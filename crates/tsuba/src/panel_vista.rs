//! Lo que se dibuja del panel del proyecto: el resumen que se asoma junto a la cara de un proyecto en el riel
//! (`.pp.peek` de `panel-proyecto-v2.html`) y el panel fijo, la capa `Layer::Proyecto` (`.pp` de
//! `barra-panel-markdown.html`). Los dos van sobre `look::alzado`.
//!
//! El panel fijo lleva un encabezado que no se desplaza, con la cara del proyecto, su nombre, su ruta y su grabado
//! (`grabados.rs`), y debajo sus secciones: los agentes que piden algo o trabajan, los worktrees, las de los
//! plugins, la Mesa y los comandos. Mide lo que mide su contenido y, si no cabe, lo de abajo se desplaza. Cada
//! sección es una lista de `Bloque` en su propia columna: el mismo que dibuja (`Bloque::vista`) dice cuánto mide
//! (`Bloque::alto`), y de ahí sale `App::panel_rect`.
//!
//! El resumen es un dossier (`dossier.rs`): el rótulo «kanji · PROYECTO», el nombre, el lema y sus renglones
//! «etiqueta · línea · valor», con el kanji apenas visible detrás y el grabado arriba, como en el panel fijo. Lo que se
//! sabe de cada proyecto y cómo cambia está en `panel_proyecto.rs`.

use std::borrow::Cow;

use iced::border::Radius;
use iced::widget::canvas::{self, Frame, Geometry, Path};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Column, Row as Fila, canvas as canvas_widget, column, container, mouse_area, opaque, pin, row,
    scrollable, space, stack, text, text_input,
};
use iced::{
    Border, Center, Color, Element, Fill, Font, Padding, Point, Rectangle, Renderer, Shadow, Size,
    Theme, Vector, mouse,
};
use tsuba_plugin::{Row, RunState, Slot, Tone};
use unicode_segmentation::UnicodeSegmentation;

use crate::agente_dibujo::{self, dibujo};
use crate::app::{App, Message, Seccion};
use crate::cajon::{aqui, campo_estilo, nombre_wt};
use crate::caras;
use crate::chrome::INSET;
use crate::dossier::{
    LABEL, ROTULO, ROW_H, SEC_BOTTOM, SEC_LABEL, SEC_LABEL_H, SEC_TOP, VALOR, VALOR_H,
    con_halo_fuerte, con_halo_heredado, cortados, desvanece_redondo, fantasma, fila, lamina, linea,
    raya, rotulo, seccion, valor_con_tono,
};
use crate::finder::pane_detail;
use crate::font::{self, ancho as medido};
use crate::grabados::Grabado;
use crate::header::{MIN_CELLS, cells, cortar, text_width};
use crate::icons::icon;
use crate::idioma::t;
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{
    self, DISPLAY_FONT, LEMA_FONT, TEXT_BOLD, TEXT_FONT, UI_FONT, UI_SIZE, fade, sobre,
};
use crate::mesa::faltan;
use crate::panel_proyecto::{RAMA, agentes, leido};
use crate::proyecto::{ProyectoId, Worktree};
use crate::rail::{cara_de, cara_rect};
use crate::sheet_spec::{MAX_CELL, MAX_CELLS, MAX_CHARS, cut, row_h, section_row, tone};
use crate::tema::legible;
use crate::tocable::{self, ENCOGE, Estilo, FLECHA_HUECO, FONDO_PRESION, Tocable};

/// El ancho del panel fijo y el del resumen (boceto `.pp`, `.pp.peek`), si caben.
const W: f32 = 560.0;
const PEEK_W: f32 = 400.0;
/// Del borde del riel al del panel y lo que el panel deja a la derecha de la ventana (los 78 px de `calc(100% − 78px)`
/// del boceto son esos dos márgenes y el riel). A la izquierda es la mitad del margen del cuerpo y no los 12 de
/// `.pp { left }`: el mismo borde que la capa partida (`App::partida_rect`).
const LEFT: f32 = INSET / 2.0;
const RIGHT: f32 = 12.0;
/// Los márgenes de lo de adentro del resumen (boceto `.izq`) y lo más que mide un renglón suyo (`.data { max-width }`).
const PEEK_PAD: Padding = Padding {
    top: 22.0,
    right: 28.0,
    bottom: 0.0,
    left: 32.0,
};
const PEEK_RENGLON: f32 = 300.0;

/// Lo que deja el rótulo (`dossier::ROTULO`) antes del nombre.
const PEEK_ROTULO_GAP: f32 = 12.0;
/// El nombre del resumen, en su renglón de 0.95.
const PEEK_NOMBRE: f32 = 40.0;
const NOMBRE_LINE: f32 = 0.95;
/// El lema (`.lema`): su letra, su renglón y lo que deja tras el nombre.
const PEEK_LEMA: [f32; 3] = [15.0, 20.0, 6.0];
/// El pie del resumen (`.pista`: 14 px antes de su raya, 12 arriba y abajo de su letra de 10.5).
const PISTA_TOP: f32 = 14.0;
const PISTA_PAD: f32 = 12.0;
/// El grabado del resumen, arriba de su raya como en el encabezado del panel fijo: su alto y a cuánto va del borde
/// derecho.
const PEEK_ARTE: [f32; 2] = [250.0, 24.0];
/// El kanji del resumen (`.bk`): su x, su y desde la raya (su tinta empieza ahí, para no cruzarse con el grabado) y su
/// tamaño.
const PEEK_BK: [f32; 3] = [30.0, -6.0, 190.0];
/// La sombra del resumen (`0 30px 60px -24px rgba(0, 0, 0, 0.95)`; iced no tiene el `-24px`).
const PEEK_SOMBRA: Shadow = Shadow {
    color: Color {
        a: 0.95,
        ..Color::BLACK
    },
    offset: Vector::new(0.0, 30.0),
    blur_radius: 36.0,
};

/// La del panel fijo, parecida a la del boceto (`0 16px 32px -14px #000`), que iced no puede encoger, y sus esquinas.
const SOMBRA: Shadow = Shadow {
    color: Color {
        a: 0.6,
        ..Color::BLACK
    },
    offset: Vector::new(0.0, 6.0),
    blur_radius: 24.0,
};
const RADIO: f32 = 10.0;
/// El encabezado (`.cabeza`), con su raya de abajo, y de la orilla del panel a sus textos y a los de cada sección.
const CABEZA: f32 = 120.0;
const MARGEN: f32 = 24.0;
/// La cara (`.cara`), lo que la separa del borde de abajo y del nombre, y lo que va entre el nombre y la ruta.
const CARA: f32 = 56.0;
const CARA_ABAJO: f32 = 32.0;
const CARA_GAP: f32 = 16.0;
const NOMBRE: f32 = 38.0;
const RUTA: f32 = 12.0;
const RUTA_TOP: f32 = 6.0;
/// «Esc» (`.cerrar`): a 12 px de la esquina, su letra y su margen.
const ESC_AT: f32 = 12.0;
const ESC: f32 = 11.0;
const ESC_PAD: [f32; 2] = [6.0, 9.0];
/// El grabado del encabezado (`.cabeza img`): su alto, a cuánto va del borde derecho y qué tanto se ve.
const ARTE: f32 = 310.0;
const ARTE_DERECHA: f32 = 44.0;
const ARTE_ALPHA: f32 = 0.75;
/// Hasta dónde entra el nombre en el grabado, en fracción de su ancho: la orilla, que va desvanecida.
const ARTE_ORILLA: f32 = 0.15;
/// Lo que se desplaza (`.cuerpo`): su id y lo que deja arriba y abajo.
pub(crate) const CUERPO: &str = "tsuba.panel.cuerpo";
const CUERPO_TOP: f32 = 8.0;
const CUERPO_BOTTOM: f32 = 22.0;
/// Antes de la primera sección y antes de las demás.
const PRIMERA: f32 = 10.0;
const ENTRE: f32 = 20.0;
/// El título de una sección (`h4`): su letra y el alto de su línea, y lo que deja abajo; lo que va entre las letras de
/// dos acciones y entre una y su ícono. La caja de una acción pasa `R_RADIO` de lo suyo a cada lado, y se lo come a
/// `ACCION_GAP` y al margen derecho: las letras van donde irían sin caja.
const TITULO: [f32; 2] = [13.5, 19.0];
const TITULO_BOTTOM: f32 = 4.0;
const ACCION_GAP: f32 = 18.0;
const ACCION_ICONO_GAP: f32 = 5.0;
/// Un renglón (`.r`): su alto, lo que su fondo pasa del margen a cada lado, sus esquinas, lo que va entre sus partes
/// y lo que además deja antes de su nota (`.e`).
const R_H: f32 = 30.0;
const R_PAD: f32 = 10.0;
const R_RADIO: f32 = 6.0;
const R_GAP: f32 = 10.0;
const R_NOTA: f32 = 16.0;
/// La letra de un renglón y la de su nota, que es también la de las acciones y la del encabezado de una tabla, con el
/// alto de su línea.
const LETRA: [f32; 2] = [12.5, 16.0];
const NOTA: [f32; 2] = [11.5, 16.0];
const ICONO: f32 = 14.0;
/// El fondo del agente que pide permiso (`.r.pide`): ámbar a esto.
const PIDE: f32 = 0.12;
/// La pastilla «aquí» (`.aqui`): su letra y el alto de su línea, su margen y sus esquinas.
const AQUI: [f32; 2] = [11.0, 12.0];
const AQUI_PAD: [f32; 2] = [3.0, 7.0];
const AQUI_RADIO: f32 = 8.0;
/// Una línea que dice qué pasa (`.nada`): su letra y su renglón.
const NADA: f32 = 13.5;
const NADA_H: f32 = 20.0;
/// La tabla: el alto de su encabezado y el de una fila, con su raya.
const TH_H: f32 = 27.0;
const TD_H: f32 = 30.0;
/// Lo más que se lee, en letras, de un texto de fuera que va en un renglón y de uno que va a su derecha; y cuántos
/// renglones de una sección.
const MAX_TEXTO: usize = 120;
const MAX_NOTA: usize = 40;
const MAX_RENGLONES: usize = 40;

const PROYECTO: &str = "PROYECTO";
const TIP: &str = "CLIC PARA FIJARLO";
const ESC_TEXT: &str = "Esc";
/// Lo que va al final de un renglón que abre algo: no se traduce.
const FLECHA: &str = "›";
const LEYENDO: &str = "…";
const RAMA_LABEL: &str = "RAMA";
const AGENTES_LABEL: &str = "AGENTES";

/// «1 pide permiso», «2 trabajando», «1 con error», «1 terminó»: el renglón «Agentes» del resumen.
fn agentes_texto(estado: RunState, n: usize) -> String {
    let (uno, varios) = match estado {
        RunState::Blocked => ("pide permiso", "piden permiso"),
        RunState::Working | RunState::Idle => ("trabajando", "trabajando"),
        RunState::Error => ("con error", "con error"),
        RunState::Done => ("terminó", "terminaron"),
    };
    format!("{n} {}", if n == 1 { uno } else { varios })
}

/// «limpio», «1 cambio», «3 cambios»; nada si git falló.
pub(crate) fn cambios_texto(n: Option<u32>) -> Option<String> {
    match n? {
        0 => Some("limpio".into()),
        1 => Some("1 cambio".into()),
        n => Some(format!("{n} cambios")),
    }
}

/// La frase del lema de `id`, si tiene; su kanji va en el rótulo.
fn frase(app: &App, id: &ProyectoId) -> Option<String> {
    let f = app
        .proyectos
        .todos
        .iter()
        .find(|p| &p.id == id)?
        .lema
        .as_ref()?
        .frase
        .trim();
    (!f.is_empty()).then(|| f.to_owned())
}

/// El kanji de `id`: el de su lema o, sin él, el de su cara, si es un kanji.
fn kanji(app: &App, id: &ProyectoId) -> Option<char> {
    app.proyectos
        .todos
        .iter()
        .find(|p| &p.id == id)
        .and_then(|p| p.lema.as_ref()?.kanji)
        .or(cara_de(app, id).kanji)
}

/// «鍔 · PROYECTO», o solo «PROYECTO» si no tiene kanji.
fn rotulo_de(app: &App, id: &ProyectoId) -> String {
    kanji(app, id).map_or_else(|| PROYECTO.to_owned(), |k| format!("{k} · {PROYECTO}"))
}

/// Las secciones de los plugins para `id` en `slot`, en el orden en que llegaron.
fn secciones<'a>(app: &'a App, id: &ProyectoId, slot: Slot) -> impl Iterator<Item = &'a Seccion> {
    let lista = match id {
        ProyectoId::Repo(root) => app.secciones.get(root).map(Vec::as_slice),
        ProyectoId::Sueltas => None,
    };
    lista
        .unwrap_or_default()
        .iter()
        .filter(move |s| s.slot == slot)
}

/// Lo que mide a lo ancho, en px, `s` en la letra de la interfaz a `size`.
fn ancho_de(app: &App, s: &str, size: f32) -> f32 {
    text_width(cells(s), app.ui_advance * size / UI_SIZE)
}

/// Dónde va el resumen o el panel en x: junto al riel.
fn left(app: &App) -> f32 {
    app.chrome.rail.x + app.chrome.rail.w + LEFT
}

/// El ancho del resumen o del panel: `max`, o lo que deje la ventana.
fn ancho(app: &App, max: f32) -> f32 {
    max.min(app.window.width - left(app) - RIGHT).max(0.0)
}

/// Dónde empieza el resumen de `id`, en y: a la altura de su cara en el riel o, si no se ve, arriba del cuerpo.
pub fn arriba(app: &App, id: &ProyectoId) -> f32 {
    cara_rect(app, id).map_or(app.body().y, |r| r.y)
}

/// Lo que mide en alto algo de `h` en y desde `top`, sin salir del cuerpo: si no cabe abajo, sube; si no cabe entero,
/// se queda arriba del cuerpo y mide el cuerpo.
fn acomodado(app: &App, top: f32, w: f32, h: f32) -> Rect {
    let body = app.body();
    let bottom = body.y + body.h;
    let h = h.min(bottom - body.y).max(0.0);
    Rect {
        x: left(app),
        y: top.min(bottom - h).max(body.y),
        w,
        h,
    }
}

/// El nombre del resumen en `room` px: a `PEEK_NOMBRE` y, si no cabe, cortado con «…».
fn peek_nombre_en(nombre: &str, room: f32) -> String {
    cortado(nombre, PEEK_NOMBRE, room)
}

/// `nombre` en Fraunces a `size` si cabe en `room`; si no, sus primeros clusters con «…», los más que quepan medidos.
pub(crate) fn cortado(nombre: &str, size: f32, room: f32) -> String {
    let cabe = |t: &str| medido(t, DISPLAY_FONT, size) <= room;
    if cabe(nombre) {
        return nombre.to_owned();
    }
    // Dónde termina cada cluster, y el nombre hasta el `n`-ésimo con «…».
    let fines: Vec<usize> = nombre
        .grapheme_indices(true)
        .map(|(at, g)| at + g.len())
        .collect();
    let con = |n: usize| format!("{}…", &nombre[..n.checked_sub(1).map_or(0, |i| fines[i])]);
    // Cuántos caben antes de «…», por bisección: el ancho crece con cada cluster.
    let (mut bajo, mut alto) = (0, fines.len());
    while bajo < alto {
        let n = (bajo + alto).div_ceil(2);
        if cabe(&con(n)) {
            bajo = n;
        } else {
            alto = n - 1;
        }
    }
    con(bajo)
}

/// El renglón de un texto de `size` px con renglón de `NOMBRE_LINE`.
fn nombre_h(size: f32) -> f32 {
    (size * NOMBRE_LINE).round()
}

/// Los renglones del resumen de `id`: la rama del checkout principal y si está limpio («…» mientras se lee), los
/// agentes si hay, y el `summary` de cada sección de plugin, primero las de en medio y luego las de abajo, como en el
/// boceto (Rama, Agentes, GitHub, Hoy): `(etiqueta, valor, tono)`. Solo los usa el resumen.
fn renglones(app: &App, id: &ProyectoId, room: f32) -> Vec<(String, String, Option<Tone>)> {
    let mut renglones = Vec::new();
    let valor = match leido(app, id).map(|l| l.worktrees.first()) {
        None => Some(LEYENDO.to_owned()),
        Some(None) => None,
        Some(Some((w, n))) => {
            let resto = cambios_texto(*n).map_or_else(String::new, |c| format!(" · {c}"));
            let advance = app.ui_advance * VALOR / UI_SIZE;
            let cabe = room - text_width(cells(&resto), advance);
            Some(format!("{}{resto}", cortar(&nombre_wt(w), advance, cabe)))
        }
    };
    if let Some(valor) = valor {
        renglones.push((RAMA_LABEL.to_owned(), valor, None));
    }
    if let Some((estado, n)) = agentes(app, id) {
        let t = (estado == RunState::Blocked).then_some(Tone::Amber);
        renglones.push((AGENTES_LABEL.to_owned(), agentes_texto(estado, n), t));
    }
    for slot in [Slot::Middle, Slot::Bottom] {
        for s in secciones(app, id, slot) {
            if let Some(summary) = &s.summary {
                renglones.push((
                    summary.text.to_uppercase(),
                    summary.note.clone(),
                    Some(summary.tone.clone()),
                ));
            }
        }
    }
    renglones
}

/// Lo que mide el resumen de `id` por dentro hasta su raya: el rótulo, el nombre y el lema.
fn resumen_cabeza_h(app: &App, id: &ProyectoId) -> f32 {
    let lema = frase(app, id).map_or(0.0, |_| PEEK_LEMA[2] + PEEK_LEMA[1]);
    PEEK_PAD.top
        + ROTULO
        + PEEK_ROTULO_GAP
        + nombre_h(PEEK_NOMBRE)
        + lema
        + SEC_TOP
        + SEC_LABEL_H / 2.0
}

/// Lo que mide el resumen de `id`: su borde, lo de arriba de la raya, los renglones y el pie.
fn resumen_h(app: &App, id: &ProyectoId) -> f32 {
    let n = renglones(app, id, PEEK_RENGLON).len() as f32;
    2.0 + resumen_cabeza_h(app, id)
        + SEC_LABEL_H / 2.0
        + SEC_BOTTOM
        + n * ROW_H
        + PISTA_TOP
        + 1.0
        + 2.0 * PISTA_PAD
        + SEC_LABEL_H
}

/// El botón «Esc» del panel en `at`: arriba a la derecha, dentro de su borde.
pub(crate) fn esc_rect(app: &App, at: Rect) -> Rect {
    let [y, x] = ESC_PAD;
    let w = ancho_de(app, ESC_TEXT, ESC) + 2.0 * x;
    Rect {
        x: at.x + at.w - 1.0 - ESC_AT - w,
        y: at.y + 1.0 + ESC_AT,
        w,
        h: ESC + 2.0 * y,
    }
}

impl App {
    /// El resumen de `id` en px lógicos de la ventana.
    pub(crate) fn resumen_rect(&self, id: &ProyectoId) -> Rect {
        acomodado(
            self,
            arriba(self, id),
            ancho(self, PEEK_W),
            resumen_h(self, id),
        )
    }

    /// El panel fijo de `id` en px lógicos de la ventana: junto al riel, desde arriba del cuerpo. Mide lo que su
    /// encabezado y sus bloques, o el cuerpo si no caben.
    pub(crate) fn panel_rect(&self, id: &ProyectoId) -> Rect {
        self.rect_con(&bloques(self, id, adentro(ancho(self, W))))
    }

