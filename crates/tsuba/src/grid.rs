//! La rejilla: un widget `shader` de Iced que dibuja la pantalla de un panel.
//!
//! Iced guarda una sola `Pipeline` por tipo de primitive (`iced_wgpu-0.14.0/src/primitive.rs:207-233`), así que la
//! `GridPipeline` es compartida: tiene las tuberías, el atlas y su mapa de glifos. Lo de cada panel (buffers, uniform,
//! bind group y la caché de filas) vive en `grids`, con el `PaneId` de llave. Iced llama a `prepare` de cada
//! primitive del cuadro, luego a `draw` de cada uno y al final a `trim`, que saca los paneles que no se dibujaron.
//!
//! El widget también convierte el ratón sobre el panel en `Message::Mouse` y `Message::Wheel`, con la celda y los
//! px relativos al panel. No es genérico sobre el mensaje: publica directo los de la app.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytemuck::{Pod, Zeroable};
use cosmic_text::FamilyOwned;
use iced::widget::shader::{self, Viewport};
use iced::{Point, Rectangle, mouse, wgpu};
use tsuba_term::{Cell, Colocacion, Cursor, Mods, MouseAction, MouseButton, MouseInput, Palette};

use crate::app::Message;
use crate::atlas::{GlyphKey, Packer, Placed};
use crate::cells::{GlyphAt, Quad, RowQuads, build_cursor, build_row};
use crate::metrics::Metrics;
use crate::raster::rasterize;
use crate::screen::Screen;

pub type PaneId = u64;

/// Lado inicial del atlas, en texeles. A escala 2 caben unos dos mil glifos.
const ATLAS_START: u32 = 1024;
/// Lado máximo del atlas (64 MiB en RGBA8), o el que permita la GPU si es menor.
const ATLAS_MAX: u32 = 4096;
/// Instancias con que nace cada buffer; crece a la siguiente potencia de dos.
const MIN_INSTANCES: usize = 256;
/// Lo más que puede tardar el siguiente clic en la misma celda para contar como doble o triple.
const MULTI_CLICK: Duration = Duration::from_millis(400);

/// Lo que la app pasa para dibujar un panel.
pub struct GridView<'a> {
    pub pane: PaneId,
    pub screen: &'a Screen,
    pub metrics: Metrics,
    pub palette: Palette,
    /// El alfa de los fondos de celda: el de la placa.
    pub bg_alpha: f32,
    pub focused: bool,
    /// La fase del parpadeo; sin foco el cursor siempre se ve.
    pub cursor_on: bool,
    pub family: FamilyOwned,
    /// Los modificadores que lleva cada evento del ratón.
    pub mods: Mods,
    /// El mouse está sobre una dirección que un clic abriría.
    pub enlace: bool,
}

impl shader::Program<Message> for GridView<'_> {
    type State = Pointer;
    type Primitive = GridPrimitive;

    fn update(
        &self,
        state: &mut Pointer,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        // Iced reparte el estado por posición en el árbol: si aquí ahora va otro panel, se empieza de cero.
        if state.pane != Some(self.pane) {
            *state = Pointer {
                pane: Some(self.pane),
                ..Pointer::default()
            };
        }
        let iced::Event::Mouse(event) = event else {
            return None;
        };
        let mouse = |action, button, (cell, px), clicks| Message::Mouse {
            pane: self.pane,
            input: MouseInput {
                action,
                button,
                cell,
                px,
                mods: self.mods,
                clicks,
            },
        };
        match *event {
            mouse::Event::ButtonPressed(b) => {
                let button = button(b)?;
                let at = locate(&self.metrics, cursor.position_in(bounds)?, bounds);
                let now = Instant::now();
                let clicks = next_clicks(state.last_click, at.0, now);
                state.last_click = Some(Click {
                    at: now,
                    cell: at.0,
                    count: clicks,
                });
                state.held = Some(button);
                state.cell = Some(at.0);
                Some(
                    shader::Action::publish(mouse(MouseAction::Press, Some(button), at, clicks))
                        .and_capture(),
                )
            }
            mouse::Event::ButtonReleased(b) => {
                let button = button(b)?;
                if state.held != Some(button) {
                    return None;
                }
                state.held = None;
                // Puede soltarse fuera del panel, o con otra capa encima: la posición se toma igual.
                let at = match cursor.land().position_from(bounds.position()) {
                    Some(p) => locate(&self.metrics, p, bounds),
                    None => (state.cell.unwrap_or_default(), (0.0, 0.0)),
                };
                Some(shader::Action::publish(mouse(
                    MouseAction::Release,
                    Some(button),
                    at,
                    1,
                )))
            }
            mouse::Event::CursorMoved { .. } => {
                // Con un botón apretado el arrastre sigue aunque el puntero salga del panel o pase sobre otro.
                let p = match state.held {
                    Some(_) => cursor.land().position_from(bounds.position()),
                    None => cursor.position_in(bounds),
                };
                let Some(p) = p else {
                    state.cell = None;
                    return None;
                };
                let at = locate(&self.metrics, p, bounds);
                // Un mensaje por celda, no por px: el arrastre y los programas que siguen el ratón ven lo mismo.
                if state.cell == Some(at.0) {
                    return None;
                }
                state.cell = Some(at.0);
                Some(shader::Action::publish(mouse(
                    MouseAction::Motion,
                    state.held,
                    at,
                    1,
                )))
            }
            mouse::Event::WheelScrolled { delta } => {
                let (cell, px) = locate(&self.metrics, cursor.position_in(bounds)?, bounds);
                Some(
                    shader::Action::publish(Message::Wheel {
                        pane: self.pane,
                        delta,
                        cell,
                        px,
                    })
                    .and_capture(),
                )
            }
            _ => None,
        }
    }

    fn draw(&self, _state: &Pointer, _cursor: mouse::Cursor, _bounds: Rectangle) -> GridPrimitive {
        GridPrimitive {
            pane: self.pane,
            // Clonar las filas solo copia sus `Arc`.
            rows: self.screen.rows.clone(),
            cursor: self.screen.cursor,
            // También solo copia `Arc`: los píxeles no se clonan.
            imagenes: self.screen.imagenes.clone(),
            metrics: self.metrics,
            palette: self.palette,
            bg_alpha: self.bg_alpha,
            focused: self.focused,
            cursor_on: self.cursor_on,
            family: self.family.clone(),
        }
    }

    fn mouse_interaction(
        &self,
        _state: &Pointer,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) && self.enlace {
            mouse::Interaction::Pointer
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Text
        } else {
            mouse::Interaction::None
        }
    }
}

