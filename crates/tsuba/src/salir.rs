//! Salir con sesión: ⌘Q (o «Salir» de la paleta) dice qué terminales siguen corriendo, con los agentes primero, y deja
//! elegir entre dejarlas corriendo en `tsuba-sesion`, lo normal, o cerrarlas todas. Sin terminales vivas, sale sin
//! hoja.
//!
//! La hoja es un dossier, como el panel del proyecto (parte 02 del boceto `agente-salir-cajon-v2.html`, spec de
//! sesiones 3.1): el rótulo, el número de terminales en grande junto al título y la frase, «Los agentes primero» en
//! renglones «nombre · línea · estado» y los dos botones; detrás, el hoplita (`GRABADO`) pegado a la derecha y el kanji
//! 続 detrás de la columna del texto. Lo común con las otras hojas como dossier está en `dossier.rs`.
//!
//! Sin sesión (paneles locales, o una segunda Tsuba que recibió `Busy`) ⌘Q sigue como antes: pide confirmación si
//! corre algo (`Pending::Quit`). El botón rojo nunca pregunta: con sesión las deja corriendo (`App::quit`).
//!
//! Al volver, lo que pasó mientras no había ventana (`regreso`): el aviso de abajo a la derecha del boceto
//! `proyectos-github-sesiones.html`, «Todo siguió corriendo», que se va con un clic, con Esc o a los `AVISO_FOR`.
//!
//! Al abrir, si un `tsuba-sesion` de otra versión del protocolo tiene terminales (`otras_versiones`), una hoja como la
//! de ⌘Q lo dice y deja escoger entre cerrarlas o abrir sin ellas (`hoja_otra`). El boceto no la trae: lleva el mismo
//! dossier que la de ⌘Q, sin lista (D3 del plan 6d).

use std::path::Path;
use std::time::{Duration, Instant};

use cosmic_text::FamilyOwned;
use iced::animation::Easing;
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{canvas, column, container, image, mouse_area, pin, row, space, stack, text};
use iced::{
    Animation, Border, Bottom, Center, Color, Element, Fill, Padding, Point, Rectangle, Renderer,
    Task, Theme, mouse,
};
use tsuba_plugin::{BlockedKind, RunState};
use tsuba_sesion::{OtraVersion, PaneInfo, SESSION_VERSION, Welcome};
use tsuba_term::Event;

use crate::app::{App, Message};
use crate::backend::Terminals;
use crate::brillo::Tinte;
use crate::dossier::{
    LABEL as VALOR_CHICO, ROTULO, ROW_H, SEC_BOTTOM, SEC_LABEL_H, SEC_TOP, VALOR, VALOR_H,
    con_halo_fuerte, cortados, enmascarado, fantasma, fila, linea, rotulo, seccion,
};
// La máscara de `.arte`, que las pruebas del grabado de la hoja revisan.
#[cfg(test)]
use crate::dossier::mascara;
use crate::font::{ancho as medido, cortado};
use crate::frame::plate_points;
use crate::grabados::Grabado;
use crate::grid::PaneId;
use crate::header::urgent;
use crate::icons::icon;
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{self, DISPLAY_FONT, LENTO, UI_FONT, UI_FONT_NAME, ease, fade};
use crate::tocable::{self, APAGADO, Estilo, Tocable};

/// Lo más que se espera a que `tsuba-sesion` diga que salió cada panel tras «Cerrarlas todas» (Ruling R14).
const KILL_WAIT: Duration = Duration::from_secs(1);

/// El ancho de la hoja (`.salir`).
const W: f32 = 500.0;
/// Dónde queda el centro de la hoja en el alto del cuerpo (`top: 46%`).
const TOP: f32 = 0.46;
/// Sus márgenes (`padding: 24px 28px 22px`).
const PAD_X: f32 = 28.0;
const PAD_TOP: f32 = 24.0;
const PAD_BOTTOM: f32 = 22.0;
/// La fila del número y el título (`.salir .fila`): 12 px bajo el rótulo, 22 entre el número y el título, abajo
/// parejos.
const FILA_TOP: f32 = 12.0;
const FILA_GAP: f32 = 22.0;
/// El número en mono de 64 px y, 4 px debajo, «terminales» de 10.5 (`.salir .dato`).
const NUMERO: f32 = 64.0;
const UNIDAD_TOP: f32 = 4.0;
const UNIDAD: f32 = 10.5;
const UNIDAD_H: f32 = 11.0;
/// El título de 34 px (`.salir .titulo`, renglón de 0.98) y 6 px bajo él la frase, en mono de 12.5 con renglones de
/// 17.5, de a lo más 250 px (`.salir .sub`).
const TITULO: f32 = 34.0;
const TITULO_H: f32 = 33.0;
const TITULO_GAP: f32 = 6.0;
const FRASE: f32 = 12.5;
const FRASE_LINE: f32 = 17.5;
const FRASE_MAX: f32 = 250.0;
/// Lo más que mide un renglón de la lista (`.salir .data`).
const RENGLON: f32 = 330.0;
/// Los renglones de la lista, como en el boceto: si hay más terminales, el último junta las que faltan («3 más»).
const ROWS: usize = 3;
/// Lo que deja la fila de los botones arriba de ellos (`.salir .acts`).
const ACTS_TOP: f32 = 18.0;
pub(crate) const BUTTON_H: f32 = 30.0;
const BUTTON_PAD_X: f32 = 12.0;
const BUTTON_GAP: f32 = 8.0;
const BUTTON_SIZE: f32 = 11.0;
const ICON: f32 = 14.0;
const ICON_GAP: f32 = 9.0;
/// El grabado de las dos hojas (Ruling R2: uno solo, aquí).
const GRABADO: Grabado = Grabado::Hoplita;
/// El grabado (`.salir .arte`): 360 px de alto, pegado a la derecha, 10 px más arriba que la hoja, al 42 %.
const ARTE_H: f32 = 360.0;
const ARTE_Y: f32 = -10.0;
const ARTE_ALPHA: f32 = 0.42;
/// Hasta dónde del alto del grabado llega al menos la hoja: abajo se corta solo donde ya va a menos de la mitad.
const CORTE: f32 = 0.86;
/// El kanji 続 detrás de la columna del texto (`.salir .bk`): x, y y tamaño.
const BK: [f32; 3] = [150.0, 120.0, 260.0];
/// El texto del aviso al volver (`--dim` del boceto de las sesiones).
fn soft() -> Color {
    Color {
        a: 0.85,
        ..look::tinta()
    }
}
/// El velo bajo la hoja (`.scrim`).
const SCRIM: Color = Color {
    a: 0.5,
    ..Color::BLACK
};

#[cfg(target_os = "macos")]
const LABEL: &str = "続 · ⌘Q · Salir de Tsuba";
#[cfg(not(target_os = "macos"))]
const LABEL: &str = "続 · Ctrl+Shift+Q · Salir de Tsuba";
/// Las dos oraciones de la frase: se parten donde caigan en sus 250 px (`renglones`).
const BODY: &str = "Se quedan vivas sin la ventana. Al volver a abrir Tsuba las encuentras igual.";
const AGENTES: &str = "Los agentes primero";
const CLOSE_ALL: &str = "Cerrarlas todas";
const LEAVE: &str = "Salir y dejarlas";
/// La hoja de otra versión: dónde viven esas terminales y qué pasa si se dejan.
const OTRA_BODY: &str = "Corren en un tsuba-sesion que esta Tsuba no abre. Si las dejas, siguen ahí hasta que terminen solas.";
const CLOSE_START: &str = "Cerrarlas y empezar";
const OPEN_WITHOUT: &str = "Abrir sin ellas";

/// Dónde va el grabado en una hoja de `ancho` por dentro: su alto, pegado a la derecha y 10 px más arriba, con su
/// proporción.
fn arte(ancho: f32) -> Rectangle {
    let (iw, ih) = GRABADO.tamano();
    let w = ARTE_H * iw / ih;
    Rectangle {
        x: ancho - w,
        y: ARTE_Y,
        width: w,
        height: ARTE_H,
    }
}

/// Lo que sigue corriendo: los paneles con un agente (con su estado) y los que tienen un programa en primer plano. Una
/// shell sola no cuenta.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vivas {
    pub agentes: Vec<(String, RunState)>,
    pub otros: Vec<String>,
}

impl Vivas {
    pub fn total(&self) -> usize {
        self.agentes.len() + self.otros.len()
    }
}

/// Las terminales vivas de `app`, en el orden de las pestañas y sus paneles, con los agentes primero. Un agente se
/// nombra como en el boceto, «claude · tsuba»: su programa y su carpeta; los demás, por su programa.
pub fn vivas(app: &App) -> Vivas {
    let mut v = Vivas::default();
    for id in app.tabs.iter().flat_map(|t| t.root.leaves()) {
        let Some(slot) = app.panes.get(&id).filter(|s| s.pane.exited().is_none()) else {
            continue;
        };
        let program = slot.pane.busy();
        if let Some((_, state)) = app.badges.get(&id) {
            let dir = slot.pwd.as_deref().or(slot.proc_cwd.as_deref());
            v.agentes.push((agent_name(program, dir), *state));
        } else if let Some(program) = program {
            v.otros.push(program);
        }
    }
    v
}

fn agent_name(program: Option<String>, dir: Option<&Path>) -> String {
    let folder = dir
        .and_then(Path::file_name)
        .map(|f| f.to_string_lossy().into_owned());
    match (program, folder) {
        (Some(p), Some(f)) => format!("{p} · {f}"),
        (Some(name), None) | (None, Some(name)) => name,
        (None, None) => "agente".into(),
    }
}

/// Un renglón de la lista.
#[derive(Debug, PartialEq)]
enum Line<'a> {
    Agent(&'a str, RunState),
    Other(&'a str),
    /// Las que no caben, juntas, y cuántas son.
    Rest(String, usize),
}

/// Los renglones: cada terminal en el suyo, agentes primero; si son más de `ROWS`, el último junta las que faltan.
fn lines(v: &Vivas) -> Vec<Line<'_>> {
    let total = v.total();
    let shown = if total > ROWS { ROWS - 1 } else { total };
    let mut all: Vec<Line<'_>> = v
        .agentes
        .iter()
        .map(|(name, state)| Line::Agent(name, *state))
        .chain(v.otros.iter().map(|name| Line::Other(name)))
        .take(shown)
        .collect();
    if total > shown {
        let rest: Vec<&str> = v
            .agentes
            .iter()
            .map(|(name, _)| name.as_str())
            .chain(v.otros.iter().map(String::as_str))
            .skip(shown)
            .collect();
        all.push(Line::Rest(rest.join(", "), total - shown));
    }
    all
}

/// El número grande: cuántas son.
fn title(n: usize) -> String {
    n.to_string()
}

/// Lo que va bajo el número.
fn unidad(n: usize) -> &'static str {
    if n == 1 { "terminal" } else { "terminales" }
}

/// El título junto al número, de acuerdo con él.
fn titulo_salir(n: usize) -> &'static str {
    if n == 1 {
        "Sigue corriendo"
    } else {
        "Siguen corriendo"
    }
}

/// Lo que dice el estado de un agente, y su color: el del punto de la ficha (`header::state_dot`), salvo en
/// «trabajando», donde la palabra va en `look::trabajando_texto` y el punto en `look::trabajando`.
fn state_label(state: RunState) -> (&'static str, Color) {
    match state {
        RunState::Working => ("trabajando", look::trabajando_texto()),
        RunState::Blocked => ("pide permiso", look::ambar()),
        RunState::Done => ("terminó", look::verde()),
        RunState::Error => ("falló", look::peligro()),
        RunState::Idle => ("en espera", look::tenue()),
    }
}

/// Lo que mide de ancho lo de adentro de una hoja de `w`, sin su borde ni sus márgenes.
fn contenido_w(w: f32) -> f32 {
    (w - 2.0 - 2.0 * PAD_X).max(0.0)
}

/// Lo que mide de ancho la columna del número `n`: el número o «terminales», lo que sea más ancho.
fn dato_w(n: usize) -> f32 {
    medido(&title(n), UI_FONT, NUMERO)
        .max(medido(unidad(n), UI_FONT, UNIDAD))
        .ceil()
}

/// Lo que queda a la derecha del número `n` para el título y la frase, en una hoja de `w`.
fn texto_w(n: usize, w: f32) -> f32 {
    (contenido_w(w) - dato_w(n) - FILA_GAP).max(0.0)
}

/// Los renglones de la frase junto al número `n` en una hoja de `w`: de a lo más `FRASE_MAX`, partidos entre palabras.
fn frase_lineas(frase: &str, n: usize, w: f32) -> Vec<String> {
    let advance = crate::font::advance(&FamilyOwned::Name(UI_FONT_NAME.into()), FRASE);
    renglones(frase, texto_w(n, w).min(FRASE_MAX), advance)
}

/// Lo que mide de alto la fila del número `n` con `frase` en una hoja de `w`: la columna del número o la del título y
/// la frase, lo que sea más alto.
fn fila_h(n: usize, frase: &str, w: f32) -> f32 {
    let dato = NUMERO + UNIDAD_TOP + UNIDAD_H;
    let texto = TITULO_H + TITULO_GAP + frase_lineas(frase, n, w).len() as f32 * FRASE_LINE;
    dato.max(texto)
}

/// Lo que mide el título de una sección (`.sec`).
const SEC_H: f32 = SEC_TOP + SEC_LABEL_H + SEC_BOTTOM;

/// El alto de una hoja de `w` con el número `n`, `frase` y, si lleva lista, sus `renglones`, con su borde: lo que pide
/// su texto, y al menos lo que el grabado necesita para no cortarse antes de irse (`CORTE`), en px enteros: así los
/// botones, que van abajo, caen en px enteros.
fn alto(n: usize, frase: &str, renglones: Option<usize>, w: f32) -> f32 {
    let lista = renglones.map_or(0.0, |r| SEC_H + r as f32 * ROW_H);
    let texto = PAD_TOP
        + ROTULO
        + FILA_TOP
        + fila_h(n, frase, w)
        + lista
        + ACTS_TOP
        + BUTTON_H
        + PAD_BOTTOM;
    (2.0 + texto.max(ARTE_Y + CORTE * ARTE_H)).ceil()
}

/// El ancho de un botón: su ícono, si lleva, y su texto, en Space Mono.
fn button_w(label: &str, with_icon: bool) -> f32 {
    let advance = crate::font::advance(&FamilyOwned::Name(UI_FONT_NAME.into()), BUTTON_SIZE);
    let icon = if with_icon { ICON + ICON_GAP } else { 0.0 };
    (2.0 * BUTTON_PAD_X + 2.0 + icon + label.chars().count() as f32 * advance).ceil()
}

/// Un renglón de la lista de a lo más `room` (`.salir .data`): el nombre en tinta y el estado en su color, o «3 más»,
/// con el halo fuerte porque caen sobre el grabado. Los dos se cortan con «…» (`cortados`), nunca se parten.
fn renglon<'a>(l: Line<'_>, room: f32, alpha: f32) -> Element<'a, Message> {
    let (nombre, valor, color) = match l {
        Line::Agent(name, state) => {
            let (label, color) = state_label(state);
            (name.to_owned(), label.to_owned(), color)
        }
        Line::Other(name) => (name.to_owned(), String::new(), look::tenue()),
        Line::Rest(names, n) => (names, format!("{n} más"), look::tenue()),
    };
    let advance = crate::font::ui_advance();
    let (nombre, valor) = cortados(advance, (&nombre, VALOR), (&valor, VALOR_CHICO), room);
    fila(
        linea(nombre, UI_FONT, VALOR, VALOR_H, look::tinta(), alpha),
        con_halo_fuerte(
            valor,
            UI_FONT,
            VALOR_CHICO,
            VALOR_H,
            fade(color, alpha),
            fade(look::alzado(), alpha),
        ),
        room,
        alpha,
    )
}

/// «Los agentes primero» y los renglones de `v`, de a lo más `RENGLON`, en una hoja de `w`.
fn lista<'a>(v: &Vivas, w: f32, alpha: f32) -> Element<'a, Message> {
    let room = RENGLON.min(contenido_w(w));
    lines(v)
        .into_iter()
        .fold(column![seccion(AGENTES.into(), alpha)], |c, l| {
            c.push(renglon(l, room, alpha))
        })
        .into()
}

