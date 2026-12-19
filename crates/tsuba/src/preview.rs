//! La vista previa: ⌘+clic en la Mac (Ctrl+Shift+clic en Linux) sobre una ruta de un panel abre una capa junto a su
//! renglón, sin taparlo nunca, con el texto y su línea marcada, el markdown dibujado o la imagen. El archivo se lee
//! fuera del hilo de la interfaz y con topes (`load`); lo que no se puede mostrar dice por qué en una línea.

use std::fs::OpenOptions;
use std::io::{Cursor, ErrorKind, Read};
use std::ops::Range;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use cosmic_text::FamilyOwned;
use iced::widget::markdown;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::{Fragment, LineHeight, Wrapping};
use iced::widget::{column, container, image, row, scrollable, space, text};
use iced::{Background, Color, Element, Fill, Font, Padding, Size, Task};
use tsuba_term::{Cell, Mods, MouseAction, MouseButton, MouseInput};

use crate::app::{App, Message};
use crate::bindings::Os;
use crate::grid::PaneId;
use crate::layers::{Layer, PreviewId, barra, sheet};
use crate::layout::Rect;
use crate::look::{self, UI_FONT, UI_SIZE, fade};
use crate::md;
use crate::palette::PALETTE;
use crate::panel_proyecto::RAMA;
use crate::paths::{Direccion, Target, path_at, url_at};
use crate::plugins::web_url;

/// Lo más que se lee de un texto o un markdown.
pub const MAX_TEXT: u64 = 512 * 1024;
/// Lo más que se muestra de un texto o un markdown, en líneas.
pub const MAX_LINES: usize = 5_000;
/// Lo más que se lee de una imagen.
pub const MAX_IMAGE: u64 = 20 * 1024 * 1024;
/// El lado más largo de una imagen, según su encabezado.
pub const MAX_SIDE: u32 = 8_192;
/// El ancho de la capa, como `.peek` del boceto.
pub const PREVIEW_W: f32 = 380.0;
/// El de la de un markdown, como `.hoja` de su boceto (J4), y los márgenes de su texto (`.md`).
const MD_W: f32 = 600.0;
const MD_PAD: Padding = Padding {
    top: 22.0,
    right: 28.0,
    bottom: 30.0,
    left: 28.0,
};
/// Lo más alto que es la capa.
pub const PREVIEW_MAX_H: f32 = 420.0;

/// El alto de cada línea del texto, como `.peek` del boceto (12px/19px).
const LINE_H: f32 = 19.0;
/// De a cuántas líneas se dibuja un texto (`drawn`): dar forma a una línea cuesta ~0.2 ms, y un texto de 5,000 líneas
/// dibujado entero congelaba la interfaz un segundo al llegar.
const CHUNK: usize = 16;
/// El margen de adentro de la hoja, como `.peek` del boceto: 12 px arriba y abajo, 14 a los lados.
const PAD_Y: f32 = 12.0;
const PAD_X: f32 = 14.0;
/// Entre el encabezado y lo que muestra, como el `margin-bottom` de `.peek .k`.
const HEADER_GAP: f32 = 10.0;
/// Entre la capa y su renglón.
const GAP: f32 = 4.0;
/// Hasta dónde se busca un `\0` para decir que un archivo es binario.
const SNIFF: usize = 8 * 1024;
/// El ancho, en px de la imagen, al que se reduce una imagen más ancha: el de la capa en una pantalla de escala 2.
const IMAGE_PX: u32 = 2 * PREVIEW_W as u32;
/// El `scrollable` de la vista previa abierta: se desplaza a la línea marcada (`App::scroll_preview`).
const PREVIEW_SCROLL: &str = "tsuba.preview";

const MISSING: &str = "no existe";
const FOLDER: &str = "es una carpeta";
const UNREADABLE: &str = "no se puede leer";
const BINARY: &str = "es binario";
const TOO_BIG: &str = "muy grande";
const NOT_A_FILE: &str = "no es un archivo";
/// Lo que dice la capa de un archivo de texto sin nada.
const EMPTY: &str = "vacío";
/// Lo que dice la capa mientras se lee el archivo.
pub const READING: &str = "leyendo…";

/// Lo que muestra una vista previa.
#[derive(Clone, Debug)]
pub enum Shown {
    /// Las líneas de un texto y la que se marca, contando desde 1.
    Text {
        lines: Vec<String>,
        focus: Option<u32>,
    },
    Markdown(Vec<markdown::Item>),
    /// La imagen, ya decodificada, y su tamaño según su encabezado.
    Image(image::Handle, (u32, u32)),
    /// Por qué no se muestra, en una línea; también «leyendo…» mientras llega.
    Refused(&'static str),
}

/// Lo que se muestra de `path`, con `line` marcada si es texto. Bloquea: se llama dentro de `spawn_blocking`.
///
/// Los metadatos deciden antes de abrir nada: un FIFO o un socket no se abren (esperarían para siempre). Se abre solo
/// un archivo regular, sin bloquear, y se vuelve a comprobar que lo es ya abierto (pudo cambiar entre una cosa y otra).
/// Se lee hasta el tope más uno: si pasa, «muy grande» sin leer el resto.
pub fn load(path: &Path, line: Option<u32>) -> Shown {
    let meta = match path.metadata() {
        Ok(meta) => meta,
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Shown::Refused(MISSING);
        }
        Err(_) => return Shown::Refused(UNREADABLE),
    };
    if meta.is_dir() {
        return Shown::Refused(FOLDER);
    }
    if !meta.is_file() {
        return Shown::Refused(NOT_A_FILE);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let shown = match ext.as_deref() {
        Some("png" | "jpg" | "jpeg" | "gif" | "webp") => picture(path, meta.len()),
        Some("md" | "markdown") => {
            read_text(path, meta.len()).map(|t| Shown::Markdown(md::leer(&md::preparar(&t, None))))
        }
        _ => read_text(path, meta.len()).map(|t| {
            let lines: Vec<String> = t.lines().map(str::to_owned).collect();
            let focus = line.filter(|&n| n >= 1 && n as usize <= lines.len());
            Shown::Text { lines, focus }
        }),
    };
    shown.unwrap_or_else(Shown::Refused)
}

/// El primero de `targets` que existe y lo que muestra (Ruling R13); si ninguno existe, «no existe» del primero.
/// Uno cuyos metadatos no se pueden leer cuenta como que existe: dirá «no se puede leer».
fn load_first(targets: &[Target]) -> (usize, Shown) {
    for (i, t) in targets.iter().enumerate() {
        match t.path.metadata() {
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            _ => return (i, load(&t.path, t.line)),
        }
    }
    (0, Shown::Refused(MISSING))
}

/// Hasta `cap` bytes de `path`, que mide `len` según sus metadatos.
fn read_capped(path: &Path, len: u64, cap: u64) -> Result<Vec<u8>, &'static str> {
    if len > cap {
        return Err(TOO_BIG);
    }
    // Sin bloquear: si entre los metadatos y aquí la ruta pasó a ser un FIFO, abrirlo no espera a quien escriba.
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| UNREADABLE)?;
    if !file.metadata().map_err(|_| UNREADABLE)?.is_file() {
        return Err(NOT_A_FILE);
    }
    let mut bytes = Vec::new();
    file.take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > cap {
        return Err(TOO_BIG);
    }
    Ok(bytes)
}

/// Un texto de hasta `MAX_TEXT` bytes y `MAX_LINES` líneas. Con un `\0` en sus primeros `SNIFF` bytes, o si no es
/// UTF-8, es binario.
fn read_text(path: &Path, len: u64) -> Result<String, &'static str> {
    let bytes = read_capped(path, len, MAX_TEXT)?;
    if bytes[..bytes.len().min(SNIFF)].contains(&0) {
        return Err(BINARY);
    }
    let text = String::from_utf8(bytes).map_err(|_| BINARY)?;
    if text.lines().count() > MAX_LINES {
        return Err(TOO_BIG);
    }
    Ok(text)
}

/// Una imagen de hasta `MAX_IMAGE` bytes. Su tamaño se lee del encabezado antes de decodificarla: con un lado de más
/// de `MAX_SIDE`, «muy grande» sin decodificar nada. La que es más ancha que `IMAGE_PX` se reduce aquí, fuera del
/// hilo de la interfaz: la capa nunca la muestra más ancha.
fn picture(path: &Path, len: u64) -> Result<Shown, &'static str> {
    let bytes = read_capped(path, len, MAX_IMAGE)?;
    let reader = || {
        ::image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .map_err(|_| UNREADABLE)
    };
    let (w, h) = reader()?.into_dimensions().map_err(|_| UNREADABLE)?;
    if w > MAX_SIDE || h > MAX_SIDE {
        return Err(TOO_BIG);
    }
    let mut decoded = reader()?.decode().map_err(|_| UNREADABLE)?;
    if w > IMAGE_PX {
        decoded = decoded.thumbnail(IMAGE_PX, MAX_SIDE);
    }
    let rgba = decoded.into_rgba8();
    let handle = image::Handle::from_rgba(rgba.width(), rgba.height(), rgba.into_raw());
    Ok(Shown::Image(handle, (w, h)))
}