/// La celda y los px físicos de un punto relativo al panel, en px lógicos. Fuera del panel (en el margen de la
/// ventana o sobre otro panel) se pega al borde: nunca sale de la rejilla.
fn locate(m: &Metrics, p: Point, bounds: Rectangle) -> ((u16, u16), (f32, f32)) {
    let (cols, rows) = m.grid((bounds.width, bounds.height));
    let px = (
        (p.x * m.scale).clamp(0.0, bounds.width * m.scale),
        (p.y * m.scale).clamp(0.0, bounds.height * m.scale),
    );
    let cell = (
        ((px.0 / m.cell_w as f32) as u16).min(cols - 1),
        ((px.1 / m.cell_h as f32) as u16).min(rows - 1),
    );
    (cell, px)
}

/// El ratón sobre un panel: qué botón sigue apretado, en qué celda está y el último clic.
#[derive(Default)]
pub struct Pointer {
    pane: Option<PaneId>,
    held: Option<MouseButton>,
    cell: Option<(u16, u16)>,
    last_click: Option<Click>,
}

#[derive(Clone, Copy)]
struct Click {
    at: Instant,
    cell: (u16, u16),
    count: u8,
}

fn button(b: mouse::Button) -> Option<MouseButton> {
    match b {
        mouse::Button::Left => Some(MouseButton::Left),
        mouse::Button::Right => Some(MouseButton::Right),
        mouse::Button::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

/// 1, 2 o 3: el clic sube la cuenta si cae en la misma celda que el anterior antes de `MULTI_CLICK`. Tras el
/// triple vuelve a empezar.
fn next_clicks(last: Option<Click>, cell: (u16, u16), now: Instant) -> u8 {
    match last {
        Some(c) if c.cell == cell && now.duration_since(c.at) < MULTI_CLICK && c.count < 3 => {
            c.count + 1
        }
        _ => 1,
    }
}

#[derive(Debug)]
pub struct GridPrimitive {
    pane: PaneId,
    rows: Vec<(u64, Arc<[Cell]>)>,
    cursor: Option<Cursor>,
    imagenes: Vec<Colocacion>,
    metrics: Metrics,
    palette: Palette,
    bg_alpha: f32,
    focused: bool,
    cursor_on: bool,
    family: FamilyOwned,
}

/// Un rectángulo en px del panel.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct QuadInstance {
    pos: [f32; 2],
    size: [f32; 2],
    color: [f32; 4],
}

impl From<&Quad> for QuadInstance {
    fn from(q: &Quad) -> QuadInstance {
        QuadInstance {
            pos: [q.x, q.y],
            size: [q.w, q.h],
            color: q.color,
        }
    }
}

/// Un glifo: dónde va en px del panel y de dónde sale en el atlas, en texeles. `color` tiñe la máscara.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlyphInstance {
    pos: [f32; 2],
    size: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

/// Una imagen de kitty: el rectángulo en NDC (izquierda, arriba, derecha, abajo) y el pedazo de la textura, en
/// coordenadas de 0 a 1. Ya recortada al panel.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
struct ImageInstance {
    rect: [f32; 4],
    uv: [f32; 4],
}

/// El tamaño físico del panel, sin redondear, y el del atlas. Lo comparten las dos tuberías.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    screen: [f32; 2],
    atlas: [f32; 2],
}