    /// El del panel con estas secciones.
    fn rect_con(&self, secciones: &[Vec<Bloque<'_>>]) -> Rect {
        let body = self.body();
        let alto: f32 = secciones.iter().flatten().map(Bloque::alto).sum();
        let h = 2.0 + CABEZA + CUERPO_TOP + alto + CUERPO_BOTTOM;
        Rect {
            x: left(self),
            y: body.y,
            w: ancho(self, W),
            h: h.min(body.h),
        }
    }
}

/// El ancho de los textos de un panel de `w`: sin su borde ni sus márgenes.
fn adentro(w: f32) -> f32 {
    (w - 2.0 - 2.0 * MARGEN).max(0.0)
}

/// El fondo del resumen (`.pp.peek`): `look::alzado` con el borde de la placa, opaco (`look::filo`), y su sombra.
pub(crate) fn placa_estilo(alpha: f32) -> container::Style {
    container::Style {
        background: Some(fade(look::alzado(), alpha).into()),
        border: borde(fade(look::filo(), alpha)),
        shadow: sombra(PEEK_SOMBRA, alpha),
        ..container::Style::default()
    }
}

/// El del panel fijo: el mismo, con sus esquinas y su sombra.
fn panel_estilo(alpha: f32) -> container::Style {
    let placa = placa_estilo(alpha);
    container::Style {
        border: placa.border.rounded(RADIO),
        shadow: sombra(SOMBRA, alpha),
        ..placa
    }
}

fn sombra(s: Shadow, alpha: f32) -> Shadow {
    Shadow {
        color: fade(s.color, alpha),
        ..s
    }
}

/// El resumen de `id` desde `top` (boceto `.pp.peek`): el rótulo, el nombre, el lema, sus renglones y el pie
/// «CLIC PARA FIJARLO», con el grabado tenue a la derecha. Un clic en él fija el panel; se queda con los clics que caen
/// en él.
pub fn resumen<'a>(app: &'a App, id: &ProyectoId, top: f32) -> Element<'a, Message> {
    let at = acomodado(app, top, ancho(app, PEEK_W), resumen_h(app, id));
    let inner = Size::new((at.w - 2.0).max(0.0), (at.h - 2.0).max(0.0));
    let room = PEEK_RENGLON.min(inner.width - PEEK_PAD.left - PEEK_PAD.right);
    let nombre_room = (inner.width - PEEK_PAD.left - PEEK_PAD.right).max(0.0);
    let mut izq = column![
        rotulo(rotulo_de(app, id), 1.0),
        space().height(PEEK_ROTULO_GAP),
        linea(
            peek_nombre_en(&app.proyectos.nombre(id), nombre_room),
            DISPLAY_FONT,
            PEEK_NOMBRE,
            nombre_h(PEEK_NOMBRE),
            look::tinta(),
            1.0
        ),
    ];
    if let Some(f) = frase(app, id) {
        izq = izq.push(space().height(PEEK_LEMA[2])).push(linea(
            f,
            LEMA_FONT,
            PEEK_LEMA[0],
            PEEK_LEMA[1],
            look::suave(),
            1.0,
        ));
    }
    izq = izq.push(seccion(String::new(), 1.0));
    for (label, valor, t) in renglones(app, id, room) {
        izq = izq.push(dato_fila(app, label, valor, t, room, 1.0));
    }
    let pista = container(linea(
        TIP,
        UI_FONT,
        SEC_LABEL,
        SEC_LABEL_H,
        look::tenue(),
        1.0,
    ))
    .padding(Padding {
        top: PISTA_PAD,
        bottom: PISTA_PAD,
        left: PEEK_PAD.left,
        right: PEEK_PAD.right,
    });
    let contenido = column![
        container(izq).padding(PEEK_PAD).width(Fill),
        space().height(PISTA_TOP),
        raya(Fill, 1.0, fade(look::linea_suave(), 1.0)),
        pista,
    ];
    let g = app.proyectos.grabado(id);
    let cabeza = Size::new(inner.width, resumen_cabeza_h(app, id));
    let [x, y, size] = PEEK_BK;
    let hoja = container(
        stack![
            grabado_de_cabeza(g, arte_en(g, cabeza, PEEK_ARTE), cabeza, 1.0),
            fantasma(kanji(app, id), [x, cabeza.height + y, size], 1.0),
            contenido,
        ]
        .width(inner.width)
        .height(inner.height),
    )
    .padding(1)
    .width(at.w)
    .height(at.h)
    .clip(true)
    .style(|_| placa_estilo(1.0));
    let fijar = mouse_area(hoja)
        .on_press(Message::FijarProyecto(id.clone()))
        .on_exit(Message::DejarDeAsomar)
        .interaction(mouse::Interaction::Pointer);
    pin(opaque(fijar)).position(Point::new(at.x, at.y)).into()
}

/// El panel fijo de `id`, fundido con `alpha` (boceto `.pp`): su encabezado y, debajo, sus bloques, que se desplazan si
/// no caben. Cada sección va en su columna: lo que aparece o se va en una no cambia de lugar lo de las demás, e iced
/// guarda el estado de un widget (el foco de «Rama») por su lugar.
pub fn panel<'a>(app: &'a App, id: &ProyectoId, alpha: f32) -> Element<'a, Message> {
    let layer = Layer::Proyecto(id.clone());
    let open = app.layers.top() == Some(&layer);
    let p = Pluma {
        advance: app.ui_advance,
        w: adentro(ancho(app, W)),
        alpha,
        open,
        reducir: app.reducir,
    };
    let secciones = bloques(app, id, p.w);
    let at = app.rect_con(&secciones);
    let columna =
        |s: Vec<Bloque<'a>>| Column::with_children(s.into_iter().map(|b| b.vista(app, &p))).into();
    let lista = Column::with_children(secciones.into_iter().map(columna)).padding(Padding {
        top: CUERPO_TOP,
        bottom: CUERPO_BOTTOM,
        ..Padding::from([0.0, MARGEN - R_PAD])
    });
    let cuerpo = desvanece_redondo(
        scrollable(lista)
            .id(CUERPO)
            .direction(Direction::Vertical(Scrollbar::hidden()))
            .height(Fill),
        fade(look::alzado(), alpha),
        RADIO - 1.0,
    );
    let hoja = container(column![cabeza(app, id, at, &p), cuerpo])
        .padding(1)
        .width(at.w)
        .height(at.h)
        .clip(true)
        .style(move |_| panel_estilo(alpha));
    let hoja: Element<'a, Message> = if open { opaque(hoja) } else { hoja.into() };
    pin(hoja)
        .position(Point::new(
            at.x,
            at.y + app.layers.rise(&layer, app.now, app.reducir),
        ))
        .into()
}

/// Con qué se dibuja el panel: el avance de la letra de la interfaz, el ancho de sus textos, su fundido, si responde y
/// si se mueve.
struct Pluma {
    advance: f32,
    w: f32,
    alpha: f32,
    open: bool,
    reducir: bool,
}

impl Pluma {
    /// Un texto en `font` a `size`, en un renglón de `alto`, sin partirse.
    fn texto<'a>(
        &self,
        s: impl Into<Cow<'a, str>>,
        font: Font,
        [size, alto]: [f32; 2],
        color: Color,
    ) -> Element<'a, Message> {
        text(s.into())
            .font(font)
            .size(size)
            .line_height(LineHeight::Absolute(alto.into()))
            .wrapping(Wrapping::None)
            .color(fade(color, self.alpha))
            .into()
    }

    /// Algo del panel que se toca con `clic`, en `estilo`. Mientras el panel se va, no responde, sin apagarse.
    fn boton<'a>(
        &self,
        content: impl Into<Element<'a, Message>>,
        clic: Message,
        estilo: Estilo,
    ) -> Tocable<'a> {
        Tocable::new(content, estilo)
            .on_press(Some(clic))
            .inerte(!self.open)
            .alfa(self.alpha)
            .reducir(self.reducir)
            .radio(R_RADIO)
    }
}

/// El encabezado del panel en `at` (`.cabeza`): la cara, el nombre, que abre «Nombre y cara», la ruta y, detrás, el
/// grabado a la altura de sus ojos. Un nombre largo se corta con «…» antes de taparlo. Arriba a la derecha, «Esc».
fn cabeza<'a>(app: &'a App, id: &ProyectoId, at: Rect, p: &Pluma) -> Element<'a, Message> {
    let alpha = p.alpha;
    let g = app.proyectos.grabado(id);
    let w = at.w - 2.0;
    let cabeza = Size::new(w, CABEZA - 1.0);
    let esc = esc_rect(
        app,
        Rect {
            x: 0.0,
            y: 0.0,
            ..at
        },
    );
    let x = MARGEN + CARA + CARA_GAP;
    let room = (esc.x - 1.0 - x).max(0.0);
    let arte = arte_de_cabeza(g, w);
    let nombre_room = lugar_del_nombre(arte, x, room);
    let cara = container(caras::dibujar(cara_de(app, id), CARA, true, alpha)).style(move |_| {
        container::Style {
            background: Some(fade(look::alzado(), alpha).into()),
            border: borde(fade(look::borde(), alpha)),
            ..container::Style::default()
        }
    });
    let nombre = app.proyectos.nombre(id);
    let nombre = linea(
        cortado(&cut(&nombre, MAX_TEXTO), NOMBRE, nombre_room),
        DISPLAY_FONT,
        NOMBRE,
        NOMBRE,
        look::tinta(),
        alpha,
    );
    // Sobre el grabado, sin caja: la mano y, al presionarlo, el encogido.
    let estilo = tocable::renglon(look::tinta(), look::tinta())
        .encoge(ENCOGE)
        .sin_caja();
    let nombre = p.boton(nombre, Message::EditarProyecto(id.clone()), estilo);
    let mut quien = column![Element::new(nombre)];
    if let ProyectoId::Repo(root) = id {
        let ruta = pane_detail(Some(root), None, app.home.as_deref());
        let ruta = cortar(&cut(&ruta, MAX_CHARS), p.advance * RUTA / UI_SIZE, room);
        quien = quien.push(space().height(RUTA_TOP)).push(con_halo_fuerte(
            ruta,
            UI_FONT,
            RUTA,
            RUTA,
            fade(look::apagado(), alpha),
            fade(look::alzado(), alpha),
        ));
    }
    let letra = con_halo_heredado(
        ESC_TEXT.to_owned(),
        UI_FONT,
        ESC,
        ESC,
        fade(look::alzado(), alpha),
        1,
    );
    let estilo = tocable::renglon(look::suave(), look::tinta()).encoge(ENCOGE);
    let cerrar = Element::new(p.boton(
        container(letra).padding(ESC_PAD),
        Message::CloseLayer,
        estilo,
    ));
    stack![
        grabado_de_cabeza(g, arte, cabeza, alpha),
        pin(row![cara, quien].spacing(CARA_GAP))
            .position(Point::new(MARGEN, CABEZA - CARA_ABAJO - CARA)),
        pin(cerrar).position(Point::new(esc.x - 1.0, esc.y - 1.0)),
        pin(raya(Fill, 1.0, fade(look::linea_suave(), alpha)))
            .position(Point::new(0.0, CABEZA - 1.0)),
    ]
    .width(w)
    .height(CABEZA)
    .into()
}

/// Lo que tiene el nombre, que empieza en `x`, de los `room` px hasta «Esc»: no le tapa la cara al grabado (Javier,
/// 12-dic), que va en `arte`, pero siempre le queda la mitad.
fn lugar_del_nombre(arte: Rectangle, x: f32, room: f32) -> f32 {
    room.min(arte.x + ARTE_ORILLA * arte.width - x)
        .max(room / 2.0)
}

/// Dónde va el grabado `g` en el encabezado de un panel de `ancho` por dentro.
fn arte_de_cabeza(g: Grabado, ancho: f32) -> Rectangle {
    arte_en(g, Size::new(ancho, CABEZA), [ARTE, ARTE_DERECHA])
}

/// Dónde va el grabado `g`, de `alto` y a `derecha` px del borde, en una `cabeza`: sus ojos, a la mitad de ella.
fn arte_en(g: Grabado, cabeza: Size, [alto, derecha]: [f32; 2]) -> Rectangle {
    let (iw, ih) = g.tamano();
    let w = alto * iw / ih;
    Rectangle::new(
        Point::new(
            cabeza.width - derecha - w,
            cabeza.height / 2.0 - g.ojo() * alto,
        ),
        Size::new(w, alto),
    )
}

/// El grabado `g` en `arte`, desvanecido a los lados y cortado en la orilla de su `cabeza`, sobre la raya de abajo.
fn grabado_de_cabeza<'a>(
    g: Grabado,
    arte: Rectangle,
    cabeza: Size,
    alpha: f32,
) -> Element<'a, Message> {
    // Con las dos cosas: un `stack` no corta su primera capa, ni la primera de otro `stack`.
    container(
        stack![
            space(),
            lamina(g, arte, ARTE_ALPHA * alpha),
            canvas_widget(Fundido::cabeza(arte, alpha))
                .width(Fill)
                .height(Fill),
        ]
        .width(cabeza.width)
        .height(cabeza.height)
        .clip(true),
    )
    .clip(true)
    .into()
}

/// Un pedazo de lo que se desplaza en el panel, con sus textos ya cortados.
enum Bloque<'a> {
    Hueco(f32),
    Titulo(String, Vec<Accion>),
    Renglon(Box<Renglon<'a>>),
    /// Una línea que dice qué pasa, partida si no cabe, y lo que mide a lo alto.
    Nada(String, Color, f32),
    /// Una fila de una tabla: sus celdas, cada una con el ancho de su columna. La del encabezado lleva el título.
    Celdas(Vec<(String, Color, f32)>, bool),
    /// El campo «Rama» de un worktree nuevo.
    Rama(ProyectoId),
    /// El renglón con este lugar de una sección, de los que el panel no dibuja a su modo: como en una capa.
    DeCapa(&'a Seccion, usize),
}

/// Lo que se puede hacer con una sección, en la línea de su título.
struct Accion {
    icono: Option<&'static str>,
    texto: String,
    clic: Message,
}

/// Un renglón (`.r`): su marca, su nombre, si es «aquí» y, a la derecha, lo que se dice de él, por tramos. Si abre algo
/// (un agente, un worktree), lleva «›» al final.
struct Renglon<'a> {
    marca: Marca<'a>,
    nombre: String,
    aqui: Option<(&'static str, Color)>,
    nota: Vec<(String, Color)>,
    pide: bool,
    clic: Option<Message>,
    abre: bool,
}

/// Lo que va antes de un renglón, en una caja de `agente_dibujo::ANCHO`. El ícono y el texto, en su color.
enum Marca<'a> {
    Icono(&'a str, Color),
    Agente(&'a str),
    Texto(String, Color),
    Nada,
}

impl<'a> Bloque<'a> {
    fn alto(&self) -> f32 {
        match self {
            Bloque::Hueco(h) | Bloque::Nada(_, _, h) => *h,
            Bloque::Titulo(..) => TITULO[1] + TITULO_BOTTOM,
            Bloque::Renglon(_) | Bloque::Rama(_) => R_H,
            Bloque::Celdas(_, true) => TH_H,
            Bloque::Celdas(_, false) => TD_H,
            Bloque::DeCapa(s, i) => row_h(&s.rows[*i]),
        }
    }

    fn vista(self, app: &'a App, p: &Pluma) -> Element<'a, Message> {
        match self {
            Bloque::Hueco(h) => space().height(h).into(),
            Bloque::Titulo(texto, acciones) => {
                let mut r = row![
                    p.texto(texto, TEXT_BOLD, TITULO, look::tinta()),
                    space::horizontal()
                ];
                for (i, a) in acciones.into_iter().enumerate() {
                    if i > 0 {
                        r = r.push(space().width(ACCION_GAP - 2.0 * R_RADIO));
                    }
                    r = r.push(a.vista(p));
                }
                container(r.height(TITULO[1]).align_y(Center))
                    .padding(Padding {
                        bottom: TITULO_BOTTOM,
                        left: R_PAD,
                        right: R_PAD - R_RADIO,
                        ..Padding::ZERO
                    })
                    .into()
            }
            Bloque::Renglon(r) => r.vista(p),
            Bloque::Nada(texto, color, _) => container(
                text(texto)
                    .font(TEXT_FONT)
                    .size(NADA)
                    .line_height(LineHeight::Absolute(NADA_H.into()))
                    .wrapping(Wrapping::WordOrGlyph)
                    .color(fade(color, p.alpha))
                    .width(p.w),
            )
            .padding([0.0, R_PAD])
            .into(),
            Bloque::Celdas(celdas, titulo) => {
                let celdas = celdas
                    .into_iter()
                    .enumerate()
                    .map(|(i, (texto, color, w))| {
                        let (font, size) = match (titulo, i) {
                            (true, 0) => (TEXT_BOLD, TITULO),
                            (true, _) => (UI_FONT, NOTA),
                            (false, _) => (UI_FONT, LETRA),
                        };
                        let celda = container(p.texto(texto, font, size, color)).width(w);
                        if i == 0 { celda } else { celda.align_right(w) }.into()
                    });
                let fila = Fila::with_children(celdas).align_y(Center);
                let fila: Element<'a, Message> = if titulo {
                    let fila = fila.height(TITULO[1]);
                    container(fila).height(TH_H).into()
                } else {
                    let raya = raya(p.w, 1.0, fade(look::linea_suave(), p.alpha));
                    column![raya, fila.height(TD_H - 1.0)].into()
                };
                container(fila).padding([0.0, R_PAD]).into()
            }
            Bloque::Rama(id) => {
                let alpha = p.alpha;
                let rama = app.panel_rama.as_deref().unwrap_or("");
                let campo = text_input(t(app.lang, "rama"), rama)
                    .id(RAMA)
                    .on_input(Message::PanelRama)
                    .on_paste(Message::PanelRamaPegada)
                    .on_submit(Message::NuevoWorktree(id, rama.to_owned()))
                    .font(UI_FONT)
                    .size(LETRA[0])
                    .padding(0)
                    .style(move |_, _| text_input::Style {
                        placeholder: fade(look::apagado(), alpha),
                        ..campo_estilo(alpha)
                    });
                row![
                    Marca::Icono("git-branch", look::apagado()).vista(alpha),
                    campo
                ]
                .spacing(R_GAP)
                .padding([0.0, R_PAD])
                .height(R_H)
                .align_y(Center)
                .into()
            }
            Bloque::DeCapa(s, i) => {
                container(section_row(app, &s.plugin, &s.id, &s.rows, i, p.w, p.alpha))
                    .padding([0.0, R_PAD])
                    .into()
            }
        }
    }
}

impl Accion {
    /// «Texto», cortado a `MAX_NOTA` letras: el de un plugin no es de fiar.
    fn new(icono: Option<&'static str>, texto: &str, clic: Message) -> Accion {
        Accion {
            icono,
            texto: cut(texto, MAX_NOTA).into_owned(),
            clic,
        }
    }

    /// Lo que mide con su caja.
    fn ancho(&self, app: &App) -> f32 {
        let icono = self.icono.map_or(0.0, |_| ICONO + ACCION_ICONO_GAP);
        icono + ancho_de(app, &self.texto, NOTA[0]) + 2.0 * R_RADIO
    }

    fn vista<'a>(self, p: &Pluma) -> Element<'a, Message> {
        let texto = p.texto(self.texto, UI_FONT, NOTA, look::tinta());
        let content = match self.icono {
            Some(name) => row![icon(name, ICONO, fade(look::tinta(), p.alpha)), texto]
                .spacing(ACCION_ICONO_GAP)
                .align_y(Center)
                .into(),
            None => texto,
        };
        let estilo = tocable::renglon(look::tinta(), look::tinta()).encoge(ENCOGE);
        let content = container(content).padding([0.0, R_RADIO]);
        Element::new(p.boton(content, self.clic, estilo))
    }
}

impl<'a> Marca<'a> {
    fn vista(self, alpha: f32) -> Element<'a, Message> {
        let content: Element<'a, Message> = match self {
            Marca::Icono(name, color) => icon(name, ICONO, fade(color, alpha)),
            Marca::Agente(agent) => return dibujo(agent, alpha),
            Marca::Texto(s, color) => text(s)
                .font(UI_FONT)
                .size(LETRA[0])
                .wrapping(Wrapping::None)
                .color(fade(color, alpha))
                .into(),
            Marca::Nada => space().into(),
        };
        container(content).center_x(agente_dibujo::ANCHO).into()
    }
}

/// Qué se corta en un renglón donde no caben el nombre y la nota: el nombre, o la nota mientras le quede un tercio.
#[derive(Clone, Copy, PartialEq)]
enum Cede {
    Nombre,
    Nota,
}

