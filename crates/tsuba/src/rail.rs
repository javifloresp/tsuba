//! El riel: la columna de 64 px a la izquierda, entre el encabezado y el pie. Arriba van las caras de los proyectos
//! abiertos, con el estado de sus agentes en la esquina, y el conteo de los que no caben; abajo, la campana de los
//! avisos y, entre los dos grupos, los metadatos en vertical. Al pasar el mouse por una cara se asoma el resumen de su
//! proyecto; un clic en la del activo fija su panel (`panel_proyecto.rs`), uno en otra cambia a su proyecto, y uno en
//! el conteo abre el cajón de proyectos. Un clic en el riel no arrastra la ventana (`frame::zone_at` solo arrastra
//! desde el encabezado).
//!
//! Las caras se traman en el hilo de `caras::Tramador` y llegan como una forma sin color (`Message::CarasListas`); el
//! riel las dibuja en la tinta del tema (`caras::dibujar`): las de kanji, como letra nítida.

use std::cell::Cell;
use std::cmp::Reverse;
use std::f32::consts::FRAC_PI_2;
use std::ffi::OsStr;
use std::sync::LazyLock;

use iced::alignment::Vertical;
use iced::widget::canvas::{self, Path, Stroke};
use iced::widget::text::{Alignment, IntoFragment, Wrapping};
use iced::widget::tooltip::Position;
use iced::widget::{
    canvas as canvas_widget, column, container, mouse_area, pin, space, stack, text, tooltip,
};
use iced::{
    Border, Center, Color, Element, Fill, Padding, Point, Rectangle, Renderer, Task, Theme, Vector,
    mouse,
};
use tsuba_plugin::RunState;

use crate::app::{App, Message};
use crate::caras::{self, FACE_PX, Fuente, Tramada, kanji_generico};
use crate::chrome::{Chrome, RAIL};
use crate::font::ui_advance;
use crate::header::{STATE_DOT, state_dot, urgent};
use crate::idioma::t;
use crate::layout::Rect;
use crate::look::{self, ICON_W, UI_FONT, UI_SIZE};
use crate::proyecto::ProyectoId;
use crate::proyectos::Proyecto;
use crate::tocable::{self, Tocable};

/// El principio de los metadatos: el nombre y la versión mayor.menor del crate. La línea que se ve le suma la shell
/// (`meta_line`). El refresco del monitor («120 HZ» en el boceto) no va: iced 0.14 no lo expone (winit sí, pero la
/// app no llega a su `MonitorHandle`).
pub const META: &str = concat!(
    "TSUBA ",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR")
);

/// Lado de cada celda del riel: los íconos y las caras (`.cell` del boceto marco v2).
const CELL: f32 = 40.0;
/// Dónde empieza el punto del estado en su celda, en x y en y: su centro cae en la esquina de abajo a la derecha
/// (boceto `.rb .st`, `right: -3px; bottom: -3px`).
const DOT_AT: f32 = CELL - STATE_DOT / 2.0;
/// El contorno del punto, del color del fondo del tema (boceto: `outline: 2px solid var(--negro)`).
const DOT_RING: f32 = 2.0;
/// Lado del cuadro de cada ícono, el `viewBox` del boceto.
const ICON: f32 = 18.0;
/// Entre dos piezas del riel.
const GAP: f32 = 6.0;
/// Arriba y abajo del riel.
const PAD: f32 = 4.0;
/// El ancho de cada separador y lo que deja arriba y abajo, además de `GAP`.
const SEP_W: f32 = 24.0;
const SEP_MARGIN: f32 = 6.0;
/// Alrededor del conteo: el relleno del boceto (5 × 7) más su borde de 1 px, que en iced no ocupa lugar.
const COUNT_PAD: [f32; 2] = [6.0, 8.0];
/// Alto del conteo: su texto, con alto de línea 1, y su relleno.
const COUNT_H: f32 = UI_SIZE + 2.0 * COUNT_PAD[0];
/// Alto de un separador: su línea y lo que deja arriba y abajo.
const SEP_H: f32 = 2.0 * SEP_MARGIN + 1.0;
/// Los metadatos van en tenue al 70 %.
const META_ALPHA: f32 = 0.7;
/// Lo que separa el número de la campana de las orillas de arriba y de la derecha de su celda: junto al hombro de la
/// campana, sin tocarla.
const BADGE_PAD: Padding = Padding {
    top: 3.0,
    right: 6.0,
    bottom: 0.0,
    left: 0.0,
};
/// Alrededor del texto de un `tooltip`.
const TIP_PAD: f32 = 6.0;

/// Una cara vacía y sin kanji: la que se ve antes de que lleguen las genéricas.
pub(crate) static EMPTY: LazyLock<Tramada> = LazyLock::new(|| {
    Tramada::new(
        vec![0; (FACE_PX * FACE_PX) as usize],
        Fuente::KanjiGenerico,
        None,
    )
});

/// La cara de un proyecto abierto, como se ve en el riel.
#[derive(Clone, Debug)]
pub struct CaraRiel {
    pub id: ProyectoId,
    pub nombre: String,
    pub cara: Tramada,
    /// El estado más urgente de los agentes de sus pestañas (`estado_de`); `None` sin ninguno que marcar.
    pub estado: Option<RunState>,
}

/// Una cara por proyecto abierto (con al menos una pestaña), del usado más recientemente al más viejo (`usado` de la
/// lista); si empatan, en el orden de sus primeras pestañas. «Sueltas», si tiene pestañas, siempre al final.
pub fn caras_del_riel(app: &App) -> Vec<CaraRiel> {
    let mut abiertos: Vec<&ProyectoId> = Vec::new();
    for tab in &app.tabs {
        if !abiertos.contains(&&tab.proyecto) {
            abiertos.push(&tab.proyecto);
        }
    }
    let usado = |id: &ProyectoId| {
        app.proyectos
            .todos
            .iter()
            .find(|p| &p.id == id)
            .map_or(0, |p| p.usado)
    };
    // `sort_by_key` es estable: los empatados se quedan en el orden de sus primeras pestañas.
    abiertos.sort_by_key(|id| (**id == ProyectoId::Sueltas, Reverse(usado(id))));
    abiertos
        .into_iter()
        .map(|id| CaraRiel {
            id: id.clone(),
            nombre: app.proyectos.nombre(id),
            cara: cara_de(app, id).clone(),
            estado: estado_de(app, id),
        })
        .collect()
}

/// La cara tramada de `id` o, mientras llega, la genérica de su nombre (道 para «Sueltas»).
pub(crate) fn cara_de<'a>(app: &'a App, id: &ProyectoId) -> &'a Tramada {
    if let Some(Some(cara)) = app.caras.get(id) {
        return cara;
    }
    let generica = match id {
        ProyectoId::Sueltas => caras::SUELTAS,
        ProyectoId::Repo(_) => kanji_generico(&app.proyectos.nombre(id)),
    };
    app.genericas.get(&generica).unwrap_or(&EMPTY)
}

/// El estado más urgente entre los paneles de todas las pestañas de `id`, en el orden del punto de las fichas
/// (`header::urgent`, Ruling R17). `idle`, o ninguno, no se marca.
fn estado_de(app: &App, id: &ProyectoId) -> Option<RunState> {
    urgent(
        app.tabs
            .iter()
            .filter(|t| &t.proyecto == id)
            .flat_map(|t| t.root.leaves())
            .filter_map(|pane| app.badges.get(&pane).map(|(_, state)| *state)),
    )
}

/// La celda de la cara de `id` en px lógicos de la ventana, si se ve: junto a ella se asoma su resumen y se fija su
/// panel (`panel_proyecto.rs`).
pub(crate) fn cara_rect(app: &App, id: &ProyectoId) -> Option<Rect> {
    let rail = app.chrome.rail;
    let caras = caras_del_riel(app);
    let fit = fit(rail.h, caras.len())?;
    let (shown, _) = shown(&caras, &app.proyecto_activo, fit);
    let i = shown.iter().position(|c| &c.id == id)?;
    let at = face_at(i);
    Some(Rect {
        x: rail.x + at.x,
        y: rail.y + at.y,
        w: CELL,
        h: CELL,
    })
}

impl App {
    /// Pide al hilo de las caras las de los proyectos abiertos que todavía no tienen la suya ni la esperan: corre tras
    /// cada mensaje (`update`), así que un proyecto pide su cara al abrirse, venga de donde venga su primera pestaña.
    /// Las de un mismo mensaje van en un solo encargo. Sin `Tramador` (las pruebas), nada.
    pub(crate) fn pedir_caras(&mut self) -> Task<Message> {
        let Some(tramador) = &self.tramador else {
            return Task::none();
        };
        let mut nuevos: Vec<Proyecto> = Vec::new();
        for tab in &self.tabs {
            let id = &tab.proyecto;
            if self.caras.contains_key(id) || nuevos.iter().any(|p| &p.id == id) {
                continue;
            }
            let proyecto = self.proyectos.todos.iter().find(|p| &p.id == id);
            nuevos.push(proyecto.cloned().unwrap_or_else(|| Proyecto {
                id: id.clone(),
                nombre: None,
                origin: None,
                lema: None,
                cara: None,
                usado: 0,
                mesa: None,
                grabado: None,
                lado: None,
            }));
        }
        if nuevos.is_empty() {
            return Task::none();
        }
        let pedidos: Vec<ProyectoId> = nuevos.iter().map(|p| p.id.clone()).collect();
        let listas = tramador.tramar(nuevos);
        self.caras_pedido += 1;
        let pedido = self.caras_pedido;
        for id in pedidos {
            self.caras.insert(id.clone(), None);
            self.caras_pedidas.insert(id, pedido);
        }
        // Si el hilo se cayó, el encargo vuelve vacío y esos proyectos se quedan con su genérica.
        Task::perform(listas, move |caras| {
            Message::CarasListas(pedido, caras.unwrap_or_default())
        })
    }