const SHADER: &str = r#"
struct Globals {
    screen: vec2<f32>,
    atlas: vec2<f32>,
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var atlas_tex: texture_2d<f32>;
@group(0) @binding(2) var atlas_smp: sampler;

// La esquina del quad para cada vértice de la tira: (0,0), (1,0), (0,1), (1,1).
fn corner(i: u32) -> vec2<f32> {
    return vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
}

// De px del panel a NDC: el viewport que pone Iced es el panel entero.
fn ndc(px: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(px.x / g.screen.x * 2.0 - 1.0, 1.0 - px.y / g.screen.y * 2.0, 0.0, 1.0);
}

struct QuadOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn quad_vs(
    @builtin(vertex_index) i: u32,
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> QuadOut {
    var out: QuadOut;
    out.pos = ndc(pos + corner(i) * size);
    out.color = color;
    return out;
}

@fragment
fn quad_fs(in: QuadOut) -> @location(0) vec4<f32> {
    return in.color;
}

struct GlyphOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn glyph_vs(
    @builtin(vertex_index) i: u32,
    @location(0) pos: vec2<f32>,
    @location(1) size: vec2<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
) -> GlyphOut {
    let c = corner(i);
    var out: GlyphOut;
    out.pos = ndc(pos + c * size);
    out.uv = (uv + c * size) / g.atlas;
    out.color = color;
    return out;
}

@fragment
fn glyph_fs(in: GlyphOut) -> @location(0) vec4<f32> {
    let t = textureSample(atlas_tex, atlas_smp, in.uv);
    return vec4<f32>(in.color.rgb * t.rgb, in.color.a * t.a);
}
"#;

/// Las imágenes de kitty: un rectángulo con su textura. Va aparte de `SHADER` porque su grupo 0 es otro (la textura y
/// su muestreador, sin `Globals`: el rectángulo llega ya en NDC).
const IMAGE_SHADER: &str = r#"
@group(0) @binding(0) var image_tex: texture_2d<f32>;
@group(0) @binding(1) var image_smp: sampler;

struct ImageOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn image_vs(
    @builtin(vertex_index) i: u32,
    @location(0) rect: vec4<f32>,
    @location(1) uv: vec4<f32>,
) -> ImageOut {
    let c = vec2<f32>(f32(i & 1u), f32((i >> 1u) & 1u));
    var out: ImageOut;
    out.pos = vec4<f32>(mix(rect.xy, rect.zw, c), 0.0, 1.0);
    out.uv = mix(uv.xy, uv.zw, c);
    return out;
}

@fragment
fn image_fs(in: ImageOut) -> @location(0) vec4<f32> {
    return textureSample(image_tex, image_smp, in.uv);
}
"#;

pub struct GridPipeline {
    quads: wgpu::RenderPipeline,
    glyphs: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    atlas: Atlas,
    /// El cuadro en curso; `trim` lo sube.
    frame: u64,
    grids: HashMap<PaneId, GridGpu>,
    /// Las imágenes de kitty: su tubería, su grupo, su muestreador (lineal: casi siempre se escalan) y el formato de
    /// sus texturas, sRGB si la superficie lo es (los píxeles llegan en sRGB).
    images: wgpu::RenderPipeline,
    image_layout: wgpu::BindGroupLayout,
    image_sampler: wgpu::Sampler,
    image_format: wgpu::TextureFormat,
    /// Una textura por imagen, por su generación; las compartan los paneles. `trim` suelta las que no se dibujaron.
    textures: HashMap<u64, ImageTexture>,
}

/// Una imagen de kitty en la GPU.
struct ImageTexture {
    /// Apunta a la textura, que vive mientras él.
    bind_group: wgpu::BindGroup,
    last_frame: u64,
}

/// Lo de un panel en la GPU.
struct GridGpu {
    globals: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// La textura del atlas a la que apunta `bind_group`.
    texture_id: u64,
    under: Instances<QuadInstance>,
    glyphs: Instances<GlyphInstance>,
    over: Instances<QuadInstance>,
    rows: Vec<RowCache>,
    /// El cursor del cuadro anterior: si cambia, se vuelven a subir las instancias.
    cursor: RowQuads,
    /// Con qué se armaron las filas: otras medidas, otra paleta u otro alfa de fondo las cambian todas.
    built_with: Option<(Metrics, Palette, f32)>,
    /// La generación del atlas con que se armaron las filas.
    generation: u64,
    last_frame: u64,
    /// Las imágenes de kitty, una instancia por colocación; `image_draws` dice de cuál imagen es cada una y si va
    /// encima del texto.
    images: Instances<ImageInstance>,
    image_draws: Vec<(u64, bool)>,
}

/// Lo que se armó de una fila: sus quads y sus glifos ya ubicados en el atlas.
#[derive(Default)]
struct RowCache {
    /// 0 es «sin armar»: ninguna fila de `Screen` la tiene.
    version: u64,
    quads: RowQuads,
    glyphs: Vec<GlyphInstance>,
}

/// Un buffer de instancias que crece a la siguiente potencia de dos.
struct Instances<T> {
    label: &'static str,
    buffer: wgpu::Buffer,
    capacity: usize,
    count: u32,
    _t: PhantomData<T>,
}

impl<T: Pod> Instances<T> {
    fn new(device: &wgpu::Device, label: &'static str) -> Instances<T> {
        Instances {
            label,
            buffer: instance_buffer::<T>(device, label, MIN_INSTANCES),
            capacity: MIN_INSTANCES,
            count: 0,
            _t: PhantomData,
        }
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, items: &[T]) {
        if items.len() > self.capacity {
            self.capacity = items.len().next_power_of_two();
            self.buffer = instance_buffer::<T>(device, self.label, self.capacity);
        }
        if !items.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(items));
        }
        self.count = items.len() as u32;
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, pipeline: &wgpu::RenderPipeline) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..4, 0..self.count);
    }
}