impl<'a> Renglon<'a> {
    /// Un renglón de `w`, con su nombre y su nota cortados para que quepan. El nombre ya viene en una línea (`cut`).
    fn new(
        app: &App,
        w: f32,
        marca: Marca<'a>,
        nombre: &str,
        nota: Vec<(String, Color)>,
        cede: Cede,
    ) -> Renglon<'a> {
        Renglon::con_aqui(app, w, marca, nombre, None, nota, cede)
    }

    fn con_aqui(
        app: &App,
        w: f32,
        marca: Marca<'a>,
        nombre: &str,
        aqui: Option<&'static str>,
        nota: Vec<(String, Color)>,
        cede: Cede,
    ) -> Renglon<'a> {
        let advance = |size: f32| app.ui_advance * size / UI_SIZE;
        let pastilla = aqui.map_or(0.0, |s| {
            R_GAP + ancho_de(app, s, AQUI[0]) + 2.0 * AQUI_PAD[1]
        });
        let mut libre = (w - agente_dibujo::ANCHO - R_GAP - pastilla).max(0.0);
        let suyo = ancho_de(app, nombre, LETRA[0]);
        let mut partes = Vec::new();
        if !nota.is_empty() {
            libre = (libre - R_GAP - R_NOTA).max(0.0);
            let mut queda = match cede {
                Cede::Nombre => libre - suyo.min(text_width(MIN_CELLS, advance(LETRA[0]))),
                Cede::Nota => (libre - suyo).max(libre / 3.0),
            };
            for (s, color) in nota {
                let s = cortar(&s, advance(NOTA[0]), queda);
                let w = ancho_de(app, &s, NOTA[0]);
                if w > queda {
                    break;
                }
                queda -= w;
                libre -= w;
                partes.push((s, color));
            }
        }
        Renglon {
            marca,
            nombre: cortar(nombre, advance(LETRA[0]), libre),
            aqui: aqui.map(|s| (s, look::apagado())),
            nota: partes,
            pide: false,
            clic: None,
            abre: false,
        }
    }

    /// El renglón con su clic. El puntero le pone fondo de tinta, hasta `FONDO_PRESION` al presionarlo, así que sus
    /// tonos se acercan a la tinta lo que haga falta para leerse sobre el más fuerte; el que pide permiso conserva su
    /// fondo, y sus tonos.
    fn con_clic(mut self, clic: Message) -> Renglon<'a> {
        self.clic = Some(clic);
        if self.pide {
            return self;
        }
        let encima = |fondo| sobre(look::realce(), look::realce().a, fondo);
        let fondo = sobre(look::tinta(), FONDO_PRESION, look::alzado());
        let acerca = |c: &mut Color, fondo| *c = legible(*c, fondo, look::tinta()).0;
        if let Marca::Icono(_, color) | Marca::Texto(_, color) = &mut self.marca {
            acerca(color, fondo);
        }
        for (_, color) in &mut self.nota {
            acerca(color, fondo);
        }
        // «aquí» va en su pastilla, que es otro realce.
        if let Some((_, color)) = &mut self.aqui {
            acerca(color, encima(fondo));
        }
        self
    }

    /// El renglón con su clic, que abre algo: lleva «›». Sus textos ya se cortaron en el ancho de `sin_flecha`.
    fn que_abre(mut self, clic: Message) -> Renglon<'a> {
        self.abre = true;
        self.con_clic(clic)
    }

    fn vista(self, p: &Pluma) -> Element<'a, Message> {
        let alpha = p.alpha;
        let nombre = p.texto(self.nombre, UI_FONT, LETRA, look::tinta());
        let mut r = row![self.marca.vista(alpha), nombre]
            .spacing(R_GAP)
            .align_y(Center);
        if let Some((aqui, color)) = self.aqui {
            let pastilla = container(p.texto(aqui, UI_FONT, AQUI, color))
                .padding(AQUI_PAD)
                .style(move |_| {
                    container::Style::default()
                        .background(fade(look::realce(), alpha))
                        .border(iced::border::rounded(AQUI_RADIO))
                });
            r = r.push(pastilla);
        }
        r = r.push(space::horizontal());
        let nota = self
            .nota
            .into_iter()
            .map(|(s, c)| p.texto(s, UI_FONT, NOTA, c));
        r = r.push(Fila::with_children(nota));
        // Con «›», lo de la derecha lo pone ella.
        let derecha = if self.abre { 0.0 } else { R_PAD };
        let r = container(r.height(Fill)).padding(Padding {
            left: R_PAD,
            right: derecha,
            ..Padding::ZERO
        });
        let Some(clic) = self.clic else {
            // Lo que no se toca no va en un `Tocable`, que lo apagaría: queda quieto, con su fondo si pide.
            let pide = self.pide;
            return container(r.width(Fill))
                .width(Fill)
                .height(R_H)
                .style(move |_| container::Style {
                    background: pide.then(|| fade(fondo_que_pide(), alpha).into()),
                    border: iced::border::rounded(R_RADIO),
                    ..container::Style::default()
                })
                .into();
        };
        // Lo único sin color propio es el «›»: en reposo, apagado, como el boceto, y en tinta encendido. Presionar sigue
        // encendido: si volviera a apagado, parpadearía entre encima y presionado.
        let mut estilo = tocable::renglon(look::apagado(), look::tinta());
        estilo.presionado.tinta = look::tinta();
        if self.pide {
            for a in [
                &mut estilo.reposo,
                &mut estilo.encima,
                &mut estilo.presionado,
            ] {
                a.fondo = fondo_que_pide();
            }
        }
        if self.abre {
            estilo = estilo.con_flecha();
        }
        let mut t = Tocable::new(r.width(Fill), estilo)
            .on_press(Some(clic))
            .inerte(!p.open)
            .alfa(alpha)
            .reducir(p.reducir)
            .width(Fill)
            .height(R_H)
            .radio(R_RADIO);
        if self.abre {
            let flecha = text(FLECHA)
                .font(UI_FONT)
                .size(NOTA[0])
                .line_height(LineHeight::Absolute(NOTA[1].into()));
            t = t.flecha(container(flecha).padding(Padding {
                right: R_PAD,
                ..Padding::ZERO
            }));
        }
        Element::new(t)
    }
}

/// Lo que queda para los textos de un renglón de `w` que abre algo: su «›» y lo que la separa van a la derecha.
fn sin_flecha(app: &App, w: f32) -> f32 {
    (w - FLECHA_HUECO - ancho_de(app, FLECHA, NOTA[0])).max(0.0)
}

/// El fondo del renglón de un agente que pide permiso.
fn fondo_que_pide() -> Color {
    Color {
        a: PIDE,
        ..look::ambar()
    }
}

/// Todo lo que se desplaza en el panel de `id`, de arriba abajo, con textos de `w`, por secciones: los agentes, los
/// worktrees, las de los plugins de en medio y las de abajo, la Mesa y los comandos. La de los agentes va siempre,
/// aunque no haya: así la de los worktrees, y en ella el campo «Rama», no cambia de lugar.
fn bloques<'a>(app: &'a App, id: &ProyectoId, w: f32) -> Vec<Vec<Bloque<'a>>> {
    let de_plugins = [Slot::Middle, Slot::Bottom]
        .into_iter()
        .flat_map(|slot| secciones(app, id, slot))
        .map(|s| seccion_de_plugin(app, s, w));
    let mut todas: Vec<_> = [agentes_b(app, id, w), worktrees_b(app, id, w)]
        .into_iter()
        .chain(de_plugins)
        .chain([mesa_b(app, id, w)])
        .collect();
    // Lo que separa una sección de la siguiente va al final de la primera: al principio, movería lo que sigue.
    for s in todas.iter_mut().filter(|s| !s.is_empty()) {
        s.push(Bloque::Hueco(ENTRE));
    }
    todas[0].insert(0, Bloque::Hueco(PRIMERA));
    todas.push(comandos_b(app, id, w));
    todas
}

/// El título de una sección, cortado para que quepan sus acciones.
fn titulo<'a>(app: &App, w: f32, texto: &str, acciones: Vec<Accion>) -> Bloque<'a> {
    // Lo mismo que sin caja: lo que va entre el título y la primera, como entre dos.
    let suyas: f32 = acciones
        .iter()
        .map(|a| ACCION_GAP - 2.0 * R_RADIO + a.ancho(app))
        .sum();
    let room = (w - suyas).max(0.0);
    let texto = font::cortado(&cut(texto, MAX_TEXTO), TEXT_BOLD, TITULO[0], room);
    Bloque::Titulo(texto, acciones)
}

/// Una línea que dice qué pasa, en los renglones que haga falta.
fn nada<'a>(texto: &str, color: Color, w: f32) -> Bloque<'a> {
    let texto = cut(texto, MAX_CHARS).into_owned();
    let alto = font::alto(&texto, TEXT_FONT, NADA, NADA_H, w);
    Bloque::Nada(texto, color, alto)
}

/// Los agentes que piden algo, fallaron o trabajan (`App::agentes_de`), con lo mismo que dice la barra. Un clic va a su
/// panel.
fn agentes_b<'a>(app: &'a App, id: &ProyectoId, w: f32) -> Vec<Bloque<'a>> {
    app.agentes_de(id)
        .into_iter()
        .map(|a| {
            let agente = cut(a.agent, MAX_NOTA);
            let nombre = match &a.rama {
                Some(rama) => t(app.lang, "agente-en")
                    .replace("{agente}", &agente)
                    .replace("{rama}", &cut(rama, MAX_TEXTO)),
                None => agente.into_owned(),
            };
            let mut dice = minuscula(&cut(&a.dice, MAX_NOTA));
            if !a.cuando.is_empty() {
                dice = format!("{dice}, {}", a.cuando);
            }
            let color = match a.state {
                RunState::Blocked => look::ambar(),
                RunState::Error => look::peligro(),
                _ => look::apagado(),
            };
            let marca = Marca::Agente(a.agent);
            let nota = vec![(dice, color)];
            let w = sin_flecha(app, w);
            let mut r = Renglon::new(app, w, marca, &nombre, nota, Cede::Nombre);
            r.pide = a.pide;
            Bloque::Renglon(Box::new(r.que_abre(Message::IrAlPanel(a.pane))))
        })
        .collect()
}

/// `s` con su primera letra en minúscula: sigue al nombre del agente en su renglón.
fn minuscula(s: &str) -> String {
    let mut letras = s.chars();
    letras
        .next()
        .map_or_else(String::new, |c| c.to_lowercase().chain(letras).collect())
}

/// Los worktrees de `id`: su rama, «aquí» en el de la pestaña activa y, a la derecha, sus cambios y su insignia, si un
/// plugin mandó una. Un clic va a su pestaña. «Nuevo» abre el campo «Rama», que va antes de la lista: con muchos, al
/// final no se vería. Mientras se leen, la rama de la pestaña activa, si se sabe.
fn worktrees_b<'a>(app: &'a App, id: &ProyectoId, w: f32) -> Vec<Bloque<'a>> {
    let lang = app.lang;
    let nuevo = Accion::new(
        Some("plus"),
        t(lang, "nuevo"),
        Message::PanelNuevo(id.clone()),
    );
    let mut lista = vec![titulo(app, w, t(lang, "worktrees"), vec![nuevo])];
    if app.panel_rama.is_some() {
        lista.push(Bloque::Rama(id.clone()));
    }
    let renglon = |w, nombre: &str, es: bool, nota| {
        let aqui = es.then(|| t(lang, "aqui"));
        let marca = Marca::Icono("git-branch", look::apagado());
        Renglon::con_aqui(
            app,
            w,
            marca,
            &cut(nombre, MAX_TEXTO),
            aqui,
            nota,
            Cede::Nombre,
        )
    };
    let Some(l) = leido(app, id) else {
        let activa = app.tabs.get(app.active).filter(|t| &t.proyecto == id);
        let rama = activa.and_then(|_| app.branch.name());
        let nota = vec![(t(lang, "leyendo").to_owned(), look::apagado())];
        let r = renglon(w, rama.unwrap_or_default(), rama.is_some(), nota);
        lista.push(Bloque::Renglon(Box::new(r)));
        return lista;
    };
    let todos = l.lista();
    let activo = aqui(app, id, &todos);
    lista.extend(l.worktrees.iter().enumerate().map(|(i, (wt, cambios))| {
        let mut nota: Vec<(String, Color)> = cambios
            .map(|n| match n {
                0 => (t(lang, "limpio").to_owned(), look::apagado()),
                1 => (t(lang, "un-cambio").to_owned(), look::tinta()),
                n => (
                    t(lang, "n-cambios").replace("{n}", &n.to_string()),
                    look::tinta(),
                ),
            })
            .into_iter()
            .collect();
        if let Some((texto, tono)) = insignia(app, id, wt) {
            let texto = cut(texto, MAX_NOTA);
            // Solo lo último va en su tono: en «PR #43 · CI falla», «CI falla».
            let corte = texto.rfind(" · ").map_or(0, |i| i + " · ".len());
            let (antes, ultimo) = texto.split_at(corte);
            let antes = if nota.is_empty() {
                antes.to_owned()
            } else {
                format!(" · {antes}")
            };
            if !antes.is_empty() {
                nota.push((antes, look::apagado()));
            }
            let color = que_avisa(Some(tono.clone())).unwrap_or(look::apagado());
            nota.push((ultimo.to_owned(), color));
        }
        let r = renglon(sin_flecha(app, w), &nombre_wt(wt), activo == Some(i), nota);
        Bloque::Renglon(Box::new(r.que_abre(Message::PanelIr(id.clone(), i))))
    }));
    lista
}

/// La insignia del worktree `w` de `id` que mandó un plugin (`FromPlugin::WorktreeBadges`): su texto y su tono.
fn insignia<'a>(app: &'a App, id: &ProyectoId, w: &Worktree) -> Option<(&'a String, &'a Tone)> {
    let ProyectoId::Repo(root) = id else {
        return None;
    };
    let (_, badges) = app.insignias.get(root)?;
    badges
        .iter()
        .find(|(dir, ..)| *dir == w.dir)
        .map(|(_, t, tone)| (t, tone))
}

/// El color de un tono en el panel: lo secundario va en `look::apagado`.
fn tono(t: &Tone) -> Color {
    match t {
        Tone::Dim => look::apagado(),
        t => tone(t),
    }
}

/// Una sección de un plugin: su título con su acción y sus renglones. Si empieza con una fila de tabla, esa es su
/// encabezado y va en lugar del título, salvo que haya una acción que poner en su línea. Sin renglones, nada.
fn seccion_de_plugin<'a>(app: &'a App, s: &'a Seccion, w: f32) -> Vec<Bloque<'a>> {
    if s.rows.is_empty() {
        return Vec::new();
    }
    let clic = |b: &String| Message::PluginClick(s.plugin.clone(), s.id.clone(), b.clone());
    let rows = &s.rows[..s.rows.len().min(MAX_RENGLONES)];
    let columnas = columnas(app, rows, w);
    let en_tabla = s.action.is_none() && matches!(rows[0], Row::Cells { .. });
    let mut lista = Vec::new();
    if !en_tabla {
        let acciones = s
            .action
            .iter()
            .map(|(texto, b)| Accion::new(None, texto, clic(b)));
        lista.push(titulo(app, w, &s.title, acciones.collect()));
    }
    lista.extend(rows.iter().enumerate().map(|(i, r)| {
        let renglon = |marca, nombre: &str, nota: &str, tone: &Tone, b: &Option<String>| {
            let nota = match cut(nota, MAX_NOTA).into_owned() {
                nota if nota.is_empty() => Vec::new(),
                nota => vec![(nota, tono(tone))],
            };
            let nombre = cut(nombre, MAX_TEXTO);
            let r = Renglon::new(app, w, marca, &nombre, nota, Cede::Nombre);
            Bloque::Renglon(Box::new(match b {
                Some(b) => r.con_clic(clic(b)),
                None => r,
            }))
        };
        match r {
            Row::Item {
                icon,
                text,
                note,
                tone,
                button,
            } => renglon(
                Marca::Icono(icon, look::apagado()),
                text,
                note,
                tone,
                button,
            ),
            Row::Metric {
                value,
                label,
                tone,
                button,
            } => renglon(Marca::Nada, label, value, tone, button),
            Row::Step {
                mark,
                tone,
                what,
                note,
                button,
                ..
            } => {
                let marca = Marca::Texto(cut(mark, 2).into_owned(), tono(tone));
                renglon(marca, what, note, &Tone::Dim, button)
            }
            Row::Note { text, tone } => nada(text, tono(tone), w),
            Row::Cells { cells } => celdas(app, cells, &columnas, en_tabla && i == 0),
            Row::Turn { .. } | Row::Ask { .. } | Row::Diff { .. } => Bloque::DeCapa(s, i),
        }
    }));
    lista
}

/// Lo que mide cada columna de la tabla de `rows`: se reparten `w` en proporción a su celda más larga, como una tabla
/// del navegador.
fn columnas(app: &App, rows: &[Row], w: f32) -> Vec<f32> {
    let mut anchos: Vec<f32> = Vec::new();
    for r in rows {
        let Row::Cells { cells } = r else { continue };
        for (i, (texto, _)) in cells.iter().take(MAX_CELLS).enumerate() {
            let suyo = ancho_de(app, &cut(texto, MAX_CELL), LETRA[0]).max(1.0);
            match anchos.get_mut(i) {
                Some(a) => *a = a.max(suyo),
                None => anchos.push(suyo),
            }
        }
    }
    let total: f32 = anchos.iter().sum();
    anchos.into_iter().map(|a| w * a / total).collect()
}

/// Una fila de una tabla: la primera celda es su etiqueta. En las demás, lo secundario va en `look::suave`, que sigue
/// siendo un dato. En el encabezado (`titulo`), la primera es el título de la sección.
fn celdas<'a>(app: &App, cells: &[(String, Tone)], columnas: &[f32], titulo: bool) -> Bloque<'a> {
    let celdas = cells.iter().zip(columnas).enumerate();
    let celdas = celdas.map(|(i, ((texto, tone), &w))| {
        let texto = cut(texto, MAX_CELL);
        // Entre una columna y la siguiente queda algo, también si hubo que cortarlas.
        let room = if i == 0 { w } else { w - R_GAP };
        if titulo && i == 0 {
            let texto = font::cortado(&texto, TEXT_BOLD, TITULO[0], room);
            return (texto, look::tinta(), w);
        }
        let color = match tone {
            Tone::Dim if i > 0 && !titulo => look::suave(),
            t => tono(t),
        };
        let [size, _] = if titulo { NOTA } else { LETRA };
        let texto = cortar(&texto, app.ui_advance * size / UI_SIZE, room);
        (texto, color, w)
    });
    Bloque::Celdas(celdas.collect(), titulo)
}

/// La Mesa de `id`: los títulos de sus pestañas como se guardaron y si están todas abiertas o cuántas faltan; sin Mesa,
/// cuándo se guarda. «Guardar como está» y, si falta alguna (`mesa::faltan`), «Abrir la mesa».
fn mesa_b<'a>(app: &App, id: &ProyectoId, w: f32) -> Vec<Bloque<'a>> {
    let lang = app.lang;
    let mesa = app.proyectos.mesa(id).filter(|m| !m.tabs.is_empty());
    let faltan = mesa.map_or(0, |m| faltan(m, app, id).len());
    let accion = |clave, clic| Accion::new(None, t(lang, clave), clic);
    let mut acciones = vec![accion("guardar-mesa", Message::GuardarMesa(id.clone()))];
    if faltan > 0 {
        acciones.insert(0, accion("abrir-mesa", Message::AbrirMesa(id.clone())));
    }
    let titulo = titulo(app, w, t(lang, "mesa"), acciones);
    let Some(mesa) = mesa else {
        return vec![titulo, nada(t(lang, "sin-mesa"), look::apagado(), w)];
    };
    let titulos: Vec<_> = mesa.tabs.iter().map(|t| cut(&t.titulo, MAX_NOTA)).collect();
    let estado = match faltan {
        0 => t(lang, "todo-abierto").to_owned(),
        1 => t(lang, "falta-una").to_owned(),
        n => t(lang, "faltan-n").replace("{n}", &n.to_string()),
    };
    let r = Renglon::new(
        app,
        w,
        Marca::Icono("terminal-window", look::apagado()),
        &titulos.join(", "),
        vec![(estado, look::apagado())],
        Cede::Nombre,
    );
    vec![titulo, Bloque::Renglon(Box::new(r))]
}

/// Los comandos de `id`, con su nota o, si no tienen, de qué archivo salieron. Un clic lo escribe en una pestaña nueva
/// (`Message::Comando`). Si no hay, de dónde saldrían.
fn comandos_b<'a>(app: &App, id: &ProyectoId, w: f32) -> Vec<Bloque<'a>> {
    let lang = app.lang;
    let mut lista = vec![titulo(app, w, t(lang, "comandos"), Vec::new())];
    let Some(l) = leido(app, id) else {
        lista.push(nada(t(lang, "leyendo-comandos"), look::apagado(), w));
        return lista;
    };
    if l.comandos.is_empty() {
        lista.push(nada(t(lang, "sin-comandos"), look::apagado(), w));
    }
    lista.extend(l.comandos.iter().map(|c| {
        let nota = c.nota.as_deref().unwrap_or(c.fuente).to_owned();
        let nota = vec![(nota, look::apagado())];
        let comando = cut(&c.linea, MAX_CHARS);
        let r = Renglon::new(
            app,
            w,
            Marca::Icono("play", look::apagado()),
            &comando,
            nota,
            Cede::Nota,
        );
        Bloque::Renglon(Box::new(r.con_clic(Message::Comando(c.linea.clone()))))
    }));
    lista
}

/// Un renglón «etiqueta · línea · valor» de `room` px (`.data`): la etiqueta en mayúsculas de 11 px, la raya y el valor
/// en tinta (`valor`). El valor nunca se parte: si no cabe, primero se corta la etiqueta y, si ni así, el valor, con
/// «…».
fn dato_fila<'a>(
    app: &App,
    label: String,
    valor: String,
    t: Option<Tone>,
    room: f32,
    alpha: f32,
) -> Element<'a, Message> {
    let (label, valor) = cortados(app.ui_advance, (&label, LABEL), (&valor, VALOR), room);
    fila(
        linea(label, UI_FONT, LABEL, VALOR_H, look::apagado(), alpha),
        valor_con_tono(valor, que_avisa(t), alpha),
        room,
        alpha,
    )
}

/// El color de un tono que avisa (peligro, ámbar, verde) para `valor_con_tono`; la tinta, lo tenue y el
/// acento (lo que corre) no avisan.
fn que_avisa(t: Option<Tone>) -> Option<Color> {
    t.filter(|t| matches!(t, Tone::Rust | Tone::Amber | Tone::Green))
        .map(|t| tone(&t))
}

/// Un borde recto de 1 px.
fn borde(color: Color) -> Border {
    Border {
        color,
        width: 1.0,
        radius: 0.0.into(),
    }
}

/// El desvanecido de un grabado (su `mask` en el boceto), pintado sobre él con el color del fondo, que es opaco: a qué
/// altura llega entero y empieza a irse, y lo mismo a lo ancho. A la izquierda puede taparlo entero hasta `tapa`, y
/// con `esquina` no pinta fuera de la esquina redonda de abajo a la derecha de su lienzo.
pub(crate) struct Fundido {
    arte: Rectangle,
    alto: [f32; 2],
    ancho: [f32; 2],
    tapa: f32,
    esquina: f32,
    alpha: f32,
}

impl Fundido {
    /// El de una hoja (`.arte`).
    pub(crate) fn hoja(arte: Rectangle, alpha: f32) -> Fundido {
        Fundido {
            arte,
            alto: [0.18, 0.70],
            ancho: [0.40, 1.0],
            tapa: 0.0,
            esquina: 0.0,
            alpha,
        }
    }

    /// El del tablero del taisho (su `.arte`): abajo y a la izquierda, donde van las letras.
    pub(crate) fn tablero(arte: Rectangle) -> Fundido {
        Fundido {
            arte,
            alto: [0.0, 0.62],
            ancho: [0.45, 1.0],
            tapa: 0.0,
            esquina: 0.0,
            alpha: 1.0,
        }
    }