/// Dónde va la capa: junto al renglón `row` (px de la ventana), empezando en `span_x`, del lado con más lugar de
/// `body` (abajo si ahí hay más que arriba), a `GAP` px. Mide `size.width` de ancho, o `body.w` si es menor, y de alto
/// `size.height`, sin pasar de `PREVIEW_MAX_H` ni del lugar de ese lado; en x se recorre a la izquierda lo necesario
/// para no salir de `body`. Nunca tapa `row` ni sale de `body`. Si no cabe ni una línea, el rect mide 0.
pub fn place(row: Rect, span_x: f32, body: Rect, size: Size) -> Rect {
    let w = size.width.min(body.w);
    let below = body.y + body.h - (row.y + row.h + GAP);
    let above = row.y - GAP - body.y;
    let h = size.height.min(PREVIEW_MAX_H).min(below.max(above));
    if h < LINE_H || w <= 0.0 {
        return Rect {
            x: body.x,
            y: body.y,
            w: 0.0,
            h: 0.0,
        };
    }
    let y = if below > above {
        row.y + row.h + GAP
    } else {
        row.y - GAP - h
    };
    let x = span_x.min(body.x + body.w - w).max(body.x);
    Rect { x, y, w, h }
}

/// El alto que pide lo que se muestra en una capa de ancho `w`. El del markdown no se sabe antes de dibujarlo: pide
/// el mayor.
fn wanted(shown: &Shown, w: f32) -> Size {
    let content = match shown {
        Shown::Text { lines, .. } => lines.len().max(1) as f32 * LINE_H,
        Shown::Markdown(_) => PREVIEW_MAX_H,
        Shown::Image(_, size) => fitted(*size, inner(w)).1,
        Shown::Refused(_) => LINE_H,
    };
    Size::new(w, 2.0 * (PAD_Y + 1.0) + UI_SIZE + HEADER_GAP + content)
}

/// El ancho que pide la capa de lo que se muestra.
fn ancho(shown: &Shown) -> f32 {
    match shown {
        Shown::Markdown(_) => MD_W,
        _ => PREVIEW_W,
    }
}

/// El ancho de adentro de una hoja de ancho `w`: sin su margen ni su borde.
fn inner(w: f32) -> f32 {
    (w - 2.0 * (PAD_X + 1.0)).max(0.0)
}

/// Una imagen de `(w, h)` px ajustada al ancho `room`, sin agrandarla.
fn fitted((w, h): (u32, u32), room: f32) -> (f32, f32) {
    let width = (w as f32).min(room);
    (width, width * h as f32 / (w as f32).max(1.0))
}

/// Una vista previa: lo que se pidió, lo que se muestra y dónde está su renglón.
pub struct Preview {
    pub id: PreviewId,
    /// Los candidatos de `path_at`, en orden; `chosen` es el que se abrió.
    targets: Vec<Target>,
    chosen: usize,
    pub shown: Shown,
    /// El renglón del clic en px de la ventana (Ruling R3), que empieza donde el panel, y cuánto mide una celda: con
    /// el `span` de la ruta elegida dan dónde empieza la capa.
    row: Rect,
    cell_w: f32,
    /// La ruta del encabezado, con `~` por la casa.
    title: String,
    /// Dónde dejó la persona el `scrollable` (`on_scroll`); `None` hasta que se mueve, y entonces va a `focus`.
    scrolled: Option<f32>,
}

/// Cuánto se corre una capa en `at` mientras se funde, si sin correrse le tocaría `rise`: se aleja de su renglón `row`
/// (Ruling R16). La de abajo entra subiendo desde más abajo y la de arriba bajando desde más arriba, y ninguna pasa del
/// borde de `body`: si no hay lugar, solo se funde.
fn rise_away(at: Rect, row: Rect, body: Rect, rise: f32) -> f32 {
    if at.y + at.h <= row.y {
        -rise.min(at.y - body.y).max(0.0)
    } else {
        rise.min(body.y + body.h - (at.y + at.h)).max(0.0)
    }
}

/// El alto de lo que se ve de lo que muestra una capa en `at`: sin su margen, su borde ni su encabezado.
fn seen(at: Rect) -> f32 {
    at.h - 2.0 * (PAD_Y + 1.0) - UI_SIZE - HEADER_GAP
}

/// Adónde va el `scrollable` de `p` en `at`, en px desde arriba: adonde lo dejó la persona; si no lo movió, a su línea
/// marcada, a media altura, y sin línea, arriba.
fn offset(p: &Preview, at: Rect) -> f32 {
    match (p.scrolled, &p.shown) {
        (Some(y), _) => y,
        (None, Shown::Text { focus: Some(n), .. }) => {
            ((*n - 1) as f32 * LINE_H - (seen(at) - LINE_H) / 2.0).max(0.0)
        }
        _ => 0.0,
    }
}

/// Las líneas de un texto de `len` líneas que se dibujan si el `scrollable` está en `offset` y se ven `seen` px: las
/// que se ven y al menos `CHUNK` más de cada lado, en tramos de `CHUNK`. Así el rango cambia cada `CHUNK` líneas y
/// no con cada px, y mientras no cambia cada renglón conserva su texto ya dispuesto (Ruling R17).
fn drawn(len: usize, offset: f32, seen: f32) -> Range<usize> {
    let seen = seen.max(0.0);
    let offset = offset.min(len as f32 * LINE_H - seen).max(0.0);
    let top = (offset / LINE_H) as usize;
    let bottom = ((offset + seen) / LINE_H).ceil() as usize;
    let start = (top / CHUNK).saturating_sub(1) * CHUNK;
    let end = (bottom.div_ceil(CHUNK) + 1) * CHUNK;
    start.min(len)..end.min(len)
}

/// Las vistas previas que se ven: la de arriba y las que se van.
#[derive(Default)]
pub struct Previews {
    next: PreviewId,
    open: Vec<Preview>,
    /// Cuántas capas había debajo de la de arriba tras el último mensaje (`App::tick_layers`).
    below: usize,
}

/// Si el clic con `mods` abre la vista previa: ⌘ en la Mac, Ctrl+Shift en Linux.
fn opens_preview(os: Os, mods: Mods) -> bool {
    let has = |bits: u16| mods.0 & bits == bits;
    match os {
        Os::Mac => has(Mods::SUPER),
        Os::Linux => has(Mods::CTRL | Mods::SHIFT),
    }
}

/// `path` con `~` por la casa.
pub(crate) fn tilde(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// Las familias por nombre: la de la rejilla llega como `FamilyOwned` y un `Font` de iced pide `&'static str`. Se
/// fuga un nombre por familia distinta: a lo más, las instaladas (Ajustes → Fuente las enseña todas).
///
/// La monoespaciada del sistema también va por el suyo (`font::mono`): con `Font::MONOSPACE`, iced busca un kanji en
/// las demás monoespaciadas, y en macOS escoge una de avance infinito (`font::drop_undrawable`) que se come el renglón.
pub(crate) fn grid_font(family: &FamilyOwned) -> Font {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let FamilyOwned::Name(name) = family else {
        return crate::font::mono().map_or(Font::MONOSPACE, Font::with_name);
    };
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let name = match names.iter().find(|n| **n == name.as_str()) {
        Some(n) => *n,
        None => {
            let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
            names.push(leaked);
            leaked
        }
    };
    Font::with_name(name)
}

/// Lee los candidatos en un hilo de tokio para lo que bloquea: un montaje lento no congela la interfaz. Si el hilo
/// falla, «no se puede leer».
fn read_preview(id: PreviewId, targets: Vec<Target>) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || load_first(&targets))
                .await
                .unwrap_or((0, Shown::Refused(UNREADABLE)))
        },
        move |(chosen, shown)| Message::Preview(id, chosen, shown),
    )
}

impl App {
    /// ⌘+clic (Ctrl+Shift+clic en Linux) sobre un panel: si hay una dirección web bajo el clic, la abre (`App::abrir_direccion`);
    /// si hay una página, también (`App::abrir_html`); si hay otra ruta, abre una vista previa nueva
    /// (la que estuviera arriba se va), «leyendo…», y devuelve la lectura. Ese clic, su arrastre y su suelta no van al
    /// PTY (`App::eats`). Sin ruta, `None`, y el clic sigue como siempre. El segundo clic de un doble clic (y los que
    /// le siguen) sobre la ruta no abre otra: se lo come, como al primero.
    pub(crate) fn cmd_click(&mut self, pane: PaneId, input: &MouseInput) -> Option<Task<Message>> {
        if input.action != MouseAction::Press
            || input.button != Some(MouseButton::Left)
            || !opens_preview(self.os, input.mods)
        {
            return None;
        }
        let (col, line) = input.cell;
        let slot = self.panes.get(&pane)?;
        let rows: Vec<&[Cell]> = slot.screen.rows.iter().map(|(_, r)| &**r).collect();
        if let Some(Direccion { url, .. }) =
            url_at(&rows, usize::from(line), col).filter(|d| web_url(&d.url))
        {
            if input.clicks == 1 {
                self.abrir_direccion(url);
            }
            self.eaten = Some((pane, MouseButton::Left));
            return Some(Task::none());
        }
        let cells = rows.get(usize::from(line))?;
        let cwd = slot.pwd.as_deref().or(slot.proc_cwd.as_deref());
        let targets = path_at(cells, col, cwd, self.home.as_deref());
        if targets.is_empty() {
            return None;
        }
        if input.clicks > 1 {
            self.eaten = Some((pane, MouseButton::Left));
            return Some(Task::none());
        }
        let (_, at) = self.visible().into_iter().find(|(id, _)| *id == pane)?;
        let (cell_w, cell_h) = self.min_cell();
        let row = Rect {
            y: at.y + f32::from(line) * cell_h,
            h: cell_h,
            ..at
        };
        self.eaten = Some((pane, MouseButton::Left));
        Some(
            self.abrir_html(&targets, row, cell_w)
                .unwrap_or_else(|| self.show_preview(targets, row, cell_w)),
        )
    }