    /// Volvieron caras tramadas del pedido `pedido`: cada una es la que muestra el riel desde ahora. La de un
    /// proyecto que se volvió a pedir después ya es vieja: se descarta.
    pub(crate) fn caras_listas(&mut self, pedido: u64, caras: Vec<(ProyectoId, Tramada)>) {
        for (id, cara) in caras {
            if self
                .caras_pedidas
                .get(&id)
                .is_some_and(|&ultimo| ultimo != pedido)
            {
                continue;
            }
            self.caras.insert(id, Some(cara));
        }
    }

    /// El conteo «+N» del riel en px lógicos de la ventana, si se ve.
    pub(crate) fn cuenta_rect(&self) -> Option<Rect> {
        let rail = self.chrome.rail;
        let caras = caras_del_riel(self);
        let fit = fit(rail.h, caras.len()).filter(|f| f.count)?;
        let (_, more) = shown(&caras, &self.proyecto_activo, fit);
        let w = format!("+{more}").chars().count() as f32 * self.ui_advance + 2.0 * COUNT_PAD[1];
        Some(Rect {
            x: rail.x + (rail.w - w) / 2.0,
            y: rail.y + face_at(fit.faces).y,
            w,
            h: COUNT_H,
        })
    }

    /// Volvieron las caras genéricas, tramadas al arrancar.
    pub(crate) fn genericas_listas(&mut self, genericas: Vec<(char, Tramada)>) {
        self.genericas.extend(genericas);
    }
}

/// Lo que entra en un riel bajo, además de la campana, su separador y los metadatos.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fit {
    /// Cuántas caras.
    faces: usize,
    /// Si va el conteo de las que no cupieron.
    count: bool,
}

impl Fit {
    /// Lo que mide la columna con los metadatos en 0: los rellenos, las piezas fijas y un `GAP` entre cada dos.
    fn height(self) -> f32 {
        // Los metadatos, el separador y la campana; luego las caras y el conteo.
        let items = 3 + self.faces + usize::from(self.count);
        let count = if self.count { COUNT_H } else { 0.0 };
        2.0 * PAD + CELL + SEP_H + self.faces as f32 * CELL + count + (items - 1) as f32 * GAP
    }
}

/// Qué cabe de `n` caras en un riel de `height`: todas, sin conteo; si no caben, sale la última y entra el conteo, y
/// luego salen las demás; al final, el conteo. `None` si ni la campana cabe: el riel queda vacío.
/// Los metadatos se acomodan en lo que sobre.
fn fit(height: f32, n: usize) -> Option<Fit> {
    let mut fit = Fit {
        faces: n,
        count: false,
    };
    while fit.height() > height {
        fit = match fit {
            Fit {
                faces: 0,
                count: false,
            } => return None,
            Fit { faces: 0, .. } => Fit {
                faces: 0,
                count: false,
            },
            Fit { faces, .. } => Fit {
                faces: faces - 1,
                count: true,
            },
        };
    }
    Some(fit)
}

/// Las caras que se ven con `fit`, en orden, y cuántas no caben. La de `activo` siempre se ve: si queda fuera, toma
/// el lugar de la última que cabe. Sin lugar para ninguna, ninguna.
fn shown<'c>(caras: &'c [CaraRiel], activo: &ProyectoId, fit: Fit) -> (Vec<&'c CaraRiel>, usize) {
    let mut shown: Vec<&CaraRiel> = caras.iter().take(fit.faces).collect();
    if !shown.iter().any(|c| &c.id == activo)
        && let (Some(last), Some(on)) = (shown.last_mut(), caras.iter().find(|c| &c.id == activo))
    {
        *last = on;
    }
    let more = caras.len() - shown.len();
    (shown, more)
}

/// Dónde empieza la celda de la cara `i` en el riel: desde arriba, una tras otra.
fn face_at(i: usize) -> Point {
    Point::new((RAIL - CELL) / 2.0, PAD + i as f32 * (CELL + GAP))
}

/// La línea de los metadatos, con la shell de `$SHELL`.
static LINE: LazyLock<String> = LazyLock::new(|| meta_line(std::env::var_os("SHELL").as_deref()));

/// Lo que mide la línea a lo largo: Space Mono es monoespaciada.
static LINE_LENGTH: LazyLock<f32> = LazyLock::new(|| LINE.chars().count() as f32 * ui_advance());

/// Lo más que se ve del nombre de la shell, en caracteres: con él, los metadatos caben en un riel de altura
/// normal y no los esconde un `$SHELL` raro.
const SHELL_MAX: usize = 10;

/// `META` y, si se sabe, el nombre de la shell en mayúsculas: «TSUBA 0.1 · ZSH». Del nombre se quitan los
/// caracteres de control, que no se dibujan, y se ven a lo más `SHELL_MAX`.
fn meta_line(shell: Option<&OsStr>) -> String {
    let name: Option<String> = shell
        .and_then(|s| std::path::Path::new(s).file_name())
        .and_then(OsStr::to_str)
        .map(|name| {
            name.to_uppercase()
                .chars()
                .filter(|c| !c.is_control())
                .take(SHELL_MAX)
                .collect()
        });
    match name.filter(|n| !n.is_empty()) {
        Some(name) => format!("{META} · {name}"),
        None => META.to_owned(),
    }
}

/// El riel, del ancho de `chrome.rail` y a todo lo alto de donde se ponga: las caras de `caras` (la de `activo`,
/// encendida) y el conteo arriba; los metadatos centrados entre los dos grupos; un separador y la campana abajo.
/// En un riel bajo solo se arma lo que cabe (`fit`): nada queda fuera del riel, ni escondido donde su `tooltip`
/// pudiera salir sin verse.
pub fn rail<'a>(
    chrome: &Chrome,
    caras: Vec<CaraRiel>,
    activo: &ProyectoId,
    esperan: usize,
    abre: bool,
    lang: &'static str,
    reducir: bool,
) -> Element<'a, Message> {
    let rail = chrome.rail;
    let mut items: Vec<Element<'a, Message>> = Vec::new();
    // Los puntos del estado van encima de la columna y no en la celda de su cara: se salen de ella por abajo y por la
    // derecha, como en el boceto, y una celda no dibuja fuera de sí.
    let mut dots: Vec<Element<'a, Message>> = Vec::new();
    if let Some(fit) = fit(rail.h, caras.len()) {
        let (shown, more) = shown(&caras, activo, fit);
        for (i, cara) in shown.into_iter().enumerate() {
            if cara.estado.is_some() {
                let at = face_at(i);
                let ring = Vector::new(DOT_AT - DOT_RING, DOT_AT - DOT_RING);
                dots.push(pin(dot(cara.estado)).position(at + ring).into());
            }
            items.push(face(cara, &cara.id == activo, reducir));
        }
        if fit.count {
            items.push(count(more, reducir));
        }
        items.push(canvas_widget(Meta).width(Fill).height(Fill).into());
        items.extend([separator(), bell(esperan, abre, lang, reducir)]);
    }

    let column = column(items)
        .spacing(GAP)
        .padding([PAD, 0.0])
        .align_x(Center)
        .width(Fill)
        .height(Fill);
    container(stack![column].extend(dots))
        .width(rail.w)
        .height(Fill)
        .into()
}

/// El rótulo de la campana: cuántos avisos esperan.
fn bell_tip(esperan: usize, lang: &'static str) -> String {
    match esperan {
        0 => t(lang, "nada-te-espera").to_owned(),
        1 => t(lang, "un-aviso-espera").to_owned(),
        n => t(lang, "n-avisos-esperan").replace("{n}", &n.to_string()),
    }
}