    /// El de un vistazo (`.sube .arte`), con el alfa de su capa: entero hasta el 55 % de su alto y nada abajo; a lo
    /// ancho, entero hasta el 35 % contado desde la derecha y nada al 90 %. El grabado se sale por la esquina redonda
    /// del vistazo, `radio`: ahí no se pinta.
    pub(crate) fn vistazo(arte: Rectangle, radio: f32, alpha: f32) -> Fundido {
        Fundido {
            arte,
            alto: [0.0, 0.55],
            ancho: [0.65, 1.0],
            tapa: 0.10,
            esquina: radio,
            alpha,
        }
    }

    /// El del encabezado del panel (`.cabeza img`): solo a los lados.
    fn cabeza(arte: Rectangle, alpha: f32) -> Fundido {
        Fundido {
            arte,
            alto: [0.0, 1.0],
            ancho: [0.38, 0.70],
            tapa: 0.0,
            esquina: 0.0,
            alpha,
        }
    }
}

impl canvas::Program<Message> for Fundido {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let fondo = fade(look::alzado(), self.alpha);
        let nada = Color { a: 0.0, ..fondo };
        let a = self.arte;
        let (abajo, derecha) = (Vector::new(0.0, a.height), Vector::new(a.width, 0.0));
        // Lo que se pinta: el grabado o, con `esquina`, lo que de él cae en el lienzo, con esa esquina redonda.
        let forma = (self.esquina > 0.0)
            .then(|| a.intersection(&Rectangle::with_size(bounds.size())))
            .flatten()
            .map(|r| {
                Path::rounded_rectangle(
                    r.position(),
                    r.size(),
                    Radius::default().bottom_right(self.esquina),
                )
            });
        for ([entra, sale], tapa, lado) in
            [(self.alto, 0.0, abajo), (self.ancho, self.tapa, derecha)]
        {
            let mut fundido = canvas::gradient::Linear::new(a.position(), a.position() + lado);
            if entra > 0.0 {
                fundido = fundido.add_stop(0.0, fondo);
                if tapa > 0.0 {
                    fundido = fundido.add_stop(tapa, fondo);
                }
                fundido = fundido.add_stop(entra, nada);
            }
            if sale < 1.0 {
                fundido = fundido.add_stop(sale, nada).add_stop(1.0, fondo);
            }
            if entra > 0.0 || sale < 1.0 {
                match &forma {
                    Some(forma) => frame.fill(forma, fundido),
                    None => frame.fill_rectangle(a.position(), a.size(), fundido),
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, Instant, SystemTime};

    use iced::advanced::Layout;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::{Id, Operation, Tree, operation};
    use iced::keyboard::key::Code;
    use iced::keyboard::{Key, Modifiers};
    use iced::{Point, Rectangle, Size};
    use tsuba_plugin::{BlockedKind, Field, FromPlugin, Summary, ToPlugin, Tone};
    use tsuba_term::Cmd;

    use super::*;
    use crate::acomodo::NodoGuardado;
    use crate::agente_dibujo::dibujo;
    use crate::caras::tramar_genericas;
    use crate::comandos::Comando;
    use crate::dossier::tests::pinta_tras_rueda;
    use crate::grabados::{Grabado, TODOS};
    use crate::grid::PaneId;
    use crate::header::tests::{headless, is, px, render};
    use crate::look::tests::poner;
    use crate::look::{ALZADO, AMBER, FILO, INK, LENTO, MEDIO, MUTED, RAPIDO, sobre};
    use crate::mesa::{Mesa, PanelMesa, TabMesa};
    use crate::palette::tests::Ui;
    use crate::panel_proyecto::Leido;
    use crate::panel_proyecto::tests::*;
    use crate::proyectos::Lema;
    use crate::salir::{Aviso, Regreso};
    use crate::sheet_spec::tests::{click, sends};
    use crate::tab_life::tests::with_projects;
    use crate::tema::contraste;
    use crate::tema::tests::los_14;

    /// El margen izquierdo de los renglones del resumen y lo más que miden.
    const PEEK_MARGEN: f32 = 32.0;
    const PEEK_RENGLON: f32 = 300.0;

    fn con_lema(app: &mut App, id: &ProyectoId, kanji: char, frase: &str) {
        let lema = Lema {
            kanji: Some(kanji),
            frase: frase.into(),
        };
        app.proyectos
            .cambiar(id, None, Some(lema), None, None, None);
    }

    /// La sección de GitHub, en medio: un PR con la CI que falla, uno que espera tu revisión y un issue tuyo.
    fn github() -> Seccion {
        let item = |icon: &str, text: &str, note: &str, tone, button: &str| Row::Item {
            icon: icon.into(),
            text: text.into(),
            note: note.into(),
            tone,
            button: Some(format!("ver:o/r:{button}")),
        };
        let pr = "git-pull-request";
        Seccion {
            plugin: "github".into(),
            id: "github".into(),
            slot: Slot::Middle,
            title: "GitHub".into(),
            summary: Some(Summary {
                text: "GitHub".into(),
                note: "2 PR esperan · CI falla en 1".into(),
                tone: Tone::Rust,
            }),
            rows: vec![
                item(
                    pr,
                    "#2151 El catálogo lleva las portadas",
                    "CI falla",
                    Tone::Rust,
                    "f:prs:2151",
                ),
                item(
                    pr,
                    "#2149 Reembolsos parciales",
                    "espera tu revisión",
                    Tone::Ink,
                    "f:revision:2149",
                ),
                item(
                    "record",
                    "#2148 El mostrador muestra la fecha de regreso real",
                    "tuyo",
                    Tone::Dim,
                    "f:asignados:2148",
                ),
            ],
            action: Some(("Ver todos".into(), "ver:todos".into())),
        }
    }

    /// El primer texto de la vista que empieza con `t`.
    fn empieza<'a>(textos: &'a [(String, Rectangle)], t: &str) -> &'a (String, Rectangle) {
        textos
            .iter()
            .find(|(s, _)| s.starts_with(t))
            .unwrap_or_else(|| panic!("ningún texto empieza con «{t}»"))
    }

    /// Si algún px de `r` es óxido: rojo muy por encima del verde, que la tinta (`INK`) no tiene.
    fn oxidado(pixels: &[u8], width: f32, r: Rectangle) -> bool {
        (r.y as usize..(r.y + r.height).ceil() as usize).any(|y| {
            (r.x as usize..(r.x + r.width).ceil() as usize).any(|x| {
                let [red, green, _] = px(pixels, width, x as f32, y as f32);
                red > 120 && red > green.saturating_add(60)
            })
        })
    }

    /// Si lo más claro de un texto es `look::apagado` en hueso: ni tinta ni `look::tenue`.
    fn apagado(rojo: u8) -> bool {
        rojo.abs_diff(MUTED.into_rgba8()[0]) <= 9
    }

    /// Si algún px de `r` es verde.
    fn verde(pixels: &[u8], width: f32, r: Rectangle) -> bool {
        (r.y as usize..(r.y + r.height).ceil() as usize).any(|y| {
            (r.x as usize..(r.x + r.width).ceil() as usize).any(|x| {
                let [red, green, blue] = px(pixels, width, x as f32, y as f32);
                green > 100 && green > red.saturating_add(6) && green > blue.saturating_add(25)
            })
        })
    }

    #[test]
    fn the_peek_shows_branch_agents_and_summaries() {
        crate::palette::tests::space_mono();
        let a = repo_id("kiosko");
        let mut app = with_projects(&[("a1", &a), ("a2", &a)], 0);
        app.tabs[1].rama = Some("feat/vendedores".into());
        app.badges
            .insert(100, ("agentes".into(), RunState::Working));
        app.badges
            .insert(101, ("agentes".into(), RunState::Blocked));
        con_lema(&mut app, &a, '店', "cada quien en su lugar");
        app.secciones
            .insert(PathBuf::from("/x/kiosko"), vec![hoy(), github()]);
        assert_eq!(agentes(&app, &a), Some((RunState::Blocked, 1)));
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        // Mientras se lee, la rama dice «…».
        assert!(hay(&textos(&app), "…"));
        llega(&mut app, &a, leido_de("kiosko"));
        let ts = textos(&app);
        let pixels = render(app.view(), size(&app));
        for t in [
            "店 · PROYECTO",
            "kiosko",
            "cada quien en su lugar",
            "RAMA",
            "main · limpio",
            "AGENTES",
            "1 pide permiso",
            "HOY",
            "$4.10 · 0.6 M tokens",
            "CLIC PARA FIJARLO",
        ] {
            assert!(entintado(&pixels, app.window.width, donde(&ts, t)), "{t}");
        }
        // El que pide permiso, en ámbar.
        let ambar = donde(&ts, "1 pide permiso");
        let medio = |r: Rectangle| r.y + r.height / 2.0;
        assert!(
            (ambar.x as usize..(ambar.x + ambar.width) as usize).any(|x| {
                let [r, g, b] = px(&pixels, app.window.width, x as f32, medio(ambar));
                r > 120 && g > 90 && r > b.saturating_add(50)
            }),
            "sin ámbar"
        );
        // El resumen, junto a la cara y alineado con ella sin salir del cuerpo, de 400 de ancho; los renglones, en el
        // orden del boceto. La primera cara empieza arriba del cuerpo: el resumen, donde empieza el cuerpo.
        let peek = app.resumen_rect(&a);
        let cara = cara_rect(&app, &a).expect("la cara se ve");
        assert!(cara.y < app.body().y);
        assert_eq!((peek.y, peek.w), (app.body().y, 400.0));
        assert!(peek.x > cara.x + cara.w);
        // Su borde izquierdo, como el del panel, en el de la capa partida.
        assert_eq!(peek.x, app.partida_rect().x);
        let y = |t: &str| donde(&ts, t).y;
        assert!(y("店 · PROYECTO") < y("kiosko"));
        assert!(y("kiosko") < y("cada quien en su lugar"));
        assert!(y("cada quien en su lugar") < y("RAMA"));
        // Rama, agentes, GitHub (en medio) y Hoy (abajo): GitHub antes que Hoy, como en el boceto.
        assert!(y("RAMA") < y("AGENTES") && y("AGENTES") < y("GITHUB") && y("GITHUB") < y("HOY"));
        assert!(y("HOY") < y("CLIC PARA FIJARLO"));
        // El resumen mide lo que lleva: el pie, abajo, dentro de él.
        let pie = donde(&ts, "CLIC PARA FIJARLO");
        assert!(
            pie.y + pie.height < peek.y + peek.h && pie.y + pie.height > peek.y + peek.h - 30.0
        );
        // Se queda mientras el mouse está en la cara, en el resumen o entre los dos; si sale, se va.
        for p in [
            centro(cara),
            Point::new(peek.x + 20.0, peek.y + 20.0),
            Point::new((cara.x + cara.w + peek.x) / 2.0, cara.y + 10.0),
        ] {
            mover(&mut app, p);
            let _ = app.update(Message::DejarDeAsomar);
            assert_eq!(app.asomado, Some(a.clone()), "{p:?}");
        }
        mover(&mut app, Point::new(700.0, 600.0));
        assert_eq!(app.asomado, None);
        assert!(!hay(&textos(&app), "CLIC PARA FIJARLO"));
        // La cara de otro proyecto, la segunda del riel, ya está dentro del cuerpo: su resumen va alineado con ella.
        let b = repo_id("bodega");
        app.tabs.push(crate::tabs::Tab::new(300, b.clone()));
        let otra = cara_rect(&app, &b).expect("la segunda cara se ve");
        assert!(otra.y > cara.y && otra.y >= app.body().y);
        assert_eq!(app.resumen_rect(&b).y, otra.y);
    }

    /// Un proyecto como el del boceto: tsuba con su lema, la máscara, su uso, dos worktrees (uno con un agente
    /// que pide permiso) y las caras genéricas.
    fn como_el_boceto() -> (App, ProyectoId) {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        crate::caras::tests::ghost_font_installed();
        let a = repo_id("tsuba");
        let mut app = with_projects(&[("t1", &a), ("t2", &a)], 0);
        app.tabs[1].rama = Some("v1/plan".into());
        app.badges
            .insert(101, ("agentes".into(), RunState::Blocked));
        let _ = app.update(Message::GenericasListas(tramar_genericas()));
        let lema = Lema {
            kanji: Some('鍔'),
            frase: "la guarda entre la mano y la hoja".into(),
        };
        app.proyectos
            .cambiar(&a, None, Some(lema), None, Some(Grabado::Menpo), None);
        app.secciones.insert(PathBuf::from("/x/tsuba"), vec![hoy()]);
        (app, a)
    }

    #[test]
    fn a_name_too_long_is_cut_with_an_ellipsis() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let largo = "la-guarda-entre-la-mano-y-hoja";
        assert_eq!(largo.len(), 30);
        let a = repo_id(largo);
        let cortado = |ts: &[(String, Rectangle)]| -> (String, Rectangle) {
            ts.iter()
                .find(|(s, _)| {
                    s.strip_suffix('…')
                        .is_some_and(|p| !p.is_empty() && largo.starts_with(p))
                })
                .cloned()
                .unwrap_or_else(|| panic!("sin el nombre cortado: {ts:?}"))
        };
        // El corte con una letra más, que ya no cabe: el corte es el más largo que cabe, medido en Fraunces.
        let uno_mas = |texto: &str| {
            let hasta = texto.strip_suffix('…').map_or(0, str::len);
            let sigue = largo[hasta..].chars().next().expect("quedan letras");
            format!("{}{sigue}…", &largo[..hasta])
        };

        // En el resumen, a 40 px: cortado y dentro de su margen derecho.
        let mut app = with_projects(&[("l1", &a), ("l2", &a)], 0);
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        llega(&mut app, &a, leido_de(largo));
        let peek = app.resumen_rect(&a);
        let (texto, r) = cortado(&textos(&app));
        let derecha = peek.x + peek.w - 1.0 - PEEK_PAD.right;
        assert!(
            r.x + medido(&texto, DISPLAY_FONT, PEEK_NOMBRE) <= derecha,
            "{texto} {r:?} {peek:?}"
        );
        assert!(
            r.x + medido(&uno_mas(&texto), DISPLAY_FONT, PEEK_NOMBRE) > derecha,
            "{texto} {r:?} {peek:?}"
        );