    /// La dirección web que abriría un clic ahora: la que tiene el mouse encima con la tecla de `opens_preview` apretada, y
    /// su panel. Con una capa abierta, ninguna.
    pub(crate) fn direccion_a_la_vista(&self) -> Option<(PaneId, Rect, Direccion)> {
        if !opens_preview(self.os, crate::keys::mods(self.modifiers)) || self.layers.top().is_some()
        {
            return None;
        }
        let p = self.pointer;
        let dentro = |r: &Rect| p.x >= r.x && p.x < r.x + r.w && p.y >= r.y && p.y < r.y + r.h;
        let (id, r) = self.visible().into_iter().find(|(_, r)| dentro(r))?;
        let (cell_w, cell_h) = self.min_cell();
        let (col, line) = ((p.x - r.x) / cell_w, (p.y - r.y) / cell_h);
        let slot = self.panes.get(&id)?;
        let rows: Vec<&[Cell]> = slot.screen.rows.iter().map(|(_, r)| &**r).collect();
        let direccion = url_at(&rows, line as usize, col as u16).filter(|d| web_url(&d.url))?;
        Some((id, r, direccion))
    }

    /// La vista previa de `path` que pide un plugin, en la línea `line`: junto al primer renglón del panel con foco
    /// (o arriba del cuerpo, sin panel). Una ruta relativa es de la carpeta de ese panel.
    pub(crate) fn preview_file(&mut self, path: PathBuf, line: Option<u32>) -> Task<Message> {
        let focused = self.tabs.get(self.active).map(|t| t.focus);
        let path = match focused.and_then(|id| self.panes.get(&id)) {
            Some(slot) if path.is_relative() => {
                match slot.pwd.as_ref().or(slot.proc_cwd.as_ref()) {
                    Some(cwd) => cwd.join(path),
                    None => path,
                }
            }
            _ => path,
        };
        let at = self
            .visible()
            .into_iter()
            .find(|(id, _)| Some(*id) == focused)
            .map_or(self.body(), |(_, r)| r);
        let (cell_w, cell_h) = self.min_cell();
        let row = Rect { h: cell_h, ..at };
        let target = Target {
            path,
            line,
            col: None,
            span: (0, 0),
        };
        self.show_preview(vec![target], row, cell_w)
    }

    /// Abre una vista previa nueva de `targets` junto a `row` (la que estuviera arriba se va), «leyendo…», y devuelve
    /// la lectura.
    pub(crate) fn show_preview(
        &mut self,
        targets: Vec<Target>,
        row: Rect,
        cell_w: f32,
    ) -> Task<Message> {
        let title = targets
            .first()
            .map(|t| tilde(&t.path, self.home.as_deref()))
            .unwrap_or_default();
        self.previews.next += 1;
        let id = self.previews.next;
        self.previews.open.push(Preview {
            id,
            targets: targets.clone(),
            chosen: 0,
            shown: Shown::Refused(READING),
            row,
            cell_w,
            title,
            scrolled: None,
        });
        self.layers.open(Layer::Preview(id), self.now);
        read_preview(id, targets)
    }

    /// Llegó la lectura de `id`: se muestra si sigue arriba, y se desplaza a su línea; si no, se descarta.
    pub(crate) fn preview_landed(
        &mut self,
        id: PreviewId,
        chosen: usize,
        shown: Shown,
    ) -> Task<Message> {
        if self.layers.top() != Some(&Layer::Preview(id)) {
            return Task::none();
        }
        let home = self.home.clone();
        let Some(p) = self.previews.open.iter_mut().find(|p| p.id == id) else {
            return Task::none();
        };
        if let Some(t) = p.targets.get(chosen) {
            p.chosen = chosen;
            p.title = tilde(&t.path, home.as_deref());
        }
        p.shown = shown;
        p.scrolled = None;
        self.scroll_preview(id)
    }

    /// Lleva el `scrollable` de la vista previa `id` adonde lo dejó la persona; si no lo movió, a su línea marcada, a
    /// media altura, y sin línea, arriba. El estado del `scrollable` es de iced, que lo reparte por posición en el
    /// árbol: hay que decírselo al abrir y cada vez que la capa cambia de lugar en la pila.
    fn scroll_preview(&self, id: PreviewId) -> Task<Message> {
        match self.scroll_offset(id) {
            Some(y) => operation::scroll_to(PREVIEW_SCROLL, AbsoluteOffset { x: 0.0, y }),
            None => Task::none(),
        }
    }

    /// Adónde lleva `scroll_preview` el `scrollable` de la vista previa `id`, en px desde arriba.
    fn scroll_offset(&self, id: PreviewId) -> Option<f32> {
        let p = self.previews.open.iter().find(|p| p.id == id)?;
        Some(offset(p, self.preview_rect(id)?))
    }

    /// Suelta las capas que terminaron de irse y las vistas previas que ya no se ven. Si con eso cambió cuántas capas
    /// hay debajo de la de arriba, la de arriba cambió de lugar en la pila y sus widgets pudieron tomar el estado de
    /// otros (el `stack` de iced lo reparte por posición): la vista previa se vuelve a llevar a su línea, y la paleta
    /// y el panel del proyecto vuelven a pedir el foco para su campo (Ruling R17).
    pub(crate) fn tick_layers(&mut self) -> Task<Message> {
        self.layers.tick(self.now);
        let visible = self.layers.visible(self.now);
        self.previews
            .open
            .retain(|p| visible.contains(&Layer::Preview(p.id)));
        self.sheet_scroll
            .retain(|(n, i), _| visible.contains(&Layer::Plugin(n.clone(), i.clone())));
        let below = visible.len() - usize::from(self.layers.top().is_some());
        let moved = std::mem::replace(&mut self.previews.below, below) != below;
        match self.layers.top() {
            Some(&Layer::Preview(id)) if moved => self.scroll_preview(id),
            Some(Layer::Palette) if moved => operation::focus(PALETTE),
            Some(Layer::Proyecto(_)) if moved && self.panel_rama.is_some() => {
                operation::focus(RAMA)
            }
            Some(Layer::Plugin(name, id)) if moved => self.scroll_sheet(name, id),
            _ => Task::none(),
        }
    }

    /// El `scrollable` de la vista previa `id` se movió (`on_scroll`): se recuerda, para volver ahí si cambia de lugar
    /// en la pila.
    pub(crate) fn preview_scrolled(&mut self, id: PreviewId, y: f32) {
        if let Some(p) = self.previews.open.iter_mut().find(|p| p.id == id) {
            p.scrolled = Some(y);
        }
    }

    /// Dónde se dibuja la vista previa `id` en el instante del último cuadro: su rect, corrido lo que va del fundido
    /// sin acercarse a su renglón ni salir del cuerpo (`rise_away`).
    pub(crate) fn preview_drawn(&self, id: PreviewId) -> Option<Rect> {
        let p = self.previews.open.iter().find(|p| p.id == id)?;
        let at = self.preview_rect(id)?;
        let rise = self
            .layers
            .rise(&Layer::Preview(id), self.now, self.reducir);
        let shift = rise_away(at, p.row, self.body(), rise);
        Some(Rect {
            y: at.y + shift,
            ..at
        })
    }

    /// Dónde está la vista previa `id`, en px lógicos de la ventana.
    pub(crate) fn preview_rect(&self, id: PreviewId) -> Option<Rect> {
        let p = self.previews.open.iter().find(|p| p.id == id)?;
        let body = self.body();
        let span_x = p.row.x + f32::from(p.targets[p.chosen].span.0) * p.cell_w;
        let w = ancho(&p.shown).min(body.w);
        Some(place(p.row, span_x, body, wanted(&p.shown, w)))
    }

    /// La vista previa `id` en el instante del último cuadro.
    pub(crate) fn preview_view(&self, id: PreviewId) -> Element<'_, Message> {
        let layer = Layer::Preview(id);
        match (
            self.previews.open.iter().find(|p| p.id == id),
            self.preview_rect(id),
            self.preview_drawn(id),
        ) {
            (Some(p), Some(at), Some(drawn)) if at.w > 0.0 => preview(
                p,
                at,
                self.layers.alpha(&layer, self.now),
                drawn.y - at.y,
                self.ui_advance,
                grid_font(&self.family),
                self.layers.top() == Some(&layer),
                self.reducir,
            ),
            _ => space().into(),
        }
    }
}