fn instance_buffer<T>(device: &wgpu::Device, label: &str, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (capacity * size_of::<T>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Dónde quedó un glifo en el atlas.
#[derive(Clone, Copy)]
struct Slot {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    colored: bool,
}

/// La textura de glifos, compartida por todos los paneles.
struct Atlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Sube cada vez que se crea otra textura: los bind groups que apuntan a la vieja se rehacen.
    texture_id: u64,
    packer: Packer,
    max: u32,
    /// `None` es un glifo sin tinta: no se vuelve a rasterizar.
    slots: HashMap<GlyphKey, Option<Slot>>,
    /// La familia con que se rasterizó lo que hay; la llave del glifo no la incluye.
    family: Option<FamilyOwned>,
    /// Sube cada vez que el atlas se vacía: lo armado con lo de antes ya no sirve.
    generation: u64,
    /// Cuántas veces se vació en el `prepare` en curso.
    resets: u32,
    warned: bool,
}

impl Atlas {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Atlas {
        let max = device.limits().max_texture_dimension_2d.min(ATLAS_MAX);
        let packer = Packer::new(ATLAS_START, max);
        let texture = atlas_texture(device, format, packer.size());
        Atlas {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            texture_id: 0,
            packer,
            max,
            slots: HashMap::new(),
            family: None,
            generation: 0,
            resets: 0,
            warned: false,
        }
    }

    /// Al empezar el `prepare` de un panel. Otra familia dibuja otros glifos con las mismas llaves: se vacía.
    fn begin(&mut self, family: &FamilyOwned) {
        self.resets = 0;
        if self.family.as_ref() != Some(family) {
            self.family = Some(family.clone());
            self.slots.clear();
            self.packer = Packer::new(self.packer.size(), self.max);
            self.generation += 1;
        }
    }

    /// Ya se vació dos veces en este `prepare`: lo que falta queda en blanco en este cuadro.
    fn exhausted(&self) -> bool {
        self.resets >= 2
    }

    /// La instancia de `g`, rasterizándolo si hace falta; `None` si no tiene tinta o no cupo.
    fn instance(
        &mut self,
        g: &GlyphAt,
        m: &Metrics,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<GlyphInstance> {
        let slot = self.slot(&g.key, m, device, queue)?;
        Some(GlyphInstance {
            pos: [g.x, g.y],
            size: [slot.w as f32, slot.h as f32],
            uv: [slot.x as f32, slot.y as f32],
            // Los emoji llevan su color: no se tiñen, solo conservan el alfa.
            color: if slot.colored {
                [1.0, 1.0, 1.0, g.color[3]]
            } else {
                g.color
            },
        })
    }

    fn slot(
        &mut self,
        key: &GlyphKey,
        m: &Metrics,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<Slot> {
        if let Some(slot) = self.slots.get(key) {
            return *slot;
        }
        if self.exhausted() {
            return None;
        }
        // `rasterize` toma el candado de las fuentes solo mientras rasteriza este glifo.
        let family = self.family.clone().unwrap_or(FamilyOwned::Monospace);
        let Some(bitmap) = rasterize(key, m, &family) else {
            self.slots.insert(key.clone(), None);
            return None;
        };
        let (x, y) = loop {
            match self.packer.place(bitmap.w, bitmap.h) {
                Placed::At { x, y } => break (x, y),
                Placed::Grew { x, y, .. } => {
                    self.resize(device, queue, true);
                    break (x, y);
                }
                Placed::Reset => {
                    self.slots.clear();
                    self.generation += 1;
                    self.resets += 1;
                    // Pudo crecer justo antes de vaciarse; vacío, no hay nada que copiar.
                    self.resize(device, queue, false);
                    if self.exhausted() {
                        if !self.warned {
                            self.warned = true;
                            eprintln!(
                                "tsuba: el atlas de glifos no alcanza para la pantalla; algunos glifos salen en blanco"
                            );
                        }
                        return None;
                    }
                }
            }
        };

        // Lo que mide más que el atlas se recorta.
        let size = self.packer.size();
        let (w, h) = (bitmap.w.min(size - x), bitmap.h.min(size - y));
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &bitmap.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bitmap.w * 4),
                rows_per_image: Some(bitmap.h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let slot = Slot {
            x,
            y,
            w,
            h,
            colored: bitmap.colored,
        };
        self.slots.insert(key.clone(), Some(slot));
        Some(slot)
    }

    /// Lleva la textura al tamaño del empaquetador. Con `keep` copia lo que había: crecer no mueve los glifos.
    fn resize(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, keep: bool) {
        let size = self.packer.size();
        if self.texture.width() == size {
            return;
        }
        let texture = atlas_texture(device, self.texture.format(), size);
        if keep {
            // Las escrituras pendientes a la textura vieja van antes que esta copia: `write_texture` se ejecuta al
            // principio del siguiente `submit`.
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("tsuba.grid.atlas.grow"),
            });
            encoder.copy_texture_to_texture(
                self.texture.as_image_copy(),
                texture.as_image_copy(),
                self.texture.size(),
            );
            queue.submit([encoder.finish()]);
        }
        self.view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.texture = texture;
        self.texture_id += 1;
    }
}

fn atlas_texture(device: &wgpu::Device, format: wgpu::TextureFormat, size: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tsuba.grid.atlas"),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    globals: &wgpu::Buffer,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("tsuba.grid"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn render_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    stage: &str,
    attributes: &[wgpu::VertexAttribute],
    stride: usize,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("tsuba.grid"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(&format!("{stage}_vs")),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: stride as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes,
            }],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(&format!("{stage}_fs")),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                // Los fondos también se mezclan: un color con alfa deja ver lo de atrás.
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

impl shader::Pipeline for GridPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tsuba.grid"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("tsuba.grid"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tsuba.grid"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let quads = render_pipeline(
            device,
            &pipeline_layout,
            &module,
            "quad",
            &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
            size_of::<QuadInstance>(),
            format,
        );
        let glyphs = render_pipeline(
            device,
            &pipeline_layout,
            &module,
            "glyph",
            &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x4],
            size_of::<GlyphInstance>(),
            format,
        );
        // Cada texel cae en un píxel: sin filtrado.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("tsuba.grid.atlas"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        // Con una superficie sRGB el atlas también lo es, para que los emoji lleguen con su color; la máscara va en
        // el alfa, que no se convierte.
        let atlas_format = if format.is_srgb() {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tsuba.grid.image"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let images = render_pipeline(
            device,
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("tsuba.grid.image"),
                bind_group_layouts: &[&image_layout],
                push_constant_ranges: &[],
            }),
            &device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("tsuba.grid.image"),
                source: wgpu::ShaderSource::Wgsl(IMAGE_SHADER.into()),
            }),
            "image",
            &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
            size_of::<ImageInstance>(),
            format,
        );
        let image_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("tsuba.grid.image"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        GridPipeline {
            quads,
            glyphs,
            atlas: Atlas::new(device, atlas_format),
            layout,
            sampler,
            frame: 0,
            grids: HashMap::new(),
            images,
            image_layout,
            image_sampler,
            image_format: atlas_format,
            textures: HashMap::new(),
        }
    }

    /// Fin del cuadro: los paneles que no se dibujaron sueltan su estado. Si vuelven a verse, se arman de nuevo
    /// con las filas que trae su primitive.
    fn trim(&mut self) {
        let frame = self.frame;
        self.grids.retain(|_, g| g.last_frame == frame);
        self.textures.retain(|_, t| t.last_frame == frame);
        self.frame += 1;
    }
}