        // En el panel fijo, a 38 px: cortado antes del grabado, y ahí mismo, no antes.
        let mut app = with_projects(&[("l1", &a), ("l2", &a)], 0);
        fijo(&mut app, &a, leido_de(largo));
        let panel = app.panel_rect(&a);
        let esc = esc_rect(&app, panel);
        let (texto, r) = cortado(&textos(&app));
        assert_eq!(r.height, NOMBRE);
        let arte = arte_de_cabeza(app.proyectos.grabado(&a), panel.w - 2.0);
        let x = r.x - panel.x - 1.0;
        let hasta = r.x + lugar_del_nombre(arte, x, esc.x - r.x);
        let fin = |t: &str| r.x + medido(t, DISPLAY_FONT, NOMBRE);
        assert!(
            hasta < esc.x && fin(&texto) <= hasta,
            "{texto} {r:?} {hasta}"
        );
        assert!(fin(&uno_mas(&texto)) > hasta, "{texto} {r:?} {hasta}");
    }

    #[test]
    fn the_panel_border_is_opaque() {
        // Ruling R14: con `BORDE`, translúcido, iced (wgpu) deja ver la terminal por el borde del panel; `FILO` es
        // opaco, y al fundirse se escala su alfa. (Las pruebas dibujan con tiny-skia, que sí compone el borde.)
        assert_eq!(placa_estilo(1.0).border.color, FILO);
        assert_eq!(placa_estilo(0.5).border.color, fade(FILO, 0.5));
        assert_eq!(panel_estilo(1.0).border.color, FILO);
    }

    #[test]
    fn the_summary_keeps_rows_left_of_the_engraving() {
        let (mut app, a) = como_el_boceto();
        app.secciones
            .insert(PathBuf::from("/x/tsuba"), vec![hoy(), github()]);
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        let mut leido = leido_de("tsuba");
        leido.worktrees[0].0.rama =
            Some("feat/otra-rama-larga-que-no-cabe-junto-a-su-estado".into());
        llega(&mut app, &a, leido);
        let peek = app.resumen_rect(&a);
        assert_eq!(peek.w, 400.0);
        let ts = textos(&app);
        let limite = peek.x + 1.0 + PEEK_MARGEN + PEEK_RENGLON;
        let desde = donde(&ts, "RAMA").y;
        let hasta = donde(&ts, "CLIC PARA FIJARLO").y;
        let renglones: Vec<_> = ts
            .iter()
            .filter(|(_, r)| r.y >= desde && r.y < hasta && r.x > peek.x && r.x < peek.x + peek.w)
            .collect();
        assert!(renglones.len() >= 8, "{renglones:?}");
        for (t, r) in renglones {
            assert!(
                r.x + r.width <= limite + 1.0,
                "«{t}» llega a {}",
                r.x + r.width - peek.x
            );
            assert!(r.height <= 16.0, "«{t}» en dos renglones");
        }
        assert!(empieza(&ts, "feat/otra-rama").0.contains('…'));
        // El grabado, tenue, a la derecha de los renglones: hay algo dibujado entre ellos y el borde.
        let pixels = render(app.view(), size(&app));
        let fondo = px(&pixels, app.window.width, peek.x + 10.0, peek.y + 6.0);
        let medio = peek.y + peek.h / 3.0;
        assert!(
            ((limite + 4.0) as usize..(peek.x + peek.w - 2.0) as usize).any(|x| px(
                &pixels,
                app.window.width,
                x as f32,
                medio
            ) != fondo),
            "sin grabado"
        );
    }

    /// El px más claro de `r`, por su rojo.
    fn mas_claro(pixels: &[u8], w: f32, r: Rectangle) -> u8 {
        (r.y as usize..(r.y + r.height).ceil() as usize)
            .flat_map(|y| {
                (r.x as usize..(r.x + r.width).ceil() as usize)
                    .map(move |x| px(pixels, w, x as f32, y as f32)[0])
            })
            .max()
            .unwrap_or(0)
    }

    // --- El panel fijo ---

    /// De la orilla del panel, por dentro de su borde, a sus textos; y lo que miden sus renglones.
    const MARGEN: f32 = 24.0;
    const DERECHA: f32 = 560.0 - 1.0 - MARGEN;

    /// Donde acaba lo que dice un renglón que abre algo, desde la orilla del panel: antes de su «›» y lo que la separa.
    fn antes_de_la_flecha(app: &App) -> f32 {
        DERECHA - FLECHA_HUECO - ancho_de(app, FLECHA, NOTA[0])
    }

    /// El evento de `agent` en el pie de `pane`, que empezó hace `hace` segundos.
    pub(crate) fn dice(
        app: &mut App,
        pane: PaneId,
        agent: &str,
        (state, kind, text): (RunState, BlockedKind, &str),
        hace: u64,
    ) {
        let hora = app.hora.duration_since(SystemTime::UNIX_EPOCH).unwrap();
        let fields = vec![Field::Event {
            state: Some(state),
            text: text.into(),
            time: "00:00".into(),
            button: "agent-panel".into(),
            agent: agent.into(),
            since: Some(hora.as_secs() - hace),
            kind,
        }];
        let pane = app.pane_ref(pane);
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Status { pane, fields },
        ));
    }

    const PIDE: (RunState, BlockedKind, &str) =
        (RunState::Blocked, BlockedKind::Permission, "Pide permiso");
    pub(crate) const TRABAJA: (RunState, BlockedKind, &str) =
        (RunState::Working, BlockedKind::None, "Trabajando");

    fn comando(linea: &str, fuente: &'static str, nota: Option<&str>) -> Comando {
        Comando {
            linea: linea.into(),
            fuente,
            nota: nota.map(Into::into),
        }
    }

    fn mesa_de(titulos: &[&str]) -> Mesa {
        let hoja = NodoGuardado::Leaf(PanelMesa {
            cwd: Some("/x/tsuba".into()),
            programa: None,
            comando: None,
        });
        Mesa {
            tabs: titulos
                .iter()
                .map(|titulo| TabMesa {
                    titulo: (*titulo).into(),
                    name: None,
                    rama: None,
                    root: hoja.clone(),
                })
                .collect(),
        }
    }

    /// Una app con el proyecto `nombre` en sus pestañas y con su grabado.
    fn proyecto(nombre: &str, pestanas: &[&str], grabado: Grabado) -> (App, ProyectoId) {
        crate::palette::tests::space_mono();
        crate::palette::tests::space_grotesk();
        crate::palette::tests::fraunces();
        crate::caras::tests::ghost_font_installed();
        let id = repo_id(nombre);
        let tabs: Vec<(&str, &ProyectoId)> = pestanas.iter().map(|t| (*t, &id)).collect();
        let mut app = with_projects(&tabs, 0);
        app.lang = "es";
        let _ = app.update(Message::GenericasListas(tramar_genericas()));
        app.proyectos
            .cambiar(&id, None, None, None, Some(grabado), None);
        (app, id)
    }

    /// Un proceso de verdad en `pane`, con `dir` como su carpeta.
    pub(crate) fn en_carpeta(app: &mut App, pane: PaneId, dir: &str) {
        crate::tab_life::tests::ready(app);
        let sleep = tsuba_term::CommandSpec {
            program: "sleep".into(),
            args: vec!["30".into()],
        };
        let size = app.grid_size(app.body());
        app.spawn(pane, size, Some("/".into()), Some(sleep), None)
            .expect("el panel");
        app.panes.get_mut(&pane).expect("el panel").pwd = Some(dir.into());
    }

    /// El primero del boceto: tsuba con dos agentes, cuatro worktrees, su uso, su Mesa y tres comandos.
    fn tsuba_del_boceto() -> (App, ProyectoId, Leido) {
        let (mut app, id) = proyecto("tsuba", &["t1", "t2"], Grabado::Oni);
        en_carpeta(&mut app, 100, "/x/tsuba");
        app.tabs[1].rama = Some("plan-8-temas".into());
        dice(&mut app, 100, "claude", TRABAJA, 70);
        dice(&mut app, 101, "claude", PIDE, 125);
        app.secciones.insert("/x/tsuba".into(), vec![hoy()]);
        let leido = Leido {
            worktrees: vec![
                (wt("/x/tsuba", "main", true), Some(0)),
                (wt("/x/tsuba-8", "plan-8-temas", false), Some(12)),
                (wt("/x/tsuba-9", "plan-9-ajustes-cuentas", false), Some(0)),
                (wt("/x/tsuba-b", "bloques", false), Some(0)),
            ],
            comandos: vec![
                comando("cargo test --workspace", "Cargo.toml", None),
                comando(
                    "cargo build --release",
                    "README",
                    Some("la app y sus plugins"),
                ),
                comando("scripts/vt.sh mac", "README", Some("libghostty, una vez")),
            ],
        };
        (app, id, leido)
    }

    /// El segundo: kiosko-api con lo que pide algo de GitHub, sin agentes.
    fn kiosko_del_boceto() -> (App, ProyectoId, Leido) {
        let (app, id) = {
            let (mut app, id) = proyecto("kiosko-api", &["s1"], Grabado::Seneca);
            en_carpeta(&mut app, 100, "/x/kiosko-api");
            let uso = Seccion {
                rows: vec![
                    titulos_de_uso(),
                    fila_de_uso("Costo", "$4.10", "$61.20"),
                    fila_de_uso("Tokens", "0.6 M", "8.4 M"),
                    fila_de_uso("Tiempo con agentes", "0 h 40", "6 h 05"),
                    fila_de_uso("Commits", "2", "19"),
                ],
                ..hoy()
            };
            // «Uso» llega antes que GitHub.
            app.secciones
                .insert("/x/kiosko-api".into(), vec![uso, github()]);
            (app, id)
        };
        let leido = Leido {
            worktrees: vec![
                (wt("/x/kiosko-api", "main", true), Some(0)),
                (
                    wt(
                        "/x/kiosko-api-885",
                        "feat/885-catalogo-con-las-portadas-de-cada-libro",
                        false,
                    ),
                    Some(3),
                ),
            ],
            comandos: vec![
                comando("make check", "Makefile", None),
                comando("make test", "Makefile", None),
            ],
        };
        (app, id, leido)
    }

    /// Una sección con solo una línea, como la que no tiene datos.
    fn sin_datos(de: Seccion, text: &str, action: Option<(&str, &str)>) -> Seccion {
        Seccion {
            rows: vec![Row::Note {
                text: text.into(),
                tone: Tone::Dim,
            }],
            action: action.map(|(t, b)| (t.into(), b.into())),
            ..de
        }
    }

    /// El tercero: kandy sin conexión, sin agentes en la semana y sin comandos.
    fn kandy_del_boceto() -> (App, ProyectoId, Leido) {
        let (mut app, id) = proyecto("kandy", &["k1"], Grabado::Casco);
        en_carpeta(&mut app, 100, "/x/kandy");
        let red = "No hay conexión. Lo último es de hace 12 min.";
        let uso = "Ningún agente ha trabajado aquí esta semana.";
        app.secciones.insert(
            "/x/kandy".into(),
            vec![
                sin_datos(
                    github(),
                    red,
                    Some(("Reintentar", "seccion:reintentar:a/kandy")),
                ),
                sin_datos(hoy(), uso, None),
            ],
        );
        let leido = Leido {
            worktrees: vec![(wt("/x/kandy", "main", true), Some(0))],
            comandos: Vec::new(),
        };
        (app, id, leido)
    }

    /// El `scrollable` del panel: su lugar y lo que mide lo que se desplaza.
    struct Cuerpo(Option<(Rectangle, Rectangle)>);

    impl Operation for Cuerpo {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&Id>,
            bounds: Rectangle,
            content: Rectangle,
            _: Vector,
            _: &mut dyn operation::Scrollable,
        ) {
            if id == Some(&Id::new(CUERPO)) {
                self.0 = Some((bounds, content));
            }
        }
    }

    /// Dónde va lo que se desplaza y cuánto mide de verdad su contenido.
    fn cuerpo(app: &App) -> (Rectangle, Rectangle) {
        let renderer = headless();
        let mut element = app.view();
        let mut tree = Tree::new(element.as_widget());
        let limits = Limits::new(Size::ZERO, app.window);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let mut visto = Cuerpo(None);
        element
            .as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut visto);
        visto.0.expect("el cuerpo del panel")
    }

    fn ventana(app: &mut App, w: f32, h: f32) {
        let _ = app.update(Message::Window(iced::window::Event::Resized(Size::new(
            w, h,
        ))));
        let _ = app.update(Message::Frame(app.now + LENTO));
    }

    fn medio(r: Rectangle) -> f32 {
        r.y + r.height / 2.0
    }

    /// Los textos del panel de `id`, sin los del marco ni los de la terminal.
    fn del_panel(app: &App, id: &ProyectoId) -> Vec<(String, Rectangle)> {
        let at = app.panel_rect(id);
        textos(app)
            .into_iter()
            .filter(|(_, r)| r.x >= at.x && r.x < at.x + at.w && r.y >= at.y && r.y < at.y + at.h)
            .collect()
    }

    /// Teclea `texto` como lo reparte iced: cada letra, primero al campo con foco y, si no lo hay, a la app.
    fn teclea(ui: &mut Ui, app: &mut App, texto: &str) {
        for c in texto.chars() {
            let c = c.to_string();
            let letra = Key::Character(c.as_str().into());
            let Message::Key(ev) = tecla(letra, Code::KeyA, Modifiers::empty(), Some(&c)) else {
                unreachable!()
            };
            ui.send(app, ev);
        }
    }

    /// Abre el campo «Rama» del panel de `id`, con el foco.
    fn abre_rama(ui: &mut Ui, app: &mut App, id: &ProyectoId) {
        let _ = app.update(Message::PanelNuevo(id.clone()));
        assert!(ui.focus(app, RAMA));
    }

    /// Lo escrito en «Rama» y cuántas teclas llegaron a un panel de la terminal.
    fn escrito(app: &App) -> (&str, usize) {
        let sent = app.sent.borrow();
        let teclas = sent.iter().filter(|(_, c)| matches!(c, Cmd::Key(_)));
        (
            app.panel_rama.as_deref().unwrap_or_default(),
            teclas.count(),
        )
    }

    #[test]
    fn typing_a_branch_survives_the_agents() {
        let (mut app, id) = proyecto("tsuba", &["t1", "t2"], Grabado::Oni);
        fijo(&mut app, &id, leido_de("tsuba"));
        let mut ui = Ui::new(&app);
        abre_rama(&mut ui, &mut app, &id);
        teclea(&mut ui, &mut app, "ab");
        // Un agente pide permiso a media palabra, otro empieza a trabajar y los dos se van.
        dice(&mut app, 101, "claude", PIDE, 0);
        teclea(&mut ui, &mut app, "cd");
        assert_eq!(escrito(&app), ("abcd", 0));
        dice(&mut app, 100, "codex", TRABAJA, 0);
        teclea(&mut ui, &mut app, "ef");
        let listo = (RunState::Done, BlockedKind::None, "Listo");
        for pane in [100, 101] {
            dice(&mut app, pane, "claude", listo, 0);
            teclea(&mut ui, &mut app, "g");
        }
        // Y llega la sección de un plugin.
        app.secciones.insert("/x/tsuba".into(), vec![github()]);
        teclea(&mut ui, &mut app, "h");
        assert_eq!(escrito(&app), ("abcdefggh", 0));
    }

    #[test]
    fn typing_a_branch_survives_the_reading() {
        let (mut app, id) = proyecto("tsuba", &["t1"], Grabado::Oni);
        let _ = app.update(Message::FijarProyecto(id.clone()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let mut ui = Ui::new(&app);
        abre_rama(&mut ui, &mut app, &id);
        teclea(&mut ui, &mut app, "ab");
        // La lectura termina a media palabra, y otra trae más worktrees.
        assert!(hay(&textos(&app), "leyendo…"));
        let mut leido = leido_de("tsuba");
        llega(&mut app, &id, leido.clone());
        teclea(&mut ui, &mut app, "cd");
        leido
            .worktrees
            .push((wt("/x/tsuba-9", "otra", false), None));
        llega(&mut app, &id, leido);
        teclea(&mut ui, &mut app, "ef");
        assert_eq!(escrito(&app), ("abcdef", 0));
    }

    #[test]
    fn typing_a_branch_survives_the_welcome_notice() {
        // El aviso al volver va debajo del panel en la ventana y se va solo, a los 12 s.
        let (mut app, id) = proyecto("tsuba", &["t1"], Grabado::Oni);
        let regreso = Regreso {
            terminales: 1,
            away: Duration::from_secs(3600),
            terminaron: Vec::new(),
            esperan: Vec::new(),
        };
        app.aviso = Some(Aviso::new(regreso, app.now));
        fijo(&mut app, &id, leido_de("tsuba"));
        let mut ui = Ui::new(&app);
        abre_rama(&mut ui, &mut app, &id);
        teclea(&mut ui, &mut app, "ab");
        app.aviso_vence(app.now + crate::salir::AVISO_FOR);
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert!(app.aviso.is_none());
        teclea(&mut ui, &mut app, "cd");
        assert_eq!(escrito(&app), ("abcd", 0));
    }

    #[test]
    fn typing_a_branch_survives_the_layer_that_leaves() {
        // La paleta se va debajo del panel: cuando termina de irse, el panel toma su lugar en la ventana.
        let (mut app, id) = proyecto("tsuba", &["t1"], Grabado::Oni);
        let _ = app.update(Message::FijarProyecto(id.clone()));
        // Empieza a irse dentro de una hora: lo que tarde la máquina en armar la ventana no la alcanza.
        let luego = app.now + Duration::from_secs(3600);
        app.layers.open(Layer::Palette, luego);
        app.layers.open(Layer::Proyecto(id.clone()), luego + LENTO);
        let mut ui = Ui::new(&app);
        abre_rama(&mut ui, &mut app, &id);
        assert_eq!(app.layers.visible(app.now).len(), 2);
        let task = app.update(Message::Frame(luego + 2 * LENTO));
        assert_eq!(app.layers.visible(app.now).len(), 1);
        ui.hace(&app, task);
        teclea(&mut ui, &mut app, "ab");
        assert_eq!(escrito(&app), ("ab", 0));
    }

    /// Cuánto está corrido cada panel que se ve.
    struct Corridos(Vec<f32>);

    impl Operation for Corridos {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&Id>,
            _: Rectangle,
            _: Rectangle,
            corrido: Vector,
            _: &mut dyn operation::Scrollable,
        ) {
            if id == Some(&Id::new(CUERPO)) {
                self.0.push(corrido.y);
            }
        }
    }

    #[test]
    fn another_project_starts_at_the_top() {
        // Con todas las pruebas corriendo, una lectura puede pasar de `FRESCO` antes de acabar y se manda a leer otra
        // vez: el hilo que la lee necesita un runtime.
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let _dentro = rt.enter();
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b)], 0);
        ventana(&mut app, 1200.0, 500.0);
        let largo = |name: &str| {
            let mut leido = leido_de(name);
            let otra = leido.worktrees[1].clone();
            leido.worktrees.extend(vec![otra; 30]);
            leido
        };
        // B ya se leyó: al pasar a él no se lee otra vez.
        fijo(&mut app, &b, largo("b"));
        fijo(&mut app, &a, largo("a"));
        let mut ui = Ui::new(&app);
        let corridos = |ui: &mut Ui, app: &App| {
            let mut visto = Corridos(Vec::new());
            ui.run(app, &mut visto);
            visto.0
        };
        let at = app.panel_rect(&a);
        let sobre = Point::new(at.x + 200.0, at.y + CABEZA + 100.0);
        let baja = |ui: &mut Ui, app: &mut App| {
            ui.mouse(app, mouse::Event::CursorMoved { position: sobre });
            let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: -400.0 };
            ui.mouse(app, mouse::Event::WheelScrolled { delta });
        };
        baja(&mut ui, &mut app);
        assert_eq!(corridos(&mut ui, &app), [400.0]);
        // Al pasar a B, desde arriba: mientras A se va y cuando ya se fue.
        let task = app.update(Message::ElegirProyecto(b.clone()));
        ui.hace(&app, task);
        assert_eq!(corridos(&mut ui, &app).last(), Some(&0.0));
        let task = app.update(Message::Frame(app.now + LENTO));
        ui.hace(&app, task);
        assert_eq!(corridos(&mut ui, &app), [0.0]);
        // El mismo no se mueve: ni con otra lectura ni si se vuelve a fijar.
        baja(&mut ui, &mut app);
        let task = app.update(Message::FijarProyecto(b.clone()));
        ui.hace(&app, task);
        llega(&mut app, &b, largo("b"));
        assert_eq!(corridos(&mut ui, &app), [400.0]);
        // Ni si se cierra y vuelve mientras se iba.
        let _ = app.update(esc());
        let task = app.update(Message::FijarProyecto(b));
        ui.hace(&app, task);
        assert_eq!(corridos(&mut ui, &app), [400.0]);
    }

    #[test]
    fn a_folder_outside_the_worktrees_has_no_branch() {
        let (mut app, id) = proyecto("tsuba", &["t1"], Grabado::Oni);
        app.tabs[0].rama = Some("plan-8-temas".into());
        dice(&mut app, 100, "claude", TRABAJA, 70);
        let rama = |app: &App| app.agentes_de(&id)[0].rama.clone();
        let suya = Some("plan-8-temas".to_owned());
        // Sin saber su carpeta, la de su pestaña.
        fijo(&mut app, &id, leido_de("tsuba"));
        assert_eq!(rama(&app), suya);
        // En un worktree del proyecto, la de ese.
        en_carpeta(&mut app, 100, "/x/tsuba-plan/src");
        assert_eq!(rama(&app), Some("v1/plan".to_owned()));
        // Fuera de todos, ninguna: el renglón dice solo quién es.
        app.panes.get_mut(&100).expect("el panel").pwd = Some("/x/otra".into());
        assert_eq!(rama(&app), None);
        assert!(hay(&textos(&app), "claude"));
        // Si todavía no se leen los worktrees, no se sabe si está fuera: la de su pestaña.
        app.paneles.clear();
        assert_eq!(rama(&app), suya);
    }

    #[test]
    fn an_empty_worktree_list_is_not_a_reading() {
        let (mut app, id) = proyecto("tsuba", &["t1"], Grabado::Oni);
        app.tabs[0].rama = Some("plan-8-temas".into());
        dice(&mut app, 100, "claude", TRABAJA, 70);
        en_carpeta(&mut app, 100, "/x/tsuba-plan/src");
        // Un repo tiene al menos su checkout: sin ninguno, git falló, y vale la rama de la pestaña.
        let mut leido = leido_de("tsuba");
        leido.worktrees.clear();
        fijo(&mut app, &id, leido);
        assert_eq!(app.agentes_de(&id)[0].rama.as_deref(), Some("plan-8-temas"));
    }

    #[test]
    fn the_panel_is_as_tall_as_its_content() {
        let (mut app, id, leido) = kandy_del_boceto();
        fijo(&mut app, &id, leido);
        let (at, body) = (app.panel_rect(&id), app.body());
        assert_eq!((at.x, at.y, at.w), (app.partida_rect().x, body.y, 560.0));
        assert!(at.h < body.h - 100.0, "{at:?} {body:?}");
        // Un clic justo arriba de su borde de abajo se lo queda el panel; justo debajo, sigue a la terminal.
        let a_la_terminal = |app: &mut App, y: f32| {
            let enviados = sends(app, Point::new(at.x + 200.0, y));
            enviados
                .iter()
                .any(|m| matches!(m, Message::Mouse { pane: 100, .. }))
        };
        assert!(!a_la_terminal(&mut app, at.y + at.h - 3.0));
        assert!(a_la_terminal(&mut app, at.y + at.h + 3.0));

        // La cuenta (`panel_rect`) y lo que ocupa el contenido, en cada caso.
        let cuadra = |app: &App, id: &ProyectoId, que: &str| {
            let (vista, adentro) = cuerpo(app);
            let at = app.panel_rect(id);
            assert!(
                (adentro.height - (at.h - 2.0 - CABEZA)).abs() < 0.5,
                "{que}: mide {} y la cuenta dice {}",
                adentro.height,
                at.h - 2.0 - CABEZA
            );
            assert!(
                (vista.height - adentro.height).abs() < 0.5,
                "{que}: {vista:?}"
            );
            // El último renglón deja abajo el margen del boceto.
            let ts = del_panel(app, id);
            let (t, ultimo) = ts
                .iter()
                .max_by(|a, b| (a.1.y + a.1.height).total_cmp(&(b.1.y + b.1.height)))
                .unwrap();
            let abajo = at.y + at.h - ultimo.y - ultimo.height;
            // Con los 7 px que un renglón deja bajo su texto, si termina en uno.
            let justo = |px: f32| (abajo - 1.0 - CUERPO_BOTTOM - px).abs() < 0.5;
            assert!(justo(0.0) || justo(7.0), "{que}: «{t}» deja {abajo}");
        };
        cuadra(&app, &id, "kandy");
        // Angosto, las líneas largas se parten en más renglones.
        ventana(&mut app, 400.0, 800.0);
        assert!(app.panel_rect(&id).w < 360.0);
        cuadra(&app, &id, "kandy, angosto");
        // El campo «Rama», y mientras se lee.
        let (mut app, id, leido) = kandy_del_boceto();
        let _ = app.update(Message::FijarProyecto(id.clone()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        cuadra(&app, &id, "leyendo");
        llega(&mut app, &id, leido);
        let sin = app.panel_rect(&id).h;
        let _ = app.update(Message::PanelNuevo(id.clone()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        cuadra(&app, &id, "el campo Rama");
        assert_eq!(app.panel_rect(&id).h, sin + 30.0);
        for (que, (mut app, id, leido)) in [
            ("tsuba", tsuba_del_boceto()),
            ("kiosko", kiosko_del_boceto()),
        ] {
            ventana(&mut app, 1200.0, 1000.0);
            fijo(&mut app, &id, leido);
            cuadra(&app, &id, que);
        }
        // Cada clase de renglón que puede mandar un plugin.
        let (mut app, id, leido) = kandy_del_boceto();
        let nota = |text: &str| Row::Note {
            text: text.into(),
            tone: Tone::Ink,
        };
        let paso = Row::Step {
            mark: "→".into(),
            tone: Tone::Amber,
            what: "Pedir aprobación".into(),
            file: None,
            note: "a la org".into(),
            when: "14:02".into(),
            button: Some("pedir".into()),
            marked: false,
        };
        let raros = vec![
            nota(
                "una nota que no cabe en un renglón porque dice y dice cosas hasta pasarse del ancho del panel",
            ),
            paso,
            Row::Metric {
                value: "12".into(),
                label: "pruebas".into(),
                tone: Tone::Green,
                button: None,
            },
            fila_de_uso("suelta", "1", "2"),
            Row::Turn {
                who: "TÚ".into(),
                text: "hola".into(),
                meta: "14:00".into(),
            },
            Row::Diff {
                lines: vec![('+', "uno".into()), ('-', "dos".into())],
            },
            nota("fin"),
        ];
        app.secciones.insert(
            "/x/kandy".into(),
            vec![Seccion {
                rows: raros,
                ..github()
            }],
        );
        fijo(&mut app, &id, leido);
        cuadra(&app, &id, "cada clase de renglón");
    }

    #[test]
    fn a_tall_panel_scrolls_under_its_header() {
        let (mut app, id, mut leido) = tsuba_del_boceto();
        for i in 4..30 {
            leido.worktrees.push((
                wt(&format!("/x/tsuba-{i}"), &format!("rama-{i}"), false),
                Some(0),
            ));
        }
        fijo(&mut app, &id, leido);
        ventana(&mut app, 1200.0, 500.0);
        let (at, body) = (app.panel_rect(&id), app.body());
        assert_eq!((at.y, at.h), (body.y, body.h));
        let (vista, adentro) = cuerpo(&app);
        assert!((vista.y - (at.y + 1.0 + CABEZA)).abs() < 0.5, "{vista:?}");
        assert!(adentro.height > vista.height + 500.0, "{adentro:?}");
        // Desplazado hasta el final, el encabezado es el mismo y abajo está el último comando, entero.
        let sobre = Point::new(at.x + 200.0, vista.y + 100.0);
        let arriba = render(app.view(), size(&app));
        let abajo = pinta_tras_rueda(app.view(), size(&app), sobre, -1e6);
        let w = app.window.width;
        let region = |pixels: &[u8], y0: f32, y1: f32| {
            (y0 as usize..y1 as usize)
                .flat_map(|y| (at.x as usize + 1..(at.x + at.w) as usize - 1).map(move |x| (x, y)))
                .map(|(x, y)| px(pixels, w, x as f32, y as f32))
                .collect::<Vec<_>>()
        };
        let cabeza = (at.y + 1.0, vista.y);
        assert!(region(&arriba, cabeza.0, cabeza.1) == region(&abajo, cabeza.0, cabeza.1));
        assert!(region(&arriba, vista.y, at.y + at.h) != region(&abajo, vista.y, at.y + at.h));
        let ultimo = donde(&textos(&app), "scripts/vt.sh mac");
        let corrido = adentro.height - vista.height;
        let se_ve = Rectangle {
            y: ultimo.y - corrido,
            ..ultimo
        };
        assert!(se_ve.y > vista.y && se_ve.y + se_ve.height <= at.y + at.h - 22.0);
        assert!(entintado(&abajo, w, se_ve), "{se_ve:?}");
        // Los renglones de abajo no se ven en el encabezado, ni pasan del panel.
        let fuera = Rectangle::new(
            Point::new(at.x + 4.0, at.y + at.h + 1.0),
            Size::new(at.w - 8.0, 4.0),
        );
        assert!(!entintado(&abajo, w, fuera));
    }

    #[test]
    fn the_header_has_face_name_and_path() {
        let (mut app, id, leido) = tsuba_del_boceto();
        app.proyectos.cambiar(
            &id,
            None,
            Some(Lema {
                kanji: Some('鍔'),
                frase: "la guarda".into(),
            }),
            None,
            Some(Grabado::Oni),
            None,
        );
        fijo(&mut app, &id, leido);
        let at = app.panel_rect(&id);
        let w = app.window.width;
        let pixels = render(app.view(), size(&app));
        let ts = del_panel(&app, &id);
        // La cara en su cuadro de 56, el nombre de 38 px y, debajo, la ruta.
        let (cara_x, cara_y) = (at.x + 1.0 + MARGEN, at.y + 1.0 + 120.0 - 32.0 - 56.0);
        let (nombre, ruta, esc) = (
            donde(&ts, "tsuba"),
            donde(&ts, "/x/tsuba"),
            donde(&ts, "Esc"),
        );
        assert!(
            (nombre.x - (cara_x + 56.0 + 16.0)).abs() < 1.0,
            "{nombre:?}"
        );
        assert_eq!((nombre.height, ruta.height), (38.0, 12.0));
        assert!((nombre.y - cara_y).abs() < 1.0 && ruta.x == nombre.x);
        assert!(
            (ruta.y + ruta.height - (cara_y + 56.0)).abs() < 1.0,
            "{ruta:?}"
        );
        for r in [nombre, ruta, esc] {
            assert!(entintado(&pixels, w, r), "{r:?}");
        }
        let cara = Rectangle::new(
            Point::new(cara_x + 8.0, cara_y + 8.0),
            Size::new(40.0, 40.0),
        );
        assert!(entintado(&pixels, w, cara), "la cara");
        // Su borde y, en medio de la letra y el borde, el fondo.
        assert!(entintado(
            &pixels,
            w,
            Rectangle::new(Point::new(cara_x + 10.0, cara_y), Size::new(30.0, 1.0))
        ));
        // «Esc», arriba a la derecha, es un botón que cierra.
        assert!(esc.x > at.x + at.w - 60.0 && esc.y < at.y + 40.0);
        click(&mut app, esc.center());
        assert_eq!(app.layers.top(), None);
        // Lo que se fue: el rótulo, el lema, la meta vertical y las mayúsculas.
        for (t, _) in &ts {
            let otro = ["PROYECTO", "ESC", "la guarda", "WORKTREES"];
            assert!(otro.iter().all(|o| !t.contains(o)), "{t}");
        }
    }

    #[test]
    fn the_engraving_stays_in_the_header() {
        let pinta = |g: Grabado| {
            let (mut app, id, leido) = tsuba_del_boceto();
            app.proyectos.cambiar(&id, None, None, None, Some(g), None);
            fijo(&mut app, &id, leido);
            let pixels = render(app.view(), size(&app));
            (pixels, app.panel_rect(&id), app.window.height)
        };
        let (uno, at, alto) = pinta(Grabado::Oni);
        let w = uno.len() as f32 / 4.0 / alto;
        for g in [Grabado::Menpo, Grabado::Ronin, Grabado::Seneca] {
            let (otro, ..) = pinta(g);
            let distintos = |y0: f32, y1: f32| {
                (y0 as usize..y1 as usize)
                    .flat_map(|y| (0..w as usize).map(move |x| (x as f32, y as f32)))
                    .filter(|&(x, y)| {
                        // Un nivel es el redondeo del desvanecido.
                        let (a, b) = (px(&uno, w, x, y), px(&otro, w, x, y));
                        a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 1)
                    })
                    .collect::<Vec<_>>()
            };
            // Del encabezado para abajo, y arriba de él, ni un px depende del grabado.
            let fin = at.y + 1.0 + CABEZA;
            assert_eq!(distintos(fin, alto).len(), 0, "{g:?}");
            assert_eq!(distintos(0.0, at.y + 1.0).len(), 0, "{g:?}");
            let en = distintos(at.y + 1.0, fin);
            assert!(en.len() > 2_000, "{g:?}: {}", en.len());
            // Todo a la derecha: la cara del proyecto y el nombre no cambian.
            let izquierda = en.iter().map(|p| p.0).fold(w, f32::min);
            assert!(izquierda > at.x + 190.0, "{g:?}: {}", izquierda - at.x);
            assert!(en.iter().all(|p| p.0 < at.x + at.w - 1.0), "{g:?}");
        }
    }

    #[test]
    fn the_summary_shows_the_face_above_its_line() {
        let pinta = |g: Grabado| {
            let (mut app, a) = como_el_boceto();
            app.proyectos.cambiar(&a, None, None, None, Some(g), None);
            let _ = app.update(Message::AsomarProyecto(a.clone()));
            llega(&mut app, &a, leido_de("tsuba"));
            let raya = donde(&textos(&app), "RAMA").y - SEC_BOTTOM;
            let pixels = render(app.view(), size(&app));
            (pixels, app.resumen_rect(&a), raya, app.window.width)
        };
        let (uno, at, raya, w) = pinta(Grabado::Ronin);
        for g in [Grabado::Kabuto, Grabado::Menpo, Grabado::Seneca] {
            let (otro, ..) = pinta(g);
            let distintos: Vec<_> = (at.y as usize..(at.y + at.h) as usize)
                .flat_map(|y| (at.x as usize..(at.x + at.w) as usize).map(move |x| (x, y)))
                .map(|(x, y)| (x as f32, y as f32))
                .filter(|&(x, y)| {
                    let (a, b) = (px(&uno, w, x, y), px(&otro, w, x, y));
                    a.iter().zip(b).any(|(a, b)| a.abs_diff(b) > 1)
                })
                .collect();
            // Nada detrás de los renglones ni contra el borde derecho, donde se cortaba.
            assert!(distintos.iter().all(|p| p.1 < raya), "{g:?}");
            assert!(distintos.iter().all(|p| p.0 < at.x + at.w - 20.0), "{g:?}");
            assert!(distintos.len() > 2_000, "{g:?}: {}", distintos.len());
        }
    }

    #[test]
    fn every_engraving_shows_its_eyes() {
        // A qué altura están los ojos en cada PNG, en px, medidos a mano sobre la imagen; en el ronin, donde el sombrero
        // deja ver la cara. La armadura no tiene: su imagen empieza en el cuello.
        let ojos = [
            (Grabado::Crisipo, 380.0),
            (Grabado::Seneca, 265.0),
            (Grabado::Quilon, 328.0),
            (Grabado::Casco, 495.0),
            (Grabado::Samurai, 203.0),
            (Grabado::Menpo, 410.0),
            (Grabado::Estoico, 365.0),
            (Grabado::Hoplita, 375.0),
            (Grabado::Oni, 357.0),
            (Grabado::Ronin, 118.0),
            (Grabado::Kabuto, 425.0),
            (Grabado::Taisho, 465.0),
            (Grabado::Cuernos, 410.0),
            (Grabado::Katana, 255.0),
        ];
        assert_eq!(ojos.len() + 1, TODOS.len());
        // Caen en el tercio de en medio del encabezado.
        for (g, ojo) in ojos {
            let r = arte_de_cabeza(g, 558.0);
            let y = r.y + ojo * r.height / g.tamano().1;
            assert!(
                (CABEZA / 3.0..CABEZA * 2.0 / 3.0).contains(&y),
                "{g:?}: {y}"
            );
        }
        // Y el grabado llega hasta abajo.
        for g in TODOS {
            let r = arte_de_cabeza(g, 558.0);
            assert!(r.y + r.height >= CABEZA, "{g:?}");
            assert!((r.x + r.width - (558.0 - 44.0)).abs() < 0.5, "{g:?}");
        }
    }

    #[test]
    fn waiting_agents_go_first() {
        let pestanas = ["a", "b", "c", "d", "e", "f", "g"];
        let (mut app, id) = proyecto("tsuba", &pestanas, Grabado::Oni);
        let otro = repo_id("otro");
        for (i, tab) in app.tabs.iter_mut().enumerate().skip(1) {
            tab.rama = Some(format!("r{i}"));
        }
        // El del último panel es de otro proyecto.
        app.tabs[6].proyecto = otro.clone();
        let falla = (RunState::Error, BlockedKind::None, "Error");
        let pregunta = (
            RunState::Blocked,
            BlockedKind::Question,
            "Espera tu respuesta",
        );
        dice(&mut app, 100, "claude", TRABAJA, 70);
        dice(&mut app, 101, "codex", TRABAJA, 3600);
        dice(&mut app, 102, "claude", falla, 30);
        dice(&mut app, 103, "claude", pregunta, 10);
        dice(&mut app, 104, "claude", PIDE, 125);
        dice(
            &mut app,
            105,
            "claude",
            (RunState::Done, BlockedKind::None, "Listo"),
            9999,
        );
        dice(&mut app, 106, "claude", PIDE, 9999);
        // Los que piden, el que lleva más tiempo antes; luego el que falló y los que trabajan. A lo más cuatro.
        let vistos = |app: &App| -> Vec<(PaneId, Option<String>, RunState)> {
            app.agentes_de(&id)
                .into_iter()
                .map(|a| (a.pane, a.rama, a.state))
                .collect()
        };
        let rama = |r: &str| Some(r.to_owned());
        assert_eq!(
            vistos(&app),
            [
                (104, rama("r4"), RunState::Blocked),
                (103, rama("r3"), RunState::Blocked),
                (102, rama("r2"), RunState::Error),
                (101, rama("r1"), RunState::Working),
            ]
        );
        // El que terminó, el de otro proyecto y el quinto no salen. El aviso de otro plugin no es de un agente.
        dice(&mut app, 104, "", PIDE, 125);
        assert_eq!(vistos(&app)[0].0, 103);
        // En el panel, arriba de todo, en ese orden, con lo mismo que dice la barra.
        dice(&mut app, 104, "claude", PIDE, 125);
        fijo(&mut app, &id, leido_de("tsuba"));
        let ts = del_panel(&app, &id);
        let hora = crate::status::clock(app.hora - Duration::from_secs(30));
        let orden = [
            ("claude en r4", "pide permiso, hace 2 min".to_owned()),
            ("claude en r3", "espera tu respuesta, ahora".to_owned()),
            ("claude en r2", format!("error, {hora}")),
            ("codex en r1", "trabajando, 1 h".to_owned()),
        ];
        let mut y = 0.0;
        for (quien, estado) in &orden {
            let (q, e) = (donde(&ts, quien), donde(&ts, estado));
            assert!(
                q.y > y && (medio(q) - medio(e)).abs() < 1.5,
                "{quien}: {q:?} {e:?}"
            );
            assert!(
                (e.x + e.width - (app.panel_rect(&id).x + antes_de_la_flecha(&app))).abs() < 2.0,
                "{e:?}"
            );
            y = q.y;
        }
        assert!(y < donde(&ts, "Worktrees").y);
        // Sin la rama de su pestaña, la del checkout principal.
        dice(&mut app, 100, "claude", PIDE, 9999);
        assert_eq!(vistos(&app)[0], (100, rama("main"), RunState::Blocked));
        // En inglés, lo que es de la app.
        app.lang = "en";
        assert!(hay(&textos(&app), "claude in r4"));
        assert!(hay(&textos(&app), "pide permiso, 2 min ago"));
        // Sin agentes, esa parte no existe: Worktrees sube.
        app.lang = "es";
        let con = donde(&textos(&app), "Worktrees").y;
        app.fields.clear();
        assert!(donde(&textos(&app), "Worktrees").y < con - 120.0);
    }

    #[test]
    fn only_a_permission_has_a_background() {
        let (mut app, id, leido) = tsuba_del_boceto();
        app.tabs[1].rama = Some("plan-8-temas".into());
        fijo(&mut app, &id, leido);
        let fondo_de = |app: &App, t: &str| {
            let r = donde(&del_panel(app, &id), t);
            let pixels = render(app.view(), size(app));
            // Entre el nombre y el estado no hay letras.
            px(&pixels, app.window.width, r.x + r.width + 12.0, medio(r))
        };
        // Lo que pide va en ámbar; lo que trabaja, apagado; lo que falló, en óxido.
        let estado = |app: &App, t: &str| {
            let r = empieza(&del_panel(app, &id), t).1;
            let pixels = render(app.view(), size(app));
            (pixels, app.window.width, r)
        };
        let (pixels, w, r) = estado(&app, "pide permiso");
        assert!(mas_claro(&pixels, w, r) > 0xb0 && !oxidado(&pixels, w, r));
        let (pixels, w, r) = estado(&app, "trabajando");
        assert!(apagado(mas_claro(&pixels, w, r)));
        let ambar = sobre(AMBER, 0.12, ALZADO);
        assert!(is(fondo_de(&app, "claude en plan-8-temas"), ambar));
        assert!(is(fondo_de(&app, "claude en main"), ALZADO));
        let pregunta = (
            RunState::Blocked,
            BlockedKind::Question,
            "Espera tu respuesta",
        );
        dice(&mut app, 101, "claude", pregunta, 10);
        assert!(is(fondo_de(&app, "claude en plan-8-temas"), ALZADO));
        dice(
            &mut app,
            101,
            "claude",
            (RunState::Error, BlockedKind::None, "Error"),
            10,
        );
        let (pixels, w, r) = estado(&app, "error, ");
        assert!(oxidado(&pixels, w, r));
    }

    #[test]
    fn an_agent_row_goes_to_its_pane() {
        let (mut app, id, leido) = tsuba_del_boceto();
        fijo(&mut app, &id, leido);
        assert_eq!(app.focused, Some(100));
        let _ = app.update(Message::PanelNuevo(id.clone()));
        let r = donde(&textos(&app), "claude en plan-8-temas");
        click(&mut app, Point::new(r.x + 300.0, medio(r)));
        assert_eq!((app.active, app.focused), (1, Some(101)));
        // El panel se quita de encima de la terminal, y con él lo que se escribía en «Rama».
        assert_eq!((app.layers.top(), &app.panel_rama), (None, &None));
        // Un panel que se cerró entre el dibujo y el clic no hace nada más.
        let _ = app.update(Message::IrAlPanel(999));
        assert_eq!((app.active, app.focused), (1, Some(101)));
    }

    /// El ratón de `ev` por la interfaz, y la app asentada después: cada mensaje que no es un cuadro pone su reloj en
    /// `Instant::now()`, unos ms después de abrirse el panel, que se vería apenas fundido.
    fn raton(ui: &mut Ui, app: &mut App, ev: mouse::Event) {
        ui.mouse(app, ev);
        let _ = app.update(Message::Frame(app.now + LENTO));
    }

    /// El panel de `tsuba_del_boceto`, fijo, con su interfaz viva en `t0` y el puntero sobre el renglón de `quien`, ya
    /// asentado en `t0 + MEDIO`: la app, su proyecto, el renglón, la interfaz y lo que dibujaba antes del puntero.
    fn encima_de(quien: &str, t0: Instant) -> (App, ProyectoId, Rectangle, Ui, Vec<u8>) {
        crate::palette::tests::space_mono();
        let (mut app, id, leido) = tsuba_del_boceto();
        fijo(&mut app, &id, leido);
        let r = donde(&del_panel(&app, &id), quien);
        let mut ui = Ui::new(&app);
        ui.cuadro(&mut app, t0);
        let antes = ui.pixeles(&app);
        raton(
            &mut ui,
            &mut app,
            mouse::Event::CursorMoved {
                position: Point::new(r.x + r.width + 40.0, medio(r)),
            },
        );
        ui.cuadro(&mut app, t0);
        ui.cuadro(&mut app, t0 + MEDIO);
        (app, id, r, ui, antes)
    }

    /// Lo que queda a la derecha de lo último que dice el renglón de `nombre`, hasta el borde del panel: donde va su
    /// «›», que no es un texto que se pueda buscar (`Tocable` no recorre su flecha).
    fn tras_la_nota(app: &App, id: &ProyectoId, nombre: &str) -> Rectangle {
        let ts = del_panel(app, id);
        let r = empieza(&ts, nombre).1;
        let fin = ts
            .iter()
            .filter(|(_, t)| (medio(*t) - medio(r)).abs() < 1.5)
            .map(|(_, t)| t.x + t.width)
            .fold(0.0, f32::max);
        let at = app.panel_rect(id);
        Rectangle::new(
            Point::new(fin + 1.0, r.y),
            Size::new(at.x + at.w - 2.0 - (fin + 1.0), r.height),
        )
    }

    /// La primera columna de `r` con un px de letra (algún canal sobre 70, que ni el panel ni sus fondos tienen), si
    /// hay.
    fn primera_letra(pixels: &[u8], w: f32, r: Rectangle) -> Option<f32> {
        (r.x as usize..(r.x + r.width).ceil() as usize)
            .find(|&x| {
                (r.y as usize..(r.y + r.height).ceil() as usize)
                    .any(|y| px(pixels, w, x as f32, y as f32).iter().any(|&c| c > 70))
            })
            .map(|x| x as f32)
    }

    /// La letra de `r` sobre su fondo, el de su primera columna: en el rojo, dónde cae su centro en x y cuánto sube su
    /// px más fuerte. Lo que es más oscuro que el fondo (fuera del renglón) no cuenta. El centro no depende del color de
    /// la letra, y lo que sube, a lo mismo de letra, es proporcional a lo que hay del fondo a su color.
    fn letra_en(pixels: &[u8], w: f32, r: Rectangle) -> (f32, f32) {
        let rojo = |x: usize, y: usize| f32::from(px(pixels, w, x as f32, y as f32)[0]);
        let ys = r.y as usize..(r.y + r.height).ceil() as usize;
        let fondo = rojo(r.x as usize, (r.y + r.height / 2.0) as usize);
        let (mut suma, mut momento, mut fuerte) = (0.0, 0.0, 0.0_f32);
        for x in r.x as usize..(r.x + r.width).ceil() as usize {
            for y in ys.clone() {
                let sube = (rojo(x, y) - fondo).max(0.0);
                suma += sube;
                momento += sube * x as f32;
                fuerte = fuerte.max(sube);
            }
        }
        assert!(suma > 0.0, "sin letra en {r:?}");
        (momento / suma, fuerte)
    }

    #[test]
    fn a_row_that_opens_has_an_arrow_that_moves() {
        use crate::tocable::{FLECHA_PX, FONDO_ENCIMA};

        let t0 = Instant::now();
        let (app, id, _, mut ui, antes) = encima_de("claude en main", t0);
        let w = app.window.width;
        // Su «›», a la derecha de su nota; encima, ya en `MEDIO`, se corrió `FLECHA_PX` a la derecha.
        let caja = tras_la_nota(&app, &id, "claude en main");
        let (quieta, apagada) = letra_en(&antes, w, caja);
        let (corrida, encendida) = letra_en(&ui.pixeles(&app), w, caja);
        assert!(
            (corrida - quieta - FLECHA_PX).abs() < 0.3,
            "{quieta} → {corrida}"
        );
        // En reposo va en `apagado` y encima sube a la tinta (Ruling del taisho, como el boceto): lo que sube su px más
        // fuerte crece como de `apagado` sobre el panel a tinta sobre el 6 %. En tinta las dos, sería menos de 1.
        let rojo = |c: Color| f32::from(c.into_rgba8()[0]);
        let fondo_encima = sobre(INK, FONDO_ENCIMA, ALZADO);
        let espera = (rojo(INK) - rojo(fondo_encima)) / (rojo(MUTED) - rojo(ALZADO));
        let k = encendida / apagada;
        assert!((k - espera).abs() < 0.12, "{k} contra {espera}");
        // Sin el puntero, la de los worktrees se queda; abren su pestaña, así que también la llevan.
        let wt = tras_la_nota(&app, &id, "plan-9-ajustes-cuentas");
        assert!(primera_letra(&antes, w, wt).is_some(), "{wt:?}");
        // Un comando no abre nada, corre: sin «›». Su letra sí se ve.
        let comando = tras_la_nota(&app, &id, "cargo test --workspace");
        assert_eq!(primera_letra(&antes, w, comando), None, "{comando:?}");
        let suyo = donde(&textos(&app), "cargo test --workspace");
        assert!(primera_letra(&antes, w, suyo).is_some(), "{suyo:?}");
        // Un renglón de plugin con botón tampoco (H13).
        let (mut app, id, leido) = kiosko_del_boceto();
        fijo(&mut app, &id, leido);
        let pixels = render(app.view(), size(&app));
        let w = app.window.width;
        let clic = empieza(&textos(&app), "#2151").1.center();
        assert_eq!(sends(&mut app, clic).len(), 1, "un renglón con botón");
        let de_plugin = tras_la_nota(&app, &id, "#2151");
        assert_eq!(primera_letra(&pixels, w, de_plugin), None, "{de_plugin:?}");
        let nota = donde(&textos(&app), "CI falla");
        assert!(primera_letra(&pixels, w, nota).is_some(), "{nota:?}");
    }

    #[test]
    fn a_pressed_row_keeps_its_arrow_lit() {
        use crate::tocable::FONDO_PRESION;

        let t0 = Instant::now();
        let (mut app, id, _, mut ui, antes) = encima_de("claude en main", t0);
        let caja = tras_la_nota(&app, &id, "claude en main");
        let (_, apagada) = letra_en(&antes, app.window.width, caja);
        // Presionar sigue encendido: el «›» se queda en tinta, sobre el fondo al 16 %. Si volviera a `apagado`,
        // parpadearía entre encima y presionado (Ruling del controlador).
        let t1 = t0 + Duration::from_millis(500);
        raton(
            &mut ui,
            &mut app,
            mouse::Event::ButtonPressed(mouse::Button::Left),
        );
        ui.cuadro(&mut app, t1);
        ui.cuadro(&mut app, t1 + RAPIDO);
        let (_, presionada) = letra_en(&ui.pixeles(&app), app.window.width, caja);
        let rojo = |c: Color| f32::from(c.into_rgba8()[0]);
        let fondo = sobre(INK, FONDO_PRESION, ALZADO);
        let espera = (rojo(INK) - rojo(fondo)) / (rojo(MUTED) - rojo(ALZADO));
        let k = presionada / apagada;
        // En `apagado` daría (MUTED − fondo)/(MUTED − ALZADO), unos 0.77.
        assert!((k - espera).abs() < 0.15, "{k} contra {espera}");
    }

    #[test]
    fn a_row_that_asks_keeps_its_amber_under_the_pointer() {
        let t0 = Instant::now();
        let (mut app, _, r, mut ui, _) = encima_de("claude en plan-8-temas", t0);
        // Entre el nombre y el estado no hay letras.
        let fondo = |ui: &mut Ui, app: &App| {
            let pixels = ui.pixeles(app);
            px(&pixels, app.window.width, r.x + r.width + 12.0, medio(r))
        };
        let ambar = sobre(AMBER, super::PIDE, ALZADO);
        let p = fondo(&mut ui, &app);
        assert!(is(p, ambar), "{p:?}");
        // Presionado, en `RAPIDO`, tampoco va al 16 %.
        let t1 = t0 + Duration::from_millis(500);
        raton(
            &mut ui,
            &mut app,
            mouse::Event::ButtonPressed(mouse::Button::Left),
        );
        ui.cuadro(&mut app, t1);
        ui.cuadro(&mut app, t1 + RAPIDO);
        let p = fondo(&mut ui, &app);
        assert!(is(p, ambar), "{p:?}");
    }

    #[test]
    fn an_action_lights_with_room_around_its_letters() {
        use crate::tocable::FONDO_ENCIMA;

        crate::palette::tests::space_mono();
        let (mut app, id, leido) = tsuba_del_boceto();
        app.proyectos
            .poner_mesa(&id, mesa_de(&["claude", "nvim", "Cargo Watch"]));
        fijo(&mut app, &id, leido);
        let at = app.panel_rect(&id);
        let ts = del_panel(&app, &id);
        let (abrir, guardar) = (donde(&ts, "Abrir la mesa"), donde(&ts, "Guardar como está"));
        // Las letras van donde iban: la última acción acaba en el margen y entre una y otra van `ACCION_GAP`.
        let fin = guardar.x + guardar.width;
        assert!((fin - (at.x + DERECHA)).abs() < 1.5, "{guardar:?}");
        let entre = guardar.x - (abrir.x + abrir.width);
        assert!((entre - ACCION_GAP).abs() < 1.5, "{entre}");
        // «Nuevo», con su ícono, también acaba en el margen. Encima, su caja pasa `R_RADIO` de lo suyo a cada lado.
        let nuevo = donde(&ts, "Nuevo");
        let fin = nuevo.x + nuevo.width;
        assert!((fin - (at.x + DERECHA)).abs() < 1.5, "{nuevo:?}");
        let t0 = Instant::now();
        let mut ui = Ui::new(&app);
        ui.cuadro(&mut app, t0);
        raton(
            &mut ui,
            &mut app,
            mouse::Event::CursorMoved {
                position: nuevo.center(),
            },
        );

        ui.cuadro(&mut app, t0);
        ui.cuadro(&mut app, t0 + MEDIO);
        let pixels = ui.pixeles(&app);
        let en = |x: f32| px(&pixels, app.window.width, x, medio(nuevo));
        let encima = sobre(INK, FONDO_ENCIMA, ALZADO);
        let icono = nuevo.x - ACCION_ICONO_GAP - ICONO;
        for x in [icono - R_RADIO + 2.0, fin + R_RADIO - 2.0] {
            assert!(is(en(x), encima), "{x}: {:?}", en(x));
        }
        for x in [icono - R_RADIO - 2.0, fin + R_RADIO + 2.0] {
            assert!(is(en(x), ALZADO), "{x}: {:?}", en(x));
        }
    }

    #[test]
    fn a_panel_row_lights_and_shrinks() {
        use crate::tocable::tests::{Viva, mano};
        use crate::tocable::{ENCOGE_RENGLON, FONDO_ENCIMA, FONDO_PRESION};

        let t0 = Instant::now();
        let (mut app, id, r, mut ui, _) = encima_de("claude en main", t0);
        let w = app.window.width;
        let y = medio(r);
        let encima = sobre(INK, FONDO_ENCIMA, ALZADO);
        let pixels = ui.pixeles(&app);
        assert!(is(px(&pixels, w, r.x + r.width + 12.0, y), encima));
        // Su orilla izquierda: el primer px del fondo, desde fuera del renglón.
        let at = app.panel_rect(&id);
        let orilla = |pixels: &[u8], fondo: Color| {
            (at.x as usize..r.x as usize)
                .find(|&x| is(px(pixels, w, x as f32, y), fondo))
                .expect("el fondo del renglón") as f32
        };
        let suelto = orilla(&pixels, encima);
        // Presionado, en `RAPIDO`: el fondo al 16 % y encogido a `ENCOGE_RENGLON` sobre su centro.
        let t1 = t0 + Duration::from_millis(500);
        raton(
            &mut ui,
            &mut app,
            mouse::Event::ButtonPressed(mouse::Button::Left),
        );
        ui.cuadro(&mut app, t1);
        ui.cuadro(&mut app, t1 + RAPIDO);
        let pixels = ui.pixeles(&app);
        let presionado = sobre(INK, FONDO_PRESION, ALZADO);
        let ancho = at.w - 2.0 - 2.0 * (MARGEN - R_PAD);
        let entra = ancho * (1.0 - ENCOGE_RENGLON) / 2.0;
        let apretado = orilla(&pixels, presionado);
        assert!(
            (apretado - suelto - entra).abs() <= 1.0,
            "{suelto} → {apretado}, {entra}"
        );
        // Con la mano.
        let v = Viva::de(app.view(), size(&app));
        let sobre_el = mouse::Cursor::Available(Point::new(r.x + r.width + 40.0, y));
        assert_eq!(mano(&v, sobre_el), mouse::Interaction::Pointer);
    }

    #[test]
    fn the_sections_keep_their_order() {
        let (mut app, id, leido) = kiosko_del_boceto();
        dice(&mut app, 100, "claude", TRABAJA, 70);
        fijo(&mut app, &id, leido);
        ventana(&mut app, 1200.0, 1000.0);
        let ts = del_panel(&app, &id);
        // Aunque «Uso» llegó antes que GitHub.
        let orden = [
            "claude en main",
            "Worktrees",
            "GitHub",
            "Uso",
            "Mesa",
            "Comandos",
        ];
        for par in orden.windows(2) {
            assert!(donde(&ts, par[0]).y < donde(&ts, par[1]).y, "{par:?}");
        }
        // Cada título una sola vez: el de la tabla es el de la sección.
        for t in orden {
            assert_eq!(ts.iter().filter(|(s, _)| s == t).count(), 1, "{t}");
        }
        // Los títulos, en el margen; 20 px entre el final de una sección y la siguiente.
        let margen = app.panel_rect(&id).x + 1.0 + MARGEN;
        for t in &orden[1..] {
            assert!((donde(&ts, t).x - margen).abs() < 1.0, "{t}");
        }
    }

    #[test]
    fn a_table_aligns_its_columns() {
        let (mut app, id, leido) = tsuba_del_boceto();
        ventana(&mut app, 1200.0, 1000.0);
        fijo(&mut app, &id, leido);
        let at = app.panel_rect(&id);
        let ts = del_panel(&app, &id);
        let derecha = |t: &str| {
            let r = donde(&ts, t);
            r.x + r.width
        };
        let columnas = [
            ["Hoy", "$118.40", "39.4 M", "20 h 56", "131"],
            ["Semana", "$1,204.85", "78.5 M", "42 h 23", "321"],
        ];
        for columna in columnas {
            for t in columna {
                assert!((derecha(t) - derecha(columna[0])).abs() < 1.0, "{t}");
            }
        }
        assert!((derecha("Semana") - (at.x + DERECHA)).abs() < 1.0);
        assert!(derecha("Hoy") < donde(&ts, "$1,204.85").x - 20.0);
        // Las etiquetas, a la izquierda, a la altura de sus números.
        for (etiqueta, valor) in [
            ("Uso", "Hoy"),
            ("Costo", "$118.40"),
            ("Tokens", "78.5 M"),
            ("Tiempo con agentes", "20 h 56"),
            ("Commits", "321"),
        ] {
            let (e, v) = (donde(&ts, etiqueta), donde(&ts, valor));
            assert!((e.x - (at.x + 1.0 + MARGEN)).abs() < 1.0, "{etiqueta}");
            assert!((medio(e) - medio(v)).abs() < 1.5, "{etiqueta}");
        }
        // Una raya sobre cada fila, y ninguna sobre el encabezado.
        let pixels = render(app.view(), size(&app));
        let x = donde(&ts, "Costo").x + 180.0;
        let raya = |de: &str| {
            let r = donde(&ts, de);
            (medio(r) as usize - 16..medio(r) as usize)
                .filter(|&y| !is(px(&pixels, app.window.width, x, y as f32), ALZADO))
                .count()
        };
        assert_eq!(raya("Uso"), 0);
        for t in ["Costo", "Tokens", "Commits"] {
            assert_eq!(raya(t), 1, "{t}");
        }
    }

    #[test]
    fn a_worktree_keeps_its_badge() {
        let (mut app, id, mut leido) = tsuba_del_boceto();
        let larga = "feat/885-una-rama-con-un-nombre-larguisimo-que-no-cabe-en-el-renglon";
        leido.worktrees[2].0.rama = Some(larga.into());
        leido.worktrees[2].1 = Some(3);
        let insignias = |b: &[(&str, &str, Tone)]| {
            Message::Plugin(
                "github".into(),
                FromPlugin::WorktreeBadges {
                    root: "/x/tsuba".into(),
                    badges: b
                        .iter()
                        .map(|(d, t, tone)| (PathBuf::from(d), (*t).to_owned(), tone.clone()))
                        .collect(),
                },
            )
        };
        let todas = [
            ("/x/tsuba", "CI pasa", Tone::Green),
            ("/x/tsuba-8", "PR #42 · CI corriendo", Tone::Dim),
            ("/x/tsuba-9", "PR #43 · CI falla", Tone::Rust),
        ];
        // Otra con la misma raíz reemplaza a la anterior.
        let _ = app.update(insignias(&[(
            "/x/tsuba-9",
            "PR #43 · CI pasa",
            Tone::Green,
        )]));
        let _ = app.update(insignias(&todas));
        fijo(&mut app, &id, leido);
        let at = app.panel_rect(&id);
        let w = app.window.width;
        let ts = del_panel(&app, &id);
        let pixels = render(app.view(), size(&app));
        // El estado y la insignia, juntos a la derecha y enteros; lo que se corta es la rama.
        let (cortada, nombre) = empieza(&ts, "feat/885");
        assert!(
            larga.starts_with(cortada.strip_suffix('…').expect("cortada")),
            "{cortada}"
        );
        let falla = donde(&ts, "CI falla");
        let pr = donde(&ts, " · PR #43 · ");
        let cambios = donde(&ts, "3 cambios");
        for r in [cambios, pr, falla] {
            assert!((medio(r) - medio(*nombre)).abs() < 1.5, "{r:?}");
        }
        assert!(nombre.x + nombre.width + 16.0 <= cambios.x);
        assert!((pr.x - (cambios.x + cambios.width)).abs() < 1.5);
        assert!((falla.x - (pr.x + pr.width)).abs() < 1.5);
        assert!((falla.x + falla.width - (at.x + antes_de_la_flecha(&app))).abs() < 1.5);
        // Solo «CI falla» va en óxido; los cambios, en tinta, y lo demás, apagado.
        assert!(oxidado(&pixels, w, falla) && !oxidado(&pixels, w, pr));
        assert!(mas_claro(&pixels, w, cambios) > 0xb0);
        for t in [" · PR #43 · ", "CI corriendo", "limpio"] {
            let rojo = mas_claro(&pixels, w, donde(&ts, t));
            assert!(apagado(rojo), "{t}: {rojo:#x}");
        }
        assert!(verde(&pixels, w, donde(&ts, "CI pasa")) && !verde(&pixels, w, falla));
        // «aquí», en su pastilla, tras la rama de la pestaña activa.
        let aqui = donde(&ts, "aquí");
        let main = donde(&ts, "main");
        assert!((medio(aqui) - medio(main)).abs() < 1.5 && aqui.x > main.x + main.width);
        let pastilla = px(&pixels, w, aqui.x - 3.0, medio(aqui));
        assert!(is(pastilla, sobre(INK, 0.08, ALZADO)), "{pastilla:?}");
        // Si el plugin se apaga, su insignia se va y el estado se queda.
        app.plugin_off("github", "github se apagó".into());
        let ts = textos(&app);
        assert!(!hay(&ts, "CI falla") && hay(&ts, "3 cambios"));
    }

    #[test]
    fn each_row_has_its_icon() {
        let (mut app, id, leido) = kiosko_del_boceto();
        dice(&mut app, 100, "claude", TRABAJA, 70);
        app.proyectos.poner_mesa(&id, mesa_de(&["uno"]));
        ventana(&mut app, 1200.0, 1000.0);
        fijo(&mut app, &id, leido);
        let at = app.panel_rect(&id);
        let ts = del_panel(&app, &id);
        let pixels = render(app.view(), size(&app));
        // Lo que se ve en la caja de 22 × 14 de antes del texto, contra el ícono solo.
        let caja = |t: &str| -> Vec<[u8; 3]> {
            let r = empieza(&ts, t).1;
            let (x0, y0) = (at.x + 1.0 + MARGEN, (medio(r) - 7.0).round());
            (0..14)
                .flat_map(|y| (0..22).map(move |x| (x, y)))
                .map(|(x, y)| px(&pixels, app.window.width, x0 + x as f32, y0 + y as f32))
                .collect()
        };
        let solo = |e: Element<'static, Message>| -> Vec<[u8; 3]> {
            let caja = container(container(e).center_x(22.0))
                .width(22.0)
                .height(14.0)
                .style(|_| container::Style::default().background(ALZADO));
            let pixels = render(caja.into(), Size::new(22.0, 14.0));
            pixels.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect()
        };
        let parecido = |t: &str, e: Element<'static, Message>| {
            let (a, b) = (caja(t), solo(e));
            a.iter()
                .flatten()
                .zip(b.iter().flatten())
                .all(|(a, b)| a.abs_diff(*b) <= 10)
        };
        // En un renglón con clic, el ícono se acerca a la tinta para leerse sobre su fondo presionado; la Mesa no tiene.
        let acercado = legible(MUTED, sobre(INK, FONDO_PRESION, ALZADO), INK).0;
        for (t, icono, color) in [
            ("main", "git-branch", acercado),
            ("#2151", "git-pull-request", acercado),
            ("#2148", "record", acercado),
            ("uno", "terminal-window", MUTED),
            ("make check", "play", acercado),
        ] {
            assert!(parecido(t, icon(icono, 14.0, color)), "{t}: {icono}");
        }
        assert!(parecido("claude en main", dibujo("claude", 1.0)));
        assert!(!parecido("main", icon("play", 14.0, acercado)));
    }

    #[test]
    fn only_ci_falla_is_rust() {
        let (mut app, id, leido) = kiosko_del_boceto();
        fijo(&mut app, &id, leido);
        let w = app.window.width;
        let pixels = render(app.view(), size(&app));
        let ts = del_panel(&app, &id);
        // Cada renglón: su título en tinta y su nota en su tono.
        assert!(oxidado(&pixels, w, donde(&ts, "CI falla")));
        for t in ["#2151 El catálogo lleva las portadas", "espera tu revisión"] {
            let r = donde(&ts, t);
            assert!(
                !oxidado(&pixels, w, r) && mas_claro(&pixels, w, r) > 0xb0,
                "{t}"
            );
        }
        let tuyo = mas_claro(&pixels, w, donde(&ts, "tuyo"));
        assert!(apagado(tuyo), "{tuyo:#x}");
        // En el resumen, lo mismo: «2 PR esperan» en tinta y «CI falla en 1» en óxido.
        let _ = app.update(esc());
        let _ = app.update(Message::Frame(app.now + LENTO));
        let _ = app.update(Message::AsomarProyecto(id));
        let pixels = render(app.view(), size(&app));
        let ts = textos(&app);
        let (_, antes) = empieza(&ts, "2 PR esperan");
        assert!(!oxidado(&pixels, w, *antes));
        assert!(oxidado(&pixels, w, donde(&ts, "CI falla en 1")));
    }

    #[test]
    fn empty_states_say_what_happens() {
        let comandos = [
            "Salen del README, de package.json, de composer.json o de Cargo.toml cuando existan.",
            "They come from the README, package.json, composer.json or Cargo.toml when they exist.",
        ];
        for (lang, aqui, leyendo, leyendo_comandos, limpio, comandos, mesa) in [
            (
                "es",
                "aquí",
                "leyendo…",
                "Leyendo los comandos…",
                "limpio",
                comandos[0],
                "Se guarda al dejar el proyecto.",
            ),
            (
                "en",
                "here",
                "reading…",
                "Reading the commands…",
                "clean",
                comandos[1],
                "Saved when you leave the project.",
            ),
        ] {
            let (mut app, id, leido) = kandy_del_boceto();
            app.branch = crate::git::Branch::default();
            let _ = app.update(Message::FijarProyecto(id.clone()));
            let _ = app.update(Message::Frame(app.now + LENTO));
            app.lang = lang;
            // Mientras se lee, lo dicen los worktrees y los comandos; lo de los plugins ya está.
            let ts = textos(&app);
            assert!(hay(&ts, leyendo) && hay(&ts, leyendo_comandos), "{lang}");
            assert!(!hay(&ts, comandos) && !hay(&ts, limpio));
            llega(&mut app, &id, leido);
            let _ = app.update(Message::Frame(app.now + LENTO));
            let ts = textos(&app);
            let pixels = render(app.view(), size(&app));
            assert!(!hay(&ts, leyendo), "{lang}");
            for t in [
                aqui,
                limpio,
                comandos,
                mesa,
                "No hay conexión. Lo último es de hace 12 min.",
                "Reintentar",
                "Ningún agente ha trabajado aquí esta semana.",
            ] {
                let r = donde(&ts, t);
                assert!(entintado(&pixels, app.window.width, r), "{lang}: {t}");
            }
        }
    }

    #[test]
    fn the_fixed_texts_follow_the_language() {
        let (mut app, id, leido) = tsuba_del_boceto();
        app.proyectos
            .poner_mesa(&id, mesa_de(&["uno", "dos", "tres"]));
        fijo(&mut app, &id, leido);
        let textos_en = |app: &mut App, lang: &'static str| {
            app.lang = lang;
            textos(app)
        };
        for (lang, dicen) in [
            (
                "es",
                [
                    "Worktrees",
                    "Nuevo",
                    "aquí",
                    "12 cambios",
                    "Mesa",
                    "Comandos",
                    "Abrir la mesa",
                    "Guardar como está",
                ],
            ),
            (
                "en",
                [
                    "Worktrees",
                    "New",
                    "here",
                    "12 changes",
                    "Workspace",
                    "Commands",
                    "Open the desk",
                    "Save as is",
                ],
            ),
        ] {
            let ts = textos_en(&mut app, lang);
            for t in dicen {
                assert!(hay(&ts, t), "{lang}: {t}");
            }
        }
    }

    #[test]
    fn the_section_buttons_reach_their_plugin() {
        let (mut app, id, leido) = kiosko_del_boceto();
        // «Pedir aprobación», un paso con su botón; un `Metric` con el suyo y otro sin él.
        let metrica = |label: &str, button: Option<&str>| Row::Metric {
            value: "3".into(),
            label: label.into(),
            tone: Tone::Ink,
            button: button.map(Into::into),
        };
        let github = app
            .secciones
            .get_mut(&PathBuf::from("/x/kiosko-api"))
            .unwrap();
        github[1].rows.extend([
            Row::Step {
                mark: "→".into(),
                tone: Tone::Amber,
                what: "Pedir aprobación".into(),
                file: None,
                note: String::new(),
                when: String::new(),
                button: Some("aprobacion".into()),
                marked: false,
            },
            metrica("PR abiertos", Some("github-prs")),
            metrica("Issues sueltos", None),
        ]);
        ventana(&mut app, 1200.0, 1000.0);
        fijo(&mut app, &id, leido);
        ventana(&mut app, 1200.0, 800.0);
        let al_plugin = |app: &App| -> Vec<String> {
            let sent = app.plugins.sent.borrow();
            sent.iter()
                .filter_map(|(to, m)| match m {
                    ToPlugin::Clicked { layer, button } => {
                        assert_eq!((to.as_deref(), layer.as_str()), (Some("github"), "github"));
                        Some(button.clone())
                    }
                    _ => None,
                })
                .collect()
        };
        let ts = textos(&app);
        // La acción del título, un `Item`, el paso y el `Metric`.
        let botones = [
            ("Ver todos", "ver:todos"),
            ("#2151 El catálogo lleva las portadas", "ver:o/r:f:prs:2151"),
            ("Pedir aprobación", "aprobacion"),
            ("PR abiertos", "github-prs"),
        ];
        for (n, (t, boton)) in botones.into_iter().enumerate() {
            click(&mut app, donde(&ts, t).center());
            assert_eq!(al_plugin(&app).len(), n + 1, "{t}");
            assert_eq!(al_plugin(&app)[n], boton);
        }
        // El renglón entero responde, hasta su nota.
        click(&mut app, donde(&ts, "CI falla").center());
        assert_eq!(al_plugin(&app).last().unwrap(), "ver:o/r:f:prs:2151");
        // Uno sin botón, uno que la sección no trae, uno de otro plugin y los de un panel cerrado no van a nadie.
        click(&mut app, donde(&ts, "Issues sueltos").center());
        let manda = |app: &mut App, plugin: &str, boton: &str| {
            let _ = app.update(Message::PluginClick(
                plugin.into(),
                "github".into(),
                boton.into(),
            ));
        };
        manda(&mut app, "github", "otro");
        manda(&mut app, "agentes", "ver:todos");
        let _ = app.update(esc());
        manda(&mut app, "github", "ver:todos");
        manda(&mut app, "github", "aprobacion");
        assert_eq!(al_plugin(&app).len(), 5);
    }

    #[test]
    fn the_panel_opens_without_plugins() {
        let (mut app, id) = proyecto("a", &["a1"], Grabado::Oni);
        fijo(&mut app, &id, leido_de("a"));
        let ts = del_panel(&app, &id);
        assert!(!hay(&ts, "Uso") && !hay(&ts, "GitHub"));
        // Tras el encabezado, Worktrees, a 18 px: sin el hueco de los agentes.
        let at = app.panel_rect(&id);
        let worktrees = donde(&ts, "Worktrees");
        assert_eq!(worktrees.y, at.y + 1.0 + CABEZA + 18.0);
        assert!(donde(&ts, "Mesa").y < donde(&ts, "Comandos").y);
    }

    #[test]
    fn the_commands_show_their_note_and_are_clickable() {
        let (mut app, id, mut leido) = tsuba_del_boceto();
        let largo = format!(
            "cargo zigbuild --release --target x86_64-unknown-linux-gnu {}",
            "--features medir ".repeat(4)
        );
        let nota = "la app, tsuba-agentes y tsuba-github, en target/release/, y lo que haga falta";
        leido.comandos = vec![
            comando("cargo test --workspace", "Cargo.toml", None),
            comando("cargo build --release", "README", Some(nota)),
            comando(&largo, "README", Some("para linux")),
        ];
        leido.worktrees.truncate(1);
        fijo(&mut app, &id, leido);
        let at = app.panel_rect(&id);
        let ts = del_panel(&app, &id);
        // Sin nota, de dónde salió; a la derecha y a la altura de su comando.
        let (test, fuente) = (
            donde(&ts, "cargo test --workspace"),
            donde(&ts, "Cargo.toml"),
        );
        assert!((medio(test) - medio(fuente)).abs() < 1.5);
        assert!(
            (fuente.x + fuente.width - (at.x + DERECHA)).abs() < 1.5,
            "{fuente:?}"
        );
        assert!(!hay(&ts, "README"));
        // Una nota larga se corta ella, no el comando.
        let build = donde(&ts, "cargo build --release");
        let (cortada, r) = empieza(&ts, "la app, tsuba-agentes");
        assert!(nota.starts_with(cortada.strip_suffix('…').expect("cortada")));
        assert!(r.x >= build.x + build.width + 16.0);
        // Un comando largo se corta, y su nota se ve entera.
        let (cortado, r) = empieza(&ts, "cargo zigbuild");
        let sin = cortado.strip_suffix('…').expect("cortado con «…»");
        assert!(largo.starts_with(sin) && sin.len() > 20, "{cortado}");
        let linux = donde(&ts, "para linux");
        assert!(r.x + r.width + 16.0 <= linux.x, "{r:?} {linux:?}");
        // Un clic de verdad en el renglón manda su línea entera.
        let enviados = sends(&mut app, linux.center());
        assert!(
            matches!(&enviados[..], [Message::Comando(l)] if *l == largo),
            "{enviados:?}"
        );
    }

    #[test]
    fn the_desk_opens_what_is_missing() {
        let (mut app, id, leido) = tsuba_del_boceto();
        // Sin Mesa: dice cuándo se guarda.
        fijo(&mut app, &id, leido.clone());
        let ts = textos(&app);
        assert!(hay(&ts, "Se guarda al dejar el proyecto."));
        assert!(!hay(&ts, "Abrir la mesa") && !hay(&ts, "todo abierto"));
        let enviados = sends(&mut app, donde(&ts, "Guardar como está").center());
        assert!(
            matches!(&enviados[..], [Message::GuardarMesa(de)] if *de == id),
            "{enviados:?}"
        );
        // Con Mesa: los títulos como se guardaron (R13) y, si falta alguna pestaña, cuántas y «Abrir la mesa».
        app.proyectos
            .poner_mesa(&id, mesa_de(&["claude", "nvim", "Cargo Watch"]));
        let ts = textos(&app);
        let faltan = faltan(app.proyectos.mesa(&id).unwrap(), &app, &id).len();
        assert!(faltan > 1);
        let (titulos, nota) = (
            donde(&ts, "claude, nvim, Cargo Watch"),
            donde(&ts, &format!("faltan {faltan}")),
        );
        assert!((medio(titulos) - medio(nota)).abs() < 1.5 && nota.x > titulos.x);
        let enviados = sends(&mut app, donde(&ts, "Abrir la mesa").center());
        assert!(
            matches!(&enviados[..], [Message::AbrirMesa(de)] if *de == id),
            "{enviados:?}"
        );
        // Guardada como está, no falta ninguna: lo dice y no hay nada que abrir.
        let _ = app.update(Message::GuardarMesa(id.clone()));
        let ts = textos(&app);
        assert!(hay(&ts, "todo abierto") && !hay(&ts, "Abrir la mesa"));
        // El renglón no es un botón.
        assert!(sends(&mut app, donde(&ts, "todo abierto").center()).is_empty());
    }

    #[test]
    fn rows_stay_inside_the_panel() {
        let largo = "una-cosa-larguisima-que-no-cabe-en-ningun-renglon-".repeat(4);
        let (mut app, id, mut leido) = tsuba_del_boceto();
        app.tabs[1].rama = Some(largo.clone());
        leido.worktrees[1].0.rama = Some(largo.clone());
        leido.comandos[0].linea.clone_from(&largo);
        app.proyectos.poner_mesa(&id, mesa_de(&[&largo, &largo]));
        let mut suya = github();
        suya.title.clone_from(&largo);
        suya.rows.push(Row::Item {
            icon: "no-existe".into(),
            text: largo.clone(),
            note: largo.clone(),
            tone: Tone::Ink,
            button: None,
        });
        suya.rows.push(Row::Note {
            text: largo.clone(),
            tone: Tone::Ink,
        });
        suya.rows.push(fila_de_uso(&largo, &largo, &largo));
        app.secciones.insert("/x/tsuba".into(), vec![hoy(), suya]);
        fijo(&mut app, &id, leido);
        for ancho in [1200.0, 480.0, 300.0] {
            ventana(&mut app, ancho, 2000.0);
            let at = app.panel_rect(&id);
            let (x0, x1) = (at.x + 1.0 + MARGEN, at.x + at.w - 1.0 - MARGEN);
            let ts = del_panel(&app, &id);
            assert!(ts.len() > 30, "{ancho}: {}", ts.len());
            for (t, r) in &ts {
                // «Esc» va en la esquina.
                if t == "Esc" {
                    continue;
                }
                assert!(
                    r.x >= x0 - 1.0 && r.x + r.width <= x1 + 1.0,
                    "{ancho}: «{t}» va de {} a {} de {x0} a {x1}",
                    r.x,
                    r.x + r.width
                );
                // Ningún renglón se parte en dos, ni un título, que mide 19. Solo la nota, que va entera.
                let cuerpo = r.y > at.y + CABEZA;
                assert!(
                    !cuerpo || *t == largo || r.height <= 16.0 || r.height == TITULO[1],
                    "{ancho}: «{t}» mide {} de alto",
                    r.height
                );
            }
        }
    }

    #[test]
    fn a_plugin_cannot_break_the_panel() {
        // Un MB de texto en cada parte y miles de renglones: se corta antes de medirse.
        let mega = "ñandú\n\u{1b}[31m ".repeat(60_000);
        let (mut app, id, leido) = kandy_del_boceto();
        let item = Row::Item {
            icon: mega.clone(),
            text: mega.clone(),
            note: mega.clone(),
            tone: Tone::Rust,
            button: Some("b".into()),
        };
        let mut rows = vec![
            item,
            Row::Note {
                text: mega.clone(),
                tone: Tone::Ink,
            },
            fila_de_uso(&mega, &mega, &mega),
        ];
        rows.extend((0..5_000).map(|i| fila_de_uso(&format!("f{i}"), "1", "2")));
        app.secciones.insert(
            "/x/kandy".into(),
            vec![Seccion {
                title: mega.clone(),
                action: Some((mega.clone(), "todo".into())),
                rows,
                ..github()
            }],
        );
        let _ = app.update(Message::Plugin(
            "github".into(),
            FromPlugin::WorktreeBadges {
                root: "/x/kandy".into(),
                badges: vec![("/x/kandy".into(), mega.clone(), Tone::Rust)],
            },
        ));
        dice(
            &mut app,
            100,
            &mega,
            (RunState::Blocked, BlockedKind::Permission, &mega),
            60,
        );
        fijo(&mut app, &id, leido);
        let antes = std::time::Instant::now();
        let ts = textos(&app);
        assert!(
            antes.elapsed() < Duration::from_secs(2),
            "{:?}",
            antes.elapsed()
        );
        for (t, _) in &ts {
            assert!(t.chars().count() <= 300, "{}", t.chars().count());
            assert!(!t.chars().any(char::is_control), "{t:?}");
        }
        assert!(hay(&ts, "f30") && !hay(&ts, "f60"));
        let (_, adentro) = cuerpo(&app);
        assert!(adentro.height < 2_500.0, "{adentro:?}");
    }

    /// Un proyecto con un agente de cada clase, cada insignia y un renglón con clic de cada tono.
    fn de_todos_los_tonos() -> (App, ProyectoId) {
        let (mut app, id) = proyecto("tsuba", &["a", "b", "c", "d"], Grabado::Oni);
        en_carpeta(&mut app, 100, "/x/tsuba");
        let pregunta = (RunState::Blocked, BlockedKind::Question, "Espera");
        let falla = (RunState::Error, BlockedKind::None, "Error");
        for (pane, que) in (100..).zip([PIDE, pregunta, falla, TRABAJA]) {
            dice(&mut app, pane, "claude", que, 60);
        }
        let tonos = [
            Tone::Ink,
            Tone::Dim,
            Tone::Accent,
            Tone::Rust,
            Tone::Amber,
            Tone::Green,
        ];
        let mut leido = leido_de("tsuba");
        let mut badges = Vec::new();
        let mut rows = Vec::new();
        for (i, tone) in tonos.into_iter().enumerate() {
            let dir = format!("/x/tsuba-{i}");
            leido
                .worktrees
                .push((wt(&dir, &dir, false), Some(i as u32)));
            badges.push((dir.into(), "PR #1 · CI".to_owned(), tone.clone()));
            rows.push(Row::Item {
                icon: "record".into(),
                text: "uno".into(),
                note: "nota".into(),
                tone: tone.clone(),
                button: Some("b".into()),
            });
            rows.push(Row::Step {
                mark: "→".into(),
                tone,
                what: "un paso".into(),
                file: None,
                note: "nota".into(),
                when: String::new(),
                button: Some("b".into()),
                marked: false,
            });
        }
        leido.comandos = vec![comando("ls", "README", None)];
        app.secciones
            .insert("/x/tsuba".into(), vec![Seccion { rows, ..github() }]);
        let root = "/x/tsuba".into();
        let insignias = FromPlugin::WorktreeBadges { root, badges };
        let _ = app.update(Message::Plugin("github".into(), insignias));
        fijo(&mut app, &id, leido);
        (app, id)
    }

    #[test]
    fn the_panel_reads_in_every_theme() {
        let (app, id) = de_todos_los_tonos();
        for (nombre, tema) in los_14() {
            let _hueso = poner(tema);
            let panel = look::alzado();
            let encima = |c: Color| sobre(c, c.a, panel);
            // Cada texto de un renglón con clic, sobre el fondo más fuerte que le pone el puntero, el de presionado; el
            // que pide permiso conserva el suyo.
            let presionado = sobre(look::tinta(), FONDO_PRESION, panel);
            let (mut con_clic, mut aquies) = (0, 0);
            for b in bloques(&app, &id, 500.0).into_iter().flatten() {
                let Bloque::Renglon(r) = b else { continue };
                if r.clic.is_none() {
                    continue;
                }
                con_clic += 1;
                let fondo = if r.pide {
                    encima(fondo_que_pide())
                } else {
                    presionado
                };
                let marca = match &r.marca {
                    Marca::Icono(_, color) | Marca::Texto(_, color) => Some(*color),
                    _ => None,
                };
                let nota = r.nota.iter().map(|(_, color)| *color);
                for color in nota.chain(marca).chain([look::tinta()]) {
                    let k = contraste(color, fondo);
                    assert!(k >= 4.5, "{nombre}, «{}» {:?}: {k}", r.nombre, r.nota);
                }
                // «aquí» va en su pastilla, otro realce sobre ese.
                if let Some((_, color)) = r.aqui {
                    let k = contraste(color, sobre(look::realce(), look::realce().a, fondo));
                    assert!(k >= 4.5, "{nombre}, «aquí» en {}: {k}", r.nombre);
                    aquies += 1;
                }
            }
            assert_eq!((con_clic, aquies), (4 + 8 + 12 + 1, 1));
            for (que, color, fondo) in [
                ("tinta", look::tinta(), panel),
                ("suave", look::suave(), panel),
                ("apagado", look::apagado(), panel),
                ("ámbar", look::ambar(), panel),
                ("verde", look::verde(), panel),
                ("peligro", look::peligro(), panel),
                ("óxido", look::oxido(), panel),
                ("pide permiso", look::ambar(), encima(fondo_que_pide())),
                ("quién pide", look::tinta(), encima(fondo_que_pide())),
                ("aquí", look::apagado(), encima(look::realce())),
            ] {
                let k = contraste(color, fondo);
                assert!(k >= 4.5, "{nombre}, {que}: {k}");
            }
        }
    }

    #[test]
    fn the_panel_fades_its_bottom_while_there_is_more() {
        use crate::dossier::DESVANECE;

        // El panel de tsuba con 30 comandos, en una ventana de `alto` px.
        let con_comandos = |alto: f32| {
            let (mut app, id, mut leido) = tsuba_del_boceto();
            leido.comandos = (0..30)
                .map(|i| comando(&format!("comando-{i:02}"), "README", None))
                .collect();
            fijo(&mut app, &id, leido);
            ventana(&mut app, 1200.0, alto);
            let at = app.panel_rect(&id);
            (app, at)
        };
        // No caben: se busca un alto de ventana en el que uno cruce los últimos 4 px de lo que se desplaza, donde la
        // franja ya es casi el fondo.
        let (app, at, cruza) = (900..950)
            .find_map(|alto| {
                let (app, at) = con_comandos(alto as f32);
                let fondo = at.y + at.h - 1.0;
                let cruza = textos(&app).into_iter().find(|(t, r)| {
                    t.starts_with("comando-") && r.y < fondo - 1.0 && r.y + r.height > fondo - 4.0
                })?;
                Some((app, at, cruza.1))
            })
            .expect("un comando cruza el pie");
        let fondo = at.y + at.h - 1.0;
        let pixels = render(app.view(), size(&app));
        let w = app.window.width;
        // Ahí, la tinta del comando ya se fundió con `ALZADO`.
        let pie = Rectangle::new(
            Point::new(cruza.x, fondo - 4.0),
            Size::new(cruza.width, 4.0),
        );
        assert!(!entintado(&pixels, w, pie), "{cruza:?} {fondo}");
        // Arriba de la franja, los comandos se ven tal cual.
        let ts = textos(&app);
        let arriba = ts
            .iter()
            .rfind(|(t, r)| t.starts_with("comando-") && r.y + r.height < fondo - DESVANECE)
            .expect("un comando arriba de la franja");
        assert!(entintado(&pixels, w, arriba.1), "{arriba:?}");
        // Con la ventana alta todo cabe: el último comando se ve entero y el panel no llega abajo.
        let (app, at) = con_comandos(1900.0);
        let pixels = render(app.view(), size(&app));
        let ultimo = donde(&textos(&app), "comando-29");
        assert!(entintado(&pixels, w, ultimo), "{ultimo:?}");
        assert!(at.y + at.h < app.body().y + app.body().h);
    }

    #[test]
    fn the_panel_has_round_corners() {
        // La franja del pie y los renglones no tapan las esquinas.
        let (mut app, id, mut leido) = tsuba_del_boceto();
        leido.comandos = (0..30)
            .map(|i| comando(&format!("comando-{i:02}"), "README", None))
            .collect();
        fijo(&mut app, &id, leido);
        let at = app.panel_rect(&id);
        let pixels = render(app.view(), size(&app));
        for (x, y) in [
            (at.x + 1.0, at.y + 1.0),
            (at.x + at.w - 2.0, at.y + 1.0),
            (at.x + 1.0, at.y + at.h - 2.0),
            (at.x + at.w - 2.0, at.y + at.h - 2.0),
        ] {
            let p = px(&pixels, app.window.width, x, y);
            assert!(!is(p, ALZADO) && !is(p, FILO), "({x}, {y}): {p:?}");
        }
    }

    /// Guarda `at` (con un margen) de la vista de `app` al doble, sin suavizar, en PNG en la ruta de `var`.
    fn guardar(app: &App, at: Rect, var: &str) {
        const ZOOM: u32 = 2;
        let out = std::env::var(var).unwrap_or_else(|_| panic!("falta {var}"));
        let pixels = render(app.view(), size(app));
        let (x0, y0) = ((at.x - 12.0).max(0.0) as u32, (at.y - 12.0).max(0.0) as u32);
        let width = app.window.width as u32;
        let height = app.window.height as u32;
        let (w, h) = (
            (at.w as u32 + 24).min(width - x0),
            (at.h as u32 + 24).min(height - y0),
        );
        let mut zoomed = Vec::with_capacity((w * h * 4 * ZOOM * ZOOM) as usize);
        for y in 0..h * ZOOM {
            for x in 0..w * ZOOM {
                let i = (((y0 + y / ZOOM) * width + x0 + x / ZOOM) * 4) as usize;
                zoomed.extend_from_slice(&pixels[i..i + 4]);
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

    /// `TSUBA_RESUMEN_PNG=resumen.png cargo test -p tsuba paints_the_peek -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_peek() {
        let (mut app, a) = como_el_boceto();
        app.secciones
            .insert(PathBuf::from("/x/tsuba"), vec![hoy(), github()]);
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        llega(&mut app, &a, leido_de("tsuba"));
        let at = app.resumen_rect(&a);
        guardar(&app, at, "TSUBA_RESUMEN_PNG");
    }

    /// `TSUBA_PANEL_PNG=panel.png cargo test -p tsuba paints_the_panel -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_panel() {
        let (mut app, id, leido) = tsuba_del_boceto();
        fijo(&mut app, &id, leido);
        let _ = app.update(Message::GuardarMesa(id.clone()));
        ventana(&mut app, 1200.0, 900.0);
        let at = app.panel_rect(&id);
        guardar(&app, at, "TSUBA_PANEL_PNG");
    }

    #[test]
    fn a_long_name_leaves_the_face_free() {
        for g in crate::grabados::TODOS {
            let (mut app, id, leido) = tsuba_del_boceto();
            let largo = "kiosko-catalogo-android";
            let nombre = |app: &App| {
                textos(app)
                    .into_iter()
                    .find(|(t, _)| t.starts_with("kiosko"))
                    .expect("el nombre")
            };
            app.proyectos
                .cambiar(&id, Some(largo.into()), None, None, Some(g), None);
            fijo(&mut app, &id, leido);
            ventana(&mut app, 1200.0, 900.0);
            let (dice, at) = nombre(&app);
            assert!(dice.ends_with('…'), "{g:?}: {dice}");
            let panel = app.panel_rect(&id);
            let arte = arte_de_cabeza(g, panel.w - 2.0);
            let entra = (at.x + at.width - panel.x - 1.0 - arte.x) / arte.width;
            // La menpō y Séneca son muy anchos: ahí gana que el nombre se entienda.
            let tope = if matches!(g, Grabado::Menpo | Grabado::Seneca | Grabado::Quilon) {
                0.4
            } else {
                ARTE_ORILLA + 0.02
            };
            assert!(entra <= tope, "{g:?}: entra {entra}");
            // Uno corto va entero.
            app.proyectos
                .cambiar(&id, Some("kiosko-api".into()), None, None, Some(g), None);
            assert_eq!(nombre(&app).0, "kiosko-api", "{g:?}");
        }
    }
}