/// La vista previa `p` en `at`, con su fundido (`alpha`, y `rise` px más abajo, o más arriba si es negativo), el avance
/// de la letra de la interfaz y la de la rejilla (`font`). Arriba, «VISTA PREVIA · ruta», cortada por la izquierda si
/// no cabe; debajo, lo que muestra, en un `scrollable`. Solo la abierta (`open`) lleva el id del `scrollable`, para que
/// `scroll_to` no mueva la que se va, y solo en ella responde lo que se toca adentro. Con `reducir`, eso cambia de golpe.
#[allow(clippy::too_many_arguments)]
pub fn preview<'a>(
    p: &'a Preview,
    at: Rect,
    alpha: f32,
    rise: f32,
    advance: f32,
    font: Font,
    open: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let dim = fade(look::tenue(), alpha);
    let md = matches!(p.shown, Shown::Markdown(_));
    let (room, ruta) = if md {
        let room = (at.w - 2.0 - MD_PAD.x()).max(0.0);
        (room, fade(look::apagado(), alpha))
    } else {
        (inner(at.w), dim)
    };
    let header = text(fit_left(&p.title, room, advance))
        .font(UI_FONT)
        .size(UI_SIZE)
        .line_height(1.0)
        .wrapping(Wrapping::None)
        .color(ruta);
    // Una línea en tenue: por qué no se muestra, o que no hay nada que mostrar.
    let note = |why: &'static str| {
        text(why)
            .font(UI_FONT)
            .size(UI_SIZE)
            .line_height(LineHeight::Absolute(LINE_H.into()))
            .wrapping(Wrapping::None)
            .color(dim)
            .into()
    };
    let body: Element<'a, Message> = match &p.shown {
        Shown::Text { lines, .. } if lines.is_empty() => note(EMPTY),
        Shown::Text { lines, focus } => {
            text_lines(lines, *focus, font, alpha, offset(p, at), seen(at))
        }
        Shown::Markdown(items) => md::ver(items, room, font, alpha, reducir, open),
        Shown::Image(handle, size) => {
            let (w, h) = fitted(*size, room);
            image(handle.clone())
                .width(w)
                .height(h)
                .opacity(alpha)
                .into()
        }
        Shown::Refused(why) => note(why),
    };
    // El markdown va en la hoja del boceto (`.hoja`): una línea bajo la ruta y márgenes anchos, dentro de lo que se
    // desplaza.
    let margen = if md { MD_PAD } else { Padding::ZERO };
    let mut list = scrollable(container(body).width(Fill).padding(margen).clip(true))
        .direction(Direction::Vertical(
            Scrollbar::new().width(3).scroller_width(3),
        ))
        .height(Fill)
        .style(move |_, _| barra(alpha));
    if open {
        let id = p.id;
        list = list
            .id(PREVIEW_SCROLL)
            .on_scroll(move |v| Message::PreviewScrolled(id, v.absolute_offset().y));
    }
    let hoja = if md {
        let linea = fade(look::linea_suave(), alpha);
        let linea = container(space())
            .width(Fill)
            .height(1)
            .style(move |_| container::Style::default().background(linea));
        let header = container(header).padding([PAD_Y, MD_PAD.left]);
        container(column![header, linea, list]).padding(1)
    } else {
        container(column![header, list].spacing(HEADER_GAP)).padding([PAD_Y, PAD_X])
    };
    sheet(hoja.clip(true), at, alpha, rise, open)
}

/// «VISTA PREVIA · ruta» en `room` px con `advance` por letra: si no cabe, la ruta pierde su principio («…»), que el
/// archivo es lo que importa.
fn fit_left(path: &str, room: f32, advance: f32) -> String {
    const LABEL: &str = "VISTA PREVIA · ";
    let fits = (room / advance.max(1.0)).floor() as usize;
    let chars = path.chars().count();
    let left = fits.saturating_sub(LABEL.chars().count());
    if chars <= left {
        return format!("{LABEL}{path}");
    }
    let keep: String = path.chars().skip(chars - left.saturating_sub(1)).collect();
    format!("{LABEL}…{keep}")
}