/// Un botón con su ícono, si lleva: el principal (`primary`) o el secundario. Sin mensaje, apagado; `inerte` (su hoja se
/// va), no responde.
pub(crate) fn act<'a>(
    name: Option<&'static str>,
    label: &'static str,
    primary: bool,
    on: impl Into<Option<Message>>,
    alpha: f32,
    inerte: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let estilo = if primary {
        tocable::principal()
    } else {
        tocable::secundario()
    };
    boton(name, label, estilo, on, alpha, inerte, reducir)
}

/// «Cerrarlas todas» y «Cerrarlas y empezar» (`.btn.peligro`): en óxido con su ×, porque cierran agentes vivos.
fn peligro<'a>(
    label: &'static str,
    on: impl Into<Option<Message>>,
    alpha: f32,
    inerte: bool,
    reducir: bool,
) -> Element<'a, Message> {
    boton(
        Some("x"),
        label,
        tocable::peligro(),
        on,
        alpha,
        inerte,
        reducir,
    )
}

/// Un botón con su ícono, si lleva, y su `Estilo`. El texto va sin color: toma la letra del estado. El ícono, que es un
/// `canvas`, no la recibe: va en la letra de reposo, fundido con `alpha` y al 40 % si está apagado.
fn boton<'a>(
    name: Option<&'static str>,
    label: &'static str,
    estilo: Estilo,
    on: impl Into<Option<Message>>,
    alpha: f32,
    inerte: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let on = on.into();
    let apagado = if on.is_some() { 1.0 } else { APAGADO };
    let content = row![]
        .push(name.map(|name| icon(name, ICON, fade(estilo.reposo.tinta, alpha * apagado))))
        .push(text(label).font(UI_FONT).size(BUTTON_SIZE))
        .spacing(ICON_GAP)
        .align_y(Center);
    let boton = Tocable::new(
        container(content)
            .padding(Padding {
                left: BUTTON_PAD_X,
                right: BUTTON_PAD_X,
                ..Padding::ZERO
            })
            .center_y(Fill),
        estilo,
    )
    .width(button_w(label, name.is_some()))
    .height(BUTTON_H)
    .on_press(on)
    .inerte(inerte)
    .alfa(alpha)
    .reducir(reducir);
    Element::new(boton)
}

/// El velo bajo la hoja (`.scrim` del boceto): negro al 50 %, fundido con `alpha`, con la forma de la placa para no
/// pintar fuera de la ventana en sus cortes. Un `canvas` no se queda con ningún evento.
pub fn velo<'a>(alpha: f32) -> Element<'a, Message> {
    canvas::Canvas::new(Velo(alpha))
        .width(Fill)
        .height(Fill)
        .into()
}

struct Velo(f32);

impl canvas::Program<Message> for Velo {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let shape = canvas::Path::new(|b| {
            let points = plate_points(bounds.size());
            b.move_to(points[0]);
            for p in &points[1..] {
                b.line_to(*p);
            }
            b.close();
        });
        frame.fill(&shape, fade(SCRIM, self.0));
        vec![frame.into_geometry()]
    }
}

/// El rótulo y la fila de una hoja de `w` (`.rotulo`, `.salir .fila`): el número `n` en grande con su unidad debajo y,
/// a su derecha, abajo parejos, `titulo` y los renglones de `frase`. El título se corta con «…» si no cabe.
fn cabeza<'a>(
    rotulo_texto: String,
    n: usize,
    titulo: &str,
    frase: &str,
    w: f32,
    alpha: f32,
) -> Element<'a, Message> {
    let dato = column![
        linea(title(n), UI_FONT, NUMERO, NUMERO, look::tinta(), alpha),
        space().height(UNIDAD_TOP),
        linea(unidad(n), UI_FONT, UNIDAD, UNIDAD_H, look::tenue(), alpha),
    ]
    .width(dato_w(n));
    let room = texto_w(n, w);
    let titulo = cortado(titulo, DISPLAY_FONT, TITULO, room);
    let texto = frase_lineas(frase, n, w).into_iter().fold(
        column![
            linea(titulo, DISPLAY_FONT, TITULO, TITULO_H, look::tinta(), alpha),
            space().height(TITULO_GAP),
        ],
        |c, l| c.push(linea(l, UI_FONT, FRASE, FRASE_LINE, look::apagado(), alpha)),
    );
    column![
        rotulo(rotulo_texto, alpha),
        space().height(FILA_TOP),
        row![dato, texto.width(room)]
            .spacing(FILA_GAP)
            .align_y(Bottom),
    ]
    .into()
}

/// Una hoja de las sesiones en `at` como dossier (`.hoja.salir`), fundida con `alpha`: `look::alzado` con su borde y
/// sus márgenes; arriba `cabeza`, luego la `lista`, si hay, y abajo los botones; detrás, el kanji 続 y el hoplita.
fn hoja<'a>(
    cabeza: Element<'a, Message>,
    lista: Option<Element<'a, Message>>,
    botones: Element<'a, Message>,
    at: Rect,
    alpha: f32,
) -> Element<'a, Message> {
    let (w, h) = ((at.w - 2.0).max(0.0), (at.h - 2.0).max(0.0));
    let copy = column![cabeza]
        .push(lista)
        // Abajo, aunque la hoja mida más que su texto (`CORTE`).
        .push(space().height(Fill))
        .push(space().height(ACTS_TOP))
        .push(botones)
        .padding(Padding {
            top: PAD_TOP,
            right: PAD_X,
            bottom: PAD_BOTTOM,
            left: PAD_X,
        })
        .width(w)
        .height(h);
    let lugar = arte(w);
    let grabado = image(enmascarado(GRABADO, look::tinta()))
        .width(lugar.width)
        .height(lugar.height)
        .opacity(ARTE_ALPHA * alpha);
    // Un `stack` mide lo que su primer hijo: la hoja entera.
    let dentro = stack![
        space().width(w).height(h),
        fantasma(Some('続'), BK, alpha),
        pin(grabado).position(Point::new(lugar.x, lugar.y)),
        copy,
    ];
    let (fondo, filo) = (fade(look::alzado(), alpha), fade(look::filo(), alpha));
    container(dentro)
        .padding(1.0)
        .clip(true)
        .style(move |_| container::Style {
            background: Some(fondo.into()),
            border: Border {
                color: filo,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// Lo de adentro de la hoja de salir en `at` (sobre la placa de `layers::sheet`), fundido con `alpha`: el rótulo, el
/// número con «Siguen corriendo» y la frase, «Los agentes primero» y los botones: «Cerrarlas todas», pegado a la
/// izquierda, y «Salir y dejarlas», el relleno, a la derecha. Sin `open` (se va), sus botones ya no responden.
pub fn hoja_salir<'a>(
    v: &'a Vivas,
    at: Rect,
    alpha: f32,
    open: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let n = v.total();
    let botones = row![
        peligro(CLOSE_ALL, Message::SalirCerrando, alpha, !open, reducir),
        space().width(Fill),
        act(
            None,
            LEAVE,
            true,
            Message::SalirDejando,
            alpha,
            !open,
            reducir
        ),
    ]
    .spacing(BUTTON_GAP);
    hoja(
        cabeza(LABEL.into(), n, titulo_salir(n), BODY, at.w, alpha),
        Some(lista(v, at.w, alpha)),
        botones.into(),
        at,
        alpha,
    )
}

/// Si la otra versión es anterior a esta o más nueva (Ruling R36).
fn otra_cual(o: &OtraVersion) -> &'static str {
    if o.version < SESSION_VERSION {
        "anterior"
    } else {
        "más nueva"
    }
}

/// El rótulo: qué `tsuba-sesion` es, si es de una versión anterior o más nueva, y su pid, el que recibe la señal si se
/// cierran.
fn otra_rotulo(o: &OtraVersion) -> String {
    format!(
        "続 · tsuba-sesion v{} · {} · pid {}",
        o.version,
        otra_cual(o),
        o.pid
    )
}

/// El título junto al número, de acuerdo con él.
fn otra_titulo(n: usize) -> &'static str {
    if n == 1 {
        "Corre en otra versión"
    } else {
        "Corren en otra versión"
    }
}

/// Lo de adentro de la hoja de otra versión en `at`, como `hoja_salir` sin lista: el rótulo, cuántas terminales tiene
/// la otra versión con su título y lo que pasa con ellas, y los dos botones, a la derecha. «Cerrarlas y empezar» va en
/// óxido con su ×, como «Cerrarlas todas», porque también cierra terminales vivas, que pueden tener agentes
/// (Ruling R9); «Abrir sin ellas», el relleno y ningún ícono (el de salir diría lo contrario de abrir), y hace lo mismo
/// que Esc: cerrar la hoja. Sin `open` (se va), sus botones ya no responden.
pub fn hoja_otra<'a>(
    o: &OtraVersion,
    at: Rect,
    alpha: f32,
    open: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let n = o.terminales;
    let botones = row![
        space().width(Fill),
        peligro(
            CLOSE_START,
            Message::OtraCerrar(o.clone()),
            alpha,
            !open,
            reducir
        ),
        act(
            None,
            OPEN_WITHOUT,
            true,
            Message::CloseLayer,
            alpha,
            !open,
            reducir
        ),
    ]
    .spacing(BUTTON_GAP);
    hoja(
        cabeza(otra_rotulo(o), n, otra_titulo(n), OTRA_BODY, at.w, alpha),
        None,
        botones.into(),
        at,
        alpha,
    )
}

/// Cuánto se queda el aviso al volver si nadie lo quita.
pub const AVISO_FOR: Duration = Duration::from_secs(12);
/// El aviso al volver (`.toast` del boceto): 430 px, a 18 px del borde derecho y 12 px arriba del pie, con 16 px de
/// margen arriba y abajo y 18 a los lados.
const AVISO_W: f32 = 430.0;
const AVISO_RIGHT: f32 = 18.0;
const AVISO_ABOVE: f32 = 12.0;
const AVISO_PAD_X: f32 = 18.0;
const AVISO_PAD_Y: f32 = 16.0;
/// La columna del ícono (`.tic`, 28 px), el ícono de 26 px y lo que la separa del texto.
const TIC: f32 = 28.0;
const PULSE: f32 = 26.0;
const TIC_GAP: f32 = 16.0;
/// «Todo siguió corriendo» a 17 px, con 5 px debajo; el texto a 13 px en renglones de 19 (`line-height: 1.45`).
const AVISO_TITLE_SIZE: f32 = 17.0;
const AVISO_TITLE_H: f32 = 20.0;
const AVISO_TITLE_GAP: f32 = 5.0;
const AVISO_SIZE: f32 = 13.0;
const AVISO_LINE: f32 = 19.0;
const AVISO_TITLE: &str = "Todo siguió corriendo";

/// Lo que pasó mientras no había ventana, para el aviso al volver.
#[derive(Clone, Debug, PartialEq)]
pub struct Regreso {
    /// Las terminales vivas.
    pub terminales: usize,
    pub away: Duration,
    /// Los agentes que terminaron mientras no estabas, por su nombre («claude»).
    pub terminaron: Vec<String>,
    /// La carpeta de cada agente que espera un permiso o una respuesta; vacía si no se sabe.
    pub esperan: Vec<String>,
}

/// El estado más urgente de los `ProgramStatus` de un panel (`header::urgent`).
fn estado(info: &PaneInfo) -> Option<RunState> {
    urgent(info.status.iter().filter_map(|e| match e {
        Event::ProgramStatus { state, .. } => Some(*state),
        _ => None,
    }))
}

/// Si el agente del panel terminó mientras no estabas. `status` es el último de siempre, no solo el de mientras no
/// había app: `tsuba-sesion` no dice cuándo llegó. Un agente que dice que terminó y escribió algo sin app (`news`)
/// terminó entonces; uno que ya había terminado antes de irte, y desde entonces no escribió nada, no cuenta.
fn termino(info: &PaneInfo) -> bool {
    info.news && estado(info) == Some(RunState::Done)
}

/// El agente de un panel, como lo reconoce el plugin de agentes (plan 4): «claude» por el `app` de su OSC 7501 o por su
/// programa (`claude`, o su versión a secas, «2.1.341»); «codex» igual. Si no es ninguno, su programa.
fn agente(info: &PaneInfo) -> String {
    let app = info
        .status
        .iter()
        .find_map(|e| match e {
            Event::ProgramStatus { app, .. } => Some(app.to_lowercase()),
            _ => None,
        })
        .unwrap_or_default();
    let program = info.program.as_deref().unwrap_or_default();
    if app.starts_with("claude") || program == "claude" || es_version(program) {
        "claude".into()
    } else if app.starts_with("codex") || program == "codex" {
        "codex".into()
    } else if !program.is_empty() {
        program.into()
    } else {
        "agente".into()
    }
}