/// La campana de los avisos, con su `tooltip`. Con `esperan` permisos y preguntas que esperan (`Pila::esperan`) va en
/// la tinta y lleva su número arriba a la derecha, en ámbar, como lo que espera en el resto de la app; sin ninguno, va
/// tenue y sin número. Si `abre` (hay escondidos con «–» y la ventana de avisos se puede mostrar), un clic los vuelve a
/// mostrar (`Message::AbrirAvisos`), con la mano, y responde como un ícono (`tocable::icono`); si no, es solo dibujo:
/// sin mano, sin fondo y sin apagarse.
fn bell<'a>(esperan: usize, abre: bool, lang: &'static str, reducir: bool) -> Element<'a, Message> {
    let mut cell = stack![
        canvas_widget(Glyph::Bell {
            espera: esperan > 0
        })
        .width(CELL)
        .height(CELL)
    ];
    if esperan > 0 {
        cell = cell.push(
            container(
                text(esperan.to_string())
                    .font(UI_FONT)
                    .size(UI_SIZE)
                    .line_height(1.0)
                    .wrapping(Wrapping::None)
                    .color(look::ambar()),
            )
            .padding(BADGE_PAD)
            .width(CELL)
            .height(CELL)
            .align_right(CELL)
            .align_top(CELL),
        );
    }
    let tip = bell_tip(esperan, lang);
    if !(abre && esperan > 0) {
        return hint(cell, tip, Position::Right);
    }
    let campana = Tocable::new(cell, tocable::icono())
        .on_press(Some(Message::AbrirAvisos))
        .reducir(reducir);
    hint(Element::new(campana), tip, Position::Right)
}

/// Un ícono que manda `press` con un clic, con su `tooltip`: el engrane del pie. Responde como un ícono
/// (`tocable::icono`).
pub fn boton<'a>(
    glyph: Glyph,
    tip: &'static str,
    press: Message,
    reducir: bool,
) -> Element<'a, Message> {
    let icono = Tocable::new(
        canvas_widget(glyph).width(CELL).height(CELL),
        tocable::icono(),
    )
    .on_press(Some(press))
    .reducir(reducir);
    hint(Element::new(icono), tip, Position::Right)
}

/// La cara de un proyecto (`caras::dibujar`) en su celda de 40 × 40: la encendida con su marco marcado y más tinta que
/// las demás (`.cell`, `.cell.on` del boceto marco v2). Responde como un ícono (`tocable::icono`), y el marco va en su
/// contenido. Al pasar el mouse se asoma el resumen del proyecto (`panel_proyecto.rs`) con un `mouse_area` por fuera,
/// que solo entra y sale; un clic en la del activo fija su panel, y en la de otro cambia a él (P1). La de «Sueltas»,
/// que no tiene panel, cambia a ella y dice su nombre en un `tooltip`.
fn face<'a>(cara: &CaraRiel, on: bool, reducir: bool) -> Element<'a, Message> {
    let mut cell = container(caras::dibujar(&cara.cara, CELL, on, 1.0)).center(CELL);
    if on {
        cell = cell.style(|_| container::Style::default().border(line(look::linea_fuerte())));
    }
    let sueltas = cara.id == ProyectoId::Sueltas;
    let press = if on && !sueltas {
        Message::FijarProyecto(cara.id.clone())
    } else {
        Message::ElegirProyecto(cara.id.clone())
    };
    let pick = Element::new(
        Tocable::new(cell, tocable::icono())
            .on_press(Some(press))
            .reducir(reducir),
    );
    if sueltas {
        return hint(pick, cara.nombre.clone(), Position::Right);
    }
    mouse_area(pick)
        .on_enter(Message::AsomarProyecto(cara.id.clone()))
        .on_exit(Message::DejarDeAsomar)
        .into()
}

/// El punto del estado (`header::state_dot`) con su contorno del color del fondo.
fn dot<'a>(estado: Option<RunState>) -> Element<'a, Message> {
    container(state_dot(estado))
        .center(STATE_DOT + 2.0 * DOT_RING)
        .style(|_| container::Style::default().background(look::negro()))
        .into()
}

/// Los proyectos que no caben. Mide `COUNT_H`, lo que cuenta `Fit::height`. Un clic abre el cajón de proyectos
/// (Ruling R4); con el cajón arriba, el conteo cuenta como parte del cajón (`App::layer_controls`): el clic no lo
/// cierra, y el cajón se queda como estaba. Soltar ahí un arrastre que empezó en otro lado no hace nada. Responde como
/// un ícono (`tocable::icono`): su letra va sin color, en la de `Tocable`, y su borde en su contenido.
fn count<'a>(more: usize, reducir: bool) -> Element<'a, Message> {
    let count = container(
        text(format!("+{more}"))
            .font(UI_FONT)
            .size(UI_SIZE)
            .line_height(1.0)
            .wrapping(Wrapping::None),
    )
    .padding(COUNT_PAD)
    .height(COUNT_H)
    .style(|_| container::Style::default().border(line(look::linea_suave())));
    Element::new(
        Tocable::new(count, tocable::icono())
            .on_press(Some(Message::AbrirCajon))
            .reducir(reducir),
    )
}

fn separator<'a>() -> Element<'a, Message> {
    container(
        container(space())
            .width(SEP_W)
            .height(1.0)
            .style(|_| container::Style::default().background(look::linea_suave())),
    )
    .padding([SEP_MARGIN, 0.0])
    .height(SEP_H)
    .into()
}

/// Un borde recto de 1 px.
fn line(color: Color) -> Border {
    Border {
        color,
        width: 1.0,
        radius: 0.0.into(),
    }
}

/// `content` con un `tooltip` en `position`, sobre la placa.
pub fn hint<'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl IntoFragment<'a>,
    position: Position,
) -> Element<'a, Message> {
    tooltip(
        content,
        text(tip)
            .font(UI_FONT)
            .size(UI_SIZE)
            .wrapping(Wrapping::None)
            .color(look::tinta()),
        position,
    )
    .gap(GAP)
    .padding(TIP_PAD)
    .style(|_| {
        container::Style::default()
            .background(look::placa(look::OPACIDAD))
            .border(line(look::linea_suave()))
    })
    .into()
}

/// Los metadatos, girados −90°: se leen de abajo arriba, centrados en su lienzo. Su lienzo es lo que dejan las demás
/// piezas (`fit` no le reserva lugar), así que son lo primero que se va: si no caben a lo largo, no se dibujan. Son
/// solo dibujo, sin `tooltip`. El texto girado sale como trazos (iced convierte los glifos en caminos), así que se
/// guarda en un caché, con el color con que se dibujó: se vuelve a dibujar si cambia, además de si cambia el tamaño.
struct Meta;

impl canvas::Program<Message> for Meta {
    type State = (canvas::Cache, Cell<Option<Color>>);

    fn draw(
        &self,
        (cache, dibujado): &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        if bounds.height < *LINE_LENGTH {
            return Vec::new();
        }
        let color = Color {
            a: META_ALPHA,
            ..look::tenue()
        };
        if dibujado.replace(Some(color)) != Some(color) {
            cache.clear();
        }
        let meta = cache.draw(renderer, bounds.size(), |frame| {
            frame.translate(Vector::new(bounds.width / 2.0, bounds.height / 2.0));
            frame.rotate(-FRAC_PI_2);
            frame.fill_text(canvas::Text {
                content: LINE.clone(),
                color,
                size: UI_SIZE.into(),
                font: UI_FONT,
                align_x: Alignment::Center,
                align_y: Vertical::Center,
                ..canvas::Text::default()
            });
        });
        vec![meta]
    }
}

/// Los íconos del riel y el del pie, con los trazos del boceto en su cuadro de 18 px, centrado en la celda.
#[derive(Clone, Copy)]
pub enum Glyph {
    /// La campana: `M5 12V8a4 4 0 0 1 8 0v4l1.5 2h-11z` y el badajo, `M7.5 16h3`. Con algo que `espera`, en la tinta.
    Bell { espera: bool },
    /// El engrane de los ajustes: un círculo de radio 2.5 y ocho rayos.
    Gear,
}

impl canvas::Program<Message> for Glyph {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        // La constante de un cuarto de círculo en Bézier cúbica, por el radio 4 de la campana.
        const K: f32 = 4.0 * 0.552_284_8;
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let origin = Vector::new((bounds.width - ICON) / 2.0, (bounds.height - ICON) / 2.0);
        let p = |x: f32, y: f32| Point::new(x, y) + origin;
        let path = match self {
            // El arco va en dos cuartos de Bézier y no con `arc`, que empieza un trazo nuevo: así la campana es
            // de una pieza y `close` vuelve a (5, 12), como en el SVG.
            Glyph::Bell { .. } => Path::new(|b| {
                b.move_to(p(5.0, 12.0));
                b.line_to(p(5.0, 8.0));
                b.bezier_curve_to(p(5.0, 8.0 - K), p(9.0 - K, 4.0), p(9.0, 4.0));
                b.bezier_curve_to(p(9.0 + K, 4.0), p(13.0, 8.0 - K), p(13.0, 8.0));
                b.line_to(p(13.0, 12.0));
                b.line_to(p(14.5, 14.0));
                b.line_to(p(3.5, 14.0));
                b.close();
                b.move_to(p(7.5, 16.0));
                b.line_to(p(10.5, 16.0));
            }),
            Glyph::Gear => Path::new(|b| {
                b.circle(p(9.0, 9.0), 2.5);
                // `M9 2v2.5M9 13.5V16M2 9h2.5M13.5 9H16M4 4l1.8 1.8M12.2 12.2L14 14M4 14l1.8-1.8M12.2 5.8L14 4`.
                let rays = [
                    ((9.0, 2.0), (9.0, 4.5)),
                    ((9.0, 13.5), (9.0, 16.0)),
                    ((2.0, 9.0), (4.5, 9.0)),
                    ((13.5, 9.0), (16.0, 9.0)),
                    ((4.0, 4.0), (5.8, 5.8)),
                    ((12.2, 12.2), (14.0, 14.0)),
                    ((4.0, 14.0), (5.8, 12.2)),
                    ((12.2, 5.8), (14.0, 4.0)),
                ];
                for ((x0, y0), (x1, y1)) in rays {
                    b.move_to(p(x0, y0));
                    b.line_to(p(x1, y1));
                }
            }),
        };
        let color = match self {
            Glyph::Bell { espera: true } => look::tinta(),
            Glyph::Bell { espera: false } | Glyph::Gear => look::tenue(),
        };
        frame.stroke(
            &path,
            Stroke::default().with_width(ICON_W).with_color(color),
        );
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::path::PathBuf;