/// Las líneas de un texto, en la letra de la rejilla a `UI_SIZE`, cada una con su número en tenue; la `focus`, con
/// fondo `look::linea_suave`. Una línea larga se corta en el borde. Solo se dibujan las que se ven desde `offset`, en
/// `seen` px, y un margen (`drawn`); las demás son un espacio arriba y otro abajo, y el alto es el del texto entero.
fn text_lines<'a>(
    lines: &'a [String],
    focus: Option<u32>,
    font: Font,
    alpha: f32,
    offset: f32,
    seen: f32,
) -> Element<'a, Message> {
    let (ink, dim, soft) = (
        fade(look::tinta(), alpha),
        fade(look::tenue(), alpha),
        fade(look::linea_suave(), alpha),
    );
    let digits = lines.len().max(1).to_string().len();
    let cell = |content: Fragment<'a>, color: Color| {
        text(content)
            .font(font)
            .size(UI_SIZE)
            .line_height(LineHeight::Absolute(LINE_H.into()))
            .wrapping(Wrapping::None)
            .color(color)
    };
    let range = drawn(lines.len(), offset, seen);
    let gap = |n: usize| space().height(n as f32 * LINE_H).into();
    let above = gap(range.start);
    let below = gap(lines.len() - range.end);
    let rows = lines[range.clone()].iter().zip(range).map(|(line, i)| {
        let n = i + 1;
        let marked = focus.is_some_and(|f| f as usize == n);
        container(
            row![
                cell(format!("{n:>digits$}").into(), dim),
                cell(line.as_str().into(), ink)
            ]
            .spacing(UI_SIZE),
        )
        .width(Fill)
        .height(LINE_H)
        .clip(true)
        .style(move |_| container::Style {
            background: marked.then_some(Background::Color(soft)),
            ..container::Style::default()
        })
        .into()
    });
    column(std::iter::once(above).chain(rows).chain([below])).into()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use iced::futures::channel::mpsc;
    use proptest::prelude::*;
    use tsuba_term::{Attrs, Cell, Cmd, CommandSpec, HUESO, Width};

    use super::*;
    use crate::header::tests::render;
    use crate::look::LENTO;
    use crate::tab_life::tests::with_tabs;

    /// Una carpeta temporal propia de la prueba `name`, vacía.
    pub(crate) fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-preview-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("carpeta temporal");
        dir
    }

    fn refused(shown: &Shown) -> Option<&'static str> {
        match shown {
            Shown::Refused(why) => Some(why),
            _ => None,
        }
    }

    #[test]
    fn load_reads_text_and_keeps_the_line() {
        let dir = scratch("text");
        let file = dir.join("a.rs");
        std::fs::write(&file, "uno\ndos\ntres\n").unwrap();
        match load(&file, Some(2)) {
            Shown::Text { lines, focus } => {
                assert_eq!(lines, ["uno", "dos", "tres"]);
                assert_eq!(focus, Some(2));
            }
            other => panic!("{other:?}"),
        }
        // Una línea que no está no se marca.
        assert!(matches!(
            load(&file, Some(9)),
            Shown::Text { focus: None, .. }
        ));
        assert!(matches!(load(&file, None), Shown::Text { focus: None, .. }));
    }

    #[test]
    fn load_refuses_what_it_cannot_show() {
        let dir = scratch("refuses");
        assert_eq!(refused(&load(&dir.join("nada.rs"), None)), Some(MISSING));
        // Debajo de un archivo no hay nada.
        std::fs::write(dir.join("f"), "x").unwrap();
        assert_eq!(refused(&load(&dir.join("f/x"), None)), Some(MISSING));
        assert_eq!(refused(&load(&dir, None)), Some(FOLDER));

        let binary = dir.join("a.bin");
        std::fs::write(&binary, b"ELF\0\x01\x02").unwrap();
        assert_eq!(refused(&load(&binary, None)), Some(BINARY));
        let latin1 = dir.join("latin1.txt");
        std::fs::write(&latin1, b"canci\xf3n").unwrap();
        assert_eq!(refused(&load(&latin1, None)), Some(BINARY));

        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'a'; MAX_TEXT as usize + 1]).unwrap();
        assert_eq!(refused(&load(&big, None)), Some(TOO_BIG));
        let long = dir.join("long.md");
        std::fs::write(&long, "x\n".repeat(MAX_LINES + 1)).unwrap();
        assert_eq!(refused(&load(&long, None)), Some(TOO_BIG));
        // Justo en los topes, sí.
        let edge = dir.join("edge.txt");
        std::fs::write(&edge, "x\n".repeat(MAX_LINES)).unwrap();
        assert!(matches!(load(&edge, None), Shown::Text { .. }));

        // Un FIFO no se abre: abrirlo esperaría a quien escriba.
        let fifo = dir.join("fifo");
        let c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        assert_eq!(refused(&load(&fifo, None)), Some(NOT_A_FILE));

        // Sin permiso de lectura; como root sí se puede leer, y no hay nada que probar.
        let locked = dir.join("locked.txt");
        std::fs::write(&locked, "x").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        if unsafe { libc::geteuid() } == 0 {
            eprintln!("aviso: corre como root, se salta «no se puede leer»");
        } else {
            assert_eq!(refused(&load(&locked, None)), Some(UNREADABLE));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un PNG de `w` × `h`, gris.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        ::image::DynamicImage::ImageRgba8(::image::RgbaImage::from_pixel(
            w,
            h,
            ::image::Rgba([90, 90, 90, 255]),
        ))
        .write_to(&mut Cursor::new(&mut out), ::image::ImageFormat::Png)
        .unwrap();
        out
    }

    #[test]
    fn load_shows_images_and_markdown() {
        let dir = scratch("media");
        let pic = dir.join("a.PNG");
        std::fs::write(&pic, png(2, 2)).unwrap();
        assert!(matches!(load(&pic, None), Shown::Image(_, (2, 2))));
        // Más de `MAX_SIDE` de lado: «muy grande», del encabezado, sin decodificar.
        let tall = dir.join("tall.png");
        std::fs::write(&tall, png(1, MAX_SIDE + 1)).unwrap();
        assert_eq!(refused(&load(&tall, None)), Some(TOO_BIG));
        // Una imagen que no lo es.
        let fake = dir.join("fake.jpg");
        std::fs::write(&fake, "hola").unwrap();
        assert_eq!(refused(&load(&fake, None)), Some(UNREADABLE));

        let md = dir.join("leeme.md");
        std::fs::write(&md, "# hola").unwrap();
        match load(&md, None) {
            Shown::Markdown(items) => assert_eq!(items.len(), 1),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_candidate_that_exists_is_shown() {
        let dir = scratch("candidates");
        std::fs::write(dir.join("a.rs"), "x").unwrap();
        let target = |p: &str| Target {
            path: dir.join(p),
            line: None,
            col: None,
            span: (0, 0),
        };
        let (i, shown) = load_first(&[target("ver a.rs ya"), target("a.rs")]);
        assert_eq!(i, 1);
        assert!(matches!(shown, Shown::Text { .. }));
        // Si ninguno existe, «no existe» del primero.
        let (i, shown) = load_first(&[target("x"), target("y")]);
        assert_eq!((i, refused(&shown)), (0, Some(MISSING)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    const BODY: Rect = Rect {
        x: 50.0,
        y: 60.0,
        w: 1000.0,
        h: 700.0,
    };

    fn line_at(y: f32) -> Rect {
        Rect {
            x: BODY.x,
            y,
            w: BODY.w,
            h: 16.0,
        }
    }

    #[test]
    fn place_prefers_the_roomier_side() {
        let size = Size::new(PREVIEW_W, 200.0);
        // Cerca de arriba: debajo, a 4 px.
        let row = line_at(80.0);
        let at = place(row, 300.0, BODY, size);
        assert_eq!(
            at,
            Rect {
                x: 300.0,
                y: 100.0,
                w: PREVIEW_W,
                h: 200.0
            }
        );
        // Cerca de abajo: arriba, a 4 px.
        let row = line_at(700.0);
        let at = place(row, 300.0, BODY, size);
        assert_eq!(
            at,
            Rect {
                x: 300.0,
                y: 496.0,
                w: PREVIEW_W,
                h: 200.0
            }
        );
        // Cerca del borde derecho: se recorre a la izquierda.
        let at = place(row, 1000.0, BODY, size);
        assert_eq!(at.x, BODY.x + BODY.w - PREVIEW_W);
        // Nunca más alto que `PREVIEW_MAX_H`, ni que el lugar del lado elegido.
        let at = place(line_at(80.0), 300.0, BODY, Size::new(PREVIEW_W, 2000.0));
        assert_eq!(at.h, PREVIEW_MAX_H);
        let short = Rect { h: 300.0, ..BODY };
        let at = place(
            line_at(BODY.y + 100.0),
            300.0,
            short,
            Size::new(PREVIEW_W, 2000.0),
        );
        assert_eq!((at.y, at.h), (BODY.y + 120.0, 300.0 - 120.0));
        // Un cuerpo angosto: la capa mide lo que él.
        let narrow = Rect { w: 200.0, ..BODY };
        assert_eq!(place(line_at(80.0), 120.0, narrow, size).w, 200.0);
        // Un cuerpo más chico que una línea: el rect mide 0.
        let tiny = Rect { h: 16.0, ..BODY };
        let at = place(
            Rect {
                y: BODY.y,
                ..line_at(0.0)
            },
            300.0,
            tiny,
            size,
        );
        assert_eq!((at.w, at.h), (0.0, 0.0));
    }

    proptest! {
        #[test]
        fn preview_never_covers_its_row(
            bx in 0f32..400., by in 0f32..400., bw in 0f32..2000., bh in 0f32..1500.,
            rh in 1f32..40., ry in 0f32..1., sx in 0f32..1., w in 0f32..800., h in 0f32..900.,
            rise in 0f32..=crate::look::LAYER_RISE,
        ) {
            let body = Rect { x: bx, y: by, w: bw, h: bh };
            prop_assume!(rh <= bh);
            let row = Rect { x: bx, y: by + ry * (bh - rh), w: bw, h: rh };
            let span_x = row.x + sx * row.w;
            let at = place(row, span_x, body, Size::new(w, h));
            if at.w > 0.0 && at.h > 0.0 {
                const EPS: f32 = 1e-3;
                prop_assert!(at.y + at.h <= row.y + EPS || at.y >= row.y + row.h - EPS, "{at:?} tapa {row:?}");
                prop_assert!(at.x >= body.x - EPS && at.x + at.w <= body.x + body.w + EPS, "{at:?} fuera de {body:?}");
                prop_assert!(at.y >= body.y - EPS && at.y + at.h <= body.y + body.h + EPS, "{at:?} fuera de {body:?}");
                prop_assert!(at.h <= PREVIEW_MAX_H && at.w <= w);
                // Mientras se funde, corrida, tampoco (Ruling R16).
                let y = at.y + rise_away(at, row, body, rise);
                prop_assert!(y + at.h <= row.y + EPS || y >= row.y + row.h - EPS, "{y} tapa {row:?} al fundirse");
                prop_assert!(y >= body.y - EPS && y + at.h <= body.y + body.h + EPS, "{y} sale de {body:?} al fundirse");
            }
        }
    }

    fn cell(text: &str) -> Cell {
        Cell {
            text: text.into(),
            fg: HUESO.fg,
            bg: None,
            attrs: Attrs::default(),
            width: Width::Narrow,
            selected: false,
        }
    }

    /// Una app de una pestaña cuyo panel (el 100) es un proceso de verdad, con `text` en su primera fila y `cwd` como
    /// carpeta: el hilo del panel nunca despierta a la app, así que la fila se queda.
    pub(crate) fn with_row(text: &str, cwd: &Path) -> App {
        with_row_at(text, 0, cwd)
    }

    /// Como `with_row`, con `text` en la fila `line` y las de antes vacías.
    fn with_row_at(text: &str, line: usize, cwd: &Path) -> App {
        let mut app = with_tabs(&["a"], 0);
        let (tx, _rx) = mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
        let size = app.grid_size(app.body());
        let sleep = CommandSpec {
            program: "sleep".into(),
            args: vec!["30".into()],
        };
        app.spawn(100, size, Some(cwd.to_path_buf()), Some(sleep), None)
            .expect("el panel");
        let slot = app.panes.get_mut(&100).expect("el panel");
        slot.pwd = Some(cwd.to_path_buf());
        let cells: Arc<[Cell]> = text.chars().map(|c| cell(&c.to_string())).collect();
        slot.screen.rows = vec![(1, Arc::from([])); line];
        slot.screen.rows.push((1, cells));
        app
    }

    pub(crate) fn press(cell: (u16, u16), mods: Mods, action: MouseAction) -> Message {
        Message::Mouse {
            pane: 100,
            input: MouseInput {
                action,
                button: Some(MouseButton::Left),
                cell,
                px: (0.0, 0.0),
                mods,
                clicks: 1,
            },
        }
    }

    fn clicks(app: &App) -> usize {
        app.sent
            .borrow()
            .iter()
            .filter(|(id, c)| *id == 100 && matches!(c, Cmd::Mouse(_)))
            .count()
    }

    #[test]
    fn cmd_click_opens_and_never_reaches_the_pty() {
        let dir = scratch("click");
        for (os, mods) in [
            (Os::Mac, Mods(Mods::SUPER)),
            (Os::Linux, Mods(Mods::CTRL | Mods::SHIFT)),
        ] {
            let mut app = with_row("cat src/a.rs", &dir);
            app.en_os(os);
            // Sobre la ruta, con la tecla: abre la vista previa, y ni el clic ni su arrastre ni su suelta llegan.
            let _ = app.update(press((6, 0), mods, MouseAction::Press));
            assert!(
                matches!(app.layers.top(), Some(Layer::Preview(_))),
                "{os:?}"
            );
            let _ = app.update(press((7, 0), mods, MouseAction::Motion));
            let _ = app.update(press((7, 0), mods, MouseAction::Release));
            assert_eq!(clicks(&app), 0, "{os:?}");
            let first = app.layers.top().cloned();
            let p = &app.previews.open[0];
            assert_eq!(p.title, tilde(&dir.join("src/a.rs"), None));
            assert_eq!(refused(&p.shown), Some(READING));
            // Otra ruta con la vista previa abierta: la cambia por una nueva, y tampoco llega.
            let _ = app.update(press((1, 0), mods, MouseAction::Press));
            assert_ne!(app.layers.top().cloned(), first, "{os:?}");
            assert!(matches!(app.layers.top(), Some(Layer::Preview(_))));
            let _ = app.update(press((1, 0), mods, MouseAction::Release));
            assert_eq!(clicks(&app), 0, "{os:?}");
            // Con la tecla pero sin ruta (el espacio), el clic sigue como siempre: cierra la capa, sin llegar.
            let _ = app.update(press((3, 0), mods, MouseAction::Press));
            assert_eq!(app.layers.top(), None, "{os:?}");
            let _ = app.update(press((3, 0), mods, MouseAction::Release));
            assert_eq!(clicks(&app), 0, "{os:?}");
            // Sin la tecla, sobre la ruta: llega al PTY.
            let _ = app.update(press((6, 0), Mods::default(), MouseAction::Press));
            let _ = app.update(press((6, 0), Mods::default(), MouseAction::Release));
            assert_eq!(app.layers.top(), None);
            assert_eq!(clicks(&app), 2, "{os:?}");
        }
        // La tecla de la otra plataforma no abre nada.
        assert!(!opens_preview(Os::Mac, Mods(Mods::CTRL | Mods::SHIFT)));
        assert!(!opens_preview(Os::Linux, Mods(Mods::SUPER)));
        assert!(!opens_preview(Os::Linux, Mods(Mods::CTRL)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cmd_click_opens_a_web_address() {
        use iced::keyboard::Modifiers;

        static ABIERTAS: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let dir = scratch("direccion");
        // En la Mac, en la página de la pestaña (`pagina.rs`); en Linux, en el navegador.
        for (os, mods, modifiers) in [
            (Os::Mac, Mods(Mods::SUPER), Modifiers::LOGO),
            (
                Os::Linux,
                Mods(Mods::CTRL | Mods::SHIFT),
                Modifiers::CTRL | Modifiers::SHIFT,
            ),
        ] {
            let mut app = with_row("ver https://x.dev/a ya", &dir);
            app.en_os(os);
            app.opener = |url| ABIERTAS.lock().unwrap().push(url.to_owned());
            for action in [MouseAction::Press, MouseAction::Release] {
                let _ = app.update(press((8, 0), mods, action));
            }
            let en_el_navegador = std::mem::take(&mut *ABIERTAS.lock().unwrap());
            if os == Os::Mac {
                assert!(app.con_pagina() && en_el_navegador.is_empty());
            } else {
                assert!(!app.con_pagina());
                assert_eq!(en_el_navegador, ["https://x.dev/a"]);
            }
            // Con la tecla y el mouse encima se sabe dónde subrayar; sin la tecla, o en otro lado, no.
            let (cell_w, cell_h) = app.min_cell();
            let r = app.visible()[0].1;
            app.pointer = iced::Point::new(r.x + 8.5 * cell_w, r.y + 0.5 * cell_h);
            assert!(app.direccion_a_la_vista().is_none());
            app.modifiers = modifiers;
            let (_, _, d) = app.direccion_a_la_vista().expect("la dirección");
            assert_eq!(d.tramos, [(0, 4, 18)]);
            app.pointer.x = r.x + 1.5 * cell_w;
            assert!(app.direccion_a_la_vista().is_none());
            // Ni vista previa ni clic para el programa; sin la tecla, el clic es suyo.
            assert_eq!(app.layers.top(), None);
            assert_eq!(clicks(&app), 0);
            let _ = app.update(press((8, 0), Mods::default(), MouseAction::Press));
            assert_eq!(clicks(&app), 1);
            assert!(ABIERTAS.lock().unwrap().is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cmd_double_click_opens_once() {
        let dir = scratch("double");
        let mut app = with_row("cat src/a.rs", &dir);
        app.en_os(Os::Mac);
        let mods = Mods(Mods::SUPER);
        let nth = |action, n| match press((6, 0), mods, action) {
            Message::Mouse { pane, mut input } => {
                input.clicks = n;
                Message::Mouse { pane, input }
            }
            _ => unreachable!(),
        };
        let _ = app.update(nth(MouseAction::Press, 1));
        let _ = app.update(nth(MouseAction::Release, 1));
        let first = app.layers.top().cloned();
        assert!(matches!(first, Some(Layer::Preview(_))));
        // El segundo y el tercer clic de la serie no abren otra, ni llegan al PTY.
        for n in [2, 3] {
            let task = app.update(nth(MouseAction::Press, n));
            assert_eq!(task.units(), 0, "clic {n}: no lee nada");
            let _ = app.update(nth(MouseAction::Motion, n));
            let _ = app.update(nth(MouseAction::Release, n));
            assert_eq!(app.layers.top().cloned(), first, "clic {n}");
        }
        assert_eq!(app.previews.open.len(), 1);
        assert_eq!(clicks(&app), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_late_load_is_dropped() {
        let dir = scratch("late");
        let mut app = with_row("a.rs b.rs", &dir);
        let mods = Mods(Mods::SUPER);
        app.en_os(Os::Mac);
        let _ = app.update(press((0, 0), mods, MouseAction::Press));
        let Some(&Layer::Preview(old)) = app.layers.top() else {
            panic!("sin vista previa");
        };
        let _ = app.update(press((5, 0), mods, MouseAction::Press));
        let Some(&Layer::Preview(new)) = app.layers.top() else {
            panic!("sin vista previa");
        };
        assert_ne!(old, new);
        let text = || Shown::Text {
            lines: vec!["viejo".into()],
            focus: None,
        };
        let _ = app.update(Message::Preview(old, 0, text()));
        let shown = |app: &App, id| {
            app.previews
                .open
                .iter()
                .find(|p| p.id == id)
                .map(|p| refused(&p.shown))
        };
        assert_eq!(shown(&app, new), Some(Some(READING)));
        // Tampoco la que se va cambia: ya no es la de arriba.
        assert_eq!(shown(&app, old), Some(Some(READING)));
        // La de arriba sí.
        let _ = app.update(Message::Preview(new, 0, text()));
        assert_eq!(shown(&app, new), Some(None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Si algún px de `[x, x + w) × [y, y + h)` tiene un canal de más de `over`.
    fn above(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32), over: u8) -> bool {
        let width = width as usize;
        (y as usize..(y + h) as usize).any(|row| {
            (x as usize..(x + w) as usize).any(|col| {
                let at = (row * width + col) * 4;
                pixels[at..at + 3].iter().any(|&c| c > over)
            })
        })
    }

    #[test]
    fn the_preview_draws_next_to_its_row() {
        crate::palette::tests::space_mono();
        let size = Size::new(1200.0, 800.0);
        let w = size.width;
        let dir = scratch("draw");
        let mut app = with_row("ver src/a.rs:3 ya", &dir);
        app.en_os(Os::Mac);
        // La letra de la rejilla: Space Mono, que la prueba carga, para no depender de las del sistema.
        app.family = FamilyOwned::Name(crate::look::UI_FONT_NAME.into());
        let _ = app.update(press((6, 0), Mods(Mods::SUPER), MouseAction::Press));
        let Some(&Layer::Preview(id)) = app.layers.top() else {
            panic!("sin vista previa");
        };
        let lines = (1..=6).map(|n| format!("linea {n} con texto")).collect();
        let _ = app.update(Message::Preview(
            id,
            0,
            Shown::Text {
                lines,
                focus: Some(3),
            },
        ));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.preview_rect(id).expect("su rect");
        let (_, pane) = app.visible()[0];
        let cell_h = app.min_cell().1;
        // El renglón 0 está arriba del panel: la capa va debajo, a 4 px, y empieza donde la ruta.
        let row = Rect { h: cell_h, ..pane };
        assert_eq!(at.y, row.y + row.h + GAP);
        assert_eq!(at.x, pane.x + 4.0 * app.min_cell().0);
        assert_eq!(at.h, wanted(&app.previews.open[0].shown, at.w).height);

        let pixels = render(app.view(), size);
        // El borde de la hoja, en su lugar.
        assert!(
            above(&pixels, w, (at.x, at.y + 10.0, 1.0, 20.0), 60),
            "sin borde izquierdo"
        );
        assert!(
            above(&pixels, w, (at.x + 10.0, at.y, 20.0, 1.0), 60),
            "sin borde de arriba"
        );
        // Nada de la hoja en el renglón: ni su borde ni su tinta.
        assert!(
            !above(&pixels, w, (at.x, row.y, at.w, row.h), 60),
            "tapa el renglón"
        );
        // El encabezado, en tenue, y las líneas, en tinta.
        let top = at.y + 1.0 + PAD_Y;
        let x = at.x + 1.0 + PAD_X;
        assert!(
            above(&pixels, w, (x, top, 200.0, UI_SIZE), 60),
            "sin encabezado"
        );
        assert!(
            !above(&pixels, w, (x, top, 200.0, UI_SIZE), 140),
            "el encabezado va en tenue"
        );
        let line = |n: f32| {
            (
                x,
                top + UI_SIZE + HEADER_GAP + (n - 1.0) * LINE_H,
                inner(at.w),
                LINE_H,
            )
        };
        assert!(above(&pixels, w, line(1.0), 140), "sin texto");
        // La línea 3 lleva su fondo: a la derecha, donde no hay letras, es más clara que la 2.
        let back = |n: f32| {
            let (lx, ly, lw, _) = line(n);
            let (px, py) = ((lx + lw - 10.0) as usize, (ly + LINE_H / 2.0) as usize);
            pixels[(py * w as usize + px) * 4]
        };
        assert!(
            back(3.0) > back(2.0) + 10,
            "{} contra {}",
            back(3.0),
            back(2.0)
        );

        // El encabezado de la ventana y sus fichas siguen ahí (la lección del plan 2).
        let header = app.chrome.header;
        let fichas = app.header_layout(&crate::header::Growth::default());
        let (pill_y, pill_h) = (crate::header::PILL_Y, crate::header::PILL_H);
        let (x0, fw) = (fichas.xs[0], fichas.widths[0]);
        let ficha = (
            header.x + x0 + 1.0,
            header.y + pill_y + 1.0,
            fw - 2.0,
            pill_h - 2.0,
        );
        assert!(above(&pixels, w, ficha, 60), "sin ficha");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn markdown_images_and_refusals_draw() {
        crate::palette::tests::space_mono();
        let size = Size::new(1200.0, 800.0);
        let w = size.width;
        let dir = scratch("kinds");
        let mut app = with_row("cat leeme.md", &dir);
        app.en_os(Os::Mac);
        let md = "# hola\n\nun `x` y [enlace](https://a.b)\n\n- uno\n\n> cita\n\n```\nfn a() {}\n```\n\n---\n";
        let gray = || {
            let bytes = png(40, 20);
            let decoded = ::image::load_from_memory(&bytes).unwrap().into_rgba8();
            Shown::Image(
                image::Handle::from_rgba(40, 20, decoded.into_raw()),
                (40, 20),
            )
        };
        let kinds = [
            Shown::Markdown(markdown::parse(md).collect()),
            gray(),
            Shown::Refused(BINARY),
        ];
        for shown in kinds {
            let _ = app.update(press((6, 0), Mods(Mods::SUPER), MouseAction::Press));
            let Some(&Layer::Preview(id)) = app.layers.top() else {
                panic!("sin vista previa");
            };
            let label = format!("{shown:?}").chars().take(20).collect::<String>();
            // El markdown empieza más abajo, con su margen.
            let lines = if matches!(shown, Shown::Markdown(_)) {
                4.0
            } else {
                1.0
            };
            let _ = app.update(Message::Preview(id, 0, shown));
            let _ = app.update(Message::Frame(app.now + LENTO));
            let at = app.preview_rect(id).expect("su rect");
            let pixels = render(app.view(), size);
            // Debajo del encabezado se dibuja algo: tinta, la imagen gris o la línea tenue.
            let content = (
                at.x + 1.0 + PAD_X,
                at.y + 1.0 + PAD_Y + UI_SIZE + HEADER_GAP,
                inner(at.w),
                lines * LINE_H,
            );
            assert!(above(&pixels, w, content, 60), "{label}: vacía");
            // Se cierra para que la siguiente entre sola.
            let _ = app.update(Message::CloseLayer);
            let _ = app.update(Message::Frame(app.now + LENTO));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_markdown_previews_are_wide() {
        // J4: 600 px el Markdown; 380, lo demás.
        crate::palette::tests::space_mono();
        let dir = scratch("wide");
        std::fs::write(dir.join("a.md"), "# hola").unwrap();
        std::fs::write(dir.join("a.markdown"), "# hola").unwrap();
        std::fs::write(dir.join("a.txt"), "hola").unwrap();
        std::fs::write(dir.join("a.png"), png(2, 2)).unwrap();
        let mut app = with_row("a.md", &dir);
        app.en_os(Os::Mac);
        let _ = app.update(press((0, 0), Mods(Mods::SUPER), MouseAction::Press));
        let Some(&Layer::Preview(id)) = app.layers.top() else {
            panic!("sin vista previa");
        };
        for (file, w) in [
            ("a.md", 600.0),
            ("a.markdown", 600.0),
            ("a.txt", 380.0),
            ("a.png", 380.0),
            ("nada.md", 380.0),
        ] {
            let _ = app.update(Message::Preview(id, 0, load(&dir.join(file), None)));
            assert_eq!(app.preview_rect(id).expect("su rect").w, w, "{file}");
        }
        // En una ventana angosta, lo que haya.
        let _ = app.update(Message::Window(iced::window::Event::Resized(Size::new(
            420.0, 800.0,
        ))));
        let _ = app.update(Message::Preview(id, 0, load(&dir.join("a.md"), None)));
        let at = app.preview_rect(id).expect("su rect");
        assert_eq!((at.x, at.w), (app.body().x, app.body().w));
        render(app.view(), Size::new(420.0, 800.0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_file_says_so_in_dim() {
        crate::palette::tests::space_mono();
        let size = Size::new(1200.0, 800.0);
        let w = size.width;
        let dir = scratch("empty");
        std::fs::write(dir.join("a.rs"), "").unwrap();
        let mut app = with_row("a.rs", &dir);
        app.en_os(Os::Mac);
        let _ = app.update(press((0, 0), Mods(Mods::SUPER), MouseAction::Press));
        let Some(&Layer::Preview(id)) = app.layers.top() else {
            panic!("sin vista previa");
        };
        let shown = load(&dir.join("a.rs"), None);
        assert!(matches!(&shown, Shown::Text { lines, .. } if lines.is_empty()));
        let _ = app.update(Message::Preview(id, 0, shown));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.preview_rect(id).expect("su rect");
        let pixels = render(app.view(), size);
        let content = (
            at.x + 1.0 + PAD_X,
            at.y + 1.0 + PAD_Y + UI_SIZE + HEADER_GAP,
            inner(at.w),
            LINE_H,
        );
        // Una línea, «vacío», en tenue: algo se dibuja, y nada en tinta.
        assert!(above(&pixels, w, content, 60), "no dice nada");
        assert!(!above(&pixels, w, content, 140), "va en tenue");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Abre con ⌘+clic la vista previa de `a.rs` en la fila `line`, con `n` líneas, y la deja leída.
    fn opened_at(line: u16, n: usize, dir: &Path) -> (App, PreviewId) {
        let mut app = with_row_at("a.rs", usize::from(line), dir);
        app.en_os(Os::Mac);
        let _ = app.update(press((0, line), Mods(Mods::SUPER), MouseAction::Press));
        let Some(&Layer::Preview(id)) = app.layers.top() else {
            panic!("sin vista previa");
        };
        let lines = (1..=n).map(|i| format!("{i}")).collect();
        let _ = app.update(Message::Preview(id, 0, Shown::Text { lines, focus: None }));
        (app, id)
    }

    #[test]
    fn reduced_motion_only_fades_a_layer_in() {
        // Con «reducir movimiento», la capa no sube `LAYER_RISE` al abrirse ni al irse: solo se funde (R-34).
        let dir = scratch("reducir");
        let rows = {
            let probe = with_row(" ", &dir);
            probe.grid_size(probe.body()).rows
        };
        let (mut app, id) = opened_at(rows - 2, 200, &dir);
        app.reducir = true;
        let at = app.preview_rect(id).expect("su rect");
        let t0 = app.now;
        for ms in [0, 20, 50, 100] {
            app.now = t0 + std::time::Duration::from_millis(ms);
            assert_eq!(app.preview_drawn(id), Some(at), "al entrar, {ms} ms");
        }
        app.now = t0 + LENTO;
        app.layers.close(app.now);
        app.now = t0 + LENTO + std::time::Duration::from_millis(50);
        assert!(app.layers.alpha(&Layer::Preview(id), app.now) < 1.0);
        assert_eq!(app.preview_drawn(id), Some(at), "al irse");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_fading_preview_never_covers_its_row() {
        let dir = scratch("fade");
        let rows = {
            let probe = with_row(" ", &dir);
            probe.grid_size(probe.body()).rows
        };
        // Cerca de abajo (va arriba), cerca de arriba (va abajo) y a media altura con un archivo largo, que llena su
        // lado y no deja lugar para correrse.
        for line in [rows - 2, 1, rows / 2] {
            let (mut app, id) = opened_at(line, 200, &dir);
            let (_, pane) = app.visible()[0];
            let cell_h = app.min_cell().1;
            let row = Rect {
                y: pane.y + f32::from(line) * cell_h,
                h: cell_h,
                ..pane
            };
            let body = app.body();
            let at = app.preview_rect(id).expect("su rect");
            let t0 = app.now;
            let check = |app: &App, when: &str| {
                let alpha = app.layers.alpha(&Layer::Preview(id), app.now);
                let d = app.preview_drawn(id).expect("se dibuja");
                assert!(
                    d.y + d.h <= row.y || d.y >= row.y + row.h,
                    "fila {line}, {when}, alfa {alpha}: {d:?} tapa {row:?}"
                );
                assert!(
                    d.y >= body.y && d.y + d.h <= body.y + body.h,
                    "fila {line}, {when}, alfa {alpha}: {d:?} sale de {body:?}"
                );
            };
            // Al entrar, con alfa 0, ~0.3 y ~0.6, y al irse.
            for ms in [0, 20, 50, 100] {
                app.now = t0 + std::time::Duration::from_millis(ms);
                check(&app, "al entrar");
            }
            if line == rows - 2 {
                // Arriba del renglón, entra bajando: empieza más arriba de su lugar.
                app.now = t0 + std::time::Duration::from_millis(20);
                assert!(app.preview_drawn(id).unwrap().y < at.y, "fila {line}");
            }
            app.now = t0 + LENTO;
            app.layers.close(app.now);
            for ms in [20, 50, 100, 150] {
                app.now = t0 + LENTO + std::time::Duration::from_millis(ms);
                check(&app, "al irse");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_manual_scroll_survives_a_move_in_the_pile() {
        let dir = scratch("scroll");
        let (mut app, id) = opened_at(1, 200, &dir);
        assert_eq!(app.scroll_offset(id), Some(0.0));
        let _ = app.update(Message::PreviewScrolled(id, 300.0));
        assert_eq!(app.scroll_offset(id), Some(300.0));
        // Uno de otra vista previa no la toca.
        let _ = app.update(Message::PreviewScrolled(id + 7, 40.0));
        assert_eq!(app.scroll_offset(id), Some(300.0));
        // Una lectura nueva vuelve a su línea.
        let lines = (1..=200).map(|i| format!("{i}")).collect();
        let _ = app.update(Message::Preview(
            id,
            0,
            Shown::Text {
                lines,
                focus: Some(150),
            },
        ));
        assert!(app.scroll_offset(id).unwrap() > 1000.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cmd_click_over_the_palette_opens_the_preview() {
        // Ruling R15: el ⌘+clic sobre una ruta con la paleta abierta la cierra y abre la vista previa, sin llegar al PTY.
        let dir = scratch("palette");
        let mut app = with_row("a.rs", &dir);
        app.en_os(Os::Mac);
        let _ = app.update(Message::Key(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character("k".into()),
            modified_key: iced::keyboard::Key::Character("k".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyK),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::LOGO,
            text: None,
            repeat: false,
        }));
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        let _ = app.update(press((1, 0), Mods(Mods::SUPER), MouseAction::Press));
        let _ = app.update(press((1, 0), Mods(Mods::SUPER), MouseAction::Release));
        assert!(matches!(app.layers.top(), Some(Layer::Preview(_))));
        // La paleta se va fundiendo, debajo.
        assert_eq!(app.layers.visible(app.now).first(), Some(&Layer::Palette));
        assert_eq!(clicks(&app), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cuántos nodos tiene el árbol de estado de `element`: uno por widget.
    fn nodes(element: &Element<'_, Message>) -> usize {
        fn count(tree: &iced::advanced::widget::Tree) -> usize {
            1 + tree.children.iter().map(count).sum::<usize>()
        }
        count(&iced::advanced::widget::Tree::new(element.as_widget()))
    }

    #[test]
    fn a_long_text_draws_only_what_is_in_view() {
        // Ruling R17: dar forma a una línea cuesta ~0.2 ms; un texto de 5,000 líneas se dibuja solo donde se ve.
        let dir = scratch("long");
        let (mut app, id) = opened_at(1, MAX_LINES, &dir);
        let at = app.preview_rect(id).expect("su rect");
        // Lo que se ve, más hasta dos tramos de cada lado; cada renglón son 3 widgets, y se cuentan 4 de holgura.
        let visible = (seen(at) / LINE_H).ceil() as usize + 1;
        let most = 4 * (visible + 4 * CHUNK) + 40;
        let n = nodes(&app.preview_view(id));
        assert!(n <= most, "{n} widgets, más de {most}");
        // Marcada muy abajo, y luego desplazada a mano a otro lado: igual.
        let lines = (1..=MAX_LINES).map(|i| format!("{i}")).collect();
        let _ = app.update(Message::Preview(
            id,
            0,
            Shown::Text {
                lines,
                focus: Some(4_000),
            },
        ));
        let n = nodes(&app.preview_view(id));
        assert!(n <= most, "{n} widgets, más de {most}");
        let _ = app.update(Message::PreviewScrolled(id, 1_234.0 * LINE_H));
        let n = nodes(&app.preview_view(id));
        assert!(n <= most, "{n} widgets, más de {most}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    proptest! {
        #[test]
        fn drawn_covers_the_view_with_a_bounded_margin(
            len in 0usize..6_000, offset in -50f32..120_000., seen in 0f32..800.,
        ) {
            let range = drawn(len, offset, seen);
            prop_assert!(range.start <= range.end && range.end <= len);
            // Lo que se ve, con el desplazamiento que deja el `scrollable`, y al menos `CHUNK` líneas de cada lado.
            let clamped = offset.min(len as f32 * LINE_H - seen).max(0.0);
            let top = (clamped / LINE_H) as usize;
            let bottom = ((clamped + seen) / LINE_H).ceil() as usize;
            prop_assert!(range.start <= top.saturating_sub(CHUNK), "{range:?} no cubre {top}");
            prop_assert!(range.end >= (bottom + CHUNK).min(len), "{range:?} no cubre {bottom}");
            prop_assert!(range.len() <= bottom - top + 4 * CHUNK, "{range:?}");
            // Dentro de un tramo el rango no cambia: un px más abajo da lo mismo, salvo al cruzar un borde de tramo.
            let next = drawn(len, offset + 1.0, seen);
            prop_assert!(next == range || (next.start >= range.start && next.end >= range.end));
        }
    }

    /// Como `render`, con el `scrollable` de la vista previa abierta donde lo lleva `scroll_preview`.
    fn render_scrolled(app: &App, id: PreviewId, size: Size) -> Vec<u8> {
        use iced::advanced::Layout as Placed;
        use iced::advanced::layout::Limits;
        use iced::advanced::renderer::{Headless, Style};
        use iced::advanced::widget::operation::black_box;
        use iced::advanced::widget::operation::scrollable::scroll_to;
        use iced::advanced::widget::{Id, Tree};

        let mut renderer = crate::header::tests::headless();
        let mut element = app.view();
        let mut tree = Tree::new(element.as_widget());
        let limits = Limits::new(Size::ZERO, size);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let y = app.scroll_offset(id).expect("su desplazamiento");
        let mut to = scroll_to::<()>(
            Id::new(PREVIEW_SCROLL),
            AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        );
        element.as_widget_mut().operate(
            &mut tree,
            Placed::new(&node),
            &renderer,
            &mut black_box(&mut to),
        );
        element.as_widget().draw(
            &tree,
            &mut renderer,
            &iced::Theme::Dark,
            &Style::default(),
            Placed::new(&node),
            iced::mouse::Cursor::Unavailable,
            &iced::Rectangle::with_size(size),
        );
        Headless::screenshot(
            &mut renderer,
            iced::Size::new(size.width as u32, size.height as u32),
            1.0,
            Color::BLACK,
        )
    }

    /// Sin `[font] family`, como sale de fábrica. En macOS, la monoespaciada que iced escogía para un kanji es «GB18030
    /// Bitmap», de avance infinito: el kanji y lo que sigue no se veían, y en debug el dibujo entraba en pánico. Donde
    /// esa fuente no está, la prueba pasa también sin el arreglo; `the_grid_font_has_a_name` lo fija en todas partes.
    #[test]
    fn a_kanji_or_an_emoji_keeps_the_rest_of_the_line() {
        crate::palette::tests::space_mono();
        let size = Size::new(1200.0, 800.0);
        let dir = scratch("kanji");
        let (mut app, id) = opened_at(1, 1, &dir);
        assert_eq!(app.family, FamilyOwned::Monospace);
        let lines = [
            "antes   despues",
            "antes 字 despues",
            "antes 🦀 despues",
            "antes",
        ]
        .map(str::to_owned)
        .to_vec();
        let font = grid_font(&app.family);
        for line in &lines {
            let mide = crate::font::ancho(line, font, UI_SIZE);
            assert!(mide < 20.0 * UI_SIZE, "{line}: {mide}");
        }
        let _ = app.update(Message::Preview(id, 0, Shown::Text { lines, focus: None }));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.preview_rect(id).expect("su rect");
        let pixels = render(app.view(), size);
        let celda = crate::font::advance(&app.family, UI_SIZE);
        // La mitad de atrás de «despues», con el número de la línea delante.
        let cola = |n: f32| {
            let x = at.x + 1.0 + PAD_X + 14.0 * celda;
            let y = at.y + 1.0 + PAD_Y + UI_SIZE + HEADER_GAP + n * LINE_H;
            above(&pixels, size.width, (x, y, 6.0 * celda, LINE_H), 140)
        };
        assert_eq!([0.0, 1.0, 2.0, 3.0].map(cola), [true, true, true, false]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_grid_font_has_a_name() {
        // Fuera de la rejilla, la monoespaciada del sistema va por su nombre: así un kanji sale de la fuente de
        // respaldo y no de otra monoespaciada.
        let suya = crate::font::mono().expect("hay una monoespaciada");
        assert_eq!(grid_font(&FamilyOwned::Monospace), Font::with_name(suya));
        // La rejilla sigue pidiendo la monoespaciada, con la celda de siempre: el avance de su «M» y el renglón que
        // dice la fuente.
        let app = crate::app::tests::app();
        assert_eq!(app.family, FamilyOwned::Monospace);
        let m = app.metrics;
        let avance = crate::font::advance(&FamilyOwned::Monospace, 13.5);
        let alto = crate::metrics::Metrics::new(&FamilyOwned::Monospace, 13.5, 1.0).cell_h;
        assert_eq!(
            (m.font_px, m.cell_w, m.cell_h),
            (13.5, avance.round() as u32, alto)
        );
        assert!((14..=27).contains(&m.cell_h), "{m:?}");
        // Y las dos miden lo mismo: lo que se corta con una cabe con la otra.
        let por_nombre = FamilyOwned::Name(suya.into());
        assert_eq!(crate::font::advance(&por_nombre, 13.5), avance);
    }

    #[test]
    fn a_long_text_shows_its_line_and_follows_the_scroll() {
        crate::palette::tests::space_mono();
        let size = Size::new(1200.0, 800.0);
        let w = size.width;
        let dir = scratch("long-draw");
        let (mut app, id) = opened_at(1, MAX_LINES, &dir);
        app.family = FamilyOwned::Name(crate::look::UI_FONT_NAME.into());
        let lines = || (1..=MAX_LINES).map(|i| format!("linea {i}")).collect();
        let _ = app.update(Message::Preview(
            id,
            0,
            Shown::Text {
                lines: lines(),
                focus: Some(2_500),
            },
        ));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.preview_rect(id).expect("su rect");
        let x = at.x + 1.0 + PAD_X;
        let top = at.y + 1.0 + PAD_Y + UI_SIZE + HEADER_GAP;
        // La línea marcada va a media altura: su fondo es más claro que el de la de arriba, y lleva tinta.
        let offset = app.scroll_offset(id).unwrap();
        let marked = top + 2_499.0 * LINE_H - offset;
        let pixels = render_scrolled(&app, id, size);
        let back = |y: f32| {
            let (px, py) = (
                (x + inner(at.w) - 10.0) as usize,
                (y + LINE_H / 2.0) as usize,
            );
            pixels[(py * w as usize + px) * 4]
        };
        assert!(
            back(marked) > back(marked - LINE_H) + 10,
            "{} contra {}",
            back(marked),
            back(marked - LINE_H)
        );
        assert!(
            above(&pixels, w, (x, marked, inner(at.w), LINE_H), 140),
            "la línea marcada, en blanco"
        );
        // Desplazada a mano lejos de ahí: lo que se ve tiene tinta, no el espacio de arriba ni el de abajo.
        let _ = app.update(Message::PreviewScrolled(id, 4_100.0 * LINE_H));
        let pixels = render_scrolled(&app, id, size);
        let view = (x, top, inner(at.w), seen(at));
        assert!(above(&pixels, w, view, 140), "desplazada, en blanco");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