impl GridGpu {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        atlas: &Atlas,
        sampler: &wgpu::Sampler,
    ) -> GridGpu {
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tsuba.grid.globals"),
            size: size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        GridGpu {
            bind_group: bind_group(device, layout, &globals, &atlas.view, sampler),
            globals,
            texture_id: atlas.texture_id,
            under: Instances::new(device, "tsuba.grid.under"),
            glyphs: Instances::new(device, "tsuba.grid.glyphs"),
            over: Instances::new(device, "tsuba.grid.over"),
            rows: Vec::new(),
            cursor: RowQuads::default(),
            built_with: None,
            generation: atlas.generation,
            last_frame: 0,
            images: Instances::new(device, "tsuba.grid.images"),
            image_draws: Vec::new(),
        }
    }

    /// Todas las filas se vuelven a armar.
    fn stale(&mut self) {
        for row in &mut self.rows {
            row.version = 0;
        }
    }
}

impl shader::Primitive for GridPrimitive {
    type Pipeline = GridPipeline;

    fn prepare(
        &self,
        p: &mut GridPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        #[cfg(feature = "medir")]
        let start = Instant::now();
        let GridPipeline {
            atlas,
            grids,
            layout,
            sampler,
            frame,
            image_layout,
            image_sampler,
            image_format,
            textures,
            ..
        } = p;
        let (m, pal) = (&self.metrics, &self.palette);
        atlas.begin(&self.family);
        let gpu = grids
            .entry(self.pane)
            .or_insert_with(|| GridGpu::new(device, layout, atlas, sampler));
        gpu.last_frame = *frame;

        let mut dirty = false;
        let built_with = Some((self.metrics, self.palette, self.bg_alpha));
        if gpu.built_with != built_with {
            gpu.built_with = built_with;
            gpu.stale();
        }
        if gpu.rows.len() != self.rows.len() {
            gpu.rows.resize_with(self.rows.len(), RowCache::default);
            dirty = true;
        }

        // Solo se arman las filas con otra versión. Si el atlas se vacía a medio camino, lo ya armado apunta a
        // glifos que no están: se arma todo otra vez, una sola.
        let (cursor, cursor_glyphs) = loop {
            let generation = atlas.generation;
            if gpu.generation != generation {
                gpu.generation = generation;
                gpu.stale();
            }
            for (y, (cache, (version, cells))) in gpu.rows.iter_mut().zip(&self.rows).enumerate() {
                if cache.version == *version {
                    continue;
                }
                cache.version = *version;
                cache.quads = RowQuads::default();
                build_row(y as u16, cells, m, pal, self.bg_alpha, &mut cache.quads);
                cache.glyphs = cache
                    .quads
                    .glyphs
                    .iter()
                    .filter_map(|g| atlas.instance(g, m, device, queue))
                    .collect();
                dirty = true;
            }

            let mut cursor = RowQuads::default();
            if let Some(c) = self.cursor
                && let Some((_, cells)) = self.rows.get(usize::from(c.y))
            {
                let visible = self.cursor_on || !self.focused;
                build_cursor(&c, self.focused, visible, m, pal, &mut cursor, cells);
            }
            let cursor_glyphs: Vec<GlyphInstance> = cursor
                .glyphs
                .iter()
                .filter_map(|g| atlas.instance(g, m, device, queue))
                .collect();

            if atlas.generation == generation || atlas.exhausted() {
                break (cursor, cursor_glyphs);
            }
        };
        if cursor != gpu.cursor {
            gpu.cursor = cursor;
            dirty = true;
        }

        if dirty {
            let cursor = &gpu.cursor;
            let quads = |pick: fn(&RowQuads) -> &Vec<Quad>| -> Vec<QuadInstance> {
                gpu.rows
                    .iter()
                    .flat_map(|row| pick(&row.quads))
                    .chain(pick(cursor))
                    .map(QuadInstance::from)
                    .collect()
            };
            let under = quads(|q| &q.under);
            let over = quads(|q| &q.over);
            // El glifo invertido del cursor de bloque reemplaza al de la fila en esa celda.
            let glyphs: Vec<GlyphInstance> = gpu
                .rows
                .iter()
                .flat_map(|row| &row.glyphs)
                .filter(|g| !cursor_glyphs.iter().any(|c| c.pos == g.pos))
                .chain(&cursor_glyphs)
                .copied()
                .collect();
            gpu.under.upload(device, queue, &under);
            gpu.glyphs.upload(device, queue, &glyphs);
            gpu.over.upload(device, queue, &over);
        }

        // El atlas pudo cambiar de textura o de tamaño en este `prepare` o en el de otro panel.
        if gpu.texture_id != atlas.texture_id {
            gpu.texture_id = atlas.texture_id;
            gpu.bind_group = bind_group(device, layout, &gpu.globals, &atlas.view, sampler);
        }
        let scale = viewport.scale_factor();
        let panel = (bounds.width * scale, bounds.height * scale);

        // Las imágenes se rehacen en cada cuadro: son pocas, y la vista las mueve sin que cambie ninguna fila.
        let max = device.limits().max_texture_dimension_2d;
        let mut instances = Vec::with_capacity(self.imagenes.len());
        gpu.image_draws.clear();
        for c in &self.imagenes {
            let i = &c.imagen;
            let Some(instance) = image_instance(c, m, panel) else {
                continue;
            };
            let texture = match textures.entry(i.generacion) {
                std::collections::hash_map::Entry::Occupied(t) => t.into_mut(),
                std::collections::hash_map::Entry::Vacant(nueva) => {
                    let Some(rgba) = &i.rgba else { continue };
                    let largo = i.ancho as usize * i.alto as usize * 4;
                    if i.ancho > max || i.alto > max || rgba.len() != largo {
                        continue;
                    }
                    nueva.insert(ImageTexture {
                        bind_group: image_texture(
                            device,
                            queue,
                            image_layout,
                            image_sampler,
                            *image_format,
                            i.ancho,
                            i.alto,
                            rgba,
                        ),
                        last_frame: *frame,
                    })
                }
            };
            texture.last_frame = *frame;
            instances.push(instance);
            gpu.image_draws.push((i.generacion, c.z >= 0));
        }
        gpu.images.upload(device, queue, &instances);

        let side = atlas.texture.width() as f32;
        let globals = Globals {
            // Sin redondear: es lo que usa Iced para el viewport (`iced_wgpu` lib.rs:551).
            screen: [panel.0, panel.1],
            atlas: [side, side],
        };
        queue.write_buffer(&gpu.globals, 0, bytemuck::bytes_of(&globals));
        #[cfg(feature = "medir")]
        crate::medir::DRAW_TIMES.push(start.elapsed());
    }