    use iced::advanced::widget::Tree;
    use iced::{Size, window};
    use tsuba_plugin::RunState;

    use crate::caras::{Tramada, tramar, tramar_genericas, tramar_sueltas};
    use crate::header::tests::{is, px, render, render_en};
    use crate::look::tests::poner;
    use crate::look::{AMBER, LINE_STRONG, RUST};
    use crate::proyectos::Proyecto;
    use crate::tab_life::tests::with_projects;
    use crate::tema::tests::tema;

    fn repo_id(name: &str) -> ProyectoId {
        ProyectoId::Repo(PathBuf::from(format!("/x/{name}")))
    }

    fn ids(app: &App) -> Vec<ProyectoId> {
        caras_del_riel(app).into_iter().map(|c| c.id).collect()
    }

    #[test]
    fn the_rail_meta_redraws_with_the_theme() {
        crate::palette::tests::space_mono();
        let size = Size::new(RAIL, 300.0);
        let meta =
            || -> Element<'_, Message> { canvas_widget(Meta).width(Fill).height(Fill).into() };
        let mut tree = Tree::new(meta().as_widget());
        let hueso = render_en(&mut tree, meta(), size);
        assert!(hueso.iter().any(|&c| c > 0 && c < 255), "hay metadatos");
        assert!(render_en(&mut tree, meta(), size) == hueso);

        let _hueso = poner(tema("rocola"));
        let kiosko = render_en(&mut tree, meta(), size);
        assert!(kiosko != hueso, "el mismo caché con otro tema");
        assert!(kiosko == render(meta(), size), "como recién dibujados");
    }

    /// La esquina de arriba a la izquierda de la celda de la cara `i`, en px de la ventana.
    fn cell(app: &App, i: usize) -> Point {
        let rail = app.chrome.rail;
        let at = face_at(i);
        Point::new(rail.x + at.x, rail.y + at.y)
    }

    fn size(app: &App) -> Size {
        Size::new(app.window.width, app.window.height)
    }

    /// El borde izquierdo de la celda de la cara `i`, a media altura: el de la encendida es `LINE_STRONG`.
    fn frame_px(app: &App, pixels: &[u8], i: usize) -> [u8; 3] {
        let at = cell(app, i);
        px(pixels, app.window.width, at.x, at.y + CELL / 2.0)
    }

    #[test]
    fn one_face_per_open_project() {
        crate::palette::tests::space_mono();
        let (a, b, c) = (repo_id("a"), repo_id("b"), repo_id("c"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("a2", &a)], 0);
        app.proyectos.tocar(&a, None, 10);
        app.proyectos.tocar(&b, None, 20);
        // C es el más reciente, pero no tiene pestañas: no tiene cara.
        app.proyectos.tocar(&c, None, 30);
        let caras = caras_del_riel(&app);
        assert_eq!(ids(&app), [b.clone(), a.clone()]);
        let names: Vec<&str> = caras.iter().map(|c| c.nombre.as_str()).collect();
        assert_eq!(names, ["b", "a"]);
        assert!(caras.iter().all(|c| c.estado.is_none()));
        // En la vista de verdad, la de A (la segunda) va encendida y la de B no.
        let pixels = render(app.view(), size(&app));
        let (on, off) = (frame_px(&app, &pixels, 1), frame_px(&app, &pixels, 0));
        assert_ne!(on, off);
        let rail_bg = px(
            &pixels,
            app.window.width,
            cell(&app, 0).x - 4.0,
            cell(&app, 0).y + 4.0,
        );
        assert_eq!(off, rail_bg, "la apagada no lleva borde");
    }