/// Tres números separados por puntos, sin nada más: «2.1.341», el nombre del programa de Claude del instalador nativo.
pub(crate) fn es_version(nombre: &str) -> bool {
    nombre.split('.').count() == 3
        && nombre
            .split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// El nombre de la carpeta del panel: la que avisó (OSC 7) o la de su shell.
fn carpeta(info: &PaneInfo) -> Option<String> {
    info.pwd
        .as_deref()
        .or(info.cwd.as_deref())
        .and_then(Path::file_name)
        .map(|f| f.to_string_lossy().into_owned())
}

/// Lo que pasó mientras no había ventana, de lo que trae el `Welcome`: cuántas terminales siguen vivas, cuánto tiempo,
/// qué agentes terminaron y cuáles esperan. `None` si no hay nada que contar: la primera app de un `tsuba-sesion`
/// (`away_secs` en 0), o nadie escribió nada y ningún agente espera.
pub fn regreso(w: &Welcome) -> Option<Regreso> {
    if w.away_secs == 0 {
        return None;
    }
    let vivos: Vec<&PaneInfo> = w.panes.iter().filter(|p| p.exited.is_none()).collect();
    let terminaron = vivos.iter().filter(|p| termino(p)).map(|p| agente(p));
    let esperan = vivos
        .iter()
        .filter(|p| estado(p) == Some(RunState::Blocked))
        .map(|p| carpeta(p).unwrap_or_default());
    let r = Regreso {
        terminales: vivos.len(),
        away: Duration::from_secs(w.away_secs),
        terminaron: terminaron.collect(),
        esperan: esperan.collect(),
    };
    (vivos.iter().any(|p| p.news) || !r.esperan.is_empty()).then_some(r)
}

/// El estado con el que volvió el agente de un panel (`App::al_volver`). `tsuba-sesion` no guarda desde cuándo, y el
/// plugin cuenta desde que la app se lo reenvió: mientras siga igual, el pie no dice ninguna hora.
#[derive(Debug, PartialEq)]
pub struct AlVolver {
    id: String,
    state: RunState,
    kind: BlockedKind,
    /// El nombre del agente, si terminó mientras no estabas (`termino`).
    pub termino: Option<String>,
}

impl AlVolver {
    /// Con varios estados, el último: es el que se queda el plugin.
    pub fn de(info: &PaneInfo, away_secs: u64) -> Option<AlVolver> {
        info.status.iter().rev().find_map(|e| match e {
            Event::ProgramStatus {
                id, state, kind, ..
            } => Some(AlVolver {
                id: id.clone(),
                state: *state,
                kind: *kind,
                termino: (away_secs > 0 && *state == RunState::Done && termino(info))
                    .then(|| agente(info)),
            }),
            _ => None,
        })
    }

    /// Si el agente está en ese estado. Lo que espera solo cuenta en `Blocked`.
    pub fn es(&self, state: RunState, kind: BlockedKind) -> bool {
        self.state == state && (state != RunState::Blocked || self.kind == kind)
    }

    /// Si tras `event` sigue igual para el plugin, que entonces no mueve su `since`: las reglas son las suyas
    /// (`tsuba-agentes`, `Panes::apply`).
    pub fn sigue(&mut self, event: &Event) -> bool {
        match event {
            Event::ProgramStatus {
                id, state, kind, ..
            } => {
                self.id.clone_from(id);
                self.es(*state, *kind)
            }
            Event::ProgramStatusClear { id } => !self
                .id
                .strip_prefix(id.as_str())
                .is_some_and(|rest| id.is_empty() || rest.is_empty() || rest.starts_with('/')),
            Event::CommandEnd { .. } => false,
            _ => true,
        }
    }
}

/// «42 min», «2 h 5 min», «1 h», o «menos de un minuto».
fn duracion(d: Duration) -> String {
    let mins = d.as_secs() / 60;
    match (mins / 60, mins % 60) {
        (0, 0) => "menos de un minuto".into(),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// «Un agente», «Dos agentes», «3 agentes»: con letra los que empiezan la frase, como en el boceto.
fn agentes(n: usize) -> String {
    match n {
        1 => "Un agente".into(),
        2 => "Dos agentes".into(),
        n => format!("{n} agentes"),
    }
}

/// Los que esperan, tras los que terminaron: «otro», «otros dos», «otros 3».
fn otros(n: usize) -> String {
    match n {
        1 => "otro".into(),
        2 => "otros dos".into(),
        n => format!("otros {n}"),
    }
}

/// El texto del aviso: cuántas terminales, cuánto tiempo y, si hubo, qué agentes terminaron y cuáles esperan. La
/// carpeta va solo si todos los que esperan están en la misma:
/// «5 terminales en 42 min sin ventana. Un agente terminó y otro te espera en kiosko-api.»
pub fn regreso_texto(r: &Regreso) -> String {
    let n = r.terminales;
    let mut s = format!(
        "{n} {} en {} sin ventana.",
        if n == 1 { "terminal" } else { "terminales" },
        duracion(r.away)
    );
    let lugar = match r.esperan.split_first() {
        Some((first, rest)) if !first.is_empty() && rest.iter().all(|e| e == first) => {
            format!(" en {first}")
        }
        _ => String::new(),
    };
    let (t, e) = (r.terminaron.len(), r.esperan.len());
    let terminaron = if t == 1 { "terminó" } else { "terminaron" };
    let esperan = if e == 1 { "te espera" } else { "te esperan" };
    let otra = match (t, e) {
        (0, 0) => return s,
        (t, 0) => format!("{} {terminaron}.", agentes(t)),
        (0, e) => format!("{} {esperan}{lugar}.", agentes(e)),
        (t, e) => format!(
            "{} {terminaron} y {} {esperan}{lugar}.",
            agentes(t),
            otros(e)
        ),
    };
    s.push(' ');
    s.push_str(&otra);
    s
}

/// `s` en renglones de `room` px con un avance de `advance` por letra (Space Mono es monoespaciada), cortado solo
/// entre palabras: nunca tras un guion («kiosko-api» va entera) ni dentro de una palabra, salvo una más larga que el
/// renglón, que se corta donde llega (Ruling R34). El aviso dibuja estos mismos renglones sin que iced los vuelva a
/// cortar, así que su alto y su dibujo no pueden discrepar.
fn renglones(s: &str, room: f32, advance: f32) -> Vec<String> {
    let fit = ((room / advance).floor() as usize).max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in s.split(' ').filter(|w| !w.is_empty()) {
        let (used, w) = (line.chars().count(), word.chars().count());
        if used > 0 && used + 1 + w <= fit {
            line.push(' ');
            line.push_str(word);
            continue;
        }
        if used > 0 {
            lines.push(std::mem::take(&mut line));
        }
        let chars: Vec<char> = word.chars().collect();
        let mut pieces = chars.chunks(fit).peekable();
        while let Some(piece) = pieces.next() {
            let piece: String = piece.iter().collect();
            if pieces.peek().is_some() {
                lines.push(piece);
            } else {
                line = piece;
            }
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// Lo que mide de ancho el texto del aviso de `w` px de ancho: sin su borde, sus márgenes ni el ícono.
fn aviso_room(w: f32) -> f32 {
    (w - 2.0 - 2.0 * AVISO_PAD_X - TIC - TIC_GAP).max(0.0)
}

/// Los renglones del texto de `r` en un aviso de `w` px de ancho.
fn aviso_lines(r: &Regreso, w: f32) -> Vec<String> {
    let advance = crate::font::advance(&FamilyOwned::Name(UI_FONT_NAME.into()), AVISO_SIZE);
    renglones(&regreso_texto(r), aviso_room(w), advance)
}

/// El alto del texto con `lines` renglones: el título, su hueco y los renglones.
fn copy_h(lines: usize) -> f32 {
    AVISO_TITLE_H + AVISO_TITLE_GAP + lines as f32 * AVISO_LINE
}

/// El alto del aviso de `w` px de ancho para `r`, con su borde.
fn aviso_h(r: &Regreso, w: f32) -> f32 {
    2.0 + 2.0 * AVISO_PAD_Y + copy_h(aviso_lines(r, w).len()).max(PULSE)
}

/// El aviso al volver en `at`, fundido con `alpha` (`.toast` del boceto): el ícono `pulse` en verde, sin recuadro y
/// centrado en el alto de todo el texto, y a su derecha «Todo siguió corriendo» y lo que pasó, en los renglones de
/// `renglones`. El clic que lo quita lo pone `App::aviso_view`.
pub fn aviso_regreso<'a>(r: &'a Regreso, at: Rect, alpha: f32) -> Element<'a, Message> {
    let copy = column![
        text(AVISO_TITLE)
            .font(UI_FONT)
            .size(AVISO_TITLE_SIZE)
            .line_height(LineHeight::Absolute(AVISO_TITLE_H.into()))
            .wrapping(Wrapping::None)
            .color(fade(look::tinta(), alpha)),
        text(aviso_lines(r, at.w).join("\n"))
            .font(UI_FONT)
            .size(AVISO_SIZE)
            .line_height(LineHeight::Absolute(AVISO_LINE.into()))
            .wrapping(Wrapping::None)
            .color(fade(soft(), alpha)),
    ]
    .spacing(AVISO_TITLE_GAP)
    .width(aviso_room(at.w));
    let content = row![
        container(icon("pulse", PULSE, fade(look::verde(), alpha))).center_x(TIC),
        copy,
    ]
    .spacing(TIC_GAP)
    .align_y(Center);
    let fill = fade(look::aviso(), alpha);
    let edge = fade(look::linea_fuerte(), alpha);
    container(content)
        .padding([AVISO_PAD_Y, AVISO_PAD_X])
        .width(at.w)
        .height(at.h)
        .center_y(at.h)
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: Border {
                color: edge,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// El aviso al volver en la app: lo que dice, hasta cuándo se queda y su fundido. `open` es falso mientras se va.
pub struct Aviso {
    pub regreso: Regreso,
    until: Instant,
    fade: Animation<f32>,
    open: bool,
}

impl Aviso {
    pub fn new(regreso: Regreso, now: Instant) -> Aviso {
        Aviso {
            regreso,
            until: now + AVISO_FOR,
            fade: Animation::new(0.0)
                .duration(LENTO)
                .easing(Easing::Custom(ease))
                .go(1.0, now),
            open: true,
        }
    }
}

impl App {
    /// Si hay sesión: los paneles viven en `tsuba-sesion` y sobreviven a la app.
    pub(crate) fn has_session(&self) -> bool {
        matches!(&self.terminals, Terminals::Remote(s) if !s.lost())
    }

    /// ⌘Q con sesión: con terminales vivas, la hoja; sin ellas, sale dejándolas (`quit`).
    pub(crate) fn ask_to_quit(&mut self) -> Task<Message> {
        self.salir = vivas(self);
        if self.salir.total() == 0 {
            return self.quit();
        }
        self.layers.open(Layer::Salir, self.now);
        Task::none()
    }

    /// «Cerrarlas todas»: antes de colgarlas se guarda la Mesa de cada proyecto (Ruling R19), y las que se van cerrando
    /// ya no la tocan. `tsuba-sesion` cuelga cada panel y avisa que salió; cuando salen todos, `wake` cierra el último y
    /// sale. Si no avisan en `KILL_WAIT`, sale igual (`Message::SalirVence`). Nada de esto espera en el hilo de la
    /// interfaz.
    pub(crate) fn close_all(&mut self) -> Task<Message> {
        crate::mesa::guardar_al_salir(self);
        self.layers.close(self.now);
        match &self.terminals {
            Terminals::Remote(session) if !session.lost() => {
                session.kill_all();
                Task::perform(async { tokio::time::sleep(KILL_WAIT).await }, |()| {
                    Message::SalirVence
                })
            }
            _ => self.quit(),
        }
    }

    /// Si el aviso al volver se ve y se puede quitar: no mientras se va.
    pub(crate) fn aviso_abierto(&self) -> bool {
        self.aviso.as_ref().is_some_and(|a| a.open)
    }

    /// Quita el aviso al volver: se va fundiéndose desde donde iba. Con él se va el «NUEVO» de la pestaña que se ve:
    /// la persona ya leyó lo que pasó con ella al frente (Ruling R35).
    pub(crate) fn aviso_visto(&mut self) {
        if let Some(a) = self.aviso.as_mut().filter(|a| a.open) {
            a.open = false;
            a.fade = a.fade.clone().go(0.0, self.now);
            self.active_seen();
        }
    }

    /// La pestaña activa ya se vio: pierde su «NUEVO».
    pub(crate) fn active_seen(&mut self) {
        let focus = self.tabs.get(self.active).map(|t| t.focus);
        self.tabs_seen([focus, None]);
    }

    /// Con `Message::Expire`: el aviso al volver se va solo a los `AVISO_FOR`.
    pub(crate) fn aviso_vence(&mut self, now: Instant) {
        if self
            .aviso
            .as_ref()
            .is_some_and(|a| a.open && now >= a.until)
        {
            self.aviso_visto();
        }
    }

    /// Si el aviso al volver se funde: mientras tanto se piden cuadros.
    pub(crate) fn aviso_moving(&self) -> bool {
        self.aviso
            .as_ref()
            .is_some_and(|a| a.fade.is_animating(self.now))
    }

    /// Suelta el aviso que terminó de irse.
    pub(crate) fn tick_aviso(&mut self) {
        if self
            .aviso
            .as_ref()
            .is_some_and(|a| !a.open && !a.fade.is_animating(self.now))
        {
            self.aviso = None;
        }
    }

    /// Las pestañas de estos paneles ya se vieron: pierden su «NUEVO» y la tinta de «terminó» (`brillo`).
    pub(crate) fn tabs_seen(&mut self, panes: [Option<PaneId>; 2]) {
        for id in panes.into_iter().flatten() {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.root.leaves().contains(&id)) {
                for leaf in tab.root.leaves() {
                    self.nuevos.remove(&leaf);
                }
                tab.brillo = tab.brillo.filter(|b| b.tinte != Tinte::Termino);
            }
        }
    }

    /// Dónde va el aviso al volver, en px lógicos de la ventana: abajo a la derecha, a `AVISO_RIGHT` del borde y
    /// `AVISO_ABOVE` arriba del pie, a lo más `AVISO_W` de ancho. `None` si no hay aviso o no hay lugar.
    pub(crate) fn aviso_rect(&self) -> Option<Rect> {
        let a = self.aviso.as_ref()?;
        let footer = self.chrome.footer;
        let w = AVISO_W.min(self.body().w);
        if w <= 0.0 {
            return None;
        }
        let h = aviso_h(&a.regreso, w);
        Some(Rect {
            x: (footer.x + footer.w - AVISO_RIGHT - w).round(),
            y: (footer.y - AVISO_ABOVE - h).round(),
            w,
            h,
        })
    }

    /// El aviso al volver en su lugar, con su fundido. Mientras se ve, un clic en él lo quita y no le llega a lo de
    /// debajo; mientras se va, los deja pasar. No se queda con ninguna tecla: lo que se teclea sigue yendo al panel.
    pub(crate) fn aviso_view(&self) -> Option<Element<'_, Message>> {
        let a = self.aviso.as_ref()?;
        let at = self.aviso_rect()?;
        let alpha = a.fade.interpolate_with(|v| v, self.now);
        let plate = aviso_regreso(&a.regreso, at, alpha);
        let plate = if a.open {
            mouse_area(plate)
                .on_press(Message::AvisoVisto)
                .interaction(mouse::Interaction::Pointer)
                .into()
        } else {
            plate
        };
        Some(pin(plate).position(Point::new(at.x, at.y)).into())
    }

    /// Dónde va la hoja de salir, en px lógicos de la ventana (`centered`): su alto depende de los renglones de la
    /// frase en su ancho.
    pub(crate) fn salir_rect(&self) -> Rect {
        let (n, renglones) = (self.salir.total(), lines(&self.salir).len());
        self.centered(|w| alto(n, BODY, Some(renglones), w))
    }

    /// Dónde va la hoja de otra versión, en px lógicos de la ventana (`centered`), como la de salir sin lista.
    pub(crate) fn otra_rect(&self, o: &OtraVersion) -> Rect {
        self.centered(|w| alto(o.terminales, OTRA_BODY, None, w))
    }

    /// Una hoja de las sesiones centrada en el cuerpo, a lo más `W` de ancho, con su centro al `TOP` de su alto, que
    /// da `height` según el ancho.
    fn centered(&self, height: impl Fn(f32) -> f32) -> Rect {
        let body = self.body();
        let w = W.min(body.w);
        let h = height(w);
        Rect {
            x: (body.x + (body.w - w) / 2.0).round(),
            y: (body.y + body.h * TOP - h / 2.0).round().max(body.y),
            w,
            h,
        }
    }

    /// «Cerrarlas y empezar»: la hoja se cierra y, en un hilo, el `tsuba-sesion` de la otra versión recibe `SIGTERM`
    /// si sigue siendo el mismo (`OtraVersion::cerrar`, que pregunta por su socket). La sesión de esta versión no
    /// cambia, se haya conectado o no.
    pub(crate) fn cerrar_otra(&mut self, otra: OtraVersion) -> Task<Message> {
        self.layers.close(self.now);
        let state = crate::config::state_dir();
        Task::future(async move {
            let version = otra.version;
            let closed = tokio::task::spawn_blocking(move || otra.cerrar(&state)).await;
            if let Err(e) = closed.map_err(std::io::Error::other).and_then(|r| r) {
                eprintln!("tsuba: no cerré el tsuba-sesion de la versión {version}: {e}");
            }
        })
        .discard()
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use iced::Size;
    use tsuba_plugin::{FromPlugin, ToPlugin};
    use tsuba_sesion::{FromSession, ToSession};

    use super::*;
    use crate::acomodo::Acomodo;
    use crate::backend::Connected;
    use crate::backend::tests::{Fixture, Recorder, connected, eventually, sh};
    use crate::bindings::Action;
    use crate::grid::PaneId;
    use iced::Font;
    use iced::widget::Text;

    use crate::dossier::con_halo;
    use crate::header::tests::{is, px, render};
    use crate::look::{
        ALZADO, AMBER, DIM, FILO, FONDO_AVISO, GREEN, INK, KANJI_TENUE, LENTO, MEDIO, NEGRO, RUST,
        sobre,
    };
    use crate::palette::tests::{fraunces, space_mono};
    use crate::sheet_spec::tests::{click, sends};
    use crate::tocable::tests::{Viva, mano};

    /// La ventana de `app()`.
    const WINDOW: Size = Size::new(1200.0, 800.0);

    /// Una app con la sesión de `t` y una pestaña por programa: `Some(estado)` es un agente, «claude» en una carpeta
    /// con el nombre que le sigue; `None`, ese programa en primer plano; «sh», solo la shell. Devuelve la app y los
    /// paneles, en orden.
    fn running(t: &Recorder, what: &[(&str, Option<RunState>)]) -> (App, Vec<PaneId>) {
        let mut app = connected(Ok(t.session()));
        for _ in 1..what.len() {
            let _ = app.update(Message::NewTab);
        }
        let ids: Vec<PaneId> = app.tabs.iter().map(|t| t.focus).collect();
        assert_eq!(ids.len(), what.len());
        for (&id, &(name, state)) in ids.iter().zip(what) {
            let program = match state {
                Some(_) => "claude",
                None if name == "sh" => continue,
                None => name,
            };
            t.tell(&FromSession::Where {
                pane: id,
                program: Some(program.into()),
                cwd: None,
                command: None,
            });
            if let Some(state) = state {
                app.panes.get_mut(&id).unwrap().pwd = Some(Path::new("/x").join(name));
                let _ = app.update(Message::Plugin(
                    "agentes".into(),
                    FromPlugin::Badge {
                        pane: app.pane_ref(id),
                        state: Some(state),
                    },
                ));
            }
        }
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            ids.iter()
                .zip(what)
                .all(|(id, (name, _))| *name == "sh" || app.panes[id].pane.busy().is_some())
        }));
        (app, ids)
    }

    /// Cuántos `bye` se mandaron a los plugins: la app salió (`App::quit`).
    fn byes(app: &App) -> usize {
        app.plugins
            .sent
            .borrow()
            .iter()
            .filter(|(_, m)| *m == ToPlugin::Bye)
            .count()
    }

    fn sent(t: &Recorder, what: &ToSession) -> bool {
        t.got().contains(what)
    }

    /// Si `pixels` (la vista de la app) tiene en `at` el mismo texto que `reference` dibujado solo ahí sobre negro, en
    /// el rect `(x, y, w, h)`: cada px muy claro de uno es al menos claro en el otro, salvo uno de cada cien. Claro es
    /// más de lo que alcanza el arte de detrás (el hoplita al 42 %, el kanji al 4.5 %); entre claro y muy claro quedan
    /// los bordes suavizados de las letras, que el arte de detrás mueve un poco.
    fn drawn(pixels: &[u8], reference: Text<'_>, at: Point, (w, h): (f32, f32)) -> bool {
        let alone = render(pin(reference.color(INK)).position(at).into(), WINDOW);
        let level = |p: [u8; 3]| p.into_iter().max().unwrap_or(0);
        let (mut lit, mut differ) = (0, 0);
        for y in at.y as usize..(at.y + h) as usize {
            for x in at.x as usize..(at.x + w) as usize {
                let (a, b) = (x as f32, y as f32);
                let (want, have) = (
                    level(px(&alone, WINDOW.width, a, b)),
                    level(px(pixels, WINDOW.width, a, b)),
                );
                lit += usize::from(want > 160);
                differ += usize::from((want > 160 && have <= 90) || (have > 160 && want <= 90));
            }
        }
        assert!(lit > 20, "el texto de referencia no se dibujó");
        differ * 100 <= lit
    }

    /// `s` como lo dibuja `dossier::linea`: en `font` a `size`, con renglón de `alto`, sin partirse.
    fn texto<'a>(s: &str, font: Font, size: f32, alto: f32) -> Text<'a> {
        text(s.to_owned())
            .font(font)
            .size(size)
            .line_height(LineHeight::Absolute(alto.into()))
            .wrapping(Wrapping::None)
    }

    /// Si `p` es `c` sobre `fondo` con al menos el 60 % de cobertura: la misma proporción en los tres canales. Así se
    /// distingue el óxido o el ámbar de una letra suavizada de la tinta del grabado.
    fn tinte(p: [u8; 3], c: Color, fondo: Color) -> bool {
        let ([r, g, b, _], [fr, fg, fb, _]) = (c.into_rgba8(), fondo.into_rgba8());
        let k = |p: u8, c: u8, f: u8| (f32::from(p) - f32::from(f)) / (f32::from(c) - f32::from(f));
        let ks = [k(p[0], r, fr), k(p[1], g, fg), k(p[2], b, fb)];
        ks.iter().all(|x| *x > 0.6 && (x - ks[0]).abs() < 0.12)
    }

    /// Las cinco del boceto: dos agentes y tres programas.
    fn cinco() -> Vivas {
        Vivas {
            agentes: vec![
                ("claude · tsuba".into(), RunState::Working),
                ("claude · kiosko-api".into(), RunState::Blocked),
            ],
            otros: vec!["cargo".into(), "nvim".into(), "htop".into()],
        }
    }

    /// La hoja de salir de `v` sola, de `W` de ancho, en un lugar de la ventana: dónde quedó y sus px.
    fn hoja_sola(v: &Vivas) -> (Rect, Vec<u8>) {
        space_mono();
        fraunces();
        let at = Rect {
            x: 350.0,
            y: 200.0,
            w: W,
            h: alto(v.total(), BODY, Some(lines(v).len()), W),
        };
        let pixels = render(
            pin(hoja_salir(v, at, 1.0, true, false))
                .position(Point::new(at.x, at.y))
                .into(),
            WINDOW,
        );
        (at, pixels)
    }

    /// Dónde empieza la fila del número en la hoja en `at`.
    fn fila_y(at: Rect) -> f32 {
        at.y + 1.0 + PAD_TOP + ROTULO + FILA_TOP
    }

    /// Dónde empieza el número `n` de la hoja en `at` con `frase`: abajo de su fila, con «terminales» debajo.
    fn numero_at(at: Rect, n: usize, frase: &str) -> Point {
        let y = fila_y(at) + fila_h(n, frase, at.w) - (NUMERO + UNIDAD_TOP + UNIDAD_H);
        Point::new(at.x + 1.0 + PAD_X, y)
    }

    /// Dónde empieza el título junto al número `n`: a su derecha, abajo parejo con él.
    fn titulo_at(at: Rect, n: usize, frase: &str) -> Point {
        let lineas = frase_lineas(frase, n, at.w).len() as f32;
        let y = fila_y(at) + fila_h(n, frase, at.w) - (TITULO_H + TITULO_GAP + lineas * FRASE_LINE);
        Point::new(at.x + 1.0 + PAD_X + dato_w(n) + FILA_GAP, y)
    }

    /// Dónde empieza el texto del renglón `i` de la lista de la hoja de ⌘Q en `at` con `n` terminales.
    fn renglon_at(at: Rect, n: usize, i: usize) -> Point {
        let y = fila_y(at) + fila_h(n, BODY, at.w) + SEC_H + i as f32 * ROW_H;
        Point::new(at.x + 1.0 + PAD_X, y + (ROW_H - VALOR_H) / 2.0)
    }

    /// Los dos botones de la hoja de salir en `at`, abajo: «Cerrarlas todas» pegado a la izquierda y «Salir y
    /// dejarlas» a la derecha.
    fn botones(at: Rect) -> (Rect, Rect) {
        let y = at.y + at.h - 1.0 - PAD_BOTTOM - BUTTON_H;
        let close = Rect {
            x: at.x + 1.0 + PAD_X,
            y,
            w: button_w(CLOSE_ALL, true),
            h: BUTTON_H,
        };
        let leave_w = button_w(LEAVE, false);
        let leave = Rect {
            x: at.x + at.w - 1.0 - PAD_X - leave_w,
            w: leave_w,
            ..close
        };
        (close, leave)
    }

    fn buttons(app: &App) -> (Rect, Rect) {
        botones(app.salir_rect())
    }

    fn center(r: Rect) -> Point {
        Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn quit_with_agents_shows_the_sheet() {
        space_mono();
        fraunces();
        let t = Recorder::new();
        // nvim en la primera pestaña y el agente en la segunda: aun así el agente va primero.
        let (mut app, _) = running(&t, &[("nvim", None), ("tsuba", Some(RunState::Working))]);
        assert_eq!(
            vivas(&app),
            Vivas {
                agentes: vec![("claude · tsuba".into(), RunState::Working)],
                otros: vec!["nvim".into()],
            }
        );
        let before = render(app.view(), WINDOW);
        let _ = app.action(Action::Quit);
        assert_eq!(app.layers.top(), Some(&Layer::Salir));
        assert_eq!(byes(&app), 0, "no sale todavía");
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), WINDOW);
        let at = app.salir_rect();
        assert_eq!(at.w, W);
        // El velo: fuera de la hoja, el marco se ve a la mitad. En la orilla del riel, donde no hay caras.
        let (x, y) = (4.0, at.y + 20.0);
        let (was, now) = (
            px(&before, WINDOW.width, x, y),
            px(&pixels, WINDOW.width, x, y),
        );
        assert!(
            was.iter().zip(now).all(|(&w, n)| n.abs_diff(w / 2) <= 1) && was[0] > 4,
            "{was:?} → {now:?}"
        );
        let numero = |s: &str| texto(s, UI_FONT, NUMERO, NUMERO);
        let room = (dato_w(2), NUMERO);
        assert!(
            drawn(&pixels, numero("2"), numero_at(at, 2, BODY), room),
            "el número"
        );
        assert!(
            !drawn(&pixels, numero("3"), numero_at(at, 2, BODY), room),
            "la prueba distingue el número"
        );
        // El agente primero, con su estado en óxido; nvim después, sin estado.
        let nombre = |s: &str| texto(s, UI_FONT, VALOR, VALOR_H);
        let name = (RENGLON / 2.0, VALOR_H);
        assert!(drawn(
            &pixels,
            nombre("claude · tsuba"),
            renglon_at(at, 2, 0),
            name
        ));
        assert!(drawn(&pixels, nombre("nvim"), renglon_at(at, 2, 1), name));
        assert!(!drawn(&pixels, nombre("nvim"), renglon_at(at, 2, 0), name));
        let rust_in = |i: usize| {
            let p = renglon_at(at, 2, i);
            (p.y as usize..(p.y + VALOR_H) as usize).any(|y| {
                (p.x as usize..(p.x + RENGLON) as usize)
                    .any(|x| tinte(px(&pixels, WINDOW.width, x as f32, y as f32), RUST, ALZADO))
            })
        };
        assert!(rust_in(0), "«trabajando» en óxido");
        assert!(!rust_in(1));
        // Nada llegó todavía a la sesión.
        assert!(!sent(&t, &ToSession::Detach) && !sent(&t, &ToSession::KillAll));
        // Esc la cierra sin salir.
        let _ = app.update(Message::CloseLayer);
        assert_eq!(app.layers.top(), None);
        assert_eq!(byes(&app), 0);
    }

    #[test]
    fn quit_from_settings_brings_the_main_window() {
        use iced::keyboard::{self, Key, Modifiers, key::Physical};
        use iced_runtime::Action as Hace;
        use iced_runtime::window::Action as Ventana;

        let t = Recorder::new();
        let (mut app, _) = running(&t, &[("tsuba", Some(RunState::Working))]);
        let ajustes = crate::ajustes::tests::abierta(&mut app);
        let principal = app.window_id.expect("la principal");
        let _ = app.update(Message::Ventana(
            ajustes,
            Box::new(Message::Window(iced::window::Event::Focused)),
        ));
        let mods = match app.os {
            crate::bindings::Os::Mac => Modifiers::LOGO,
            crate::bindings::Os::Linux => Modifiers::CTRL | Modifiers::SHIFT,
        };
        let q = Key::Character("q".into());
        let cmd_q = keyboard::Event::KeyPressed {
            key: q.clone(),
            modified_key: q,
            physical_key: Physical::Code(keyboard::key::Code::KeyQ),
            location: keyboard::Location::Standard,
            modifiers: mods,
            text: None,
            repeat: false,
        };
        let hechas = crate::ajustes::tests::acciones(
            app.update(Message::Ventana(ajustes, Box::new(Message::Key(cmd_q)))),
        );
        assert_eq!(
            app.layers.top(),
            Some(&Layer::Salir),
            "la hoja, en la principal"
        );
        assert!(
            hechas
                .iter()
                .any(|a| matches!(a, Hace::Window(Ventana::GainFocus(i)) if *i == principal)),
            "{hechas:?}"
        );
        assert_eq!(byes(&app), 0, "no sale todavía");
    }

    #[test]
    fn quit_with_only_shells_leaves() {
        let t = Recorder::new();
        let (mut app, _) = running(&t, &[("sh", None), ("sh", None)]);
        let _ = app.action(Action::Quit);
        assert_eq!(app.layers.top(), None, "sin hoja");
        assert_eq!(byes(&app), 1, "salió");
        assert!(eventually(|| sent(&t, &ToSession::Detach)));
        assert!(!sent(&t, &ToSession::KillAll));
    }

    #[test]
    fn leaving_detaches_and_closing_kills() {
        let what = [("tsuba", Some(RunState::Blocked)), ("nvim", None)];
        // «Salir y dejarlas»: `Detach` y nada más.
        let t = Recorder::new();
        let (mut app, _) = running(&t, &what);
        let _ = app.action(Action::Quit);
        let (_, leave) = buttons(&app);
        click(&mut app, center(leave));
        assert_eq!(byes(&app), 1, "salió");
        assert!(eventually(|| sent(&t, &ToSession::Detach)));
        assert!(!sent(&t, &ToSession::KillAll));

        // «Cerrarlas todas»: `KillAll`, y sale cuando salieron todos los paneles.
        let t = Recorder::new();
        let (mut app, ids) = running(&t, &what);
        let _ = app.action(Action::Quit);
        let (close, _) = buttons(&app);
        click(&mut app, center(close));
        assert!(eventually(|| sent(&t, &ToSession::KillAll)));
        assert_eq!(byes(&app), 0, "espera a que salgan");
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            byes(&app) == 1
        }));
        assert!(ids.iter().all(|id| !app.panes.contains_key(id)));

        // Si no avisan a tiempo, sale igual.
        let t = Recorder::new();
        let (mut app, _) = running(&t, &what);
        let _ = app.action(Action::Quit);
        let _ = app.update(Message::SalirCerrando);
        let _ = app.update(Message::SalirVence);
        assert_eq!(byes(&app), 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_menu_quit_asks_like_cmd_q() {
        // «Quit» del menú de la app (`input::free_cmd_q`): con agentes, la hoja; nada llega todavía a la sesión.
        let t = Recorder::new();
        let (mut app, _) = running(&t, &[("tsuba", Some(RunState::Working))]);
        let _ = app.update(Message::MenuQuit);
        assert_eq!(app.layers.top(), Some(&Layer::Salir));
        assert_eq!(byes(&app), 0);
        let _ = app.update(Message::SalirDejando);
        assert_eq!(byes(&app), 1);
        assert!(eventually(|| sent(&t, &ToSession::Detach)));
    }

    #[test]
    fn the_red_button_never_asks() {
        let t = Recorder::new();
        let (mut app, _) = running(&t, &[("tsuba", Some(RunState::Working)), ("nvim", None)]);
        let _ = app.update(Message::CloseRequested);
        assert_eq!(app.layers.top(), None, "sin hoja");
        assert_eq!(byes(&app), 1);
        assert!(eventually(|| sent(&t, &ToSession::Detach)));
        assert!(!sent(&t, &ToSession::KillAll));
    }

    #[test]
    fn the_list_sums_up_past_three_rows() {
        // Las cinco del boceto: dos agentes y tres más.
        let v = cinco();
        assert_eq!(title(v.total()), "5");
        assert_eq!(unidad(v.total()), "terminales");
        assert_eq!(titulo_salir(v.total()), "Siguen corriendo");
        assert_eq!(
            lines(&v),
            [
                Line::Agent("claude · tsuba", RunState::Working),
                Line::Agent("claude · kiosko-api", RunState::Blocked),
                Line::Rest("cargo, nvim, htop".into(), 3),
            ]
        );
        // Tres caben sin juntar.
        let v = Vivas {
            agentes: vec![("claude · tsuba".into(), RunState::Done)],
            otros: vec!["nvim".into(), "htop".into()],
        };
        assert_eq!(
            lines(&v),
            [
                Line::Agent("claude · tsuba", RunState::Done),
                Line::Other("nvim"),
                Line::Other("htop"),
            ]
        );
    }

    #[test]
    fn the_number_goes_big() {
        assert_eq!(title(5), "5");
        assert_eq!(unidad(5), "terminales");
        #[cfg(target_os = "macos")]
        assert_eq!(LABEL.to_uppercase(), "続 · ⌘Q · SALIR DE TSUBA");
        #[cfg(not(target_os = "macos"))]
        assert_eq!(LABEL.to_uppercase(), "続 · CTRL+SHIFT+Q · SALIR DE TSUBA");
        let (at, pixels) = hoja_sola(&cinco());
        // El número, en una franja de 64 px a la izquierda, bajo el rótulo, y «terminales» debajo.
        let numero = numero_at(at, 5, BODY);
        assert!(numero.y >= fila_y(at), "bajo el rótulo");
        assert_eq!(numero.x, at.x + 1.0 + PAD_X, "a la izquierda");
        let big = |s: &str| texto(s, UI_FONT, NUMERO, NUMERO);
        assert!(drawn(&pixels, big("5"), numero, (dato_w(5), NUMERO)));
        assert!(
            !drawn(&pixels, big("6"), numero, (dato_w(5), NUMERO)),
            "la prueba distingue el número"
        );
        let tinta: Vec<usize> = (numero.y as usize..(numero.y + NUMERO) as usize)
            .filter(|&y| {
                (numero.x as usize..(numero.x + dato_w(5)) as usize).any(|x| {
                    px(&pixels, WINDOW.width, x as f32, y as f32)
                        .into_iter()
                        .max()
                        .unwrap_or(0)
                        > 160
                })
            })
            .collect();
        assert!(tinta.len() > 40, "en grande: {} px de alto", tinta.len());
        let unidad_at = Point::new(numero.x, numero.y + NUMERO + UNIDAD_TOP);
        assert!(drawn(
            &pixels,
            texto("terminales", UI_FONT, UNIDAD, UNIDAD_H),
            unidad_at,
            (dato_w(5), UNIDAD_H)
        ));
        // El título, a su derecha.
        let titulo = titulo_at(at, 5, BODY);
        assert!(titulo.x >= numero.x + dato_w(5) + FILA_GAP);
        assert!(drawn(
            &pixels,
            texto("Siguen corriendo", DISPLAY_FONT, TITULO, TITULO_H),
            titulo,
            (texto_w(5, at.w), TITULO_H)
        ));
        // Y la frase, sus dos oraciones partidas donde caen, en 250 px a lo más.
        let frase = frase_lineas(BODY, 5, at.w);
        assert_eq!(frase.join(" "), BODY);
        assert!(frase.len() > 1);
        let advance = crate::font::advance(&FamilyOwned::Name(UI_FONT_NAME.into()), FRASE);
        assert!(
            frase
                .iter()
                .all(|l| l.chars().count() as f32 * advance <= FRASE_MAX)
        );
    }

    #[test]
    fn one_and_many_terminals() {
        assert_eq!((title(1), unidad(1)), ("1".to_owned(), "terminal"));
        let uno = Vivas {
            agentes: vec![("claude · tsuba".into(), RunState::Working)],
            otros: Vec::new(),
        };
        let (at, pixels) = hoja_sola(&uno);
        let unidad_at = |at: Rect, n: usize| {
            let p = numero_at(at, n, BODY);
            Point::new(p.x, p.y + NUMERO + UNIDAD_TOP)
        };
        let chica = |s: &str| texto(s, UI_FONT, UNIDAD, UNIDAD_H);
        // A lo ancho de «terminales», para que la prueba vea si sobra la «s».
        let room = (medido("terminales", UI_FONT, UNIDAD).ceil() + 4.0, UNIDAD_H);
        assert!(drawn(&pixels, chica("terminal"), unidad_at(at, 1), room));
        assert!(!drawn(&pixels, chica("terminales"), unidad_at(at, 1), room));
        assert!(drawn(
            &pixels,
            texto("Sigue corriendo", DISPLAY_FONT, TITULO, TITULO_H),
            titulo_at(at, 1, BODY),
            (texto_w(1, at.w), TITULO_H)
        ));

        // Con 120, el número de 64 px no saca el título de la hoja: va entero y dentro del margen.
        let muchas = Vivas {
            agentes: Vec::new(),
            otros: (0..120).map(|i| format!("p{i}")).collect(),
        };
        let (at, pixels) = hoja_sola(&muchas);
        assert!(drawn(
            &pixels,
            texto("120", UI_FONT, NUMERO, NUMERO),
            numero_at(at, 120, BODY),
            (dato_w(120), NUMERO)
        ));
        let titulo = titulo_at(at, 120, BODY);
        let entero = texto("Siguen corriendo", DISPLAY_FONT, TITULO, TITULO_H);
        assert!(drawn(
            &pixels,
            entero,
            titulo,
            (texto_w(120, at.w), TITULO_H)
        ));
        let right = right_edge(
            texto("Siguen corriendo", DISPLAY_FONT, TITULO, TITULO_H),
            titulo,
            TITULO_H,
        );
        assert!(
            right <= at.x + at.w - 1.0 - PAD_X,
            "el título llega a {right}"
        );
    }

    #[test]
    fn agents_first_in_their_color() {
        let (at, pixels) = hoja_sola(&cinco());
        let nombre = |s: &str| texto(s, UI_FONT, VALOR, VALOR_H);
        let name = (RENGLON / 2.0, VALOR_H);
        assert!(drawn(
            &pixels,
            nombre("claude · tsuba"),
            renglon_at(at, 5, 0),
            name
        ));
        assert!(drawn(
            &pixels,
            nombre("claude · kiosko-api"),
            renglon_at(at, 5, 1),
            name
        ));
        assert!(drawn(
            &pixels,
            nombre("cargo, nvim, htop"),
            renglon_at(at, 5, 2),
            name
        ));
        // El estado de cada agente en su color, al final de su renglón; el de «3 más», en ninguno.
        let en = |i: usize, c: Color| {
            let p = renglon_at(at, 5, i);
            (p.y as usize..(p.y + VALOR_H) as usize).any(|y| {
                ((p.x + RENGLON / 2.0) as usize..(p.x + RENGLON) as usize)
                    .any(|x| tinte(px(&pixels, WINDOW.width, x as f32, y as f32), c, ALZADO))
            })
        };
        assert!(en(0, RUST), "«trabajando» en óxido");
        assert!(!en(0, AMBER));
        assert!(en(1, AMBER), "«pide permiso» en ámbar");
        assert!(!en(1, RUST));
        assert!(!en(2, RUST) && !en(2, AMBER));
        // Bajo su sección, en mayúsculas.
        assert_eq!(AGENTES.to_uppercase(), "LOS AGENTES PRIMERO");
    }

    #[test]
    fn close_all_is_rust() {
        assert_eq!(CLOSE_ALL, "Cerrarlas todas", "sin mayúsculas");
        assert_eq!(LEAVE, "Salir y dejarlas", "sin mayúsculas");
        let (at, pixels) = hoja_sola(&cinco());
        let (close, leave) = botones(at);
        let p = |x: f32, y: f32| px(&pixels, WINDOW.width, x, y);
        // El borde de «Cerrarlas todas», óxido al 55 % sobre la hoja.
        let medio = sobre(RUST, 0.55, ALZADO);
        // A la izquierda y arriba, donde no lo cruza el kanji de detrás.
        let mid = close.y + close.h / 2.0;
        assert!(is(p(close.x, mid), medio), "{:?}", p(close.x, mid));
        assert!(is(p(close.x + 10.0, close.y), medio));
        // Su texto, en óxido, sin relleno debajo.
        let text_x = close.x + BUTTON_PAD_X + ICON + ICON_GAP;
        let oxido = (close.y as usize..(close.y + close.h) as usize).any(|y| {
            (text_x as usize..(close.x + close.w) as usize)
                .any(|x| tinte(p(x as f32, y as f32), RUST, ALZADO))
        });
        assert!(oxido, "el texto en óxido");
        assert!(is(p(close.x + 3.0, close.y + 3.0), ALZADO));
        assert!(drawn(
            &pixels,
            text(CLOSE_ALL).font(UI_FONT).size(BUTTON_SIZE),
            Point::new(text_x, close.y + (BUTTON_H - BUTTON_SIZE * 1.3) / 2.0),
            (close.x + close.w - text_x, BUTTON_SIZE * 1.3)
        ));
        // «Salir y dejarlas», relleno de tinta con el texto en negro.
        assert!(is(p(leave.x + 3.0, leave.y + 3.0), INK));
        let negro = (leave.y as usize..(leave.y + leave.h) as usize).any(|y| {
            (leave.x as usize..(leave.x + leave.w) as usize)
                .any(|x| tinte(p(x as f32, y as f32), NEGRO, INK))
        });
        assert!(negro, "el texto en negro");
    }

    #[test]
    fn while_the_sheet_leaves_its_buttons_do_not_answer() {
        space_mono();
        fraunces();
        let v = cinco();
        let at = Rect {
            x: 350.0,
            y: 200.0,
            w: W,
            h: alto(v.total(), BODY, Some(lines(&v).len()), W),
        };
        let (close, leave) = botones(at);
        for (nombre, r) in [("Cerrarlas todas", close), ("Salir y dejarlas", leave)] {
            // A medio fundirse: se ve, pero ya no está abierta.
            let mut vista = Viva::de(
                pin(hoja_salir(&v, at, 0.6, false, false))
                    .position(Point::new(at.x, at.y))
                    .into(),
                WINDOW,
            );
            let t0 = Instant::now();
            let fuera = mouse::Cursor::Unavailable;
            vista.cuadro(t0, fuera);
            let reposo = vista.pixeles(fuera);
            let c = center(r);
            let encima = mouse::Cursor::Available(c);
            assert_eq!(
                mano(&vista, encima),
                mouse::Interaction::default(),
                "{nombre}"
            );
            vista.raton(mouse::Event::CursorMoved { position: c }, encima);
            vista.cuadro(t0, encima);
            vista.cuadro(t0 + MEDIO, encima);
            assert!(vista.pixeles(encima) == reposo, "{nombre}: no se enciende");
            vista.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
            vista.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
            assert!(vista.mensajes.is_empty(), "{nombre}: {:?}", vista.mensajes);
        }
    }

    #[test]
    fn closing_them_all_is_a_danger_button() {
        space_mono();
        fraunces();
        let v = cinco();
        let at = Rect {
            x: 350.0,
            y: 200.0,
            w: W,
            h: alto(v.total(), BODY, Some(lines(&v).len()), W),
        };
        let (close, _) = botones(at);
        let mut vista = Viva::de(
            pin(hoja_salir(&v, at, 1.0, true, false))
                .position(Point::new(at.x, at.y))
                .into(),
            WINDOW,
        );
        let t0 = Instant::now();
        let fuera = mouse::Cursor::Unavailable;
        vista.cuadro(t0, fuera);
        // En reposo, su borde: óxido al 55 % sobre la hoja. A la izquierda, donde no lo cruza el kanji de detrás.
        let izquierda = (close.x, close.y + close.h / 2.0);
        let p = |pixels: &[u8], (x, y): (f32, f32)| px(pixels, WINDOW.width, x, y);
        let reposo = vista.pixeles(fuera);
        assert!(
            is(p(&reposo, izquierda), sobre(RUST, 0.55, ALZADO)),
            "{:?}",
            p(&reposo, izquierda)
        );
        // Encima y asentado, su fondo (lejos de la letra y del ícono): óxido al 12 % sobre la hoja.
        let fondo = (close.x + 3.0, close.y + 3.0);
        assert!(is(p(&reposo, fondo), ALZADO));
        let c = center(close);
        let encima = mouse::Cursor::Available(c);
        vista.raton(mouse::Event::CursorMoved { position: c }, encima);
        vista.cuadro(t0, encima);
        vista.cuadro(t0 + MEDIO, encima);
        let lleno = vista.pixeles(encima);
        assert!(
            is(p(&lleno, fondo), sobre(RUST, 0.12, ALZADO)),
            "{:?}",
            p(&lleno, fondo)
        );
        // Soltarlo encima cierra todas.
        vista.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        vista.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(matches!(&vista.mensajes[..], [Message::SalirCerrando]));
    }

    #[test]
    fn close_and_restart_is_rust() {
        space_mono();
        fraunces();
        let o = otra(0, 5);
        let at = Rect {
            x: 350.0,
            y: 200.0,
            w: W,
            h: alto(o.terminales, OTRA_BODY, None, W),
        };
        let pixels = render(
            pin(hoja_otra(&o, at, 1.0, true, false))
                .position(Point::new(at.x, at.y))
                .into(),
            WINDOW,
        );
        let p = |x: f32, y: f32| px(&pixels, WINDOW.width, x, y);
        let (close, open) = otra_buttons(at);
        // Su borde, óxido al 55 % sobre la hoja o sobre el kanji de detrás, que lo cruza.
        let medio = |fondo: Color| sobre(RUST, 0.55, fondo);
        let borde = |c: [u8; 3]| is(c, medio(ALZADO)) || is(c, medio(KANJI_TENUE));
        let izquierda = (close.y as usize + 1..(close.y + close.h) as usize - 1)
            .all(|y| borde(p(close.x, y as f32)));
        let arriba = (close.x as usize + 1..(close.x + close.w) as usize - 1)
            .all(|x| borde(p(x as f32, close.y)));
        assert!(izquierda && arriba, "el borde en óxido al 55 %");
        // Su texto, en óxido.
        let text_x = close.x + BUTTON_PAD_X + ICON + ICON_GAP;
        let oxido = (close.y as usize..(close.y + close.h) as usize).any(|y| {
            (text_x as usize..(close.x + close.w) as usize)
                .any(|x| tinte(p(x as f32, y as f32), RUST, ALZADO))
        });
        assert!(oxido, "el texto en óxido");
        assert!(drawn(
            &pixels,
            text(CLOSE_START).font(UI_FONT).size(BUTTON_SIZE),
            Point::new(text_x, close.y + (BUTTON_H - BUTTON_SIZE * 1.3) / 2.0),
            (close.x + close.w - text_x, BUTTON_SIZE * 1.3)
        ));
        // «Abrir sin ellas» sigue igual: relleno de tinta con el texto en negro, sin óxido.
        assert!(is(p(open.x + 3.0, open.y + 3.0), INK));
        let en_open = |c: Color, fondo: Color| {
            (open.y as usize..(open.y + open.h) as usize).any(|y| {
                (open.x as usize..(open.x + open.w) as usize)
                    .any(|x| tinte(p(x as f32, y as f32), c, fondo))
            })
        };
        assert!(en_open(NEGRO, INK), "el texto en negro");
        assert!(!en_open(RUST, ALZADO));
    }

    #[test]
    fn the_hoplite_stands_whole() {
        assert_eq!(GRABADO, Grabado::Hoplita);
        let inner = W - 2.0;
        let lugar = arte(inner);
        assert_eq!(lugar.x + lugar.width, inner, "pegado a la derecha");
        assert!(lugar.x > 0.0, "cabe a lo ancho");
        assert_eq!((lugar.y, lugar.height), (ARTE_Y, ARTE_H));
        // Abajo, la hoja llega hasta donde ya se va (`CORTE`): con una terminal, con cinco y la de otra versión.
        for h in [
            alto(1, BODY, Some(1), W),
            alto(5, BODY, Some(3), W),
            alto(5, OTRA_BODY, None, W),
        ] {
            assert!(h - 2.0 >= lugar.y + CORTE * lugar.height, "{h}");
        }
        // Se desvanece como `.arte`: nada en su orilla izquierda, arriba ni abajo; entero en medio.
        assert_eq!(mascara(0.0, 0.5), 0.0);
        assert_eq!(mascara(0.5, 0.0), 0.0);
        assert_eq!(mascara(0.5, 1.0), 0.0);
        assert_eq!(mascara(0.4, 0.5), 1.0);
        assert_eq!(mascara(1.0, 0.72), 1.0);
        // En la hoja dibujada (sola, sobre negro): el grabado se ve en su cuarto derecho, el borde es el de la hoja y
        // nada del grabado sale de ella, ni a la derecha ni arriba.
        let (at, pixels) = hoja_sola(&cinco());
        let level = |x: f32, y: f32| {
            px(&pixels, WINDOW.width, x, y)
                .into_iter()
                .max()
                .unwrap_or(0)
        };
        let fondo = ALZADO.into_rgba8()[..3].iter().copied().max().unwrap_or(0);
        let arte_en = |x: f32| {
            (at.y as usize + 60..at.y as usize + 240).any(|y| level(x, y as f32) > fondo + 20)
        };
        assert!(
            arte_en(at.x + 1.0 + lugar.x + 0.75 * lugar.width),
            "el grabado"
        );
        assert!(is(
            px(&pixels, WINDOW.width, at.x + at.w - 1.0, at.y + 150.0),
            FILO
        ));
        let afuera = (at.y as usize..(at.y + at.h) as usize)
            .all(|y| level(at.x + at.w, y as f32) == 0)
            && (at.x as usize..(at.x + at.w) as usize).all(|x| level(x as f32, at.y - 1.0) == 0);
        assert!(afuera, "el grabado sale de la hoja");
    }

    #[test]
    fn values_over_art_keep_their_halo() {
        space_mono();
        // La columna más a la derecha que no es el fondo rojo, con `e` a 10 px del borde.
        let hasta = |e: Element<'static, Message>| {
            let size = Size::new(RENGLON + 40.0, ROW_H + 20.0);
            let pixels = render(
                container(e)
                    .padding(10)
                    .width(Fill)
                    .height(Fill)
                    .style(|_| {
                        container::Style::default().background(Color::from_rgb(1.0, 0.0, 0.0))
                    })
                    .into(),
                size,
            );
            (0..size.width as usize)
                .rev()
                .find(|&x| {
                    (0..size.height as usize).any(|y| {
                        let p = px(&pixels, size.width, x as f32, y as f32);
                        !(p[0] > 240 && p[1] < 15 && p[2] < 15)
                    })
                })
                .expect("algo se dibujó")
        };
        for (l, valor, color) in [
            (
                Line::Agent("claude · tsuba", RunState::Working),
                "trabajando",
                RUST,
            ),
            (Line::Rest("cargo, nvim, htop".into(), 3), "3 más", DIM),
        ] {
            let solo = |fuerte: bool| {
                let halo = if fuerte { con_halo_fuerte } else { con_halo };
                hasta(fila(
                    space(),
                    halo(valor.into(), UI_FONT, VALOR_CHICO, VALOR_H, color, ALZADO),
                    RENGLON,
                    1.0,
                ))
            };
            let (fuerte, normal) = (solo(true), solo(false));
            assert_eq!(fuerte, normal + 1, "la prueba distingue los halos");
            assert_eq!(hasta(renglon(l, RENGLON, 1.0)), fuerte, "«{valor}»");
        }
    }

    #[test]
    fn long_names_cut_not_wrap() {
        space_mono();
        let v = Vivas {
            agentes: vec![(
                "claude · una-carpeta-con-un-nombre-muy-largo-de-verdad".into(),
                RunState::Blocked,
            )],
            otros: vec![
                "cargo-watch-con-un-nombre-larguisimo-que-no-cabe".into(),
                "nvim".into(),
                "htop".into(),
            ],
        };
        // El nombre se corta con «…» y el estado queda entero.
        let advance = crate::font::ui_advance();
        let (nombre, valor) = cortados(
            advance,
            (&v.agentes[0].0, VALOR),
            ("pide permiso", VALOR_CHICO),
            RENGLON,
        );
        assert!(nombre.ends_with('…'), "{nombre}");
        assert_eq!(valor, "pide permiso");
        // Los renglones, solos sobre negro a 10 px del borde: nada claro pasa de 330 px desde el margen y cada uno
        // queda en su renglón.
        let size = Size::new(600.0, 160.0);
        let filas = lines(&v)
            .into_iter()
            .fold(iced::widget::Column::new(), |c, l| {
                c.push(renglon(l, RENGLON, 1.0))
            });
        let pixels = render(container(filas).padding(10).into(), size);
        let claro = |x: usize, y: usize| {
            px(&pixels, size.width, x as f32, y as f32)
                .into_iter()
                .max()
                .unwrap_or(0)
                > 40
        };
        let fuera = (0..size.height as usize)
            .flat_map(|y| ((10.0 + RENGLON) as usize..size.width as usize).map(move |x| (x, y)))
            .find(|&(x, y)| claro(x, y));
        assert_eq!(fuera, None, "pasa de 330 px");
        let abajo = ((10.0 + ROWS as f32 * ROW_H) as usize..size.height as usize)
            .find(|&y| (0..size.width as usize).any(|x| claro(x, y)));
        assert_eq!(abajo, None, "un renglón se partió");
        // Y en la hoja, el nombre cortado es el que se dibuja.
        let (at, pixels) = hoja_sola(&v);
        let p = renglon_at(at, v.total(), 0);
        let hasta = right_edge(texto(&nombre, UI_FONT, VALOR, VALOR_H), p, VALOR_H);
        assert!(drawn(
            &pixels,
            texto(&nombre, UI_FONT, VALOR, VALOR_H),
            p,
            (hasta - p.x + 1.0, VALOR_H)
        ));
    }

    /// Dibuja la hoja como en el boceto (dos agentes y tres programas) y la guarda en PNG en `TSUBA_HOJA_PNG`, para
    /// compararla con el boceto: `TSUBA_HOJA_PNG=hoja.png cargo test -p tsuba paints_the_sheet -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_sheet() {
        let out = std::env::var("TSUBA_HOJA_PNG").expect("falta TSUBA_HOJA_PNG");
        space_mono();
        fraunces();
        let t = Recorder::new();
        let (mut app, _) = running(
            &t,
            &[
                ("tsuba", Some(RunState::Working)),
                ("kiosko-api", Some(RunState::Blocked)),
                ("cargo", None),
                ("nvim", None),
                ("htop", None),
            ],
        );
        let _ = app.action(Action::Quit);
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), WINDOW);
        let at = app.salir_rect();
        let (x0, y0) = ((at.x - 40.0) as u32, (at.y - 40.0) as u32);
        let (w, h) = (at.w as u32 + 80, at.h as u32 + 80);
        let mut crop = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y0 + h {
            let start = ((y * WINDOW.width as u32 + x0) * 4) as usize;
            crop.extend_from_slice(&pixels[start..start + (w * 4) as usize]);
        }
        ::image::save_buffer(out, &crop, w, h, ::image::ExtendedColorType::Rgba8).unwrap();
    }

    // --- Otra versión ---

    fn otra(version: u32, terminales: usize) -> OtraVersion {
        OtraVersion {
            version,
            pid: 4127,
            terminales,
        }
    }

    /// Una app con la sesión de `t` que, al conectarse, encontró estos `tsuba-sesion` de otras versiones.
    fn found(t: &Recorder, otras: Vec<OtraVersion>) -> App {
        let mut app = crate::app::tests::app();
        let _ = app.update(Message::Connected(Connected::found(
            Ok(t.session()),
            None,
            Default::default(),
            otras,
            None,
            None,
        )));
        let (tx, _rx) = iced::futures::channel::mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
        app
    }

    /// Los dos botones de la hoja de otra versión, «Cerrarlas y empezar» y «Abrir sin ellas», a la derecha, abajo.
    fn otra_buttons(at: Rect) -> (Rect, Rect) {
        let y = at.y + at.h - 1.0 - PAD_BOTTOM - BUTTON_H;
        let open_w = button_w(OPEN_WITHOUT, false);
        let open = Rect {
            x: at.x + at.w - 1.0 - PAD_X - open_w,
            y,
            w: open_w,
            h: BUTTON_H,
        };
        let close_w = button_w(CLOSE_START, true);
        let close = Rect {
            x: open.x - BUTTON_GAP - close_w,
            w: close_w,
            ..open
        };
        (close, open)
    }

    #[test]
    fn the_title_says_how_many_and_which_version() {
        assert_eq!(
            otra_rotulo(&otra(0, 5)),
            "続 · tsuba-sesion v0 · anterior · pid 4127"
        );
        assert_eq!(
            otra_rotulo(&otra(SESSION_VERSION + 1, 1)),
            format!(
                "続 · tsuba-sesion v{} · más nueva · pid 4127",
                SESSION_VERSION + 1
            )
        );
        assert_eq!(otra_titulo(5), "Corren en otra versión");
        assert_eq!(otra_titulo(1), "Corre en otra versión");
        // Los botones de hoy, sin mayúsculas.
        assert_eq!(
            (CLOSE_START, OPEN_WITHOUT),
            ("Cerrarlas y empezar", "Abrir sin ellas")
        );
    }

    #[test]
    fn another_version_with_terminals_shows_its_sheet() {
        space_mono();
        fraunces();
        let t = Recorder::new();
        let mut app = found(&t, vec![otra(0, 0), otra(1, 5)]);
        // La de esta versión se conecta igual.
        assert!(app.has_session());
        // La que no tiene terminales no pregunta nada.
        assert_eq!(app.layers.top(), Some(&Layer::Otra(otra(1, 5))));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), WINDOW);
        let at = app.otra_rect(&otra(1, 5));
        assert_eq!(at.w, W);
        // El mismo dossier: el número de sus terminales en grande y, a su derecha, el título entero.
        let big = |s: &str| texto(s, UI_FONT, NUMERO, NUMERO);
        let numero = numero_at(at, 5, OTRA_BODY);
        assert!(drawn(&pixels, big("5"), numero, (dato_w(5), NUMERO)));
        assert!(
            !drawn(&pixels, big("4"), numero, (dato_w(5), NUMERO)),
            "la prueba distingue el número"
        );
        let titulo = titulo_at(at, 5, OTRA_BODY);
        assert!(drawn(
            &pixels,
            texto("Corren en otra versión", DISPLAY_FONT, TITULO, TITULO_H),
            titulo,
            (texto_w(5, at.w), TITULO_H)
        ));
        let right = right_edge(
            texto("Corren en otra versión", DISPLAY_FONT, TITULO, TITULO_H),
            titulo,
            TITULO_H,
        );
        assert!(right <= at.x + at.w - 1.0 - PAD_X, "llega a {right}");
        // La frase, en sus renglones.
        let lineas = frase_lineas(OTRA_BODY, 5, at.w);
        assert_eq!(lineas.join(" "), OTRA_BODY);
        let frase_y = titulo.y + TITULO_H + TITULO_GAP;
        for (i, l) in lineas.iter().enumerate() {
            assert!(drawn(
                &pixels,
                texto(l, UI_FONT, FRASE, FRASE_LINE),
                Point::new(titulo.x, frase_y + i as f32 * FRASE_LINE),
                (FRASE_MAX, FRASE_LINE)
            ));
        }
        // «Abrir sin ellas» lleva el relleno; «Cerrarlas y empezar», no.
        let (close, open) = otra_buttons(at);
        assert!(is(
            px(&pixels, WINDOW.width, open.x + 3.0, open.y + 3.0),
            INK
        ));
        assert!(!is(
            px(&pixels, WINDOW.width, close.x + 3.0, close.y + 3.0),
            INK
        ));
    }

    /// La columna más a la derecha que pinta `t` dibujado solo en `at` sobre negro, en `h` px de alto.
    fn right_edge(t: Text<'_>, at: Point, h: f32) -> f32 {
        let alone = render(pin(t.color(INK)).position(at).into(), WINDOW);
        let mut right = 0.0_f32;
        for y in at.y as usize..(at.y + h) as usize {
            for x in 0..WINDOW.width as usize {
                let p = px(&alone, WINDOW.width, x as f32, y as f32);
                if p.into_iter().max().unwrap_or(0) > 40 {
                    right = right.max(x as f32 + 1.0);
                }
            }
        }
        right
    }

    #[test]
    fn without_terminals_there_is_no_sheet() {
        let t = Recorder::new();
        assert_eq!(found(&t, vec![otra(0, 0)]).layers.top(), None);
        let t = Recorder::new();
        assert_eq!(found(&t, Vec::new()).layers.top(), None);
    }

    #[test]
    fn its_buttons_close_them_or_open_without_them() {
        let t = Recorder::new();
        let mut app = found(&t, vec![otra(0, 3)]);
        let (close, open) = otra_buttons(app.otra_rect(&otra(0, 3)));
        assert!(matches!(
            &sends(&mut app, center(close))[..],
            [Message::OtraCerrar(o)] if *o == otra(0, 3)
        ));
        assert!(matches!(
            &sends(&mut app, center(open))[..],
            [Message::CloseLayer]
        ));
        // Ninguna tecla llega al panel mientras se ve.
        assert!(app.layers.top().is_some_and(Layer::keeps_keys));
        // «Abrir sin ellas» solo cierra la hoja. (La señal de «Cerrarlas y empezar» va en una tarea que aquí no corre.)
        click(&mut app, center(open));
        assert_eq!(app.layers.top(), None);
        let t = Recorder::new();
        let mut app = found(&t, vec![otra(0, 3)]);
        click(&mut app, center(close));
        assert_eq!(app.layers.top(), None);
        // Esc es «Abrir sin ellas».
        let t = Recorder::new();
        let mut app = found(&t, vec![otra(0, 3)]);
        assert!(matches!(app.escape(), Some(Message::CloseLayer)));
        let _ = app.update(Message::Escape);
        assert_eq!(app.layers.top(), None);
        assert!(app.has_session());
    }

    /// Dibuja la hoja de otra versión y la guarda en PNG en `TSUBA_OTRA_PNG`, para verla a ojo:
    /// `TSUBA_OTRA_PNG=otra.png cargo test -p tsuba paints_the_other_version_sheet -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_other_version_sheet() {
        let out = std::env::var("TSUBA_OTRA_PNG").expect("falta TSUBA_OTRA_PNG");
        space_mono();
        fraunces();
        let t = Recorder::new();
        let mut app = found(&t, vec![otra(0, 5)]);
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), WINDOW);
        let at = app.otra_rect(&otra(0, 5));
        let (x0, y0) = ((at.x - 40.0) as u32, (at.y - 40.0) as u32);
        let (w, h) = (at.w as u32 + 80, at.h as u32 + 80);
        let mut crop = Vec::with_capacity((w * h * 4) as usize);
        for y in y0..y0 + h {
            let start = ((y * WINDOW.width as u32 + x0) * 4) as usize;
            crop.extend_from_slice(&pixels[start..start + (w * 4) as usize]);
        }
        ::image::save_buffer(out, &crop, w, h, ::image::ExtendedColorType::Rgba8).unwrap();
    }

    // --- Al volver ---

    fn status(state: RunState) -> Event {
        Event::ProgramStatus {
            id: String::new(),
            app: "claude-code".into(),
            state,
            kind: if state == RunState::Blocked {
                BlockedKind::Permission
            } else {
                BlockedKind::None
            },
            progress: None,
            title: String::new(),
            message: String::new(),
        }
    }

    /// Un panel vivo que vuelve: en `/x/<dir>`, con su programa, si escribió sin app y el estado de su agente.
    fn pane(
        pane: PaneId,
        dir: &str,
        program: Option<&str>,
        news: bool,
        state: Option<RunState>,
    ) -> PaneInfo {
        PaneInfo {
            pane,
            title: None,
            pwd: Some(Path::new("/x").join(dir)),
            program: program.map(Into::into),
            cwd: None,
            command: None,
            exited: None,
            news,
            status: state.map(status).into_iter().collect(),
        }
    }

    /// Lo del boceto: cinco terminales tras 42 min; claude terminó en tsuba y escribió, el de kiosko-api pide permiso,
    /// cargo escribió, nvim y la shell no. Y una que salió, que no cuenta.
    fn the_mock() -> Welcome {
        let mut gone = pane(6, "tsuba", None, true, None);
        gone.exited = Some(0);
        Welcome {
            version: tsuba_sesion::SESSION_VERSION,
            sesion_pid: 4127,
            away_secs: 42 * 60 + 10,
            panes: vec![
                pane(1, "tsuba", Some("claude"), true, Some(RunState::Done)),
                pane(2, "nvim", Some("nvim"), false, None),
                pane(3, "tsuba", Some("cargo"), true, None),
                pane(
                    4,
                    "kiosko-api",
                    Some("2.1.341"),
                    false,
                    Some(RunState::Blocked),
                ),
                pane(5, "tsuba", None, false, None),
                gone,
            ],
            next_pane: 7,
        }
    }

    /// Tres pestañas como en el boceto: el agente que terminó (activa), nvim y cargo; y otra con el agente que espera y
    /// la shell.
    fn mock_layout() -> Acomodo {
        use crate::acomodo::{NodoGuardado, TabGuardada, VERSION};
        let tab = |name: &str, root: NodoGuardado, focus: PaneId| TabGuardada {
            name: Some(name.into()),
            root,
            focus,
            proyecto: Some(crate::proyecto::ProyectoId::Sueltas),
            rama: None,
            lados: std::collections::BTreeMap::new(),
        };
        Acomodo {
            version: VERSION,
            active: 0,
            proyecto_activo: Some(crate::proyecto::ProyectoId::Sueltas),
            tabs: vec![
                tab("claude · main", NodoGuardado::Leaf(1), 1),
                tab("nvim", NodoGuardado::Leaf(2), 2),
                tab("cargo watch", NodoGuardado::Leaf(3), 3),
                tab(
                    "kiosko-api",
                    NodoGuardado::Split {
                        dir: crate::layout::Dir::Right,
                        ratio: 0.5,
                        a: Box::new(NodoGuardado::Leaf(4)),
                        b: Box::new(NodoGuardado::Leaf(5)),
                    },
                    4,
                ),
            ],
        }
    }

    /// Una app que vuelve: se conecta a la sesión de `t`, que la saluda con `welcome` (con su pid de siempre) y el
    /// acomodo `a`.
    fn back(t: &Recorder, welcome: Welcome, a: Option<Acomodo>) -> App {
        let (session, mut got) = t.session();
        got.away_secs = welcome.away_secs;
        got.panes = welcome.panes;
        returned(session, got, a)
    }

    /// La app que vuelve a esa sesión.
    fn returned(session: tsuba_sesion::Session, got: Welcome, a: Option<Acomodo>) -> App {
        let mut app = crate::app::tests::app();
        let _ = app.update(Message::Connected(Connected::new(Ok((session, got)), a)));
        let (tx, _rx) = iced::futures::channel::mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
        app
    }

    #[test]
    fn the_text_reads_like_the_mock() {
        let r = regreso(&the_mock()).expect("hay que contar");
        assert_eq!(
            r,
            Regreso {
                terminales: 5,
                away: Duration::from_secs(42 * 60 + 10),
                terminaron: vec!["claude".into()],
                esperan: vec!["kiosko-api".into()],
            }
        );
        assert_eq!(
            regreso_texto(&r),
            "5 terminales en 42 min sin ventana. Un agente terminó y otro te espera en kiosko-api."
        );
        // En el pie: el agente del panel 1 terminó, y del que espera no se sabe desde cuándo.
        let w = the_mock();
        let al_volver = |i: usize| AlVolver::de(&w.panes[i], w.away_secs);
        assert_eq!(al_volver(0).unwrap().termino, Some("claude".into()));
        assert_eq!(al_volver(1), None);
        assert_eq!(al_volver(3).unwrap().termino, None);
    }

    #[test]
    fn the_text_covers_every_case() {
        let r = |terminales: usize, secs: u64, terminaron: &[&str], esperan: &[&str]| Regreso {
            terminales,
            away: Duration::from_secs(secs),
            terminaron: terminaron.iter().map(|s| (*s).into()).collect(),
            esperan: esperan.iter().map(|s| (*s).into()).collect(),
        };
        for (got, want) in [
            (r(1, 5 * 60, &[], &[]), "1 terminal en 5 min sin ventana."),
            (
                r(3, 2 * 3600 + 5 * 60 + 30, &["claude"], &[]),
                "3 terminales en 2 h 5 min sin ventana. Un agente terminó.",
            ),
            (
                r(2, 3600 + 59, &[], &["api"]),
                "2 terminales en 1 h sin ventana. Un agente te espera en api.",
            ),
            (
                r(2, 59, &["claude", "codex"], &[]),
                "2 terminales en menos de un minuto sin ventana. Dos agentes terminaron.",
            ),
            (
                r(4, 600, &[], &["api", "web"]),
                "4 terminales en 10 min sin ventana. Dos agentes te esperan.",
            ),
            (
                r(4, 600, &[], &["api", "api"]),
                "4 terminales en 10 min sin ventana. Dos agentes te esperan en api.",
            ),
            (
                r(4, 600, &[], &[""]),
                "4 terminales en 10 min sin ventana. Un agente te espera.",
            ),
            (
                r(6, 600, &["a", "b", "c"], &["api", "web"]),
                "6 terminales en 10 min sin ventana. 3 agentes terminaron y otros dos te esperan.",
            ),
            (
                r(9, 600, &["a", "b"], &["x", "x", "x"]),
                "9 terminales en 10 min sin ventana. Dos agentes terminaron y otros 3 te esperan en x.",
            ),
        ] {
            assert_eq!(regreso_texto(&got), want);
        }
    }

    #[test]
    fn lines_break_only_between_words() {
        // Renglones de 10 letras de 1 px.
        assert_eq!(renglones("uno dos", 10.0, 1.0), ["uno dos"]);
        assert_eq!(renglones("uno dos tres", 10.0, 1.0), ["uno dos", "tres"]);
        // Nunca tras un guion: «kiosko-api» baja entera.
        assert_eq!(
            renglones("en kiosko-api.", 12.0, 1.0),
            ["en", "kiosko-api."]
        );
        // Una palabra más larga que el renglón se corta donde llega, como último recurso.
        assert_eq!(
            renglones("a abcdefghijklmnopqrstuvwxy z", 10.0, 1.0),
            ["a", "abcdefghij", "klmnopqrst", "uvwxy z"]
        );
        assert_eq!(renglones("", 10.0, 1.0), [""]);
    }

    #[test]
    fn nothing_to_say_no_notice() {
        // La primera app de un `tsuba-sesion`: aunque haya de todo, no estuvo fuera.
        let mut w = the_mock();
        w.away_secs = 0;
        assert_eq!(regreso(&w), None);
        assert_eq!(
            AlVolver::de(&w.panes[0], w.away_secs).unwrap().termino,
            None
        );
        // Fuera un rato, pero nadie escribió y nadie espera. El agente que ya había terminado antes de irte, sin
        // salida nueva, no cuenta.
        let w = Welcome {
            panes: vec![
                pane(1, "tsuba", Some("claude"), false, Some(RunState::Done)),
                pane(2, "nvim", Some("nvim"), false, None),
            ],
            ..the_mock()
        };
        assert_eq!(regreso(&w), None);
        assert_eq!(
            AlVolver::de(&w.panes[0], w.away_secs).unwrap().termino,
            None
        );
        // Una que salió con salida nueva tampoco: ya no está.
        let mut gone = pane(3, "tsuba", None, true, None);
        gone.exited = Some(1);
        let w = Welcome {
            panes: vec![gone],
            ..the_mock()
        };
        assert_eq!(regreso(&w), None);
        // En la app: sin aviso, sin marcas y sin nadie que haya terminado sin ti.
        let t = Recorder::new();
        let mut w = the_mock();
        w.away_secs = 0;
        let app = back(&t, w, None);
        assert!(app.aviso.is_none());
        assert!(app.nuevos.is_empty());
        assert!(app.al_volver.values().all(|v| v.termino.is_none()));
    }

    /// Dónde cae el ícono del aviso en `at`: a la izquierda tras el margen, centrado en su columna y en el alto.
    fn pulse_box(at: Rect) -> Rect {
        Rect {
            x: at.x + AVISO_PAD_X + (TIC - PULSE) / 2.0,
            y: at.y + (at.h - PULSE) / 2.0,
            w: PULSE,
            h: PULSE,
        }
    }

    /// Los px a `d` px fuera de `r`, por sus cuatro lados.
    fn ring(r: Rect, d: f32) -> Vec<(f32, f32)> {
        let (x0, y0, x1, y1) = (r.x - d, r.y - d, r.x + r.w + d, r.y + r.h + d);
        let mut out = Vec::new();
        for x in x0 as usize..=x1 as usize {
            out.push((x as f32, y0));
            out.push((x as f32, y1));
        }
        for y in y0 as usize..=y1 as usize {
            out.push((x0, y as f32));
            out.push((x1, y as f32));
        }
        out
    }

    #[test]
    fn the_notice_draws_without_a_box() {
        space_mono();
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        assert!(app.aviso_abierto());
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), WINDOW);
        let at = app.aviso_rect().expect("el aviso tiene lugar");
        // Abajo a la derecha, de 430 px, a 18 del borde y 12 arriba del pie.
        assert_eq!(at.w, AVISO_W);
        assert_eq!(at.x + at.w, WINDOW.width - AVISO_RIGHT);
        assert_eq!(at.y + at.h, app.chrome.footer.y - AVISO_ABOVE);
        let p = |x: f32, y: f32| px(&pixels, WINDOW.width, x, y);
        // La placa tiene su borde, y la prueba lo distingue del fondo.
        let edge = p(at.x, at.y + at.h / 2.0);
        assert!(!is(edge, FONDO_AVISO) && edge[0] > 60, "{edge:?}");
        // El ícono: tinta verde en su caja.
        let icon = pulse_box(at);
        let green = (icon.y as usize..(icon.y + icon.h) as usize)
            .flat_map(|y| (icon.x as usize..(icon.x + icon.w) as usize).map(move |x| (x, y)))
            .filter(|&(x, y)| is(p(x as f32, y as f32), GREEN))
            .count();
        assert!(green > 15, "{green} px verdes");
        // Sin recuadro: a 3 y a 4 px fuera de la caja del ícono, todo es el fondo de la placa.
        for d in [3.0, 4.0] {
            for (x, y) in ring(icon, d) {
                assert!(
                    is(p(x, y), FONDO_AVISO),
                    "({x}, {y}) a {d} px: {:?}",
                    p(x, y)
                );
            }
        }
        // El título y el texto, a la derecha del ícono. En Space Mono, tres renglones (el boceto, en una sans más
        // angosta, lo cabe en dos), y la carpeta entera en uno: nunca «kiosko-» y «api».
        let renglon = aviso_lines(&app.aviso.as_ref().unwrap().regreso, at.w);
        assert_eq!(renglon.len(), 3, "{renglon:?}");
        let at_api = renglon
            .iter()
            .position(|l| l.split(' ').any(|w| w == "kiosko-api."))
            .expect("«kiosko-api.» entera en un renglón");
        assert!(renglon.iter().all(|l| !l.ends_with('-')), "{renglon:?}");
        let lines = renglon.len() as f32;
        let block = copy_h(renglon.len());
        let copy_x = at.x + AVISO_PAD_X + TIC + TIC_GAP;
        let title_at = Point::new(copy_x, at.y + (at.h - block) / 2.0);
        let title = text(AVISO_TITLE)
            .font(UI_FONT)
            .size(AVISO_TITLE_SIZE)
            .line_height(LineHeight::Absolute(AVISO_TITLE_H.into()))
            .wrapping(Wrapping::None);
        assert!(drawn(
            &pixels,
            title,
            title_at,
            (aviso_room(at.w), AVISO_TITLE_H)
        ));
        // Los renglones que se calcularon son los que dibuja iced: el último tiene letras y debajo de él no hay
        // ninguna, hasta el borde de la placa.
        let lit = |y0: f32, y1: f32| {
            (y0 as usize..y1 as usize).any(|y| {
                (copy_x as usize..(at.x + at.w - AVISO_PAD_X) as usize)
                    .any(|x| p(x as f32, y as f32).into_iter().max().unwrap_or(0) > 120)
            })
        };
        let line_y = |i: f32| title_at.y + AVISO_TITLE_H + AVISO_TITLE_GAP + i * AVISO_LINE;
        let last = line_y(lines - 1.0);
        assert!(lit(last, last + AVISO_LINE), "el último renglón");
        assert!(!lit(last + AVISO_LINE, at.y + at.h - 1.0), "nada debajo");
        // Y iced dibuja ese renglón tal cual, con la carpeta entera.
        let api = text(renglon[at_api].clone())
            .font(UI_FONT)
            .size(AVISO_SIZE)
            .line_height(LineHeight::Absolute(AVISO_LINE.into()))
            .wrapping(Wrapping::None);
        assert!(drawn(
            &pixels,
            api,
            Point::new(copy_x, line_y(at_api as f32)),
            (aviso_room(at.w), AVISO_LINE)
        ));
        // Simétrico: el centro de la tinta del ícono cae en el centro del bloque de texto entero (título y renglones),
        // no en el del primer renglón.
        let inked: Vec<usize> = (icon.y as usize..(icon.y + icon.h) as usize)
            .filter(|&y| {
                (icon.x as usize..(icon.x + icon.w) as usize)
                    .any(|x| !is(p(x as f32, y as f32), FONDO_AVISO))
            })
            .collect();
        let (top, bottom) = (inked[0] as f32, *inked.last().unwrap() as f32 + 1.0);
        let center = (top + bottom) / 2.0;
        let block_center = title_at.y + block / 2.0;
        assert!(
            (center - block_center).abs() <= 1.5,
            "ícono {center} · texto {block_center}"
        );
    }

    #[test]
    fn the_return_notice_reads_in_a_light_theme() {
        use crate::header::tests::extremes;
        use crate::tema::contraste;

        space_mono();
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let claro = crate::tema::tests::tema("apple-light");
        let _hueso = crate::look::tests::poner(claro);
        let pixels = render(app.view(), WINDOW);
        let at = app.aviso_rect().expect("el aviso tiene lugar");
        // El título y los renglones: todo lo que va a la derecha del ícono, en dos zonas.
        let x = at.x + AVISO_PAD_X + TIC + TIC_GAP;
        let w = aviso_room(at.w);
        let lines = aviso_lines(&app.aviso.as_ref().unwrap().regreso, at.w).len();
        let y = at.y + (at.h - copy_h(lines)) / 2.0;
        let cuerpo = y + AVISO_TITLE_H + AVISO_TITLE_GAP;
        for (que, zona) in [
            ("el título", (x, y, w, AVISO_TITLE_H)),
            ("el texto", (x, cuerpo, w, lines as f32 * AVISO_LINE)),
        ] {
            let (letra, fondo) = extremes(&pixels, WINDOW.width, zona);
            assert!(is(fondo, claro.aviso), "{que}: {fondo:?}");
            let [letra, fondo] = [letra, fondo].map(|[r, g, b]| Color::from_rgb8(r, g, b));
            let k = contraste(letra, fondo);
            assert!(k >= 4.5, "{que}: {k}");
        }
    }

    #[test]
    fn the_notice_goes_with_a_click_esc_or_time() {
        use iced::keyboard::key::{Code, Named, Physical};
        use iced::keyboard::{self, Key, Modifiers};
        use tsuba_term::Cmd;

        let press = |key: Key, code: Code, text: Option<&str>| keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: text.map(Into::into),
            repeat: false,
        };
        let esc = || press(Key::Named(Named::Escape), Code::Escape, None);
        let keys = |app: &App, pane: PaneId| {
            app.sent
                .borrow()
                .iter()
                .filter(|(id, c)| *id == pane && matches!(c, Cmd::Key(_)))
                .count()
        };

        // Lo que se teclea sigue yendo al panel; Esc quita el aviso y no le llega.
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        let pane = app.focused.expect("panel con foco");
        let _ = app.update(Message::Key(press(
            Key::Character("a".into()),
            Code::KeyA,
            Some("a"),
        )));
        assert_eq!(keys(&app, pane), 1);
        assert!(app.aviso_abierto());
        let _ = app.update(Message::Key(esc()));
        assert!(!app.aviso_abierto());
        assert_eq!(keys(&app, pane), 1, "ese Esc no llegó al panel");
        // Se funde y se suelta.
        assert!(app.aviso_moving());
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert!(app.aviso.is_none());
        // Ya sin aviso, Esc va al panel.
        let _ = app.update(Message::Key(esc()));
        assert_eq!(keys(&app, pane), 2);

        // Con la hoja de ⌘Q abierta, Esc es de la hoja; el siguiente, del aviso.
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        app.layers.open(Layer::Salir, app.now);
        let _ = app.update(Message::Key(esc()));
        assert_eq!(app.layers.top(), None);
        assert!(app.aviso_abierto());
        let _ = app.update(Message::Key(esc()));
        assert!(!app.aviso_abierto());

        // Un clic en él lo quita, y no le llega al panel de debajo.
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        let mice = |app: &App| {
            app.sent
                .borrow()
                .iter()
                .filter(|(_, c)| matches!(c, Cmd::Mouse(_)))
                .count()
        };
        let at = app.aviso_rect().unwrap();
        click(&mut app, Point::new(at.x + at.w / 2.0, at.y + at.h / 2.0));
        assert!(!app.aviso_abierto());
        assert_eq!(mice(&app), 0);

        // Solo, a los 12 s; antes, no.
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        let since = app.now;
        app.aviso_vence(since + AVISO_FOR - Duration::from_millis(1));
        assert!(app.aviso_abierto());
        app.aviso_vence(since + AVISO_FOR);
        assert!(!app.aviso_abierto());
    }

    /// Si la ficha `i` de la vista lleva la marca «NUEVO»: su fondo hueso, a la derecha del texto.
    fn marked(app: &App, pixels: &[u8], i: usize) -> bool {
        use crate::header::{FICHA_PAD, Growth, PILL_H, PILL_Y, SLOT, SLOT_GAP, new_extra};
        let row = app.header_layout(&Growth::default());
        let right = row.xs[i] + row.widths[i] - FICHA_PAD - SLOT - SLOT_GAP;
        let left = right - (new_extra(app.ui_advance) - SLOT_GAP);
        let y = app.chrome.header.y + PILL_Y + PILL_H / 2.0;
        // El margen izquierdo de la marca, de arriba abajo, sin letras.
        (-4..=4).all(|dy| is(px(pixels, WINDOW.width, left + 2.0, y + dy as f32), INK))
    }

    #[test]
    fn new_marks_clear_when_seen() {
        space_mono();
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        // Escribieron sin app el 1 (la pestaña activa) y el 3 (cargo).
        assert_eq!(app.tab_marks(), [true, false, true, false]);
        let pixels = render(app.view(), WINDOW);
        assert!(
            marked(&app, &pixels, 0),
            "la activa también, como en el boceto"
        );
        assert!(!marked(&app, &pixels, 1));
        assert!(marked(&app, &pixels, 2));
        // La marca no tapa el texto: la ficha crece lo que mide.
        let still = app.header_layout(&crate::header::Growth::default());
        assert_eq!(still.texts[2], "cargo watch");
        // Sin el foco de la ventana, elegirla no es verla.
        let _ = app.update(Message::Window(iced::window::Event::Unfocused));
        let _ = app.update(Message::SelectTab(2));
        assert_eq!(app.tab_marks(), [true, false, true, false]);
        let _ = app.update(Message::Window(iced::window::Event::Focused));
        let _ = app.update(Message::SelectTab(0));
        // Volver a la primera con la ventana enfocada: la primera se ve, y la de cargo, que estaba al frente, también.
        assert_eq!(app.tab_marks(), [false, false, false, false]);
        let pixels = render(app.view(), WINDOW);
        assert!(!marked(&app, &pixels, 0) && !marked(&app, &pixels, 2));

        // Elegir una con la ventana enfocada le quita la suya, y deja la de la que no se ha visto.
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        let _ = app.update(Message::SelectTab(2));
        assert_eq!(app.tab_marks(), [false, false, false, false]);
        let mut w = the_mock();
        w.panes[1].news = true;
        let t = Recorder::new();
        let mut app = back(&t, w, Some(mock_layout()));
        assert_eq!(app.tab_marks(), [true, true, true, false]);
        let _ = app.update(Message::SelectTab(1));
        assert_eq!(app.tab_marks(), [false, false, true, false]);
    }

    #[test]
    fn the_active_mark_goes_with_the_notice() {
        space_mono();
        // Esc, un clic o los 12 s: con el aviso se va el «NUEVO» de la pestaña que se ve; el de cargo se queda.
        let esc = Message::Key(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            modified_key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        });
        for how in ["esc", "clic", "tiempo"] {
            let t = Recorder::new();
            let mut app = back(&t, the_mock(), Some(mock_layout()));
            assert_eq!(app.tab_marks(), [true, false, true, false], "{how}");
            match how {
                "esc" => _ = app.update(esc.clone()),
                "clic" => {
                    let at = app.aviso_rect().unwrap();
                    click(&mut app, Point::new(at.x + at.w / 2.0, at.y + at.h / 2.0));
                }
                _ => {
                    let since = app.now;
                    app.aviso_vence(since + AVISO_FOR);
                }
            }
            assert!(!app.aviso_abierto(), "{how}");
            assert_eq!(app.tab_marks(), [false, false, true, false], "{how}");
        }
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        let _ = app.update(esc);
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), WINDOW);
        assert!(!marked(&app, &pixels, 0) && marked(&app, &pixels, 2));

        // Sin aviso, la activa pierde su marca al volver. Hoy `regreso` siempre avisa si algún panel vivo escribió,
        // así que la app solo llega aquí sin marcas: se prueba el paso con el estado que deja `reattach` sin aviso.
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        app.aviso = None;
        app.active_seen();
        assert_eq!(app.tab_marks(), [false, false, true, false]);
    }

    #[test]
    fn the_footer_says_who_finished_while_away() {
        use crate::panel_proyecto::tests::{hay, textos};

        space_mono();
        let ve = |app: &App| hay(&textos(app), "Listo") && hay(&textos(app), "mientras no estabas");
        // Cuando el agente avisa otro estado, o ya no corre, el evento es viejo.
        let avisa = |event| FromSession::Events {
            pane: 1,
            events: vec![event],
        };
        let corre = |program: Option<&str>| FromSession::Where {
            pane: 1,
            program: program.map(Into::into),
            cwd: None,
            command: None,
        };
        for msg in [
            avisa(status(RunState::Working)),
            avisa(Event::ProgramStatusClear { id: String::new() }),
            avisa(Event::CommandEnd { exit: Some(0) }),
            // Volvió la shell.
            corre(None),
        ] {
            let t = Recorder::new();
            let mut app = back(&t, the_mock(), Some(mock_layout()));
            assert_eq!(app.al_volver[&1].termino, Some("claude".into()));
            assert_eq!(app.focused, Some(1));
            assert!(ve(&app));
            // Con la carpeta del panel, y sin el reloj.
            let vistos = textos(&app);
            assert!(hay(&vistos, "tsuba") && !hay(&vistos, &app.clock));
            // En otra pestaña no se ve: es del panel del agente.
            let _ = app.update(Message::SelectTab(1));
            assert!(!ve(&app) && hay(&textos(&app), &app.clock));
            let _ = app.update(Message::SelectTab(0));
            assert!(ve(&app));
            // El programa no viene en el saludo del `Recorder`.
            t.tell(&corre(Some("claude")));
            assert!(eventually(|| {
                let _ = app.update(Message::Wake);
                app.told[&1].1.is_some()
            }));
            assert!(ve(&app));
            t.tell(&msg);
            assert!(eventually(|| {
                let _ = app.update(Message::Wake);
                !app.al_volver.contains_key(&1)
            }));
            assert!(!ve(&app));
        }
    }

    #[test]
    fn what_came_back_lasts_while_the_plugin_sees_the_same() {
        let de = |id: &str, state, kind| Event::ProgramStatus {
            id: id.into(),
            app: "claude-code".into(),
            state,
            kind,
            progress: None,
            title: String::new(),
            message: String::new(),
        };
        let borra = |id: &str| Event::ProgramStatusClear { id: id.into() };
        use BlockedKind::{None as Nada, Permission, Question};
        let (espera, trabaja) = (RunState::Blocked, RunState::Working);
        for (event, sigue) in [
            (de("a/b", espera, Permission), true),
            (de("otro", espera, Permission), true),
            (de("a/b", espera, Question), false),
            (de("a/b", trabaja, Nada), false),
            (borra("otro"), false),
            (borra("a/b"), true),
            (borra(""), false),
            (borra("ot"), true),
            (Event::CommandEnd { exit: None }, false),
            (Event::Bell, true),
        ] {
            let mut v = AlVolver::de(
                &PaneInfo {
                    status: vec![de("x", trabaja, Nada), de("a/b", espera, Permission)],
                    ..pane(1, "tsuba", Some("claude"), true, None)
                },
                60,
            )
            .expect("trae un estado");
            // El último `ProgramStatus` dice qué id lo borra.
            assert!(v.sigue(&de("otro", espera, Permission)));
            assert_eq!(v.sigue(&event), sigue, "{event:?}");
        }
        // Lo que espera no cuenta si no espera.
        let info = PaneInfo {
            status: vec![de("a", trabaja, Permission)],
            ..pane(1, "tsuba", Some("claude"), true, None)
        };
        let mut v = AlVolver::de(&info, 60).expect("trae un estado");
        assert!(v.sigue(&de("a", trabaja, Nada)));
        assert!(!v.sigue(&borra("a")));
    }

    /// Lo que dice el pie del panel `id`, con el foco en él, de izquierda a derecha.
    fn pie_de(app: &mut App, id: PaneId) -> Vec<String> {
        let fila = app.visibles();
        let i = fila.iter().position(|&t| app.tabs[t].focus == id);
        let _ = app.update(Message::SelectTab(i.expect("su pestaña")));
        let y = app.chrome.footer.y;
        let textos = crate::panel_proyecto::tests::textos(app).into_iter();
        textos.filter(|(_, r)| r.y > y).map(|(s, _)| s).collect()
    }

    /// El plugin manda el evento de Claude en `id`, con `since` en `desde`.
    fn plugin_dice(
        app: &mut App,
        id: PaneId,
        dicho: (RunState, BlockedKind, &str),
        desde: SystemTime,
    ) {
        plugin_dice_de("claude", app, id, dicho, desde);
    }

    fn plugin_dice_de(
        agente: &str,
        app: &mut App,
        id: PaneId,
        (state, kind, text): (RunState, BlockedKind, &str),
        desde: SystemTime,
    ) {
        let evento = tsuba_plugin::Field::Event {
            state: Some(state),
            text: text.into(),
            time: "00:00".into(),
            button: "agent-panel".into(),
            agent: agente.into(),
            since: Some(
                desde
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap()
                    .as_secs(),
            ),
            kind,
        };
        let pane = app.pane_ref(id);
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Status {
                pane,
                fields: vec![evento],
            },
        ));
    }

    #[test]
    fn nobody_invents_an_hour_on_return() {
        use BlockedKind::{None as Nada, Permission, Question};

        use crate::acomodo::{NodoGuardado, TabGuardada};
        space_mono();
        let claude = |id, news, state| pane(id, "tsuba", Some("claude"), news, Some(state));
        let welcome = || Welcome {
            panes: vec![
                claude(1, true, RunState::Done),
                claude(2, true, RunState::Done),
                // Ya había terminado cuando te fuiste.
                claude(3, false, RunState::Done),
                claude(4, true, RunState::Working),
                claude(5, true, RunState::Blocked),
            ],
            ..the_mock()
        };
        // Cada panel, en su pestaña.
        let pestana = |id| TabGuardada {
            name: None,
            root: NodoGuardado::Leaf(id),
            focus: id,
            proyecto: Some(crate::proyecto::ProyectoId::Sueltas),
            rama: None,
            lados: std::collections::BTreeMap::new(),
        };
        let pestanas = || Acomodo {
            tabs: (1..=5).map(pestana).collect(),
            ..mock_layout()
        };
        let listo = (RunState::Done, Nada, "Listo");
        let trabaja = (RunState::Working, Nada, "Trabajando");
        let pide = (RunState::Blocked, Permission, "Pide permiso");
        let t = Recorder::new();
        let mut app = back(&t, welcome(), Some(pestanas()));
        // El plugin cuenta desde que la app le reenvió el estado.
        let ahora = app.hora;
        for (id, dicho) in [(1, listo), (2, listo), (3, listo), (4, trabaja), (5, pide)] {
            plugin_dice(&mut app, id, dicho, ahora);
        }
        let sin_hora = |app: &mut App| {
            for (id, dice) in [
                (1, &["Listo", "mientras no estabas"][..]),
                (2, &["Listo", "mientras no estabas"]),
                (3, &["Listo"]),
                (4, &["Trabajando"]),
                (5, &["Pide permiso"]),
            ] {
                assert_eq!(pie_de(app, id), [&["tsuba"], dice].concat(), "{id}");
            }
        };
        sin_hora(&mut app);
        // Lo mismo en los renglones del panel de su proyecto.
        let agentes: Vec<_> = app
            .agentes_de(&crate::proyecto::ProyectoId::Sueltas)
            .into_iter()
            .map(|a| (a.pane, a.dice.into_owned(), a.cuando.into_owned(), a.since))
            .collect();
        let sin = |id, dice: &str| (id, dice.to_owned(), String::new(), None);
        assert_eq!(agentes, [sin(5, "Pide permiso"), sin(4, "Trabajando")]);

        // Un estado repetido no mueve el `since` del plugin: sigue sin saberse.
        let avisa = |app: &mut App, id, event: Event| {
            let visto = format!("{event:?}");
            t.tell(&FromSession::Events {
                pane: id,
                events: vec![event, Event::Title(visto.clone())],
            });
            assert!(eventually(|| {
                let _ = app.update(Message::Wake);
                app.panes[&id]
                    .title
                    .as_ref()
                    .is_some_and(|t| t.text == visto)
            }));
        };
        let estados = [
            RunState::Done,
            RunState::Done,
            RunState::Done,
            RunState::Working,
            RunState::Blocked,
        ];
        for (id, state) in (1..).zip(estados) {
            avisa(&mut app, id, status(state));
        }
        sin_hora(&mut app);

        // Otro estado, u otra cosa que espera, sí se sabe desde cuándo.
        let hace = |min: u64| ahora - Duration::from_secs(60 * min);
        for id in [1, 3] {
            avisa(&mut app, id, status(RunState::Working));
            plugin_dice(&mut app, id, trabaja, hace(3));
            assert_eq!(pie_de(&mut app, id), ["tsuba", "Trabajando", "3 min"]);
        }
        avisa(&mut app, 4, status(RunState::Done));
        plugin_dice(&mut app, 4, listo, hace(2));
        let hora = crate::status::clock(hace(2));
        assert_eq!(pie_de(&mut app, 4), ["tsuba", "Listo", &hora]);
        let mut pregunta = status(RunState::Blocked);
        if let Event::ProgramStatus { kind, .. } = &mut pregunta {
            *kind = Question;
        }
        avisa(&mut app, 5, pregunta);
        let espera = (RunState::Blocked, Question, "Espera tu respuesta");
        plugin_dice(&mut app, 5, espera, hace(1));
        assert_eq!(
            pie_de(&mut app, 5),
            ["tsuba", "Espera tu respuesta", "hace 1 min"]
        );
        // Y si vuelve al estado con el que volvió, también.
        avisa(&mut app, 1, status(RunState::Done));
        plugin_dice(&mut app, 1, listo, hace(2));
        assert_eq!(pie_de(&mut app, 1), ["tsuba", "Listo", &hora]);

        // Lo que el plugin sabe por el hook, sin que Claude diga otro estado, tiene su hora; al contestar, vuelve lo
        // que no la tiene.
        let t = Recorder::new();
        let mut app = back(&t, welcome(), Some(pestanas()));
        plugin_dice(&mut app, 4, pide, hace(2));
        assert_eq!(pie_de(&mut app, 4), ["tsuba", "Pide permiso", "hace 2 min"]);
        plugin_dice(&mut app, 4, trabaja, ahora);
        assert_eq!(pie_de(&mut app, 4), ["tsuba", "Trabajando"]);
    }

    #[test]
    fn codex_does_not_inherit_what_a_dead_claude_said() {
        // Con un `tsuba-sesion` de verdad: Claude terminó, murió sin limpiar, y Codex (que no manda OSC 7501) corre
        // después en ese panel y sigue escribiendo mientras no estás.
        space_mono();
        let t = Fixture::new();
        let (before, _) = t.session();
        let claude = r#"printf "\033]7501;state=done:app=claude-code\007"; read x"#;
        let codex = "while :; do echo turno; sleep 0.05; done";
        let script = format!("set -m; sh -c '{claude}'; read x; sh -c '{codex}'");
        let pane = before.spawn(sh(1, &script));
        let sigue = || pane.send(tsuba_term::Cmd::Input(b"\n".to_vec()));
        let mut dicho = Vec::new();
        assert!(eventually(|| {
            dicho.extend(pane.try_events());
            pane.busy().is_some()
                && dicho
                    .iter()
                    .any(|e| matches!(e, Event::ProgramStatus { .. }))
        }));
        sigue();
        assert!(eventually(|| pane.busy().is_none()));
        sigue();
        assert!(eventually(|| pane.busy().is_some()));
        before.detach();
        drop((pane, before));
        let mut vuelta = None;
        assert!(eventually(|| {
            let (session, w) = t.next_session();
            let escribio = w.panes[0].news;
            if escribio {
                vuelta = Some((session, w));
            }
            escribio
        }));
        let (session, mut w) = vuelta.unwrap();
        w.away_secs = 42 * 60;
        let mut app = returned(session, w, None);
        let listo = (RunState::Done, BlockedKind::None, "Listo");
        let fin = app.hora - Duration::from_secs(2 * 60);
        plugin_dice_de("codex", &mut app, 1, listo, fin);
        let pie = pie_de(&mut app, 1);
        assert!(
            pie.ends_with(&["Listo".into(), crate::status::clock(fin)]),
            "{pie:?}"
        );
    }

    #[test]
    fn codex_after_coming_back_tells_its_own_hour() {
        // Un `claude -p …` terminó mientras no estabas; al volver, en ese panel se abre Codex.
        space_mono();
        let t = Recorder::new();
        let w = Welcome {
            panes: vec![pane(1, "tsuba", None, true, Some(RunState::Done))],
            ..the_mock()
        };
        let mut app = back(&t, w, None);
        assert_eq!(
            pie_de(&mut app, 1),
            ["tsuba", "Listo", "mientras no estabas"]
        );
        t.tell(&FromSession::Where {
            pane: 1,
            program: Some("codex".into()),
            cwd: None,
            command: None,
        });
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            app.told[&1].1.is_some()
        }));
        let listo = (RunState::Done, BlockedKind::None, "Listo");
        let fin = app.hora - Duration::from_secs(2 * 60);
        plugin_dice_de("codex", &mut app, 1, listo, fin);
        assert_eq!(
            pie_de(&mut app, 1),
            ["tsuba", "Listo", &crate::status::clock(fin)]
        );
    }

    /// Dibuja la app al volver como en el boceto (el aviso, las fichas con «NUEVO» y el evento del pie) y la guarda en
    /// PNG en `TSUBA_AVISO_PNG`: `TSUBA_AVISO_PNG=aviso.png cargo test -p tsuba paints_the_return -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_return() {
        let out = std::env::var("TSUBA_AVISO_PNG").expect("falta TSUBA_AVISO_PNG");
        space_mono();
        let t = Recorder::new();
        let mut app = back(&t, the_mock(), Some(mock_layout()));
        for (pane, state) in [(1, RunState::Done), (4, RunState::Blocked)] {
            let _ = app.update(Message::Plugin(
                "agentes".into(),
                FromPlugin::Badge {
                    pane: app.pane_ref(pane),
                    state: Some(state),
                },
            ));
        }
        let _ = app.update(Message::Frame(app.now + LENTO));
        let pixels = render(app.view(), WINDOW);
        ::image::save_buffer(
            out,
            &pixels,
            WINDOW.width as u32,
            WINDOW.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    fn each_state_word_reads_its_role() {
        let t = crate::look::tests::roles_distintos();
        let _hueso = crate::look::tests::poner(t);
        assert_eq!(state_label(RunState::Working).1, t.trabajando_texto);
        assert_eq!(state_label(RunState::Error).1, t.peligro);
    }
}