    fn draw(&self, p: &GridPipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(gpu) = p.grids.get(&self.pane) else {
            return true;
        };
        pass.set_bind_group(0, &gpu.bind_group, &[]);
        gpu.under.draw(pass, &p.quads);
        // Las de z negativa entre los fondos y el texto; las demás, encima del texto y debajo del cursor.
        draw_images(p, gpu, pass, false);
        pass.set_bind_group(0, &gpu.bind_group, &[]);
        gpu.glyphs.draw(pass, &p.glyphs);
        draw_images(p, gpu, pass, true);
        pass.set_bind_group(0, &gpu.bind_group, &[]);
        gpu.over.draw(pass, &p.quads);
        true
    }
}

/// Las imágenes del panel que van encima del texto (`encima`) o debajo, cada una con su textura.
fn draw_images(p: &GridPipeline, gpu: &GridGpu, pass: &mut wgpu::RenderPass<'_>, encima: bool) {
    let mut set = false;
    for (n, (generacion, arriba)) in gpu.image_draws.iter().enumerate() {
        let Some(t) = p.textures.get(generacion).filter(|_| *arriba == encima) else {
            continue;
        };
        if !set {
            pass.set_pipeline(&p.images);
            pass.set_vertex_buffer(0, gpu.images.buffer.slice(..));
            set = true;
        }
        pass.set_bind_group(0, &t.bind_group, &[]);
        let n = n as u32;
        pass.draw(0..4, n..n + 1);
    }
}