    #[test]
    fn sueltas_goes_last() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        // Aunque su pestaña sea la primera, la activa, y A y B no se hayan usado nunca.
        let app = with_projects(&[("s", &ProyectoId::Sueltas), ("a1", &a), ("b1", &b)], 0);
        assert_eq!(ids(&app), [a.clone(), b.clone(), ProyectoId::Sueltas]);
        assert_eq!(caras_del_riel(&app)[2].nombre, "Sueltas");
        // Con A más reciente que B, igual al final.
        let mut app = with_projects(&[("s", &ProyectoId::Sueltas), ("b1", &b), ("a1", &a)], 0);
        app.proyectos.tocar(&a, None, 20);
        app.proyectos.tocar(&b, None, 10);
        assert_eq!(ids(&app), [a, b, ProyectoId::Sueltas]);
        // Sin pestañas sueltas, no hay cara de «Sueltas».
        let app = with_projects(&[("a1", &repo_id("a"))], 0);
        assert_eq!(ids(&app), [repo_id("a")]);
    }

    #[test]
    fn the_face_shows_the_most_urgent_agent() {
        crate::palette::tests::space_mono();
        let (a, b, c, d) = (repo_id("a"), repo_id("b"), repo_id("c"), repo_id("d"));
        // Paneles 100 a 105, uno por pestaña.
        let mut app = with_projects(
            &[
                ("a1", &a),
                ("a2", &a),
                ("b1", &b),
                ("b2", &b),
                ("c1", &c),
                ("d1", &d),
            ],
            0,
        );
        for (pane, state) in [
            (100, RunState::Working),
            (101, RunState::Blocked),
            (102, RunState::Error),
            (103, RunState::Working),
            (104, RunState::Done),
            (105, RunState::Idle),
        ] {
            app.badges.insert(pane, ("agentes".into(), state));
        }
        let estados: Vec<Option<RunState>> =
            caras_del_riel(&app).into_iter().map(|c| c.estado).collect();
        // El orden del punto de las fichas (`header::urgent`, Ruling R17): Blocked > Error > Working > Done; Idle no se
        // marca.
        assert_eq!(
            estados,
            [
                Some(RunState::Blocked),
                Some(RunState::Error),
                Some(RunState::Done),
                None
            ]
        );
        // El punto, en la esquina de abajo a la derecha de cada celda, con su contorno negro: ámbar en contorno en A,
        // óxido en contorno en B.
        let pixels = render(app.view(), size(&app));
        let w = app.window.width;
        let dot = |i: usize| {
            let at = cell(&app, i);
            (at.x + DOT_AT, at.y + DOT_AT)
        };
        let (x, y) = dot(0);
        assert!(
            is(px(&pixels, w, x + 2.0, y), AMBER),
            "{:?}",
            px(&pixels, w, x + 2.0, y)
        );
        assert!(!is(px(&pixels, w, x + 3.0, y + 3.0), AMBER));
        let (x, y) = dot(1);
        assert!(is(px(&pixels, w, x + 2.0, y), RUST));
        assert!(!is(px(&pixels, w, x + 3.0, y + 3.0), RUST));
        // El contorno negro, fuera del punto y dentro de la celda.
        assert_eq!(px(&pixels, w, x - 1.0, y + 3.0), [0, 0, 0]);
        // Sin estado, nada en la esquina.
        let (x, y) = dot(3);
        assert_ne!(px(&pixels, w, x - 1.0, y + 3.0), [0, 0, 0]);
    }

    #[test]
    fn clicking_a_face_switches_project() {
        crate::palette::tests::space_mono();
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("b2", &b)], 0);
        app.proyectos.tocar(&a, None, 20);
        app.proyectos.tocar(&b, None, 10);
        assert_eq!(ids(&app), [a.clone(), b.clone()]);
        // Un clic de verdad en el centro de la cara de B.
        let at = cell(&app, 1);
        crate::sheet_spec::tests::click(&mut app, Point::new(at.x + CELL / 2.0, at.y + CELL / 2.0));
        assert_eq!(app.proyecto_activo, b);
        assert_eq!(app.active, 1);
        // Un cambio pedido toca B en la lista: ahora va primero.
        assert!(
            app.proyectos
                .todos
                .iter()
                .any(|p| p.id == b && p.usado > 20)
        );
        assert_eq!(ids(&app), [b, a]);
    }

    #[test]
    fn the_active_face_always_fits() {
        crate::palette::tests::space_mono();
        let projects: Vec<ProyectoId> = (0..12).map(|i| repo_id(&format!("p{i}"))).collect();
        let tabs: Vec<(String, &ProyectoId)> = projects
            .iter()
            .enumerate()
            .map(|(i, p)| (format!("t{i}"), p))
            .collect();
        let tabs: Vec<(&str, &ProyectoId)> = tabs.iter().map(|(n, p)| (n.as_str(), *p)).collect();
        // El activo es el 12.º, el que menos se ha usado.
        let mut app = with_projects(&tabs, 11);
        for (i, p) in projects.iter().enumerate() {
            app.proyectos.tocar(p, None, 100 - i as u64);
        }
        // Un riel de 304 px: la ventana menos el encabezado de 44 y el pie de 38.
        let _ = app.update(Message::Window(window::Event::Resized(Size::new(
            1200.0, 386.0,
        ))));
        assert_eq!(app.chrome.rail.h, 304.0);
        let caras = caras_del_riel(&app);
        assert_eq!(caras.len(), 12);
        let fit = fit(app.chrome.rail.h, caras.len()).expect("cabe algo");
        assert_eq!(
            fit,
            Fit {
                faces: 4,
                count: true
            }
        );
        // Se ven las tres primeras y la activa, en el lugar de la última que cabe; las otras ocho van en el conteo.
        let shown_ids = |activo: &ProyectoId, fit: Fit| {
            let (shown, more) = shown(&caras, activo, fit);
            let ids: Vec<ProyectoId> = shown.into_iter().map(|c| c.id.clone()).collect();
            (ids, more)
        };
        assert_eq!(
            shown_ids(&app.proyecto_activo, fit),
            (
                vec![
                    projects[0].clone(),
                    projects[1].clone(),
                    projects[2].clone(),
                    projects[11].clone()
                ],
                8
            )
        );
        // Si el activo cabe, cada una se queda en su lugar.
        let five = Fit {
            faces: 5,
            count: true,
        };
        assert_eq!(shown_ids(&projects[3], five), (projects[..5].to_vec(), 7));
        // Sin lugar para ninguna cara, ni la activa.
        let none = Fit {
            faces: 0,
            count: true,
        };
        assert_eq!(shown_ids(&projects[11], none), (Vec::new(), 12));
        // En la vista de verdad: la cuarta celda es la encendida y bajo ella está el conteo.
        let pixels = render(app.view(), size(&app));
        assert_ne!(frame_px(&app, &pixels, 3), frame_px(&app, &pixels, 0));
        let below = cell(&app, 4);
        let w = app.window.width;
        let bg = px(&pixels, w, below.x - 4.0, below.y + 4.0);
        let count_drawn = (0..COUNT_H as usize).any(|dy| {
            (0..CELL as usize)
                .any(|dx| px(&pixels, w, below.x + dx as f32, below.y + dy as f32) != bg)
        });
        assert!(count_drawn, "sin conteo bajo la cara activa");
    }

    /// Una cara de kanji se ve como letra (`writes_kanji`). Las demás, la imagen: cada pixel de la cara de 19 px se ve
    /// como un cuadro de 2 × 2 en la celda, sin suavizar, tinta donde la cara tiene tinta y el fondo del riel donde no.
    fn face_matches(app: &App, pixels: &[u8], i: usize, face: &Tramada) {
        if face.kanji.is_some() {
            return writes_kanji(app, pixels, i);
        }
        let at = cell(app, i);
        let w = app.window.width;
        // La cara empieza 1 px dentro de la celda; tiny-skia pone una imagen escalada en un múltiplo de su escala
        // (`raster.rs`: `(bounds.x / width_scale) as i32`), así que en una x impar cae 1 px antes.
        let origin = |v: f32| ((v + 1.0) / 2.0).floor() * 2.0;
        let (x0, y0) = (origin(at.x), origin(at.y));
        let (mut ink, mut empty) = (None, None);
        for y in 0..FACE_PX as usize {
            for x in 0..FACE_PX as usize {
                let seen = px(
                    pixels,
                    w,
                    x0 + 2.0 * x as f32 + 1.0,
                    y0 + 2.0 * y as f32 + 1.0,
                );
                let slot = if face.alfa[y * FACE_PX as usize + x] != 0 {
                    &mut ink
                } else {
                    &mut empty
                };
                assert_eq!(
                    *slot.get_or_insert(seen),
                    seen,
                    "cara {i}, pixel ({x}, {y})"
                );
            }
        }
        assert!(
            ink.is_some() && empty.is_some() && ink != empty,
            "cara {i}: {ink:?} {empty:?}"
        );
    }

    #[test]
    fn real_faces_are_drawn() {
        crate::palette::tests::space_mono();
        crate::caras::tests::ghost_font_installed();
        let (tsuba, dotfiles) = (repo_id("tsuba"), repo_id("dotfiles"));
        let mut app = with_projects(
            &[
                ("t1", &tsuba),
                ("d1", &dotfiles),
                ("s", &ProyectoId::Sueltas),
            ],
            0,
        );
        // Antes de que llegue nada, la celda está vacía; con las genéricas, la de cada nombre.
        let _ = app.update(Message::GenericasListas(tramar_genericas()));
        let generic = |nombre: &str| {
            let k = crate::caras::kanji_generico(nombre);
            tramar_genericas()
                .into_iter()
                .find(|(g, _)| *g == k)
                .unwrap()
                .1
        };
        let genericas = render(app.view(), size(&app));
        face_matches(&app, &genericas, 0, &generic("tsuba"));
        face_matches(&app, &genericas, 1, &generic("dotfiles"));
        face_matches(&app, &genericas, 2, &tramar_sueltas());
        // Llegan las de verdad: 鍔 para tsuba; la genérica de dotfiles no cambia.
        let proyecto = |id: &ProyectoId| Proyecto {
            id: id.clone(),
            nombre: None,
            origin: None,
            lema: None,
            cara: None,
            usado: 0,
            mesa: None,
            grabado: None,
            lado: None,
        };
        let caras: Vec<(ProyectoId, Tramada)> = [&tsuba, &dotfiles, &ProyectoId::Sueltas]
            .into_iter()
            .map(|id| (id.clone(), tramar(&proyecto(id))))
            .collect();
        let _ = app.update(Message::CarasListas(0, caras.clone()));
        let pixels = render(app.view(), size(&app));
        for (i, (_, face)) in caras.iter().enumerate() {
            face_matches(&app, &pixels, i, face);
        }
        assert_ne!(caras[0].1, generic("tsuba"));
        // 鍔 no se escribe como la genérica de tsuba.
        let celda = |pixels: &[u8]| {
            let at = cell(&app, 0);
            (0..CELL as usize)
                .flat_map(|y| (0..CELL as usize).map(move |x| (x, y)))
                .map(|(x, y)| px(pixels, app.window.width, at.x + x as f32, at.y + y as f32))
                .collect::<Vec<_>>()
        };
        assert_ne!(celda(&pixels), celda(&genericas));
        // Una cara de imagen, sin kanji, se ve tramada.
        let imagen = Tramada::new(generic("dotfiles").alfa, Fuente::Repo, None);
        let _ = app.update(Message::CarasListas(0, vec![(dotfiles, imagen.clone())]));
        let pixels = render(app.view(), size(&app));
        face_matches(&app, &pixels, 1, &imagen);
    }

    /// El kanji nítido en la celda de la cara `i` (M4): tinta centrada de unos 24 px de alto, con bordes suavizados (más
    /// de dos tonos), no la trama de 38 px, que solo tiene tinta y fondo.
    fn writes_kanji(app: &App, pixels: &[u8], i: usize) {
        let at = cell(app, i);
        let w = app.window.width;
        let bg = px(pixels, w, at.x + 2.0, at.y + 2.0);
        let (mut top, mut bottom, mut left, mut right) = (f32::MAX, 0.0_f32, f32::MAX, 0.0_f32);
        let mut tones = Vec::new();
        for y in 1..CELL as usize - 1 {
            for x in 1..CELL as usize - 1 {
                let (x, y) = (at.x + x as f32, at.y + y as f32);
                let seen = px(pixels, w, x, y);
                if !tones.contains(&seen) {
                    tones.push(seen);
                }
                if seen != bg {
                    (top, bottom, left, right) =
                        (top.min(y), bottom.max(y), left.min(x), right.max(x));
                }
            }
        }
        let (alto, ancho) = (bottom - top + 1.0, right - left + 1.0);
        assert!((16.0..=26.0).contains(&alto), "cara {i}: {alto} px de alto");
        assert!(
            (16.0..=26.0).contains(&ancho),
            "cara {i}: {ancho} px de ancho"
        );
        let centro = |a: f32, b: f32, desde: f32| ((a + b) / 2.0 - desde - CELL / 2.0).abs();
        assert!(
            centro(top, bottom, at.y) <= 3.0,
            "cara {i}: no está centrada en y"
        );
        assert!(
            centro(left, right, at.x) <= 3.0,
            "cara {i}: no está centrada en x"
        );
        assert!(tones.len() > 2, "cara {i}: tramada, solo {tones:?}");
    }

    #[test]
    fn the_rail_writes_the_kanji() {
        crate::palette::tests::space_mono();
        crate::caras::tests::ghost_font_installed();
        let (tsuba, kiosko) = (repo_id("tsuba"), repo_id("kiosko"));
        let mut app = with_projects(&[("t1", &tsuba), ("s1", &kiosko)], 0);
        let proyecto = |id: &ProyectoId| Proyecto {
            id: id.clone(),
            nombre: None,
            origin: None,
            lema: None,
            cara: None,
            usado: 0,
            mesa: None,
            grabado: None,
            lado: None,
        };
        let caras = [&tsuba, &kiosko]
            .into_iter()
            .map(|id| (id.clone(), tramar(&proyecto(id))))
            .collect();
        let _ = app.update(Message::CarasListas(0, caras));
        let pixels = render(app.view(), size(&app));
        let w = app.window.width;
        // 鍔 y 店, las dos con letra; tsuba, la activa, en la primera celda.
        writes_kanji(&app, &pixels, 0);
        writes_kanji(&app, &pixels, 1);
        // La celda mide 40 × 40 y la activa lleva un borde `LINE_STRONG` de 1 px (`.cell.on`); la otra, ninguno.
        let on = cell(&app, 0);
        let rail_bg = px(&pixels, w, on.x - 4.0, on.y + 4.0);
        let strong = Color {
            r: LINE_STRONG.r * LINE_STRONG.a
                + f32::from(rail_bg[0]) / 255.0 * (1.0 - LINE_STRONG.a),
            g: LINE_STRONG.g * LINE_STRONG.a
                + f32::from(rail_bg[1]) / 255.0 * (1.0 - LINE_STRONG.a),
            b: LINE_STRONG.b * LINE_STRONG.a
                + f32::from(rail_bg[2]) / 255.0 * (1.0 - LINE_STRONG.a),
            a: 1.0,
        };
        for (x, y) in [
            (on.x, on.y + CELL / 2.0),
            (on.x + CELL - 1.0, on.y + CELL / 2.0),
            (on.x + CELL / 2.0, on.y),
            (on.x + CELL / 2.0, on.y + CELL - 1.0),
        ] {
            assert!(is(px(&pixels, w, x, y), strong), "sin borde en ({x}, {y})");
        }
        // De 1 px: el de junto, por dentro, ya es el fondo.
        assert_eq!(px(&pixels, w, on.x + 1.0, on.y + 4.0), rail_bg);
        let off = cell(&app, 1);
        assert_eq!(
            px(&pixels, w, off.x, off.y + 4.0),
            rail_bg,
            "la apagada no lleva borde"
        );
    }

    /// Dibuja el riel con tres proyectos y «Sueltas», con sus caras de verdad y el estado de sus agentes, y lo guarda
    /// al triple, sin suavizar, en PNG en `TSUBA_RIEL_PNG`, para compararlo a ojo con el boceto:
    /// `TSUBA_RIEL_PNG=riel.png cargo test -p tsuba paints_the_rail -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_rail() {
        const ZOOM: u32 = 3;
        let out = std::env::var("TSUBA_RIEL_PNG").expect("falta TSUBA_RIEL_PNG");
        crate::palette::tests::space_mono();
        crate::caras::tests::ghost_font_installed();
        let (tsuba, kiosko, dotfiles) = (repo_id("tsuba"), repo_id("kiosko"), repo_id("dotfiles"));
        let mut app = with_projects(
            &[
                ("t1", &tsuba),
                ("s1", &kiosko),
                ("d1", &dotfiles),
                ("x", &ProyectoId::Sueltas),
            ],
            0,
        );
        for (pane, state) in [
            (100, RunState::Working),
            (101, RunState::Blocked),
            (103, RunState::Done),
        ] {
            app.badges.insert(pane, ("agentes".into(), state));
        }
        let proyecto = |id: &ProyectoId| Proyecto {
            id: id.clone(),
            nombre: None,
            origin: None,
            lema: None,
            cara: None,
            usado: 0,
            mesa: None,
            grabado: None,
            lado: None,
        };
        let caras = [&tsuba, &kiosko, &dotfiles, &ProyectoId::Sueltas]
            .into_iter()
            .map(|id| (id.clone(), tramar(&proyecto(id))))
            .collect();
        let _ = app.update(Message::CarasListas(0, caras));
        let pixels = render(app.view(), size(&app));
        let rail = app.chrome.rail;
        let (w, h) = (rail.w as u32, 300);
        let width = app.window.width as u32;
        let mut zoomed = Vec::with_capacity((w * h * 4 * ZOOM * ZOOM) as usize);
        for y in 0..h * ZOOM {
            for x in 0..w * ZOOM {
                let at = (((rail.y as u32 + y / ZOOM) * width + x / ZOOM) * 4) as usize;
                zoomed.extend_from_slice(&pixels[at..at + 4]);
            }
        }
        ::image::save_buffer(
            out,
            &zoomed,
            w * ZOOM,
            h * ZOOM,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    fn faces_are_asked_once_per_open_project() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b)], 0);
        // Las pruebas no traman nada salvo que pongan su `Tramador`.
        assert_eq!(app.pedir_caras().units(), 0);
        app.tramador = Some(crate::caras::Tramador::nuevo());
        assert_eq!(app.pedir_caras().units(), 1);
        // Ya pedidas, no se vuelven a pedir.
        assert_eq!(app.pedir_caras().units(), 0);
        // Un proyecto que se abre después, sí: solo él.
        app.tabs.push(crate::tabs::Tab::new(300, repo_id("c")));
        assert_eq!(app.pedir_caras().units(), 1);
        assert_eq!(app.caras.len(), 3);
    }

    /// La forma de la cara de `id` que muestra el riel.
    fn forma_de(app: &App, id: &ProyectoId) -> Vec<u8> {
        match app.caras.get(id) {
            Some(Some(cara)) => cara.alfa.clone(),
            other => panic!("sin cara: {other:?}"),
        }
    }

    #[test]
    fn a_late_face_does_not_overwrite_a_newer_one() {
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        app.tramador = Some(crate::caras::Tramador::nuevo());
        // Cada una con tinta en un solo pixel, el `n`.
        let cara = |n: usize| {
            let mut alfa = vec![0; (FACE_PX * FACE_PX) as usize];
            alfa[n] = 255;
            Tramada::new(alfa, Fuente::Elegida, None)
        };
        let _ = app.pedir_caras();
        let viejo = app.caras_pedido;
        // La cara cambió (la hoja «Nombre y cara»): se borra y se pide otra vez.
        app.caras.remove(&a);
        let _ = app.pedir_caras();
        let nuevo = app.caras_pedido;
        assert_ne!(viejo, nuevo);
        // La nueva llega antes que la vieja: la vieja se descarta.
        let _ = app.update(Message::CarasListas(nuevo, vec![(a.clone(), cara(2))]));
        let _ = app.update(Message::CarasListas(viejo, vec![(a.clone(), cara(1))]));
        assert_eq!(forma_de(&app, &a), cara(2).alfa);
        // Y en orden, también la nueva.
        app.caras.remove(&a);
        let _ = app.pedir_caras();
        let otro = app.caras_pedido;
        let _ = app.update(Message::CarasListas(nuevo, vec![(a.clone(), cara(1))]));
        let _ = app.update(Message::CarasListas(otro, vec![(a.clone(), cara(3))]));
        assert_eq!(forma_de(&app, &a), cara(3).alfa);
    }

    #[test]
    fn meta_uses_the_crate_version() {
        let version = format!(
            "TSUBA {}.{}",
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR")
        );
        assert!(META.starts_with(&version), "{META}");
    }

    #[test]
    fn rail_fits_short_heights() {
        let four = Fit {
            faces: 4,
            count: false,
        };
        // Cuatro caras sin conteo: 8 de relleno, 4 × 40 + 13 + 40 y 6 separaciones de 6.
        assert_eq!(four.height(), 257.0);
        assert_eq!(fit(600.0, 4), Some(four));
        assert_eq!(fit(257.0, 4), Some(four));
        // Un poco menos y ya no cabe la cuarta: la suma el conteo.
        let three = Fit {
            faces: 3,
            count: true,
        };
        assert_eq!(fit(256.0, 4), Some(three));
        // Sin proyectos abiertos, ni caras ni conteo.
        let bare = Fit {
            faces: 0,
            count: false,
        };
        assert_eq!(fit(600.0, 0), Some(bare));
        // A 60 ni la campana con su separador (73): nada. A 0 tampoco.
        assert_eq!(bare.height(), 73.0);
        assert_eq!(fit(60.0, 4), None);
        assert_eq!(fit(0.0, 0), None);
        assert_eq!(fit(73.0, 4), Some(bare));
        // A cualquier altura y con cualquier número de caras: lo que entra cabe, el conteo dice las que faltan, y una
        // pieza más (la cara siguiente o el conteo) ya no.
        for n in 0..14 {
            let all = Fit {
                faces: n,
                count: false,
            };
            for h in (0..=1600).map(|h| h as f32 * 0.5) {
                match fit(h, n) {
                    None => assert!(h < bare.height(), "{h}"),
                    Some(f) => {
                        assert!(f.height() <= h, "{n} en {h}: {f:?}");
                        assert!(f.faces <= n);
                        // El conteo va si falta alguna cara, salvo que ni él quepa.
                        assert!(!f.count || f.faces < n, "{n} en {h}: conteo de nada");
                        assert!(f.count || f.faces == n || f.faces == 0, "{n} en {h}: {f:?}");
                        let bigger = if f.count {
                            Fit {
                                faces: f.faces + 1,
                                count: f.faces + 1 < n,
                            }
                        } else {
                            Fit { count: true, ..f }
                        };
                        assert!(f == all || bigger.height() > h, "{n} en {h}: {f:?}");
                    }
                }
            }
        }
        // Armar el riel tampoco entra en pánico en una ventana mínima.
        let caras = (0..3)
            .map(|i| CaraRiel {
                id: repo_id(&i.to_string()),
                nombre: i.to_string(),
                cara: EMPTY.clone(),
                estado: Some(RunState::Working),
            })
            .collect::<Vec<_>>();
        for (w, h) in [
            (0.0, 0.0),
            (10.0, 50.0),
            (40.0, 120.0),
            (64.0, 233.0),
            (800.0, 441.0),
        ] {
            let _ = rail(
                &Chrome::new(iced::Size::new(w, h), crate::bindings::Os::Linux),
                caras.clone(),
                &repo_id("2"),
                3,
                true,
                "es",
                false,
            );
        }
    }

    /// Una pregunta del panel `pane` que espera.
    fn pregunta(pane: &str, desde: u64) -> tsuba_plugin::Aviso {
        tsuba_plugin::Aviso {
            id: format!("{pane}:pregunta:{desde}"),
            pane: pane.into(),
            clase: tsuba_plugin::Clase::Pregunta,
            titulo: "¿El corte lleva las propinas?".into(),
            detalle: Vec::new(),
            cambio: None,
            nota: None,
            agente: "claude".into(),
            desde,
            botones: Vec::new(),
            soltar: Some(format!("pregunta:soltar:{desde}")),
            vence: Some(format!("pregunta:soltar:{desde}")),
        }
    }

    /// La esquina de arriba a la izquierda de la celda de la campana, en px de un riel de `rail`.
    fn bell_cell(rail: Rect) -> Point {
        Point::new(rail.x + (RAIL - CELL) / 2.0, rail.y + rail.h - PAD - CELL)
    }

    #[test]
    fn the_bell_says_how_many_wait() {
        assert_eq!(bell_tip(0, "es"), "Nada te espera.");
        assert_eq!(bell_tip(1, "es"), "1 aviso te espera.");
        assert_eq!(bell_tip(3, "es"), "3 avisos te esperan.");
        assert_eq!(bell_tip(0, "en"), "Nothing is waiting for you.");
        assert_eq!(bell_tip(1, "en"), "1 notice is waiting for you.");
        assert_eq!(bell_tip(12, "en"), "12 notices are waiting for you.");
    }

    #[test]
    fn the_bell_shows_how_many_wait_in_amber() {
        crate::palette::tests::space_mono();
        let mut app = with_projects(&[("a1", &repo_id("a"))], 0);
        let w = app.window.width;
        // Los px de la celda de la campana: arriba a la derecha va el número, abajo a la izquierda el cuerpo y el badajo.
        let celda = |app: &App, x: std::ops::Range<usize>, y: std::ops::Range<usize>| {
            let pixels = render(app.view(), size(app));
            let at = bell_cell(app.chrome.rail);
            y.flat_map(|dy| x.clone().map(move |dx| (dx, dy)))
                .map(|(dx, dy)| px(&pixels, w, at.x + dx as f32, at.y + dy as f32))
                .collect::<Vec<_>>()
        };
        // Ámbar: más rojo que azul, lejos de la tinta, el fondo y lo tenue, que son grises o hueso.
        let ambar = |p: &[u8; 3]| i16::from(p[0]) - i16::from(p[2]) > 60;
        let luz = |ps: &[[u8; 3]]| ps.iter().map(|p| u32::from(p[1])).max().unwrap_or(0);
        let numero = 22..CELL as usize;
        let cuerpo = 12..28;

        // Sin nada que espere, sin número, y la campana tenue.
        assert!(!celda(&app, numero.clone(), 0..14).iter().any(ambar));
        let tenue = luz(&celda(&app, cuerpo.clone(), 18..30));
        // Dos preguntas esperan: el número, en ámbar, y la campana, en la tinta.
        app.avisos.poner(
            vec![pregunta("4127-3", 100), pregunta("4127-5", 200)],
            app.now,
        );
        assert_eq!(app.avisos.esperan().0, 2);
        assert!(celda(&app, numero.clone(), 0..14).iter().any(ambar));
        let viva = luz(&celda(&app, cuerpo.clone(), 18..30));
        assert!(viva > tenue + 20, "{viva} contra {tenue}");
        // El número no toca la campana.
        assert!(!celda(&app, cuerpo, 14..CELL as usize).iter().any(ambar));
        // Cerradas con «×», ya no esperan: vuelve a estar tenue y sin número.
        app.avisos.cerrar("4127-3:pregunta:100");
        app.avisos.cerrar("4127-5:pregunta:200");
        assert!(!celda(&app, numero, 0..14).iter().any(ambar));
        assert_eq!(luz(&celda(&app, 12..28, 18..30)), tenue);
    }

    /// Lo que hace un riel de 64 × 400 con `esperan` y `abre` bajo un clic en el centro de la campana: lo que manda y
    /// la forma del puntero.
    fn bell_click(esperan: usize, abre: bool) -> (Vec<Message>, mouse::Interaction) {
        crate::palette::tests::space_mono();
        let size = Size::new(RAIL, 400.0);
        let chrome = Chrome::new(
            Size::new(800.0, 400.0 + 44.0 + 38.0),
            crate::bindings::Os::Mac,
        );
        let element = rail(
            &chrome,
            Vec::new(),
            &ProyectoId::Sueltas,
            esperan,
            abre,
            "es",
            false,
        );
        let at = bell_cell(Rect {
            x: 0.0,
            y: 0.0,
            w: RAIL,
            h: size.height,
        });
        click_y_mano(element, size, at + Vector::new(CELL / 2.0, CELL / 2.0))
    }

    /// Lo que manda `element`, dibujado en `size`, bajo un clic en `p`, y la forma del puntero ahí.
    fn click_y_mano(
        mut element: Element<'_, Message>,
        size: Size,
        p: Point,
    ) -> (Vec<Message>, mouse::Interaction) {
        use iced::advanced::layout::{Layout, Limits};
        use iced::advanced::{Shell, clipboard};

        let renderer = crate::header::tests::headless();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let cursor = mouse::Cursor::Available(p);
        let viewport = Rectangle::with_size(size);
        let mano = element.as_widget().mouse_interaction(
            &tree,
            Layout::new(&node),
            cursor,
            &viewport,
            &renderer,
        );
        let mut messages = Vec::new();
        for ev in [
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            element.as_widget_mut().update(
                &mut tree,
                &iced::Event::Mouse(ev),
                Layout::new(&node),
                cursor,
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut messages),
                &viewport,
            );
        }
        (messages, mano)
    }

    #[test]
    fn the_bell_opens_only_when_something_waits() {
        let abre = |m: &[Message]| m.iter().any(|m| matches!(m, Message::AbrirAvisos));
        // Con algo escondido que mostrar, la mano y el clic.
        let (messages, mano) = bell_click(2, true);
        assert!(abre(&messages), "{messages:?}");
        assert_eq!(mano, mouse::Interaction::Pointer);
        // Sin nada que espere, o sin ventana de avisos (Linux, `[avisos] mostrar = false`), ni mano ni clic.
        for (esperan, activos) in [(0, true), (0, false), (2, false)] {
            let (messages, mano) = bell_click(esperan, activos);
            assert!(!abre(&messages), "{esperan} {activos}: {messages:?}");
            assert_ne!(mano, mouse::Interaction::Pointer, "{esperan} {activos}");
        }
        // En la app: dos esperan y se ven en la ventana de avisos, ninguno escondido. El clic no cambiaría nada: ni mano
        // ni clic, aunque el número diga 2.
        let mut app = with_projects(&[("a1", &repo_id("a"))], 0);
        let _ = app.update(Message::Window(window::Event::Unfocused));
        app.avisos.poner(
            vec![pregunta("4127-3", 100), pregunta("4127-5", 200)],
            app.now,
        );
        assert_eq!(app.avisos.esperan().0, 2);
        let centro = bell_cell(app.chrome.rail) + Vector::new(CELL / 2.0, CELL / 2.0);
        let (messages, mano) = click_y_mano(app.view(), size(&app), centro);
        assert!(!abre(&messages), "{messages:?}");
        assert_ne!(mano, mouse::Interaction::Pointer);
        // Con uno escondido con «–», sí, donde hay ventana de avisos (la Mac).
        app.avisos.esconder("4127-3:pregunta:100");
        let (messages, mano) = click_y_mano(app.view(), size(&app), centro);
        assert_eq!(abre(&messages), app.avisos_activos(), "{messages:?}");
        assert_eq!(mano == mouse::Interaction::Pointer, app.avisos_activos());
        // Cerrado con «×», ya no hay escondido que mostrar.
        app.avisos.cerrar("4127-3:pregunta:100");
        let (messages, mano) = click_y_mano(app.view(), size(&app), centro);
        assert!(!abre(&messages), "{messages:?}");
        assert_ne!(mano, mouse::Interaction::Pointer);
    }

    #[test]
    fn the_rail_buttons_answer_with_time() {
        use std::time::Instant;

        use crate::look::{MEDIO, sobre};
        use crate::tema::Tema;
        use crate::tocable::tests::{Viva, mano};
        use crate::tocable::{ENCOGE_ICONO, FONDO_ENCIMA, FONDO_PRESION};

        crate::palette::tests::space_mono();
        let _hueso = poner(Tema::hueso());
        let (tinta, negro) = (look::tinta(), Color::BLACK);
        let (seis, dieciseis) = (
            sobre(tinta, FONDO_ENCIMA, negro),
            sobre(tinta, FONDO_PRESION, negro),
        );
        let t0 = Instant::now();
        // Del ancho de la celda y lo que necesita su `tooltip`, que va a la derecha.
        let size = Size::new(CELL + 300.0, CELL);
        let centro = Point::new(CELL / 2.0, CELL / 2.0);
        // Un px del fondo, lejos del dibujo; con `ENCOGE_ICONO` la esquina queda fuera de la celda encogida.
        let (fondo, esquina) = ((2.0, 2.0), (0.0, 0.0));
        let en = |p: &[u8], (x, y): (f32, f32)| px(p, size.width, x, y);
        let responde = |element: Element<'static, Message>, que: &str| {
            let mut v = Viva::de(element, size);
            let [reposo, medio, lit] = v.llega(centro, t0);
            assert_eq!(
                mano(&v, mouse::Cursor::Available(centro)),
                mouse::Interaction::Pointer,
                "{que}"
            );
            assert!(
                is(en(&reposo, fondo), negro),
                "{que}: {:?}",
                en(&reposo, fondo)
            );
            // A medio `MEDIO`, en camino: ni negro ni tan claro como al llegar.
            let suma = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
            let (m, l) = (en(&medio, fondo), en(&lit, fondo));
            assert!(
                !is(m, negro) && suma(m) < suma(l),
                "{que}, a medio MEDIO: {m:?} {l:?}"
            );
            assert!(is(l, seis), "{que}: {l:?}");
            let p = v.aprieta(centro, t0 + MEDIO * 3);
            assert!(is(en(&p, fondo), dieciseis), "{que}: {:?}", en(&p, fondo));
            // Encogido a `ENCOGE_ICONO` sobre su centro: la esquina se queda sin fondo.
            const { assert!(CELL * (1.0 - ENCOGE_ICONO) / 2.0 > 1.0) };
            assert!(is(en(&p, esquina), negro), "{que}: {:?}", en(&p, esquina));
            v
        };

        responde(
            boton(Glyph::Gear, "Ajustes", Message::AbrirAjustes, false),
            "engrane",
        );
        responde(bell(2, true, "es", false), "campana");
        // La campana sin nada que esperar, o sin ventana que abrir, no responde: ni mano ni fondo.
        for (esperan, abre) in [(0, true), (2, false)] {
            let mut v = Viva::de(bell(esperan, abre, "es", false), size);
            let [_, _, lit] = v.llega(centro, t0);
            let mano = mano(&v, mouse::Cursor::Available(centro));
            assert_ne!(mano, mouse::Interaction::Pointer, "{esperan} {abre}");
            assert!(is(en(&lit, fondo), negro), "{esperan} {abre}");
        }

        // Una cara sin encender: responde y se asoma su proyecto al entrar.
        let cara = |id: &str| CaraRiel {
            id: repo_id(id),
            nombre: id.into(),
            cara: EMPTY.clone(),
            estado: None,
        };
        let v = responde(face(&cara("a"), false, false), "cara");
        let asoma = |m: &Message| matches!(m, Message::AsomarProyecto(id) if *id == repo_id("a"));
        assert!(v.mensajes.iter().any(asoma), "{:?}", v.mensajes);
        // La encendida conserva su marco `linea_fuerte`, también encima.
        let mut v = Viva::de(face(&cara("b"), true, false), size);
        let [reposo, _, lit] = v.llega(centro, t0);
        let fuerte = look::linea_fuerte();
        let marco = (0.0, CELL / 2.0);
        assert!(
            is(en(&reposo, marco), sobre(fuerte, fuerte.a, negro)),
            "{:?}",
            en(&reposo, marco)
        );
        assert!(
            is(en(&lit, marco), sobre(fuerte, fuerte.a, seis)),
            "{:?}",
            en(&lit, marco)
        );

        // «+N»: su borde `linea_suave` va en su contenido, y su letra en `tenue` sube a la tinta.
        let mut v = Viva::de(count(3, false), size);
        let dentro = Point::new(3.0, 3.0);
        let [reposo, _, lit] = v.llega(dentro, t0);
        assert_eq!(
            mano(&v, mouse::Cursor::Available(dentro)),
            mouse::Interaction::Pointer
        );
        assert!(is(en(&reposo, (3.0, 3.0)), negro));
        assert!(is(en(&lit, (3.0, 3.0)), seis), "{:?}", en(&lit, (3.0, 3.0)));
        let suave = look::linea_suave();
        assert!(is(en(&reposo, (0.0, 3.0)), sobre(suave, suave.a, negro)));
        let letra = |p: &[u8]| {
            (0..COUNT_H as u32)
                .flat_map(|y| (0..40).map(move |x| (x as f32, y as f32)))
                .map(|q| en(p, q).iter().map(|&c| u32::from(c)).sum::<u32>())
                .max()
                .unwrap_or(0)
        };
        assert!(
            letra(&lit) > letra(&reposo) + 60,
            "{} {}",
            letra(&lit),
            letra(&reposo)
        );
    }

    /// Un clic de verdad en la campana vuelve a mostrar los que esperan, escondidos con «–», en la ventana de avisos.
    /// Esa ventana solo se abre en la Mac (`App::avisos_activos`).
    #[cfg(target_os = "macos")]
    #[test]
    fn clicking_the_bell_shows_again_what_waits() {
        use crate::avisos::Fila;

        crate::palette::tests::space_mono();
        let mut app = with_projects(&[("a1", &repo_id("a"))], 0);
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let avisos = vec![pregunta("4127-3", 100), pregunta("4127-5", 200)];
        let ids: Vec<String> = avisos.iter().map(|a| a.id.clone()).collect();
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            tsuba_plugin::FromPlugin::Avisos { avisos },
        ));
        let vistas = |app: &App| -> Vec<String> {
            app.avisos_filas
                .iter()
                .filter_map(|f| match f {
                    Fila::Aviso { aviso, .. } => Some(aviso.id.clone()),
                    Fila::Mas { .. } => None,
                })
                .collect()
        };
        assert_eq!(vistas(&app), ids);
        for id in &ids {
            app.avisos.esconder(id);
        }
        let _ = app.update(Message::Window(window::Event::Unfocused));
        assert!(vistas(&app).is_empty());
        let at = bell_cell(app.chrome.rail);
        crate::sheet_spec::tests::click(&mut app, at + Vector::new(CELL / 2.0, CELL / 2.0));
        assert_eq!(vistas(&app), ids);
        // Siguen esperando, igual que antes.
        assert_eq!(app.avisos.esperan().0, 2);
    }

    #[test]
    fn meta_line_adds_the_shell() {
        let line = |shell: Option<&str>| meta_line(shell.map(OsStr::new));
        assert_eq!(line(Some("/bin/zsh")), format!("{META} · ZSH"));
        assert_eq!(
            line(Some("/opt/homebrew/bin/fish")),
            format!("{META} · FISH")
        );
        // Sin `$SHELL`, o con uno sin nombre, solo la versión.
        assert_eq!(line(None), META);
        assert_eq!(line(Some("")), META);
        assert_eq!(line(Some("/")), META);
        // Los caracteres de control no se dibujan, y un nombre de puro control es como no tenerlo.
        assert_eq!(
            line(Some("/bin/z\u{1b}[31msh\n")),
            format!("{META} · Z[31MSH")
        );
        assert_eq!(line(Some("/bin/\u{7}\t")), META);
        // Un nombre largo se corta en `SHELL_MAX` caracteres: los metadatos siempre caben en el riel.
        let long = line(Some("/usr/local/bin/una-shell-con-un-nombre-larguísimo"));
        assert_eq!(long, format!("{META} · UNA-SHELL-"));
        assert_eq!(
            long.chars().count(),
            META.chars().count() + " · ".chars().count() + SHELL_MAX
        );
    }
}