/// La textura de una imagen y su grupo.
#[allow(clippy::too_many_arguments)]
fn image_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    format: wgpu::TextureFormat,
    ancho: u32,
    alto: u32,
    rgba: &[u8],
) -> wgpu::BindGroup {
    let size = wgpu::Extent3d {
        width: ancho,
        height: alto,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tsuba.grid.image"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(ancho * 4),
            rows_per_image: Some(alto),
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("tsuba.grid.image"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// Dónde va `c` en el panel de `panel` px físicos, recortada a él: el rectángulo en NDC y el pedazo de su textura.
/// `None` si no queda nada adentro.
fn image_instance(c: &Colocacion, m: &Metrics, panel: (f32, f32)) -> Option<ImageInstance> {
    let i = &c.imagen;
    if i.ancho == 0 || i.alto == 0 || c.ancho_px == 0 || c.alto_px == 0 {
        return None;
    }
    let x0 = c.col as f32 * m.cell_w as f32;
    let y0 = c.fila as f32 * m.cell_h as f32;
    let (w, h) = (c.ancho_px as f32, c.alto_px as f32);
    let [fx, fy, fw, fh] = c.fuente.map(|v| v as f32);
    let (iw, ih) = (i.ancho as f32, i.alto as f32);
    // Lo que se ve, en px del panel, y la parte de la textura que le toca.
    let (cx0, cy0) = (x0.max(0.0), y0.max(0.0));
    let (cx1, cy1) = ((x0 + w).min(panel.0), (y0 + h).min(panel.1));
    if cx1 <= cx0 || cy1 <= cy0 {
        return None;
    }
    let u = |x: f32| (fx + (x - x0) / w * fw) / iw;
    let v = |y: f32| (fy + (y - y0) / h * fh) / ih;
    let ndc_x = |x: f32| x / panel.0 * 2.0 - 1.0;
    let ndc_y = |y: f32| 1.0 - y / panel.1 * 2.0;
    Some(ImageInstance {
        rect: [ndc_x(cx0), ndc_y(cy0), ndc_x(cx1), ndc_y(cy1)],
        uv: [u(cx0), v(cy0), u(cx1), v(cy1)],
    })
}

#[cfg(test)]
mod image_tests {
    use super::*;
    use tsuba_term::Imagen;

    fn colocada(col: i32, fila: i32) -> Colocacion {
        Colocacion {
            imagen: Arc::new(Imagen {
                generacion: 1,
                ancho: 100,
                alto: 50,
                rgba: None,
            }),
            col,
            fila,
            ancho_px: 200,
            alto_px: 100,
            fuente: [0, 0, 100, 50],
            z: 0,
        }
    }

    fn metrics() -> Metrics {
        Metrics {
            font_px: 20.0,
            cell_w: 10,
            cell_h: 20,
            baseline: 15.0,
            scale: 1.0,
        }
    }

    #[test]
    fn an_image_lands_on_its_cell() {
        let i = image_instance(&colocada(2, 1), &metrics(), (400.0, 200.0)).unwrap();
        // De (20, 20) a (220, 120) en un panel de 400×200.
        for (a, b) in i.rect.iter().zip([-0.9, 0.8, 0.1, -0.2]) {
            assert!((a - b).abs() < 1e-6, "{:?}", i.rect);
        }
        assert_eq!(i.uv, [0.0, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn what_scrolled_up_or_spills_out_is_clipped() {
        // Subió dos filas: se ven sus últimos 60 de 100 px, y la textura desde el 40 %.
        let i = image_instance(&colocada(0, -2), &metrics(), (400.0, 200.0)).unwrap();
        assert_eq!(i.rect[1], 1.0);
        assert!((i.uv[1] - 0.4).abs() < 1e-6, "{:?}", i.uv);
        // Se sale por la derecha: se corta en el borde.
        let i = image_instance(&colocada(30, 0), &metrics(), (400.0, 200.0)).unwrap();
        assert_eq!(i.rect[2], 1.0);
        assert!((i.uv[2] - 0.5).abs() < 1e-6, "{:?}", i.uv);
        // Del todo fuera: nada.
        assert!(image_instance(&colocada(0, -6), &metrics(), (400.0, 200.0)).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wgpu::naga;

    /// Sin GPU: naga, el mismo que usa wgpu, valida el WGSL y las entradas de las dos tuberías.
    #[test]
    fn shader_is_valid_wgsl() {
        let module = naga::front::wgsl::parse_str(SHADER).expect("el WGSL se lee");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("el WGSL es válido");
        let mut entries: Vec<&str> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        entries.sort_unstable();
        assert_eq!(entries, ["glyph_fs", "glyph_vs", "quad_fs", "quad_vs"]);
    }

    /// Lo mismo con el de las imágenes de kitty.
    #[test]
    fn image_shader_is_valid_wgsl() {
        let module = naga::front::wgsl::parse_str(IMAGE_SHADER).expect("el WGSL se lee");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("el WGSL es válido");
        let mut entries: Vec<&str> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        entries.sort_unstable();
        assert_eq!(entries, ["image_fs", "image_vs"]);
    }

    #[test]
    fn locate_stays_inside_the_grid() {
        let m = Metrics {
            font_px: 16.0,
            cell_w: 10,
            cell_h: 20,
            baseline: 15.0,
            scale: 2.0,
        };
        // El panel empieza tras el margen de la ventana; el punto es relativo al panel.
        let bounds = Rectangle {
            x: 8.0,
            y: 36.0,
            width: 100.0,
            height: 60.0,
        };
        // 200 × 120 px físicos: 20 columnas y 6 filas.
        assert_eq!(
            locate(&m, Point::new(0.0, 0.0), bounds),
            ((0, 0), (0.0, 0.0))
        );
        assert_eq!(locate(&m, Point::new(4.9, 9.9), bounds).0, (0, 0));
        assert_eq!(locate(&m, Point::new(5.0, 10.0), bounds).0, (1, 1));
        // Un arrastre que pasa por el margen se pega al borde, sin salir de la rejilla.
        assert_eq!(
            locate(&m, Point::new(-8.0, -8.0), bounds),
            ((0, 0), (0.0, 0.0))
        );
        assert_eq!(
            locate(&m, Point::new(500.0, 500.0), bounds),
            ((19, 5), (200.0, 120.0))
        );
    }

    #[test]
    fn clicks_count_in_the_same_cell_and_window() {
        let t0 = Instant::now();
        let click = |count, at| {
            Some(Click {
                at,
                cell: (3, 4),
                count,
            })
        };
        assert_eq!(next_clicks(None, (3, 4), t0), 1);
        assert_eq!(
            next_clicks(click(1, t0), (3, 4), t0 + Duration::from_millis(399)),
            2
        );
        assert_eq!(
            next_clicks(click(2, t0), (3, 4), t0 + Duration::from_millis(100)),
            3
        );
        // Tras el triple, otra vez uno.
        assert_eq!(
            next_clicks(click(3, t0), (3, 4), t0 + Duration::from_millis(100)),
            1
        );
        // Otra celda, o tarde: uno.
        assert_eq!(
            next_clicks(click(1, t0), (4, 4), t0 + Duration::from_millis(100)),
            1
        );
        assert_eq!(next_clicks(click(1, t0), (3, 4), t0 + MULTI_CLICK), 1);
    }

    #[test]
    fn instance_layouts_match_their_attributes() {
        // Float32x2 ocupa 8 bytes y Float32x4 16: las instancias van sin relleno.
        assert_eq!(size_of::<QuadInstance>(), 8 + 8 + 16);
        assert_eq!(size_of::<GlyphInstance>(), 8 + 8 + 8 + 16);
        assert_eq!(size_of::<Globals>(), 16);
        assert_eq!(size_of::<ImageInstance>(), 16 + 16);
    }

    /// Con la GPU de verdad y sin ventana: una rejilla con texto y una imagen de kitty encima, dibujada con las
    /// tuberías de la app en una textura sRGB, como la superficie. Comprueba los píxeles y, con `TSUBA_IMAGENES_PNG`,
    /// guarda el cuadro para verlo a ojo.
    #[test]
    #[ignore = "usa la GPU; escribe un PNG para verlo a ojo"]
    fn paints_a_kitty_image_with_the_gpu() {
        use iced::futures::executor::block_on;
        use tsuba_term::{Attrs, HUESO, Imagen, Width};

        let instance = wgpu::Instance::default();
        let Ok(adapter) =
            block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        else {
            eprintln!("sin GPU: no se prueba");
            return;
        };
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("el dispositivo");
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let (w, h) = (448u32, 200u32);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut pipeline = <GridPipeline as shader::Pipeline>::new(&device, &queue, format);

        let metrics = Metrics::new(&FamilyOwned::Monospace, 13.5, 1.0);
        let row: Arc<[Cell]> = "texto debajo de la imagen ......"
            .chars()
            .map(|c| Cell {
                text: c.to_string().into(),
                fg: [230, 230, 230],
                bg: None,
                attrs: Attrs::default(),
                width: Width::Narrow,
                selected: false,
            })
            .collect();
        // Una imagen de 4×2 px: la mitad de arriba roja y la de abajo azul, opaca, en 8 columnas y 3 filas.
        let rgba: Vec<u8> = (0..8)
            .flat_map(|p| {
                if p < 4 {
                    [220, 30, 20, 255]
                } else {
                    [20, 60, 220, 255]
                }
            })
            .collect();
        let imagen = Colocacion {
            imagen: Arc::new(Imagen {
                generacion: 1,
                ancho: 4,
                alto: 2,
                rgba: Some(rgba.into()),
            }),
            col: 2,
            fila: 1,
            ancho_px: metrics.cell_w * 8,
            alto_px: metrics.cell_h * 3,
            fuente: [0, 0, 4, 2],
            z: 0,
        };
        let primitive = GridPrimitive {
            pane: 1,
            rows: (0..6).map(|y| (y + 1, row.clone())).collect(),
            cursor: None,
            imagenes: vec![imagen],
            metrics,
            palette: HUESO,
            bg_alpha: 1.0,
            focused: true,
            cursor_on: true,
            family: FamilyOwned::Monospace,
        };
        let bounds = Rectangle {
            x: 0.0,
            y: 0.0,
            width: w as f32,
            height: h as f32,
        };
        let viewport = Viewport::with_physical_size(iced::Size::new(w, h), 1.0);
        shader::Primitive::prepare(
            &primitive,
            &mut pipeline,
            &device,
            &queue,
            &bounds,
            &viewport,
        );

        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            shader::Primitive::draw(&primitive, &pipeline, &mut pass);
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(w * h * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(h),
                },
            },
            target.size(),
        );
        queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("se lee"));
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("la GPU termina");
        let pixels = buffer.slice(..).get_mapped_range().to_vec();
        if let Ok(path) = std::env::var("TSUBA_IMAGENES_PNG") {
            ::image::save_buffer(&path, &pixels, w, h, ::image::ExtendedColorType::Rgba8)
                .expect("el PNG");
        }
        let px = |x: u32, y: u32| {
            let o = ((y * w + x) * 4) as usize;
            [pixels[o], pixels[o + 1], pixels[o + 2]]
        };
        let (cw, ch) = (metrics.cell_w, metrics.cell_h);
        // En medio de la mitad de arriba, rojo; en medio de la de abajo, azul; fuera, el fondo.
        let arriba = px(2 * cw + 4 * cw, ch + ch * 3 / 4);
        let abajo = px(2 * cw + 4 * cw, ch + ch * 9 / 4);
        assert!(arriba[0] > 180 && arriba[2] < 80, "arriba: {arriba:?}");
        assert!(abajo[2] > 180 && abajo[0] < 80, "abajo: {abajo:?}");
        let fuera = px(w - 2, h - 2);
        assert!(fuera[0] < 100 && fuera[2] < 100, "fuera: {fuera:?}");
    }
}
