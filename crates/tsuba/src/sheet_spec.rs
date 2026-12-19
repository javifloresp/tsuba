//! Las capas que describe un plugin (`tsuba_plugin::Sheet`): dónde van (`sheet_rect`) y cómo se dibujan
//! (`sheet_view`), con las medidas de `.agent` del boceto. Un clic en un botón, un tick, un chip o un archivo va al
//! plugin como `ToPlugin::Clicked`; cuando la capa deja de estar arriba sin que el plugin lo pida, `LayerClosed`.
//!
//! Cada renglón mide un alto fijo según su clase (`row_h`): el texto va en una sola línea, cortada en el borde. Así se
//! sabe dónde cae cada uno sin dibujarlo, y una capa larga dibuja solo los que se ven más un margen (`drawn`, como la
//! vista previa de texto, Ruling R17). Lo que manda un plugin no es de fiar: los textos se cortan, y los anchos, los
//! altos y las listas se acotan.
//!
//! Ruling R32: una capa al pie se abre al fondo y lo sigue mientras llegan renglones, hasta que la persona sube
//! (`BOTTOM`). Los botones de un permiso (`Row::Ask`) solo responden si su fila se ve entera y ninguna línea de lo que
//! aprueba se cortó (`Ready`): nada se aprueba sin verlo.

use std::borrow::Cow;
use std::ops::Range;

use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Id, Text, button, column, container, opaque, pin, row, scrollable, space, text,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Padding, Point, Rectangle, Size, Task,
};
use tsuba_plugin::{Anchor, ButtonId, Chip, LayerId, Row, Sheet, Tick, ToPlugin, Tone};

use crate::agente_vista;
use crate::app::{App, Message};
use crate::dossier::{
    LABEL, LINEA_MIN, ROW_GAP, ROW_H, VALOR, con_halo, con_halo_fuerte, con_halo_heredado,
    desvanece, fila,
};
use crate::layers::{Layer, barra};
use crate::layout::Rect;
use crate::look::{self, LEMA_FONT, UI_FONT, UI_SIZE, fade};
use crate::palette::palette_rect;
use crate::preview::grid_font;
use crate::proyecto::ProyectoId;
use crate::registro_vista;
use crate::tocable::{self, Tocable};

/// A cada lado de una capa al centro más ancha que la paleta queda al menos esto del cuerpo (Ruling R24).
const CENTER_MARGIN: f32 = 24.0;
/// Lo más alto que es una capa al pie (`.agent { max-height: 390px }`).
pub const FOOTER_MAX_H: f32 = 390.0;
/// El encabezado: 12 px arriba y abajo, la fila de los chips y su línea de abajo.
pub const HEAD_H: f32 = 2.0 * HEAD_PAD_Y + CHIP_H + 1.0;
/// El margen del encabezado arriba y abajo.
pub const HEAD_PAD_Y: f32 = 12.0;
/// El margen a los lados: del encabezado, de los turnos y a la derecha de los pasos.
pub const PAD_X: f32 = 22.0;
/// El alto de un chip: su letra, 4 px arriba y abajo y su borde.
pub const CHIP_H: f32 = SMALL + 2.0 * 4.0 + 2.0;
/// Entre un chip y el siguiente.
pub const CHIP_GAP: f32 = 4.0;
/// Entre el encabezado y el primer renglón, y después del último (`.ag-list { padding: 6px 0 10px }`).
pub const LIST_TOP: f32 = 6.0;
const LIST_BOTTOM: f32 = 10.0;

/// El texto de la capa.
const TEXT: f32 = 12.0;
/// La etiqueta, los chips y los botones.
const SMALL: f32 = 11.0;
/// El alto de una línea de texto: 12 px × 1.4.
const LINE: f32 = 17.0;
/// Entre las columnas de un renglón y entre las partes del encabezado.
const GAP: f32 = 12.0;
/// La línea de tiempo: ticks de 8 px de alto con 2 px entre ellos, a 10 px del título; el hueco, de 6.
const TICK_H: f32 = 8.0;
const HOLLOW_H: f32 = 6.0;
const TICK_GAP: f32 = 2.0;
const TICKS_LEFT: f32 = 10.0;
/// Lo más ancho que es un tick.
const TICK_MAX: f32 = 120.0;
/// Las líneas de un diff van a la derecha de esto, desde el margen de la lista: donde iba lo que hizo un paso, a 34 px
/// del borde con su marca de 14.
const DIFF_INDENT: f32 = 34.0 + 14.0 + GAP - PAD_X;
/// La barra de un permiso, a su izquierda.
pub(crate) const ASK_BAR: f32 = 2.0;
/// Entre la pregunta de un permiso, lo que aprueba y sus botones.
const ASK_GAP: f32 = 6.0;
pub(crate) const BUTTON_H: f32 = SMALL + 2.0 * 5.0 + 2.0;
pub(crate) const BUTTON_PAD_X: f32 = 10.0;
pub(crate) const BUTTON_GAP: f32 = 6.0;
const DIFF_PAD_Y: f32 = 4.0;
const CELLS_PAD_Y: f32 = 4.0;
const NOTE_PAD_Y: f32 = 6.0;

/// Un turno (`.turno`): 9 px arriba y 3 abajo de su línea de 20 (15 px × 1.3); «TÚ» en mono de 10 px en su columna
/// de 34, tu mensaje en Fraunces cursiva de 15 y, a la derecha, la hora; 10 px entre los tres.
pub(crate) const TURN_TOP: f32 = 9.0;
const TURN_BOTTOM: f32 = 3.0;
pub(crate) const TURN_LINE: f32 = 20.0;
pub(crate) const TURN_SIZE: f32 = 15.0;
pub(crate) const WHO_SIZE: f32 = 10.0;
pub(crate) const WHO_W: f32 = 34.0;
pub(crate) const TURN_GAP: f32 = 10.0;
/// Un paso (`.data.paso`): un renglón «etiqueta · línea · valor» de `dossier::ROW_H`, 44 px más adentro que un turno;
/// su marca y 8 px hasta lo que hizo.
pub(crate) const STEP_INDENT: f32 = 44.0;
pub(crate) const MARK_GAP: f32 = 8.0;
/// Un permiso (`.permiso`): su raya de arriba, 12 px arriba y abajo, su marca con sus 10 px y 14 entre la pregunta y los
/// botones. El fondo es el ámbar al 14 % y la raya, al 45 %.
pub(crate) const ASK_LINE: f32 = 1.0;
pub(crate) const ASK_PAD_Y: f32 = 12.0;
pub(crate) const ASK_MARK_W: f32 = 18.0;
const ASK_GAP_X: f32 = 14.0;
pub(crate) const ASK_BACK: f32 = 0.14;
pub(crate) const ASK_EDGE: f32 = 0.45;

/// Lo más que se muestra: letras de un texto, líneas de un diff, chips, celdas y botones.
pub(crate) const MAX_CHARS: usize = 300;
pub(crate) const MAX_LABEL: usize = 24;
pub(crate) const MAX_CHIP: usize = 24;
pub(crate) const MAX_CELL: usize = 64;
const MAX_DIFF: usize = 60;
pub(crate) const MAX_CHIPS: usize = 8;
pub(crate) const MAX_CELLS: usize = 16;
const MAX_BUTTONS: usize = 6;
/// De a cuántos renglones cambia lo que se dibuja de una capa larga (`drawn`).
const CHUNK: usize = 16;

/// Cuánto mide `row`: fijo por clase, más las líneas de un diff y las de lo que aprueba un permiso.
pub fn row_h(row: &Row) -> f32 {
    match row {
        Row::Turn { .. } => TURN_TOP + TURN_LINE + TURN_BOTTOM,
        Row::Step { .. } => ROW_H,
        Row::Ask { detail, .. } if detail.is_empty() => ASK_LINE + 2.0 * ASK_PAD_Y + BUTTON_H,
        Row::Ask { detail, .. } => {
            ASK_LINE
                + 2.0 * (ASK_PAD_Y + ASK_GAP)
                + LINE
                + diff_lines(detail.len()) as f32 * LINE
                + BUTTON_H
        }
        Row::Diff { lines } => 2.0 * DIFF_PAD_Y + diff_lines(lines.len()) as f32 * LINE,
        Row::Cells { .. } => 2.0 * CELLS_PAD_Y + LINE,
        Row::Note { .. } | Row::Metric { .. } | Row::Item { .. } => 2.0 * NOTE_PAD_Y + LINE,
    }
}

/// Las líneas que se ven de un diff de `n`: hasta `MAX_DIFF`, y una más que dice cuántas faltan.
fn diff_lines(n: usize) -> usize {
    if n > MAX_DIFF { MAX_DIFF + 1 } else { n }
}

/// Dónde empieza cada renglón, desde el primero, y al final el alto de todos.
pub(crate) fn tops(rows: &[Row]) -> Vec<f32> {
    tops_con(rows, row_h)
}

/// Como `tops`, con lo que mide cada renglón según `alto`: en la capa del registro, `registro_vista::fila_h`.
fn tops_con(rows: &[Row], alto: fn(&Row) -> f32) -> Vec<f32> {
    let mut at = 0.0;
    let mut tops = Vec::with_capacity(rows.len() + 1);
    for r in rows {
        tops.push(at);
        at += alto(r);
    }
    tops.push(at);
    tops
}

/// Lo que mide cada renglón de `s` en su lista: con registro, las filas de tabla miden lo de su tabla.
fn alto_de(s: &Sheet) -> fn(&Row) -> f32 {
    if registro_vista::registro_de(s).is_some() {
        registro_vista::fila_h
    } else {
        row_h
    }
}

/// Lo que mide la capa entera: su borde, el encabezado y todos los renglones.
fn content_h(s: &Sheet) -> f32 {
    2.0 + HEAD_H + LIST_TOP + s.rows.iter().map(row_h).sum::<f32>() + LIST_BOTTOM
}

/// Dónde va la capa `s`, en px lógicos de la ventana:
/// - `Footer`: a todo lo ancho de `body`, pegada arriba de `footer`, con alto `min(max_h, 390, contenido)`; con ficha
///   (la del agente), `agente_vista::AGENTE_H`, o lo que haya si no cabe;
/// - `Center`: donde la paleta, hasta el fondo del cuerpo. Con filas de tabla, tan ancha como su contenido
///   (`center_w`), centrada igual: nunca menos que la paleta ni más que el cuerpo menos `CENTER_MARGIN` de cada lado
///   (Ruling R24). Lo que aun así no cabe se corta, como siempre. Con registro (`Sheet.ledger`), `CENTER_MARGIN` bajo
///   el borde de arriba del cuerpo y tan alta como lo que lleva (`registro_h`), sin mirar `max_h`, hasta el cuerpo
///   menos `CENTER_MARGIN` abajo; tan ancha como su tabla entera (`registro_vista::mesa_w`) y al menos
///   `registro_vista::ANCHO`, acotada igual;
/// - `Pane`: dentro de `pane`, abajo. Sin panel a la vista (otra pestaña, o ya cerrado), mide 0 y no se dibuja.
///
/// Nunca sale del cuerpo ni del panel. Un `max_h` que no es un número no cuenta; uno menor que el encabezado da
/// el encabezado. `advance` es el de la letra de la interfaz a `UI_SIZE`.
pub fn sheet_rect(
    anchor: &Anchor,
    s: &Sheet,
    body: Rect,
    footer: Rect,
    pane: Option<Rect>,
    advance: f32,
) -> Rect {
    let max_h = if s.max_h.is_nan() {
        f32::INFINITY
    } else {
        s.max_h.max(2.0 + HEAD_H)
    };
    let want = content_h(s).min(max_h);
    let (x, w, bottom, h) = match (anchor, pane) {
        (Anchor::Footer, _) => {
            let h = if s.card.is_some() {
                agente_vista::AGENTE_H
            } else {
                want.min(FOOTER_MAX_H)
            };
            (body.x, body.w, footer.y, h.min(footer.y - body.y))
        }
        (Anchor::Center, _) => {
            let p = palette_rect(body, 0);
            // Con registro, lo que lleva, hasta casi todo el alto: `CENTER_MARGIN` arriba y abajo, como a los lados.
            let (top, h, content) = match registro_vista::registro_de(s) {
                Some(l) => (
                    body.y + CENTER_MARGIN,
                    registro_h(s, l).min(body.h - 2.0 * CENTER_MARGIN),
                    Some(
                        (2.0 + 2.0 * registro_vista::PAD_X
                            + registro_vista::mesa_w(&s.rows, l, advance))
                        .max(registro_vista::ANCHO),
                    ),
                ),
                None => (p.y, want.min(body.y + body.h - p.y), center_w(s, advance)),
            };
            let (x, w) = match content {
                Some(content) => {
                    let most = (body.w - 2.0 * CENTER_MARGIN).max(p.w);
                    let w = content.clamp(p.w, most);
                    ((body.x + (body.w - w) / 2.0).round(), w)
                }
                None => (p.x, p.w),
            };
            (x, w, top + h.max(0.0), h)
        }
        (Anchor::Pane(_), Some(p)) => (p.x, p.w, p.y + p.h, want.min(p.h)),
        (Anchor::Pane(_), None) => (body.x, 0.0, body.y, 0.0),
    };
    if w <= 0.0 || h <= 0.0 {
        return Rect {
            x: body.x,
            y: body.y,
            w: 0.0,
            h: 0.0,
        };
    }
    Rect {
        x,
        y: bottom - h,
        w,
        h,
    }
}

/// Lo que mide entera la capa `s` con su registro `l`: su borde, lo de arriba, el encabezado fijo de la tabla y los
/// renglones, como los acomoda `lista`.
fn registro_h(s: &Sheet, l: &tsuba_plugin::Ledger) -> f32 {
    let cabeza = usize::from(matches!(s.rows.first(), Some(Row::Cells { .. })));
    2.0 + registro_vista::arriba(l)
        + registro_vista::cabeza_h(&s.rows[..cabeza])
        + s.rows[cabeza..]
            .iter()
            .map(registro_vista::fila_h)
            .sum::<f32>()
        + LIST_BOTTOM
}

/// Lo que pide de ancho una capa al centro con filas de tabla: sus columnas (`cell_widths`) con sus huecos, y que
/// quepan enteros cada `Note` y el encabezado sin ticks; más los márgenes y el borde. Sin filas de tabla, `None`: mide
/// lo que la paleta.
fn center_w(s: &Sheet, advance: f32) -> Option<f32> {
    if !s.rows.iter().any(|r| matches!(r, Row::Cells { .. })) {
        return None;
    }
    let (a12, a11) = (adv(advance, TEXT), adv(advance, SMALL));
    let widths = cell_widths(&s.rows, advance);
    let cells = widths.iter().sum::<f32>() + GAP * widths.len().saturating_sub(1) as f32;
    let notes = s
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Note { text, .. } => Some(chars(text, MAX_CHARS) as f32 * a12),
            _ => None,
        })
        .fold(0.0, f32::max);
    let label = cut(&s.label, MAX_LABEL).to_uppercase().chars().count() as f32 * a11;
    let chips: Vec<&Chip> = s.chips.iter().take(MAX_CHIPS).collect();
    let chips_w = chips.iter().map(|c| chip_w(&c.text, advance)).sum::<f32>()
        + CHIP_GAP * chips.len().saturating_sub(1) as f32;
    let head = label + chars(&s.title, MAX_CHARS) as f32 * a12 + chips_w + 4.0 * GAP;
    let w = 2.0 + 2.0 * PAD_X + cells.max(notes).max(head);
    w.is_finite().then_some(w)
}

/// Cómo se dibuja una capa en el instante del último cuadro.
#[derive(Clone)]
pub struct Placed {
    /// Su rect, ya en su lugar (`sheet_rect`).
    pub at: Rect,
    pub alpha: f32,
    /// Cuánto le falta subir: se dibuja más abajo, recortada en su borde de abajo, que nunca pasa.
    pub rise: f32,
    /// El avance de la letra de la interfaz a `UI_SIZE`.
    pub advance: f32,
    /// La letra de la rejilla, para los diffs.
    pub font: Font,
    /// El avance de la letra de la rejilla a `TEXT`, sin redondear (`font::advance`): cuántas letras de un diff caben en
    /// su renglón.
    pub grid_advance: f32,
    /// Dónde está su `scrollable`, en px; `BOTTOM`, al fondo.
    pub offset: f32,
    /// Se queda al fondo mientras la persona no suba (las capas al pie).
    pub stick: bool,
    /// La abierta lleva el id de su `scrollable` y se queda con los clics que caen en ella.
    pub open: bool,
    /// Solo el borde de arriba, como `.agent` al pie; si no, los cuatro, como la paleta.
    pub top_only: bool,
    /// Con registro, lo que se mueve de él (`registro_vista::Momento`); sin registro, nada.
    pub(crate) momento: Option<registro_vista::Momento>,
    /// El alto con que se ve la hoja mientras va hacia `at.h` (la del registro, `registro_vista::Asiento::marco_en`): lo
    /// de adentro ya se acomoda en `at.h` y la hoja lo recorta. Sin eso, `at.h`.
    pub(crate) visto: Option<f32>,
    /// «Reducir movimiento»: sus botones llegan a su estado en el primer cuadro.
    pub(crate) reducir: bool,
}

/// Dónde va la lista de renglones de una capa y cómo se acomodan en ella.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lista {
    /// Lo que hay arriba de su vista, desde el borde de adentro de la capa: el encabezado.
    pub(crate) arriba: f32,
    /// Lo ancho de su vista.
    pub(crate) w: f32,
    /// El margen de los renglones a cada lado.
    pub(crate) pad: f32,
    /// Lo que va antes del primer renglón y después del último.
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    /// La capa lleva ficha (`Sheet.card`) y la ventana le deja lugar: va a la izquierda de la lista.
    pub(crate) ficha: bool,
    /// Es la capa del agente (`agente_vista`): la barra del `scrollable` va oculta y su pie se desvanece.
    pub(crate) agente: bool,
    /// Cuántos renglones van fijos al pie, fuera de la lista (`fijos`: cero o uno), y lo que miden.
    pub(crate) fijos: usize,
    pub(crate) abajo: f32,
    /// Cuántos renglones van fijos arriba, fuera de la lista: con registro (`registro_vista`), el encabezado de la tabla
    /// si es la primera fila; si no, ninguno. `arriba` ya los cuenta, con su raya (`cabeza_h`).
    pub(crate) cabeza: usize,
}

/// Cuántos renglones van fijos al pie de la capa del agente, fuera de la lista, en un `cuerpo` de ese alto (Ruling R13,
/// enmendado): a lo más uno, el último si es un permiso sin contestar, y solo si cabe dejando a la lista al menos un
/// renglón (`ROW_H`) arriba de él. Si no cabe, vuelve a la lista con la regla de siempre (`Seen::ask`): así un permiso
/// alto nunca tapa la lista ni deja sus botones y su aviso fuera de la vista.
fn fijos(rows: &[Row], cuerpo: f32) -> usize {
    match rows.last() {
        Some(r @ Row::Ask { done: None, .. }) if row_h(r) <= cuerpo - ROW_H => 1,
        _ => 0,
    }
}

/// Lo que mide la capa en `at` bajo lo que tiene arriba (`arriba`) y su borde: donde van la lista y, al pie, lo fijo.
fn cuerpo(at: Rect, arriba: f32) -> f32 {
    (at.h - 2.0 - arriba).max(0.0)
}

/// La lista de la capa `s` en `at`: bajo el encabezado de siempre, a todo lo ancho; con registro, bajo lo de arriba
/// (`registro_vista::alto`) y el encabezado de la tabla, fijo si es la primera fila; o, con ficha, la de «Lo que hizo»
/// (`agente_vista`), a la derecha de la ficha si la capa mide al menos `agente_vista::MIN_W`, con el último permiso fijo
/// al pie si cabe (`fijos`).
pub(crate) fn lista(s: &Sheet, at: Rect) -> Lista {
    let w = (at.w - 2.0).max(0.0);
    if let Some(ledger) = registro_vista::registro_de(s) {
        let cabeza = usize::from(matches!(s.rows.first(), Some(Row::Cells { .. })));
        let fijo = registro_vista::cabeza_h(&s.rows[..cabeza]);
        return Lista {
            arriba: registro_vista::alto(ledger, at, fijo) + fijo,
            w,
            pad: registro_vista::PAD_X,
            top: 0.0,
            bottom: LIST_BOTTOM,
            ficha: false,
            agente: false,
            fijos: 0,
            abajo: 0.0,
            cabeza,
        };
    }
    if s.card.is_none() {
        return Lista {
            arriba: HEAD_H,
            w,
            pad: PAD_X,
            top: LIST_TOP,
            bottom: LIST_BOTTOM,
            ficha: false,
            agente: false,
            fijos: 0,
            abajo: 0.0,
            cabeza: 0,
        };
    }
    let ficha = at.w >= agente_vista::MIN_W;
    let fijos = fijos(&s.rows, cuerpo(at, agente_vista::CABEZA_H));
    Lista {
        arriba: agente_vista::CABEZA_H,
        w: if ficha {
            (w - agente_vista::FICHA_W - 1.0).max(0.0)
        } else {
            w
        },
        pad: agente_vista::PAD_X,
        top: 0.0,
        bottom: 0.0,
        ficha,
        agente: true,
        fijos,
        abajo: s.rows[s.rows.len() - fijos..].iter().map(row_h).sum(),
        cabeza: 0,
    }
}

/// En `App::sheet_scroll`: la capa está al fondo y lo sigue cuando llegan renglones. Una capa al pie se abre así, y se
/// queda así mientras la persona no suba (Ruling R32).
pub(crate) const BOTTOM: f32 = f32::INFINITY;

/// Lo que dicen los botones de un permiso que no responden.
const SCROLL_HINT: &str = "Desplaza para verlo entero";
const TERMINAL_HINT: &str = "No cabe entero: contesta en la terminal";

/// Si los botones de un permiso responden (Ruling R32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ready {
    /// La fila se ve entera y no se cortó nada de lo que aprueba.
    Yes,
    /// Una parte de la fila no se ve: hay que desplazar.
    Scroll,
    /// Lo que aprueba no cabe: una línea se cortó con «…», trae controles, son más líneas de las que se muestran, o la
    /// fila es más alta que la capa. Se contesta en la terminal.
    Terminal,
}

/// Lo que se ve de la lista de una capa en `at`: hasta dónde bajó (`offset`, acotado como lo acota su `scrollable`),
/// cuánto mide su vista (`room`) y cuánto se ve ahora (`shown`: mientras sube, su borde de abajo queda tapado), y
/// cuántas letras de la rejilla caben en un renglón de lo que aprueba un permiso (`fits`).
pub(crate) struct Seen {
    pub(crate) offset: f32,
    room: f32,
    shown: f32,
    fits: usize,
    top: f32,
    /// Lo que mide la capa bajo su encabezado: donde van la lista y, al pie, lo fijo.
    cuerpo: f32,
    /// Lo que miden los renglones fijos al pie (`Lista::abajo`) y cuánto le falta subir a la capa.
    abajo: f32,
    rise: f32,
}

impl Seen {
    /// `l` es la lista de la capa en `at` (`lista`); `total`, el alto de todos los renglones (`tops`); `offset`, `rise`
    /// y `grid_advance`, los de `Placed`.
    pub(crate) fn new(
        at: Rect,
        l: &Lista,
        offset: f32,
        rise: f32,
        grid_advance: f32,
        total: f32,
    ) -> Seen {
        let cuerpo = cuerpo(at, l.arriba);
        let room = (cuerpo - l.abajo).max(0.0);
        let most = (l.top + total + l.bottom - room).max(0.0);
        let offset = if offset.is_nan() {
            0.0
        } else {
            offset.clamp(0.0, most)
        };
        let rise = if rise.is_finite() {
            rise.clamp(0.0, at.h)
        } else {
            0.0
        };
        Seen {
            offset,
            room,
            shown: room - rise,
            fits: detail_fit(l, grid_advance),
            top: l.top,
            cuerpo,
            abajo: l.abajo,
            rise,
        }
    }

    /// Lo que permite un permiso fijo al pie con `detail` (Ruling R13): solo se fija si cabe (`fijos`), así que se ve
    /// entero y responde, salvo que se haya cortado algo de lo que aprueba (se contesta en la terminal), o mientras la
    /// capa sube y su pie queda tapado.
    pub(crate) fn fijo(&self, detail: &[String]) -> Ready {
        const SLACK: f32 = 0.5;
        if detail.len() > MAX_DIFF
            || !detail.iter().all(|l| whole_line(l, self.fits))
            || self.abajo > self.cuerpo + SLACK
        {
            Ready::Terminal
        } else if self.rise > SLACK {
            Ready::Scroll
        } else {
            Ready::Yes
        }
    }

    /// Lo que permite un permiso con `detail` que empieza `top` px debajo del primer renglón y mide `h`.
    pub(crate) fn ask(&self, detail: &[String], top: f32, h: f32) -> Ready {
        const SLACK: f32 = 0.5;
        let at = self.top + top - self.offset;
        if detail.len() > MAX_DIFF
            || !detail.iter().all(|l| whole_line(l, self.fits))
            || h > self.room + SLACK
        {
            Ready::Terminal
        } else if at < -SLACK || at + h > self.shown + SLACK {
            Ready::Scroll
        } else {
            Ready::Yes
        }
    }
}

/// Cuántas letras de la rejilla caben en un renglón de lo que aprueba un permiso, en la lista `l`: lo que queda a la
/// derecha de su marca, sin el margen ni la barra del `scrollable`.
fn detail_fit(l: &Lista, grid_advance: f32) -> usize {
    let left = ASK_BAR + l.pad + ASK_MARK_W;
    fit(l.w - left - l.pad - SCROLLBAR_W, grid_advance)
}

/// Si `l` se ve tal cual en `fits` letras: sin cortarla y sin controles, que se dibujarían como espacios.
fn whole_line(l: &str, fits: usize) -> bool {
    l.chars()
        .enumerate()
        .all(|(i, c)| i < fits && !c.is_control())
}

/// El `scrollable` de la capa `id` del plugin `name`: uno por capa, para que `scroll_to` mueva el suyo.
fn scroll_id(name: &str, id: &str) -> Id {
    Id::from(format!("tsuba.sheet/{name}/{id}"))
}

/// El avance de la letra de la interfaz a `size`.
fn adv(advance: f32, size: f32) -> f32 {
    advance * size / UI_SIZE
}

/// Lo ancho de la barra del `scrollable`: se dibuja encima del borde derecho de los renglones.
const SCROLLBAR_W: f32 = 3.0;

/// Cuántas letras de `advance` caben en `room` px, de 1 a `MAX_CHARS`: lo que no cabe se corta con «…» (`cut`) en vez
/// de quedar recortado en el borde sin aviso. Sin lugar ni para una, 1: el renglón dice al menos «…».
fn fit(room: f32, advance: f32) -> usize {
    if advance > 0.0 && room.is_finite() {
        ((room / advance).floor().max(1.0) as usize).min(MAX_CHARS)
    } else {
        MAX_CHARS
    }
}

/// Una línea de un diff con su marca, en `fits` letras: la marca y su espacio son dos. Sin lugar para el texto, «…».
fn diff_line(m: char, t: &str, fits: usize) -> String {
    let m = if m.is_control() { ' ' } else { m };
    format!("{m} {}", cut(t, fits.saturating_sub(2).max(1)))
}

/// Cuántas letras de `advance` caben en `room` px, de 0 a `MAX_CHARS`.
fn letras(room: f32, advance: f32) -> usize {
    if advance > 0.0 && room.is_finite() {
        ((room / advance).floor().max(0.0) as usize).min(MAX_CHARS)
    } else {
        0
    }
}

/// `s` en lo que queda de un renglón de `quedan` letras, cortado con «…» si no cabe, y lo que queda después de él y
/// de un espacio. Vacío, o sin lugar, nada.
fn tomar<'s>(s: &'s str, quedan: &mut usize) -> Option<Cow<'s, str>> {
    if s.is_empty() || *quedan == 0 {
        return None;
    }
    let t = cut(s, *quedan);
    *quedan = quedan.saturating_sub(t.chars().count() + 1);
    Some(t)
}

/// Cuántas letras tiene `s`, contando hasta `max`.
fn chars(s: &str, max: usize) -> usize {
    s.chars().take(max).count()
}

/// `s` en una línea de hasta `max` letras: los saltos y demás controles van como espacios, y lo que no cabe se corta
/// con «…». Lee a lo más `max + 1` letras, aunque `s` mida un MB.
pub(crate) fn cut(s: &str, max: usize) -> Cow<'_, str> {
    if max == 0 {
        return Cow::Borrowed("");
    }
    if s.len() <= max && !s.chars().any(char::is_control) {
        return Cow::Borrowed(s);
    }
    let mut out: String = s
        .chars()
        .take(max + 1)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if out.chars().count() > max {
        out = out.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
    }
    Cow::Owned(out)
}

/// El color de `tone`.
pub(crate) fn tone(t: &Tone) -> Color {
    match t {
        Tone::Ink => look::tinta(),
        Tone::Dim => look::tenue(),
        Tone::Accent => look::oxido(),
        Tone::Rust => look::peligro(),
        Tone::Amber => look::ambar(),
        Tone::Green => look::verde(),
    }
}

/// Un texto de una línea en la letra de la interfaz.
pub(crate) fn line<'a>(content: Cow<'a, str>, size: f32, height: f32, color: Color) -> Text<'a> {
    text(content)
        .font(UI_FONT)
        .size(size)
        .line_height(LineHeight::Absolute(height.into()))
        .wrapping(Wrapping::None)
        .color(color)
}

/// El ancho de un chip con `text`: su letra a 11 px, 9 px a cada lado y su borde.
pub fn chip_w(text: &str, advance: f32) -> f32 {
    chars(text, MAX_CHIP) as f32 * adv(advance, SMALL) + 2.0 * 9.0 + 2.0
}

/// Un botón sin aspecto propio: lo que lleva adentro es lo que se ve.
pub(crate) fn bare<'a>(content: impl Into<Element<'a, Message>>) -> button::Button<'a, Message> {
    button(content)
        .padding(0)
        .style(|_, _| button::Style::default())
}

/// Lo que se le manda a la app con un clic en `b`.
pub(crate) fn on<'a>(name: &'a str, id: &'a str, b: &'a str) -> impl Fn() -> Message + 'a {
    move || Message::PluginClick(name.to_owned(), id.to_owned(), b.to_owned())
}

/// Una franja lisa de `color`.
fn bar<'a>(
    w: impl Into<iced::Length>,
    h: impl Into<iced::Length>,
    color: Color,
) -> Element<'a, Message> {
    container(space())
        .width(w)
        .height(h)
        .style(move |_| container::Style {
            background: Some(color.into()),
            ..container::Style::default()
        })
        .into()
}

/// La capa `id` del plugin `name` con la hoja `s`, como diga `p`: con ficha, la del agente, partida
/// (`agente_vista`); con registro, la alta del consumo (`registro_vista`); si no, el encabezado y, debajo, los renglones
/// en un `scrollable`, solo los que se ven más un margen.
pub fn sheet_view<'a>(name: &'a str, id: &'a str, s: &'a Sheet, p: Placed) -> Element<'a, Message> {
    if let Some(ledger) = registro_vista::registro_de(s) {
        return registro_vista::vista(name, id, s, ledger, p);
    }
    if let Some(card) = s.card.as_deref() {
        return agente_vista::vista(name, id, s, card, p);
    }
    let l = lista(s, p.at);
    let content = column![
        header(name, id, s, &p),
        bar(Fill, 1.0, fade(look::linea_suave(), p.alpha)),
        list_view(name, id, s, &p, &l)
    ];
    plate(content, &p)
}

/// Los renglones de `s` en la lista `l` (`lista`), sin los fijos arriba ni al pie, en un `scrollable`: solo los que se
/// ven más un margen (`drawn`).
/// La abierta lleva el id de su `scrollable` y, al pie, lo sigue al fondo (`BOTTOM`). En la capa del agente, su barra va
/// oculta y su pie se desvanece mientras hay más abajo (`dossier::desvanece`).
pub(crate) fn list_view<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Sheet,
    p: &Placed,
    l: &Lista,
) -> Element<'a, Message> {
    let at = p.at;
    let seen = (at.h - 2.0 - l.arriba - l.abajo).max(0.0);
    let listed = &s.rows[l.cabeza..s.rows.len() - l.fijos];
    let alto = alto_de(s);
    let tops = tops_con(listed, alto);
    let range = drawn(&tops, p.offset - l.top, seen);
    let widths = cell_widths(&s.rows, p.advance);
    // Con registro, sus filas de tabla van con su aire (`registro_vista::mesa`).
    let mesa = registro_vista::registro_de(s)
        .map(|r| registro_vista::mesa(&s.rows, r, p.advance, l.w - 2.0 * l.pad));
    let gap = |h: f32| -> Element<'a, Message> { space().height(h).into() };
    let above = gap(l.top + tops[range.start]);
    let below = gap(tops[listed.len()] - tops[range.end] + l.bottom);
    let view = Seen::new(at, l, p.offset, p.rise, p.grid_advance, tops[listed.len()]);
    // Con registro, al entrar la tabla, las filas se asientan una tras otra desde la primera que se ve.
    let filas = p.momento.as_ref().and_then(|m| m.filas);
    let primera = tops
        .partition_point(|&y| y <= (p.offset - l.top).max(0.0))
        .saturating_sub(1);
    let rows = listed[range.clone()]
        .iter()
        .zip(&tops[range.clone()])
        .enumerate()
        .map(move |(k, (r, &top))| {
            let ready = match r {
                Row::Ask { detail, .. } => view.ask(detail, top, row_h(r)),
                _ => Ready::Yes,
            };
            let (baja, se_ve) = match (filas, r) {
                (Some(pasado), Row::Cells { .. }) => {
                    registro_vista::asienta_fila((range.start + k).saturating_sub(primera), pasado)
                }
                _ => (1.0, 1.0),
            };
            let fila = |p: &Placed| match (&mesa, r) {
                (Some(mesa), Row::Cells { cells }) => {
                    registro_vista::celdas(cells, mesa, l.pad, true, p)
                }
                _ => row_view(name, id, r, p, l, &widths, ready),
            };
            if baja < 1.0 || se_ve < 1.0 {
                let q = Placed {
                    alpha: p.alpha * se_ve,
                    ..p.clone()
                };
                registro_vista::fila_asentada(fila(&q), alto(r), baja)
            } else {
                fila(p)
            }
        });
    let list = column(std::iter::once(above).chain(rows).chain([below])).width(Fill);
    let alpha = p.alpha;
    let raya = if l.agente {
        Scrollbar::hidden()
    } else {
        Scrollbar::new()
            .width(SCROLLBAR_W)
            .scroller_width(SCROLLBAR_W)
    };
    let mut list = scrollable(list)
        .direction(Direction::Vertical(raya))
        .height(Fill)
        .style(move |_, _| barra(alpha));
    if p.open {
        let stick = p.stick;
        list = list.id(scroll_id(name, id)).on_scroll(move |v| {
            let y = v.absolute_offset().y;
            let end = (v.content_bounds().height - v.bounds().height).max(0.0);
            let y = if stick && y >= end - 0.5 { BOTTOM } else { y };
            Message::SheetScrolled(name.to_owned(), id.to_owned(), y)
        });
    }
    if l.agente {
        desvanece(list, fade(look::capa(), p.alpha))
    } else {
        list.into()
    }
}

/// Los renglones fijos al pie de la lista `l` (`Lista::fijos`), de borde a borde: el último permiso de la capa del
/// agente, si cabe. Responde como dice `Seen::fijo`.
pub(crate) fn fijos_view<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Sheet,
    p: &Placed,
    l: &Lista,
) -> Element<'a, Message> {
    let n = s.rows.len() - l.fijos;
    let listed = &s.rows[l.cabeza..n];
    let total = tops_con(listed, alto_de(s))[listed.len()];
    let view = Seen::new(p.at, l, p.offset, p.rise, p.grid_advance, total);
    let widths = cell_widths(&s.rows, p.advance);
    column(s.rows[n..].iter().map(|r| {
        let ready = match r {
            Row::Ask { detail, .. } => view.fijo(detail),
            _ => Ready::Yes,
        };
        row_view(name, id, r, p, l, &widths, ready)
    }))
    .width(Fill)
    .into()
}

/// Los renglones fijos arriba de la lista `l` (`Lista::cabeza`), con las columnas alineadas a las de la lista, y su raya
/// `linea_suave` entre los márgenes (`.sesiones th { border-bottom }`). Sin ninguno, nada.
pub(crate) fn cabeza_view<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Sheet,
    p: &Placed,
    l: &Lista,
) -> Element<'a, Message> {
    if l.cabeza == 0 {
        return space().into();
    }
    let widths = cell_widths(&s.rows, p.advance);
    let mesa = registro_vista::registro_de(s)
        .map(|r| registro_vista::mesa(&s.rows, r, p.advance, l.w - 2.0 * l.pad));
    let rows = s.rows[..l.cabeza].iter().map(|r| match (&mesa, r) {
        (Some(mesa), Row::Cells { cells }) => registro_vista::celdas(cells, mesa, l.pad, false, p),
        _ => row_view(name, id, r, p, l, &widths, Ready::Yes),
    });
    let raya = container(bar(Fill, 1.0, fade(look::linea_suave(), p.alpha))).padding(Padding {
        left: l.pad,
        right: l.pad,
        ..Padding::ZERO
    });
    column(rows.chain([raya.into()])).width(Fill).into()
}

/// La hoja: `look::capa` con su borde (solo el de arriba, o los cuatro), escalados con `alpha`, y el contenido 1 px
/// adentro. Mientras sube se dibuja `rise` px más abajo, recortada en su borde de abajo: entra desde detrás del pie
/// (o del borde de su panel) sin pasarlo nunca (Ruling R16). La abierta se queda con los clics que caen en ella.
pub(crate) fn plate<'a>(
    content: impl Into<Element<'a, Message>>,
    p: &Placed,
) -> Element<'a, Message> {
    let at = p.at;
    let fill = fade(look::capa(), p.alpha);
    let edge = fade(look::linea_fuerte(), p.alpha);
    let top_only = p.top_only;
    let borde = move |fondo: Option<Background>| container::Style {
        background: fondo,
        border: Border {
            color: edge,
            width: if top_only { 0.0 } else { 1.0 },
            radius: 0.0.into(),
        },
        ..container::Style::default()
    };
    let sheet: Element<'a, Message> = match p.visto {
        // Va hacia `at.h`: lo de adentro ya mide eso, la hoja se ve de `h` y su borde va encima de lo recortado.
        Some(h) => {
            let inner = container(content).padding(1).width(Fill).height(at.h);
            iced::widget::stack![
                container(inner)
                    .width(at.w)
                    .height(h)
                    .clip(true)
                    .style(move |_| container::Style {
                        background: Some(fill.into()),
                        ..container::Style::default()
                    }),
                container(space())
                    .width(at.w)
                    .height(h)
                    .style(move |_| borde(None)),
            ]
            .into()
        }
        None => container(container(content).padding(1).width(Fill).height(Fill))
            .width(at.w)
            .height(at.h)
            .style(move |_| borde(Some(fill.into())))
            .into(),
    };
    let alto = p.visto.unwrap_or(at.h);
    let sheet: Element<'a, Message> = if p.top_only {
        iced::widget::stack![sheet, bar(Fill, 1.0, edge)].into()
    } else {
        sheet
    };
    let rise = if p.rise.is_finite() {
        p.rise.clamp(0.0, alto)
    } else {
        0.0
    };
    let moved = container(column![space().height(rise), sheet])
        .width(at.w)
        .height(alto)
        .clip(true);
    let moved: Element<'a, Message> = if p.open { opaque(moved) } else { moved.into() };
    pin(moved).position(Point::new(at.x, at.y)).into()
}

/// Los renglones que se dibujan si el `scrollable` está en `offset` (desde el primero; `BOTTOM`, al fondo) y se ven
/// `seen` px: los que se ven y al menos `CHUNK` más de cada lado, en tramos de `CHUNK`, como `preview::drawn`. `tops` es
/// lo de `tops`.
fn drawn(tops: &[f32], offset: f32, seen: f32) -> Range<usize> {
    let len = tops.len() - 1;
    let total = tops[len];
    let seen = seen.max(0.0);
    let offset = if offset.is_nan() { 0.0 } else { offset };
    let offset = offset.min(total - seen).max(0.0);
    let top = tops.partition_point(|&y| y <= offset).saturating_sub(1);
    let bottom = tops.partition_point(|&y| y < offset + seen);
    let start = (top / CHUNK).saturating_sub(1) * CHUNK;
    let end = (bottom.div_ceil(CHUNK) + 1) * CHUNK;
    start.min(len)..end.min(len)
}

/// El ancho de cada columna de las filas de tabla: el de su celda más larga, para que queden alineadas.
fn cell_widths(rows: &[Row], advance: f32) -> Vec<f32> {
    let mut most = Vec::new();
    for r in rows {
        if let Row::Cells { cells } = r {
            for (i, (t, _)) in cells.iter().take(MAX_CELLS).enumerate() {
                if most.len() <= i {
                    most.push(0);
                }
                most[i] = most[i].max(chars(t, MAX_CELL));
            }
        }
    }
    most.into_iter()
        .map(|n| n as f32 * adv(advance, TEXT))
        .collect()
}

/// «ETIQUETA» en tenue, el título en tinta, la línea de tiempo y, a la derecha, los chips. El título toma lo que le
/// deja lo demás, y la línea de tiempo lo que queda: si no caben todos sus ticks, los últimos.
fn header<'a>(name: &'a str, id: &'a str, s: &'a Sheet, p: &Placed) -> Element<'a, Message> {
    let (a12, a11) = (adv(p.advance, TEXT), adv(p.advance, SMALL));
    let label = cut(&s.label, MAX_LABEL).to_uppercase();
    let label_w = label.chars().count() as f32 * a11;
    let chips: Vec<&'a Chip> = s.chips.iter().take(MAX_CHIPS).collect();
    let chips_w = chips
        .iter()
        .map(|c| chip_w(&c.text, p.advance))
        .sum::<f32>()
        + CHIP_GAP * chips.len().saturating_sub(1) as f32;
    let room = (p.at.w - 2.0 - 2.0 * PAD_X - label_w - chips_w - 4.0 * GAP).max(0.0);
    let title = cut(&s.title, (room / a12.max(1.0)) as usize);
    let title_w = title.chars().count() as f32 * a12;
    let ticks = timeline(name, id, &s.ticks, room - title_w - TICKS_LEFT, p);
    let chips = row(chips.into_iter().map(|c| chip(name, id, c, p))).spacing(CHIP_GAP);
    let head = row![
        line(label.into(), SMALL, LINE, fade(look::tenue(), p.alpha)).width(label_w),
        line(title, TEXT, LINE, fade(look::tinta(), p.alpha)).width(title_w),
        ticks,
        space().width(Fill),
        chips
    ]
    .spacing(GAP)
    .align_y(Center);
    container(head)
        .padding([HEAD_PAD_Y, PAD_X])
        .width(Fill)
        .height(HEAD_H - 1.0)
        .clip(true)
        .into()
}

/// Los ticks que caben en `room` px, los últimos, a `TICKS_LEFT` del título. Un ancho que no es un número vale 1;
/// ninguno pasa de `TICK_MAX`. Mientras su capa se va, el de un botón no responde: ni mano ni clic.
fn timeline<'a>(
    name: &'a str,
    id: &'a str,
    ticks: &'a [Tick],
    room: f32,
    p: &Placed,
) -> Element<'a, Message> {
    let alpha = p.alpha;
    let width = |t: &Tick| {
        if t.width.is_finite() {
            t.width.clamp(1.0, TICK_MAX)
        } else {
            1.0
        }
    };
    let mut used = 0.0;
    let first = ticks
        .iter()
        .rposition(|t| {
            used += width(t) + TICK_GAP;
            used > room + TICK_GAP
        })
        .map_or(0, |i| i + 1);
    let marks = ticks[first..].iter().map(|t| {
        let (h, fill, edge) = if t.hollow {
            (HOLLOW_H, None, fade(look::ambar(), alpha))
        } else {
            (TICK_H, Some(fade(tone(&t.tone), alpha)), Color::TRANSPARENT)
        };
        let mark = container(space())
            .width(width(t))
            .height(h)
            .style(move |_| container::Style {
                background: fill.map(Background::Color),
                border: Border {
                    color: edge,
                    width: if t.hollow { 1.0 } else { 0.0 },
                    radius: 0.0.into(),
                },
                ..container::Style::default()
            });
        match &t.button {
            Some(b) => bare(mark)
                .on_press_maybe(p.open.then(on(name, id, b)))
                .into(),
            None => mark.into(),
        }
    });
    row(marks)
        .spacing(TICK_GAP)
        .align_y(Center)
        .padding(Padding {
            left: TICKS_LEFT,
            ..Padding::ZERO
        })
        .into()
}

/// Un chip: con borde `look::linea_suave` y letra tenue, que se enciende como una `opcion` (letra `suave`); el
/// oprimido, con fondo `look::tinta` y letra del color de la placa, que no se enciende y al que se cruza en `MEDIO`
/// (`Tocable::elegida`). Su letra va sin color: toma la del estado. Mientras su capa se va, no responde.
fn chip<'a>(name: &'a str, id: &'a str, c: &'a Chip, p: &Placed) -> Element<'a, Message> {
    let label = text(cut(&c.text, MAX_CHIP))
        .font(UI_FONT)
        .size(SMALL)
        .line_height(LineHeight::Absolute(SMALL.into()))
        .wrapping(Wrapping::None);
    let tinta = look::tinta();
    Element::new(
        Tocable::new(
            container(label).padding([4.0, 9.0]),
            tocable::opcion(look::linea_suave(), look::tenue(), look::suave()),
        )
        .elegida(
            tocable::quieto(tinta, tinta, look::placa(look::OPACIDAD)),
            c.pressed,
        )
        .width(chip_w(&c.text, p.advance))
        .height(CHIP_H)
        .alfa(p.alpha)
        .on_press(Some(on(name, id, &c.button)()))
        .inerte(!p.open)
        .reducir(p.reducir),
    )
}

/// Un renglón en su alto (`row_h`), a todo lo ancho, recortado. `ready` dice si responden los botones de un permiso.
pub(crate) fn row_view<'a>(
    name: &'a str,
    id: &'a str,
    r: &'a Row,
    p: &Placed,
    l: &Lista,
    widths: &[f32],
    ready: Ready,
) -> Element<'a, Message> {
    let alpha = p.alpha;
    let (ink, dim) = (fade(look::tinta(), alpha), fade(look::tenue(), alpha));
    // Los textos que pueden caer sobre el grabado de la capa del agente llevan su halo.
    let halo = fade(look::alzado(), alpha);
    let a12 = adv(p.advance, TEXT);
    let h = row_h(r);
    let band = |content: Element<'a, Message>, pad: Padding| {
        container(content)
            .padding(pad)
            .width(Fill)
            .height(h)
            .clip(true)
    };
    // Lo que se corta a la derecha: toma lo que queda y no tapa lo de su lado.
    let fill = |t: Text<'a>| container(t).width(Fill).clip(true);
    // Un texto que se ve entero a la derecha.
    let right = |s: &'a str, color: Color| {
        let s = cut(s, 40);
        let w = s.chars().count() as f32 * a12;
        line(s, TEXT, LINE, color).width(w)
    };
    let sides = |y: f32, left: f32| Padding {
        top: y,
        bottom: y,
        left,
        right: l.pad,
    };
    match r {
        // «TÚ» en mono de 10 px, tu mensaje en Fraunces cursiva de 15 (cortado con «…» a lo que cabe) y la hora a la
        // derecha, con el halo fuerte: puede caer sobre el grabado.
        Row::Turn { who, text, meta } => {
            let meta = cut(meta, 40);
            let meta_w = meta.chars().count() as f32 * adv(p.advance, LABEL);
            let room = l.w - 2.0 * l.pad - SCROLLBAR_W - WHO_W - 3.0 * TURN_GAP - meta_w;
            let said = crate::font::cortado(
                &format!("«{}»", cut(text, MAX_CHARS)),
                LEMA_FONT,
                TURN_SIZE,
                room.max(0.0),
            );
            // Cortado a su columna: uno largo no se mete en el mensaje.
            let who = cut(who, 12).to_uppercase();
            let who = con_halo(
                cut(&who, letras(WHO_W, adv(p.advance, WHO_SIZE)).max(1)).into_owned(),
                UI_FONT,
                WHO_SIZE,
                TURN_LINE,
                dim,
                halo,
            );
            let content = row![
                container(who).width(WHO_W),
                con_halo(said, LEMA_FONT, TURN_SIZE, TURN_LINE, ink, halo),
                space().width(Fill),
                con_halo_fuerte(meta.into_owned(), UI_FONT, LABEL, TURN_LINE, dim, halo),
            ]
            .spacing(TURN_GAP)
            .align_y(Center);
            let pad = Padding {
                top: TURN_TOP,
                bottom: TURN_BOTTOM,
                left: l.pad,
                right: l.pad,
            };
            band(content.into(), pad).into()
        }
        // Un renglón «etiqueta · línea · valor» (`.data.paso`): la marca en su tono, lo que hizo, su archivo y su nota
        // hasta donde quepan; la hora y la duración a la derecha, con el halo fuerte.
        Row::Step {
            mark,
            tone: t,
            what,
            file,
            note,
            when,
            button: b,
            marked,
        } => {
            let a = adv(p.advance, VALOR);
            let when = cut(when, 40);
            let when_w = when.chars().count() as f32 * adv(p.advance, LABEL);
            let room = (l.w - 2.0 * l.pad - STEP_INDENT).max(0.0);
            let mark = cut(mark, 2);
            let mark_w = mark.chars().count() as f32 * a;
            let libre = room - SCROLLBAR_W - when_w - 2.0 * ROW_GAP - LINEA_MIN - mark_w - MARK_GAP;
            let mut quedan = letras(libre, a);
            let mut texts = row![].spacing(a);
            if let Some(w) = tomar(what, &mut quedan) {
                texts = texts.push(con_halo(w.into_owned(), UI_FONT, VALOR, LINE, ink, halo));
            }
            if let Some((shown, fb)) = file
                && let Some(f) = tomar(shown, &mut quedan)
            {
                texts = texts.push(link(name, id, f.into_owned(), fb, p));
            }
            if let Some(n) = tomar(note, &mut quedan) {
                texts = texts.push(con_halo(n.into_owned(), UI_FONT, VALOR, LINE, dim, halo));
            }
            let left = row![
                con_halo(
                    mark.into_owned(),
                    UI_FONT,
                    VALOR,
                    LINE,
                    fade(tone(t), alpha),
                    halo
                ),
                space().width(MARK_GAP),
                texts.align_y(Center),
            ]
            .align_y(Center);
            let value = con_halo_fuerte(when.into_owned(), UI_FONT, LABEL, LINE, dim, halo);
            let soft = marked.then(|| fade(look::linea_suave(), alpha));
            let pad = Padding {
                left: l.pad + STEP_INDENT,
                right: l.pad,
                ..Padding::ZERO
            };
            let band = band(fila(left, value, room, alpha), pad).style(move |_| container::Style {
                background: soft.map(Background::Color),
                ..container::Style::default()
            });
            match b {
                Some(b) => bare(band)
                    .width(Fill)
                    .on_press_maybe(p.open.then(on(name, id, b)))
                    .into(),
                None => band.into(),
            }
        }
        // Una franja de borde a borde (`.permiso`): su raya de arriba, la barra a la izquierda y el fondo ámbar (verdes
        // y sin fondo, ya contestado); la pregunta y, a la derecha, los botones con «Sí» relleno. Con lo que aprueba,
        // la pregunta, esas líneas en la letra de la rejilla y abajo los botones.
        Row::Ask {
            text: asks,
            buttons,
            done,
            detail,
        } => {
            let edge = if done.is_some() {
                look::verde()
            } else {
                look::ambar()
            };
            let back = done.is_none().then(|| {
                fade(
                    Color {
                        a: ASK_BACK,
                        ..look::ambar()
                    },
                    alpha,
                )
            });
            let top_line = fade(
                Color {
                    a: ASK_EDGE,
                    ..edge
                },
                alpha,
            );
            let mark = if done.is_some() { "✓" } else { "?" };
            let (answer, answer_w): (Element<'a, Message>, f32) = match done {
                Some(d) => {
                    let w = chars(d, 40) as f32 * a12;
                    (right(d, dim).into(), w)
                }
                None => {
                    let enabled = ready == Ready::Yes;
                    let shown: Vec<&(String, ButtonId)> =
                        buttons.iter().take(MAX_BUTTONS).collect();
                    let shown_w = shown
                        .iter()
                        .map(|(t, _)| ask_button_w(t, p.advance))
                        .sum::<f32>()
                        + BUTTON_GAP * shown.len().saturating_sub(1) as f32;
                    let shown = row(shown
                        .into_iter()
                        .enumerate()
                        .map(|(i, (t, b))| ask_button(name, id, t, b, i == 0, enabled, p)))
                    .spacing(BUTTON_GAP);
                    let hint = match ready {
                        _ if buttons.is_empty() => None,
                        Ready::Yes => None,
                        Ready::Scroll => Some(SCROLL_HINT),
                        Ready::Terminal => Some(TERMINAL_HINT),
                    };
                    match hint {
                        Some(h) => {
                            let w = shown_w + GAP + chars(h, 40) as f32 * a12;
                            let both = row![shown, right(h, dim)].spacing(GAP).align_y(Center);
                            (both.into(), w)
                        }
                        None => (shown.into(), shown_w),
                    }
                }
            };
            let a = adv(p.advance, VALOR);
            // La marca y la pregunta llevan su halo, como todo lo que cae sobre el grabado; los botones, no.
            let mark = container(con_halo(
                mark.into(),
                UI_FONT,
                VALOR,
                LINE,
                fade(edge, alpha),
                halo,
            ))
            .width(ASK_MARK_W);
            let inner_w = l.w - ASK_BAR - 2.0 * l.pad - SCROLLBAR_W - ASK_MARK_W;
            let room = if detail.is_empty() {
                inner_w - ASK_GAP_X - answer_w
            } else {
                inner_w
            };
            let asked = con_halo(
                cut(asks, letras(room, a).max(1)).into_owned(),
                UI_FONT,
                VALOR,
                LINE,
                ink,
                halo,
            );
            let content: Element<'a, Message> = if detail.is_empty() {
                let right_side = row![container(asked).width(Fill).clip(true), answer]
                    .spacing(ASK_GAP_X)
                    .align_y(Center);
                row![mark, right_side].align_y(Center).into()
            } else {
                // La pregunta, lo que aprueba en la letra de la rejilla y en tinta, y abajo los botones.
                let fits = detail_fit(l, p.grid_advance);
                let lines = detail.iter().take(MAX_DIFF).map(|l| {
                    text(cut(l, fits))
                        .font(p.font)
                        .size(TEXT)
                        .line_height(LineHeight::Absolute(LINE.into()))
                        .wrapping(Wrapping::None)
                        .color(ink)
                        .into()
                });
                let more = (detail.len() > MAX_DIFF).then(|| {
                    let left = format!("… {} líneas más", detail.len() - MAX_DIFF);
                    line(left.into(), TEXT, LINE, dim).into()
                });
                let under = Padding {
                    left: ASK_MARK_W,
                    ..Padding::ZERO
                };
                column![
                    row![mark, asked].height(LINE),
                    container(column(lines.chain(more)))
                        .padding(under)
                        .width(Fill)
                        .clip(true),
                    container(answer).padding(under).height(BUTTON_H),
                ]
                .spacing(ASK_GAP)
                .into()
            };
            let inner = container(content)
                .padding(Padding {
                    top: ASK_PAD_Y,
                    bottom: ASK_PAD_Y,
                    left: l.pad,
                    right: l.pad,
                })
                .width(Fill)
                .height(Fill)
                .clip(true);
            container(column![
                bar(Fill, ASK_LINE, top_line),
                row![bar(ASK_BAR, Fill, fade(edge, alpha)), inner].height(Fill)
            ])
            .width(Fill)
            .height(h)
            .style(move |_| container::Style {
                background: back.map(Background::Color),
                ..container::Style::default()
            })
            .into()
        }
        Row::Diff { lines } => {
            let left = l.pad + DIFF_INDENT;
            let diff_fit = fit(l.w - left - l.pad - SCROLLBAR_W, p.grid_advance);
            let shown = lines.iter().take(MAX_DIFF).map(|(m, t)| {
                let color = match m {
                    '+' => look::verde(),
                    '-' => look::peligro(),
                    _ => look::tenue(),
                };
                text(diff_line(*m, t, diff_fit))
                    .font(p.font)
                    .size(TEXT)
                    .line_height(LineHeight::Absolute(LINE.into()))
                    .wrapping(Wrapping::None)
                    .color(fade(color, alpha))
                    .into()
            });
            let more = (lines.len() > MAX_DIFF).then(|| {
                let left = format!("… {} líneas más", lines.len() - MAX_DIFF);
                line(left.into(), TEXT, LINE, dim).into()
            });
            let content = column(shown.chain(more));
            band(content.into(), sides(DIFF_PAD_Y, left)).into()
        }
        Row::Cells { cells } => {
            let content = row(cells
                .iter()
                .take(MAX_CELLS)
                .zip(widths)
                .map(|((t, c), &w)| {
                    line(cut(t, MAX_CELL), TEXT, LINE, fade(tone(c), alpha))
                        .width(w)
                        .into()
                }))
            .spacing(GAP);
            band(content.into(), sides(CELLS_PAD_Y, l.pad)).into()
        }
        Row::Note { text, tone: t } => {
            let n = fit(l.w - 2.0 * l.pad - SCROLLBAR_W, a12);
            band(
                fill(line(cut(text, n), TEXT, LINE, fade(tone(t), alpha))).into(),
                sides(NOTE_PAD_Y, l.pad),
            )
            .into()
        }
        // En una capa, sola en su renglón: el valor en su tono y la etiqueta en `look::tenue`. La rejilla es del panel
        // del proyecto.
        Row::Metric {
            value,
            label,
            tone: t,
            ..
        } => {
            let content = row![
                right(value, fade(tone(t), alpha)),
                fill(line(cut(label, MAX_CHARS), TEXT, LINE, dim)),
            ]
            .spacing(GAP);
            band(content.into(), sides(NOTE_PAD_Y, l.pad)).into()
        }
        // El texto en tinta, cortado a lo que deja su nota, y la nota a la derecha, en su tono. El ícono no se dibuja.
        Row::Item {
            text,
            note,
            tone: t,
            button: b,
            ..
        } => {
            let note_w = chars(note, 40) as f32 * a12;
            // En el registro, el botón es solo «quitar filtro», en su caja (`.quitar`).
            if let (Some(b), Some(m)) = (b, &p.momento) {
                let (caja, caja_w) = registro_vista::quitar(
                    cut(note, 40).into_owned(),
                    note_w,
                    TEXT,
                    on(name, id, b)(),
                    alpha,
                    !p.open,
                    m.reducir,
                );
                let n = fit(l.w - 2.0 * l.pad - SCROLLBAR_W - GAP - caja_w, a12);
                let content = row![fill(line(cut(text, n), TEXT, LINE, ink)), caja]
                    .spacing(GAP)
                    .align_y(Center);
                let y = ((h - registro_vista::QUITAR_H) / 2.0).max(0.0);
                return band(content.into(), sides(y, l.pad)).into();
            }
            let n = fit(l.w - 2.0 * l.pad - SCROLLBAR_W - GAP - note_w, a12);
            let content = row![
                fill(line(cut(text, n), TEXT, LINE, ink)),
                right(note, fade(tone(t), alpha)),
            ]
            .spacing(GAP);
            let band = band(content.into(), sides(NOTE_PAD_Y, l.pad));
            match b {
                Some(b) => bare(band)
                    .width(Fill)
                    .on_press_maybe(p.open.then(on(name, id, b)))
                    .into(),
                None => band.into(),
            }
        }
    }
}

/// El renglón `i` de una sección del panel del proyecto (`panel_vista.rs`) de `w` de ancho: como en una capa, con
/// las columnas de sus filas de tabla alineadas entre los renglones de la sección. Solo llegan aquí un turno, un
/// permiso y un diff: los pasos, los `Item` y lo demás los dibuja el panel con su propio `Tocable`
/// (`panel_vista::seccion_de_plugin`). Va como una capa que no está abierta: sus botones no responden ni llevan mano,
/// y lo de un permiso se contesta en la terminal.
pub(crate) fn section_row<'a>(
    app: &App,
    plugin: &'a str,
    id: &'a str,
    rows: &'a [Row],
    i: usize,
    w: f32,
    alpha: f32,
) -> Element<'a, Message> {
    let p = Placed {
        at: Rect {
            x: 0.0,
            y: 0.0,
            w,
            h: 0.0,
        },
        alpha,
        rise: 0.0,
        advance: app.ui_advance,
        font: grid_font(&app.family),
        grid_advance: crate::font::advance(&app.family, TEXT),
        offset: 0.0,
        stick: false,
        open: false,
        top_only: false,
        visto: None,
        momento: None,
        reducir: app.reducir,
    };
    let l = Lista {
        arriba: 0.0,
        w: (w - 2.0).max(0.0),
        pad: PAD_X,
        top: 0.0,
        bottom: 0.0,
        ficha: false,
        agente: false,
        fijos: 0,
        abajo: 0.0,
        cabeza: 0,
    };
    let widths = cell_widths(rows, app.ui_advance);
    row_view(plugin, id, &rows[i], &p, &l, &widths, Ready::Terminal)
}

/// Un archivo de un paso, ya cortado (pieza 10, `.enlace`): en tinta con su halo, y un subrayado fino y continuo que se
/// llena con el puntero encima (`tocable::enlace`). Su clic es suyo, no del paso; mientras su capa se va, no responde.
fn link<'a>(
    name: &'a str,
    id: &'a str,
    shown: String,
    b: &'a str,
    p: &Placed,
) -> Element<'a, Message> {
    let w = shown.chars().count() as f32 * adv(p.advance, VALOR);
    let tinta = look::tinta();
    let halo = fade(look::alzado(), p.alpha);
    let letra = con_halo_heredado(shown, UI_FONT, VALOR, LINE - 1.0, halo, 1);
    let subrayado = Rectangle::new(Point::new(0.0, LINE - 1.0), Size::new(w, 1.0));
    Element::new(
        Tocable::new(letra, tocable::enlace())
            .width(w)
            .height(LINE)
            .marcas(
                vec![subrayado],
                fade(tinta, tocable::SUBRAYA * p.alpha),
                fade(tinta, p.alpha),
            )
            .alfa(p.alpha)
            .on_press(Some(on(name, id, b)()))
            .inerte(!p.open)
            .reducir(p.reducir),
    )
}

/// El ancho de un botón de un permiso con `t`: su letra a 11 px, su relleno y su borde.
fn ask_button_w(t: &str, advance: f32) -> f32 {
    chars(t, MAX_CHIP) as f32 * adv(advance, SMALL) + 2.0 * (BUTTON_PAD_X + 1.0)
}

/// Un botón de un permiso: el primero, el principal (`.btn.lleno`); los demás, secundarios (`.btn`). Sin `enabled`, no
/// responde y se ve apagado: al 40 %. Su texto va sin color: toma la letra del estado.
fn ask_button<'a>(
    name: &'a str,
    id: &'a str,
    t: &'a str,
    b: &'a str,
    first: bool,
    enabled: bool,
    p: &Placed,
) -> Element<'a, Message> {
    let estilo = if first {
        tocable::principal()
    } else {
        tocable::secundario()
    };
    let shown = text(cut(t, MAX_CHIP))
        .font(UI_FONT)
        .size(SMALL)
        .line_height(LineHeight::Absolute(SMALL.into()))
        .wrapping(Wrapping::None);
    Element::new(
        Tocable::new(container(shown).padding([5.0, BUTTON_PAD_X]), estilo)
            .width(ask_button_w(t, p.advance))
            .height(BUTTON_H)
            .alfa(p.alpha)
            .on_press(enabled.then(on(name, id, b)))
            .inerte(!p.open)
            .reducir(p.reducir),
    )
}

impl App {
    /// La capa `id` del plugin `name`: su nombre y su id con la vida de la app, su ancla, su hoja y su rect. La capa
    /// partida cubre la terminal (`partida_rect`), venga con el ancla que venga.
    fn sheet_at(&self, name: &str, id: &str) -> Option<(&str, &str, &Anchor, &Sheet, Rect)> {
        let ((n, i), (anchor, s)) = self
            .sheets
            .get_key_value(&(name.to_owned(), id.to_owned()))?;
        if s.split.is_some() {
            return Some((n, i, anchor, s, self.partida_rect()));
        }
        let meta = self.sheet_meta(anchor, s);
        // Con registro, va hacia su lugar cuando cambia lo que lleva (`registro_vista::Asiento::marco_en`).
        let at = match self.registros.get(&(n.clone(), i.clone())) {
            Some(a) => a.marco_en(meta, self.now),
            None => meta,
        };
        Some((n, i, anchor, s, at))
    }

    /// Dónde va la hoja `s` con su ancla, sin lo que se mueve (`sheet_rect`).
    pub(crate) fn sheet_meta(&self, anchor: &Anchor, s: &Sheet) -> Rect {
        let pane = match anchor {
            Anchor::Pane(pane) => self.pane_of(pane).and_then(|pid| {
                self.visible()
                    .into_iter()
                    .find(|(v, _)| *v == pid)
                    .map(|(_, r)| r)
            }),
            _ => None,
        };
        sheet_rect(
            anchor,
            s,
            self.body(),
            self.chrome.footer,
            pane,
            self.ui_advance,
        )
    }

    /// Dónde se acomoda lo de adentro de la hoja `s` que se ve en `at`, y con qué alto se ve (`Placed::visto`): con
    /// registro, en el alto adonde va la hoja, para que lo de arriba no se recorte mientras crece; sin él, en `at`.
    pub(crate) fn sheet_lugar(&self, anchor: &Anchor, s: &Sheet, at: Rect) -> (Rect, Option<f32>) {
        match registro_vista::registro_de(s) {
            Some(_) => {
                let meta = self.sheet_meta(anchor, s);
                (Rect { h: meta.h, ..at }, Some(at.h))
            }
            None => (at, None),
        }
    }

    /// Dónde está la capa `id` del plugin `name`, en px lógicos de la ventana: un clic fuera la cierra.
    pub(crate) fn plugin_sheet_rect(&self, name: &str, id: &str) -> Option<Rect> {
        self.sheet_at(name, id)
            .map(|(.., at)| at)
            .filter(|at| at.w > 0.0 && at.h > 0.0)
    }

    /// La capa `id` del plugin `name` en el instante del último cuadro. Si no tiene hoja o no cabe, un espacio: ocupa
    /// su lugar en la pila igual (el estado de los widgets de iced va por posición).
    pub(crate) fn plugin_sheet_view(&self, name: &str, id: &str) -> Element<'_, Message> {
        let Some((name, id, anchor, s, at)) = self.sheet_at(name, id) else {
            return space().into();
        };
        if at.w <= 0.0 || at.h <= 0.0 {
            return space().into();
        }
        if let Some(split) = s.split.as_deref() {
            return self.partida_view(name, id, split, at);
        }
        let layer = Layer::Plugin(name.to_owned(), id.to_owned());
        let (at, visto) = self.sheet_lugar(anchor, s, at);
        let offset = self
            .sheet_scroll
            .get(&(name.to_owned(), id.to_owned()))
            .copied()
            .unwrap_or(0.0);
        sheet_view(
            name,
            id,
            s,
            Placed {
                at,
                alpha: self.layers.alpha(&layer, self.now),
                rise: self.layers.rise(&layer, self.now, self.reducir),
                advance: self.ui_advance,
                font: grid_font(&self.family),
                grid_advance: crate::font::advance(&self.family, TEXT),
                offset,
                stick: *anchor == Anchor::Footer,
                open: self.layers.top() == Some(&layer),
                top_only: *anchor == Anchor::Footer,
                momento: registro_vista::registro_de(s)
                    .is_some()
                    .then(|| self.registro_momento(&(name.to_owned(), id.to_owned()))),
                visto,
                reducir: self.reducir,
            },
        )
    }

    /// Un clic en el botón `button` de la capa `layer` de `name`: va a ese plugin, si su capa es la de arriba (la que
    /// se va ya no responde) y no es un botón de un permiso que no se ve entero (`answerable`). Un clic en otra cosa
    /// (un paso, un chip) deja de seguir el fondo: lo que el plugin agregue debajo, como el detalle de un paso, no se
    /// lleva de la vista lo que se pulsó (`pin_sheet`).
    pub(crate) fn plugin_click(
        &mut self,
        name: String,
        layer: LayerId,
        button: ButtonId,
    ) -> Task<Message> {
        if self.de_una_seccion(&name, &layer, &button) {
            self.plugins
                .send_to(&name, &ToPlugin::Clicked { layer, button });
            return Task::none();
        }
        let top = Layer::Plugin(name, layer);
        if self.layers.top() != Some(&top) {
            return Task::none();
        }
        let Layer::Plugin(name, layer) = top else {
            return Task::none();
        };
        let pinned = match self.answerable(&name, &layer, &button) {
            Some(false) => return Task::none(),
            Some(true) => Task::none(),
            None => self.pin_sheet(&name, &layer),
        };
        self.plugins
            .send_to(&name, &ToPlugin::Clicked { layer, button });
        pinned
    }

    /// Si `button` es de un renglón o de la acción de la sección `id` que `name` mandó al panel del proyecto fijo,
    /// el de arriba: su clic le llega como el de una capa, con `layer` igual al id de la sección (como «Ver todos» o
    /// «Pedir aprobación» de GitHub, R-39).
    fn de_una_seccion(&self, name: &str, id: &str, button: &str) -> bool {
        let Some(Layer::Proyecto(ProyectoId::Repo(root))) = self.layers.top() else {
            return false;
        };
        let de_un_renglon = |r: &Row| match r {
            Row::Step { button: b, .. }
            | Row::Metric { button: b, .. }
            | Row::Item { button: b, .. } => b.as_deref() == Some(button),
            _ => false,
        };
        self.secciones.get(root).is_some_and(|lista| {
            lista
                .iter()
                .filter(|s| s.plugin == name && s.id == id)
                .any(|s| {
                    s.rows.iter().any(de_un_renglon)
                        || s.action.as_ref().is_some_and(|(_, b)| b == button)
                })
        })
    }

    /// Lo que se ve de la lista de la capa `layer` de `name` en su rect `at` (`Seen`), ahora. `tops` es el de todos sus
    /// renglones: la lista empieza tras los fijos arriba.
    fn seen(&self, name: &str, layer: &str, s: &Sheet, at: Rect, tops: &[f32]) -> Seen {
        let key = (name.to_owned(), layer.to_owned());
        let offset = self.sheet_scroll.get(&key).copied().unwrap_or(0.0);
        let rise = self
            .layers
            .rise(&Layer::Plugin(key.0, key.1), self.now, self.reducir);
        let advance = crate::font::advance(&self.family, TEXT);
        let l = lista(s, at);
        let total = tops[s.rows.len() - l.fijos] - tops[l.cabeza];
        Seen::new(at, &l, offset, rise, advance, total)
    }

    /// Si el botón `button` de la capa `layer` de `name` es de un permiso, si puede contestar: lo que dibuja
    /// `sheet_view` (Ruling R32), solo si su fila se ve entera y sin cortes. Así tampoco contesta un clic que llegó junto
    /// con un desplazamiento que sacó la fila de la vista. `None` si no es de un permiso.
    fn answerable(&self, name: &str, layer: &str, button: &str) -> Option<bool> {
        let (.., s, at) = self.sheet_at(name, layer)?;
        let i = s.rows.iter().position(|r| {
            matches!(r, Row::Ask { buttons, done: None, .. }
                if buttons.iter().take(MAX_BUTTONS).any(|(_, b)| b == button))
        })?;
        let Row::Ask { detail, .. } = &s.rows[i] else {
            return None;
        };
        let tops = tops(&s.rows);
        let view = self.seen(name, layer, s, at, &tops);
        let l = lista(s, at);
        let ready = if i >= s.rows.len() - l.fijos {
            view.fijo(detail)
        } else {
            view.ask(detail, tops[i] - tops[l.cabeza], row_h(&s.rows[i]))
        };
        Some(ready == Ready::Yes)
    }

    /// Si la capa seguía el fondo (`BOTTOM`), se queda donde está ahora: su `scrollable` pasa al desplazamiento de ese
    /// fondo, que ya no se mueve cuando crece la lista.
    fn pin_sheet(&mut self, name: &str, layer: &str) -> Task<Message> {
        let key = (name.to_owned(), layer.to_owned());
        if self.sheet_scroll.get(&key) != Some(&BOTTOM) {
            return Task::none();
        }
        let Some((.., s, at)) = self.sheet_at(name, layer) else {
            return Task::none();
        };
        let y = self.seen(name, layer, s, at, &tops(&s.rows)).offset;
        self.sheet_scroll.insert(key, y);
        self.scroll_sheet(name, layer)
    }

    /// El `scrollable` de la capa se movió: se recuerda, para dibujar lo que se ve y para volver ahí si cambia de
    /// lugar en la pila.
    pub(crate) fn sheet_scrolled(&mut self, name: String, layer: LayerId, y: f32) {
        self.sheet_scroll.insert((name, layer), y);
    }

    /// Lleva el `scrollable` de la capa adonde lo dejó la persona, o arriba: tras cambiar de lugar en la pila, sus
    /// widgets pudieron tomar el estado de los de otra capa (Ruling R17). Al fondo (`BOTTOM`), con `snap_to_end`: el
    /// `scrollable` se queda al fondo aunque crezca, hasta que la persona lo mueva.
    pub(crate) fn scroll_sheet(&self, name: &str, id: &str) -> Task<Message> {
        let y = self
            .sheet_scroll
            .get(&(name.to_owned(), id.to_owned()))
            .copied()
            .unwrap_or(0.0);
        if y == BOTTOM {
            operation::snap_to_end(scroll_id(name, id))
        } else {
            operation::scroll_to(scroll_id(name, id), AbsoluteOffset { x: 0.0, y })
        }
    }

    /// Tras un mensaje: si arriba estaba una capa de plugin y ya no (Esc, un clic fuera, otra capa encima), se le dice
    /// a su plugin con `LayerClosed`, una vez. No si la cerró o la reemplazó el mismo plugin (`by`).
    pub(crate) fn layer_left(&self, before: Option<Layer>, by: Option<&str>) {
        let Some(before) = before else {
            return;
        };
        if self.layers.top() == Some(&before) {
            return;
        }
        let Layer::Plugin(name, layer) = before else {
            return;
        };
        if by == Some(name.as_str()) {
            return;
        }
        self.plugins
            .send_to(&name, &ToPlugin::LayerClosed { layer });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use iced::advanced::Layout as Placement;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    use iced::advanced::{Shell, clipboard};
    use iced::keyboard::key::{Code, Named, Physical};
    use iced::keyboard::{self, Key, Modifiers};
    use iced::{Point, Rectangle, Renderer, Size, Theme, event, mouse};
    use std::time::Duration;
    use tsuba_plugin::{Chip, FromPlugin, Ledger, Rest, Share, Tick, ToPlugin, Tone};
    use tsuba_term::{Mods, MouseAction, MouseButton, MouseInput};

    use super::*;
    use crate::bindings::Os;
    use crate::chrome::Chrome;
    use crate::font::ui_advance;
    use crate::header::tests::{headless, is, px, render};
    use crate::header::{Growth, PILL_H, PILL_Y};
    use crate::look::LENTO;
    use crate::palette::{PALETTE_W, palette_rect};
    use crate::tab_life::tests::with_tabs;
    use crate::tocable::tests::{Viva, mano};

    /// La ventana de `with_tabs`.
    pub(crate) const WINDOW: Size = Size::new(1200.0, 800.0);

    fn note(text: &str) -> Row {
        Row::Note {
            text: text.into(),
            tone: Tone::Dim,
        }
    }

    fn step(i: usize) -> Row {
        Row::Step {
            mark: "✓".into(),
            tone: Tone::Green,
            what: format!("paso {i}"),
            file: None,
            note: format!("nota {i}"),
            when: "14:01".into(),
            button: Some(format!("p-{i}")),
            marked: false,
        }
    }

    fn sheet(rows: Vec<Row>) -> Sheet {
        Sheet {
            label: "AGENTE".into(),
            title: "tsuba · claude".into(),
            rows,
            max_h: 390.0,
            ..Sheet::default()
        }
    }

    /// Una capa con un renglón de cada clase, dos chips (el primero oprimido) y tres ticks.
    fn every_kind() -> Sheet {
        let tick = |width: f32, tone: Tone, hollow: bool| Tick {
            width,
            tone,
            hollow,
            button: Some("t".into()),
        };
        Sheet {
            ticks: vec![
                tick(12.0, Tone::Dim, false),
                tick(30.0, Tone::Amber, false),
                tick(14.0, Tone::Amber, true),
            ],
            chips: vec![
                Chip {
                    text: "Todo".into(),
                    pressed: true,
                    button: "c-todo".into(),
                },
                Chip {
                    text: "Pasos".into(),
                    pressed: false,
                    button: "c-pasos".into(),
                },
            ],
            ..sheet(vec![
                Row::Turn {
                    who: "Tú".into(),
                    text: "corre las pruebas".into(),
                    meta: "14:01".into(),
                },
                Row::Step {
                    mark: "✓".into(),
                    tone: Tone::Green,
                    what: "Editó".into(),
                    file: Some(("src/lib.rs".into(), "f-1".into())),
                    note: "+12 −3".into(),
                    when: "14:01".into(),
                    button: Some("p-1".into()),
                    marked: true,
                },
                Row::Ask {
                    text: "¿Correr cargo test?".into(),
                    buttons: vec![
                        ("Sí".into(), "si".into()),
                        ("Siempre".into(), "siempre".into()),
                        ("No".into(), "no".into()),
                    ],
                    done: None,
                    detail: Vec::new(),
                },
                Row::Diff {
                    lines: vec![
                        ('-', "let a = 1;".into()),
                        ('+', "let a = 2;".into()),
                        (' ', "}".into()),
                    ],
                },
                Row::Cells {
                    cells: vec![("Opus".into(), Tone::Ink), ("1.2 M".into(), Tone::Dim)],
                },
                note("Sin sesiones"),
                Row::Metric {
                    value: "12".into(),
                    label: "commits".into(),
                    tone: Tone::Green,
                    button: None,
                },
                Row::Item {
                    icon: "record".into(),
                    text: "#12 Un issue".into(),
                    note: "tuyo".into(),
                    tone: Tone::Dim,
                    button: None,
                },
            ])
        }
    }

    /// Abre la capa `agente` del plugin `uno` con `s` y la deja ya entrada.
    pub(crate) fn opened(s: Sheet, anchor: Anchor) -> App {
        let mut app = with_tabs(&["uno", "dos"], 0);
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Layer {
                id: "agente".into(),
                anchor,
                sheet: s,
            },
        ));
        let _ = app.update(Message::Frame(app.now + LENTO));
        app
    }

    fn agent() -> Layer {
        Layer::Plugin("uno".into(), "agente".into())
    }

    /// Si algún px de `[x, x + w) × [y, y + h)` cumple `what`.
    pub(crate) fn any(
        pixels: &[u8],
        rect: (f32, f32, f32, f32),
        what: impl Fn(&[u8]) -> bool,
    ) -> bool {
        any_in(pixels, WINDOW.width, rect, what)
    }

    /// `any` en una imagen de `width` px de ancho.
    pub(crate) fn any_in(
        pixels: &[u8],
        width: f32,
        (x, y, w, h): (f32, f32, f32, f32),
        what: impl Fn(&[u8]) -> bool,
    ) -> bool {
        let width = width as usize;
        (y as usize..(y + h) as usize).any(|row| {
            (x as usize..(x + w) as usize).any(|col| {
                let at = (row * width + col) * 4;
                what(&pixels[at..at + 3])
            })
        })
    }

    fn inked(p: &[u8]) -> bool {
        p.iter().any(|&c| c > 60)
    }

    #[test]
    fn footer_sheets_sit_on_the_footer() {
        let chrome = Chrome::new(WINDOW, Os::Mac);
        let (body, footer) = (chrome.body, chrome.footer);
        let place = |s: &Sheet| sheet_rect(&Anchor::Footer, s, body, footer, None, ui_advance());
        // Larga: llega a 390 y no más, a todo lo ancho del cuerpo, pegada arriba del pie.
        let long = sheet((0..100).map(step).collect());
        let at = place(&long);
        assert_eq!(at.y + at.h, footer.y, "{at:?}");
        assert_eq!((at.x, at.w), (body.x, body.w));
        assert_eq!(at.h, FOOTER_MAX_H);
        // Corta: lo que mide su contenido.
        let short = sheet(vec![note("nada")]);
        let at = place(&short);
        assert_eq!(at.y + at.h, footer.y);
        let content = 2.0 + HEAD_H + LIST_TOP + row_h(&short.rows[0]) + 10.0;
        assert_eq!(at.h, content);
        // Con `max_h` menor, ese.
        let at = place(&Sheet {
            max_h: 120.0,
            ..long.clone()
        });
        assert_eq!(at.h, 120.0);
        // Lo que mande el plugin no rompe nada: siempre finita, dentro del cuerpo y pegada al pie.
        for max_h in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -5.0, 0.0, 1e30] {
            let at = place(&Sheet {
                max_h,
                ..long.clone()
            });
            assert!(
                at.h.is_finite() && at.h > 0.0 && at.h <= FOOTER_MAX_H,
                "{max_h}: {at:?}"
            );
            assert_eq!(at.y + at.h, footer.y, "{max_h}");
        }
        // En una ventana chica no pasa del cuerpo.
        let small = Chrome::new(Size::new(600.0, 300.0), Os::Mac);
        let at = sheet_rect(
            &Anchor::Footer,
            &long,
            small.body,
            small.footer,
            None,
            ui_advance(),
        );
        assert!(at.y >= small.body.y, "{at:?}");
        // Al centro, como la paleta.
        let at = sheet_rect(&Anchor::Center, &short, body, footer, None, ui_advance());
        let p = palette_rect(body, 0);
        assert_eq!((at.x, at.y, at.w), (p.x, p.y, p.w));
        // En un panel, abajo y a su ancho; sin panel a la vista, no se dibuja.
        let pane = Rect {
            x: 300.0,
            y: 100.0,
            w: 400.0,
            h: 300.0,
        };
        let anchor = Anchor::Pane("1-100".into());
        let at = sheet_rect(&anchor, &long, body, footer, Some(pane), ui_advance());
        assert_eq!((at.x, at.w, at.y + at.h), (pane.x, pane.w, pane.y + pane.h));
        assert!(at.h <= pane.h);
        assert_eq!(
            sheet_rect(&anchor, &long, body, footer, None, ui_advance()).w,
            0.0
        );
    }

    /// Una hoja como la del consumo (consumo.rs): el total arriba, los nombres de las columnas y dos sesiones con
    /// proyecto, rama y título largos, cortados donde los corta el plugin.
    fn usage_sheet() -> Sheet {
        let row = |cells: [&str; 8]| Row::Cells {
            cells: cells.iter().map(|c| ((*c).into(), Tone::Ink)).collect(),
        };
        Sheet {
            label: "CONSUMO".into(),
            title: "los últimos 30 días".into(),
            chips: ["Hoy", "Semana", "Mes"]
                .iter()
                .enumerate()
                .map(|(i, t)| Chip {
                    text: (*t).into(),
                    pressed: i == 2,
                    button: format!("rango:{i}"),
                })
                .collect(),
            rows: vec![
                Row::Note {
                    text: "3 sesiones · 2 h 10 min · 1.2 M tokens · $4.50 (1 sin costo) · +300 −20"
                        .into(),
                    tone: Tone::Ink,
                },
                row([
                    "proyecto",
                    "rama",
                    "título",
                    "modelo",
                    "duración",
                    "tokens",
                    "$",
                    "+/−",
                ]),
                row([
                    "tsuba-v1-plan-4-…",
                    "v1/plan-4-agente…",
                    "El consumo, sesión por sesi…",
                    "opus-5-5 +1",
                    "1 h 5 min",
                    "1.2 M",
                    "$4.50",
                    "+1200 −300",
                ]),
                row([
                    "kiosko-api",
                    "main",
                    "Arreglar el cobro",
                    "sonnet-5",
                    "12 min",
                    "300.0 k",
                    "—",
                    "+8 −1",
                ]),
            ],
            max_h: 520.0,
            ..Sheet::default()
        }
    }

    /// Una hoja de consumo con registro, como la manda el plugin: los nombres de las columnas, `n` sesiones y el pie.
    fn ledger_sheet(n: usize) -> Sheet {
        let names = ["proyecto", "rama", "título", "$"];
        let mut rows = vec![Row::Cells {
            cells: names.iter().map(|t| ((*t).into(), Tone::Dim)).collect(),
        }];
        rows.extend((0..n).map(|i| {
            Row::Cells {
                cells: [
                    format!("kandy-{i}"),
                    format!("rama-{i}"),
                    format!("sesión {i}"),
                    format!("${i}.00"),
                ]
                .into_iter()
                .map(|t| (t, Tone::Ink))
                .collect(),
            }
        }));
        rows.push(note(&format!("{n} sesiones")));
        let share = |name: &str, ratio: f32| Share {
            name: name.into(),
            value: "$10.00".into(),
            pct: "50 %".into(),
            ratio,
            button: Some(format!("proyecto:{name}")),
        };
        Sheet {
            rows,
            ledger: Some(Box::new(Ledger {
                kanji: Some('費'),
                hint: "⌘⇧U".into(),
                dates: "15 nov – 14 dic".into(),
                projects: vec![share("kandy", 0.6), share("kiosko-api", 0.3)],
                rest: Some(Rest {
                    text: "+2 más".into(),
                    names: "notas, cartas".into(),
                    value: "$4.00".into(),
                    pct: "10 %".into(),
                }),
                sides: vec![share("casa", 0.7), share("trabajo", 0.3)],
                rows_label: "録 · Sesiones".into(),
                ..Ledger::default()
            })),
            ..usage_sheet()
        }
    }

    /// Los px de `[x, x + w) × [y, y + h)` de una imagen de `width` de ancho, renglón por renglón.
    fn franja(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32)) -> Vec<u8> {
        let width = width as usize;
        (y as usize..(y + h) as usize)
            .flat_map(|row| {
                let at = (row * width + x as usize) * 4;
                pixels[at..at + w as usize * 4].iter().copied()
            })
            .collect()
    }

    #[test]
    fn a_ledger_sheet_is_as_tall_as_what_it_holds_up_to_the_body() {
        let chrome = Chrome::new(WINDOW, Os::Mac);
        let a = ui_advance();
        let body = Rect {
            w: 1400.0,
            h: 2_000.0,
            ..chrome.body
        };
        let place =
            |s: &Sheet, body: Rect| sheet_rect(&Anchor::Center, s, body, chrome.footer, None, a);
        // Con tres sesiones: 24 bajo el borde de arriba del cuerpo, tan alta como lo que lleva, de 820 y centrada.
        let s = ledger_sheet(3);
        let at = place(&s, body);
        let ledger = s.ledger.as_deref().expect("con registro");
        let lleva = 2.0
            + registro_vista::arriba(ledger)
            + (registro_vista::FILA_H + 1.0)
            + 3.0 * registro_vista::FILA_H
            + row_h(&note("3 sesiones"))
            + LIST_BOTTOM;
        assert_eq!(at.y, body.y + 24.0, "{at:?}");
        assert_eq!(at.h, lleva, "{at:?}");
        assert_eq!(at.w, registro_vista::ANCHO);
        assert_eq!(at.x, (body.x + (body.w - at.w) / 2.0).round());
        // Su `max_h` no la cambia; con muchas sesiones, hasta el cuerpo menos 24 abajo.
        let corta = Sheet {
            max_h: 120.0,
            ..s.clone()
        };
        assert_eq!(place(&corta, body), at);
        let long = Sheet {
            max_h: 120.0,
            ..ledger_sheet(200)
        };
        let at = place(&long, body);
        assert_eq!(at.y + at.h, body.y + body.h - 24.0, "{at:?}");
        // Una tabla más ancha que la hoja la ensancha, acotada como siempre.
        let wide = Sheet {
            rows: vec![Row::Cells {
                cells: vec![("𝔸".repeat(500), Tone::Ink); 40],
            }],
            ..s.clone()
        };
        assert_eq!(place(&wide, body).w, body.w - 2.0 * CENTER_MARGIN);
        // En un cuerpo angosto, el cuerpo menos sus márgenes.
        let small = Chrome::new(Size::new(700.0, 500.0), Os::Mac);
        assert_eq!(place(&s, small.body).w, small.body.w - 2.0 * CENTER_MARGIN);
    }

    #[test]
    fn the_table_head_stays_while_the_rows_scroll() {
        crate::palette::tests::space_mono();
        let s = ledger_sheet(200);
        let mut app = opened(s.clone(), Anchor::Center);
        // Las filas entran al abrir: ya asentadas, se dibujan las mismas cada vez.
        let _ = app.update(Message::Frame(app.now + Duration::from_secs(2)));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let l = lista(&s, at);
        assert_eq!(l.cabeza, 1);
        // El encabezado, justo arriba de su raya y de la vista del `scrollable`; y el primer renglón que se ve.
        let head_h = registro_vista::FILA_H;
        let head = (
            at.x + 1.0,
            at.y + 1.0 + l.arriba - 1.0 - head_h,
            at.w - 2.0,
            head_h,
        );
        let first = (at.x + 1.0, at.y + 1.0 + l.arriba, at.w - 2.0, head_h);
        let before = render_scrolled(&app);
        assert!(any(&before, head, inked), "sin encabezado");
        let _ = app.update(Message::SheetScrolled(
            "uno".into(),
            "agente".into(),
            2_000.0,
        ));
        let _ = app.update(Message::Frame(app.now + Duration::from_secs(2)));
        let after = render_scrolled(&app);
        assert_ne!(
            franja(&before, WINDOW.width, first),
            franja(&after, WINDOW.width, first),
            "no se desplazó"
        );
        assert!(
            franja(&before, WINDOW.width, head) == franja(&after, WINDOW.width, head),
            "el encabezado se movió"
        );
        // Dibuja lo que se ve, no las 200: con diez veces más, en el mismo lugar, los mismos widgets.
        let n = nodes(&app.layer_view(&agent()));
        let mut more = opened(ledger_sheet(2_000), Anchor::Center);
        let _ = more.update(Message::SheetScrolled(
            "uno".into(),
            "agente".into(),
            2_000.0,
        ));
        let _ = more.update(Message::Frame(more.now + Duration::from_secs(2)));
        assert_eq!(nodes(&more.layer_view(&agent())), n);
    }

    #[test]
    fn a_short_window_keeps_the_table_head() {
        crate::palette::tests::space_mono();
        let s = ledger_sheet(50);
        let mut app = opened(s.clone(), Anchor::Center);
        let size = Size::new(
            WINDOW.width,
            400.0 + crate::chrome::BAR + crate::chrome::FOOT + crate::chrome::INSET,
        );
        let _ = app.update(Message::Window(iced::window::Event::Resized(size)));
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert_eq!(app.chrome.body.h, 400.0);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let l = lista(&s, at);
        let ledger = s.ledger.as_deref().expect("con registro");
        // Lo de arriba no cabe: se recorta, y a la tabla le quedan su encabezado y un renglón entero.
        let head_h = registro_vista::FILA_H;
        assert_eq!(l.cabeza, 1);
        assert!(
            l.arriba - 1.0 - head_h < registro_vista::arriba(ledger),
            "{l:?}"
        );
        assert!(
            l.arriba + registro_vista::FILA_H <= at.h - 2.0,
            "{l:?} {at:?}"
        );
        let pixels = render_scrolled_in(&app, size);
        let head = (
            at.x + 1.0,
            at.y + 1.0 + l.arriba - 1.0 - head_h,
            at.w - 2.0,
            head_h,
        );
        let first = (
            at.x + 1.0,
            at.y + 1.0 + l.arriba,
            at.w - 2.0,
            registro_vista::FILA_H,
        );
        assert!(any_in(&pixels, size.width, head, inked), "sin encabezado");
        assert!(any_in(&pixels, size.width, first, inked), "sin renglón");
    }

    #[test]
    fn a_sheet_with_card_and_ledger_is_the_agent_one() {
        // Un solo predicado dice «hoja con registro»: con ficha manda la ficha, en el rect, en la lista y en la vista.
        crate::palette::tests::space_mono();
        let chrome = Chrome::new(WINDOW, Os::Mac);
        let a = ui_advance();
        let ambas = Sheet {
            card: Some(Box::new(tsuba_plugin::Card {
                title: "claude".into(),
                ..tsuba_plugin::Card::default()
            })),
            ..ledger_sheet(3)
        };
        let ficha = Sheet {
            ledger: None,
            ..ambas.clone()
        };
        for anchor in [Anchor::Center, Anchor::Footer] {
            let place = |s: &Sheet| sheet_rect(&anchor, s, chrome.body, chrome.footer, None, a);
            let at = place(&ambas);
            assert_eq!(at, place(&ficha), "{anchor:?}");
            assert_eq!(lista(&ambas, at), lista(&ficha, at), "{anchor:?}");
        }
        // Y se dibuja igual que la ficha sola: nada del registro.
        let textos = |s: Sheet| crate::panel_proyecto::tests::textos(&opened(s, Anchor::Center));
        let (con, sin) = (textos(ambas), textos(ficha));
        assert!(!crate::panel_proyecto::tests::hay(&con, "15 nov – 14 dic"));
        assert_eq!(con, sin);
    }

    #[test]
    fn a_sheet_without_ledger_is_as_before() {
        crate::palette::tests::space_mono();
        let chrome = Chrome::new(WINDOW, Os::Mac);
        let (body, footer) = (chrome.body, chrome.footer);
        let a = ui_advance();
        let s = usage_sheet();
        assert!(s.ledger.is_none());
        // El rect de siempre: tan ancha como su tabla, centrada a la altura de la paleta y tan alta como su contenido.
        let at = sheet_rect(&Anchor::Center, &s, body, footer, None, a);
        let w = center_w(&s, a).expect("tiene filas de tabla");
        let h = 2.0 + HEAD_H + LIST_TOP + s.rows.iter().map(row_h).sum::<f32>() + LIST_BOTTOM;
        let x = (body.x + (body.w - w) / 2.0).round();
        assert_eq!(
            at,
            Rect {
                x,
                y: palette_rect(body, 0).y,
                w,
                h
            }
        );
        // Su lista, la de siempre: bajo el encabezado, sin nada fijo arriba.
        let want = Lista {
            arriba: HEAD_H,
            w: at.w - 2.0,
            pad: PAD_X,
            top: LIST_TOP,
            bottom: LIST_BOTTOM,
            ficha: false,
            agente: false,
            fijos: 0,
            abajo: 0.0,
            cabeza: 0,
        };
        assert_eq!(lista(&s, at), want);
        // Cada renglón, en su franja bajo el encabezado de siempre.
        let app = opened(s.clone(), Anchor::Center);
        let pixels = render(app.view(), WINDOW);
        let mut y = at.y + 1.0 + HEAD_H + LIST_TOP;
        for r in &s.rows {
            let band = (at.x + 1.0, y, at.w - 2.0, row_h(r));
            assert!(any(&pixels, band, inked), "sin tinta: {r:?}");
            y += row_h(r);
        }
        // Larga y sin registro, su primera fila de tabla se va con las demás: todo se desplaza junto.
        let mut rows = ledger_sheet(200).rows;
        rows.insert(0, note("total"));
        let mut app = opened(Sheet { rows, ..s }, Anchor::Center);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert_eq!(at.h, 520.0);
        let head = (
            at.x + 1.0,
            at.y + 1.0 + HEAD_H + LIST_TOP + row_h(&note("total")),
            at.w - 2.0,
            ROW_H,
        );
        let before = render_scrolled(&app);
        let _ = app.update(Message::SheetScrolled(
            "uno".into(),
            "agente".into(),
            2_000.0,
        ));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let after = render_scrolled(&app);
        assert_ne!(
            franja(&before, WINDOW.width, head),
            franja(&after, WINDOW.width, head)
        );
    }

    #[test]
    fn a_center_sheet_with_cells_is_as_wide_as_its_content() {
        // Ruling R24: una tabla al centro no cabe en los 520 px de la paleta.
        let chrome = Chrome::new(WINDOW, Os::Mac);
        let (body, footer) = (chrome.body, chrome.footer);
        let a = ui_advance();
        let p = palette_rect(body, 0);
        let place = |s: &Sheet, body: Rect, footer: Rect| {
            sheet_rect(&Anchor::Center, s, body, footer, None, a)
        };
        let s = usage_sheet();
        let want = center_w(&s, a).expect("tiene filas de tabla");
        assert!(want > PALETTE_W && want < body.w, "{want}");
        let at = place(&s, body, footer);
        assert_eq!(at.w, want);
        // Centrada como la paleta, a su altura.
        assert_eq!(at.x, (body.x + (body.w - at.w) / 2.0).round());
        assert_eq!(at.y, p.y);
        // Sin filas de tabla, exactamente la paleta, aunque su título y su nota sean largos.
        let plain = Sheet {
            rows: vec![note(&"x".repeat(200))],
            ..s.clone()
        };
        let at = place(&plain, body, footer);
        assert_eq!((at.x, at.y, at.w), (p.x, p.y, p.w));
        // Una tabla angosta no la hace más chica que la paleta.
        let narrow = Sheet {
            rows: vec![Row::Cells {
                cells: vec![("a".into(), Tone::Ink)],
            }],
            ..sheet(Vec::new())
        };
        let at = place(&narrow, body, footer);
        assert_eq!((at.x, at.w), (p.x, p.w));
        // En una ventana angosta: el cuerpo menos sus márgenes; más angosta que la paleta, la paleta.
        let small = Chrome::new(Size::new(700.0, 500.0), Os::Mac);
        let at = place(&s, small.body, small.footer);
        assert_eq!(at.w, small.body.w - 2.0 * CENTER_MARGIN, "{at:?}");
        assert_eq!(at.x, small.body.x + CENTER_MARGIN);
        let tiny = Chrome::new(Size::new(400.0, 400.0), Os::Mac);
        let at = place(&s, tiny.body, tiny.footer);
        assert_eq!(at.w, palette_rect(tiny.body, 0).w);
        // Lo que mande el plugin no la saca del cuerpo: 16 columnas de 64 letras se cortan, como antes.
        let huge = Sheet {
            rows: vec![Row::Cells {
                cells: vec![("𝔸".repeat(500), Tone::Ink); 40],
            }],
            ..sheet(Vec::new())
        };
        let at = place(&huge, body, footer);
        assert_eq!(at.w, body.w - 2.0 * CENTER_MARGIN);
        assert!(at.x >= body.x && at.x + at.w <= body.x + body.w, "{at:?}");
    }

    #[test]
    fn a_wide_center_sheet_draws_its_last_column_and_its_total() {
        crate::palette::tests::space_mono();
        let s = usage_sheet();
        let app = opened(s.clone(), Anchor::Center);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert!(at.w > PALETTE_W, "{at:?}");
        // Por la vista de la app, con toda la pila.
        let pixels = render(app.view(), WINDOW);
        let widths = cell_widths(&s.rows, app.ui_advance);
        assert_eq!(widths.len(), 8);
        let a12 = adv(app.ui_advance, TEXT);
        let tops = tops(&s.rows);
        let top = at.y + 1.0 + HEAD_H + LIST_TOP;
        // La última columna («+/−») de cada fila de tabla tiene tinta, dentro de la capa.
        let last_x = at.x + 1.0 + PAD_X + widths[..7].iter().sum::<f32>() + 7.0 * GAP;
        assert!(last_x + widths[7] <= at.x + at.w - 1.0, "{last_x} {at:?}");
        for (i, r) in s.rows.iter().enumerate().skip(1) {
            let band = (last_x, top + tops[i], widths[7], row_h(r));
            assert!(any(&pixels, band, inked), "la fila {i} sin «+/−»");
        }
        // Y a su derecha, en el margen de la capa, nada: la tinta de arriba es su texto, no el fondo.
        let margin = (
            last_x + widths[7] + 2.0,
            top + tops[2],
            PAD_X - 4.0,
            row_h(&s.rows[2]),
        );
        assert!(!any(&pixels, margin, inked), "tinta en el margen");
        // El final del total («+300 −20»): sus últimas 8 letras.
        let Row::Note { text, .. } = &s.rows[0] else {
            unreachable!()
        };
        let n = text.chars().count() as f32;
        let end = (
            at.x + 1.0 + PAD_X + (n - 8.0) * a12,
            top + tops[0],
            8.0 * a12,
            row_h(&s.rows[0]),
        );
        assert!(end.0 + end.2 <= at.x + at.w - 1.0, "{end:?} {at:?}");
        assert!(any(&pixels, end, inked), "el total sin su final");
    }

    #[test]
    fn a_sheet_draws_every_row_kind() {
        crate::palette::tests::space_mono();
        let s = every_kind();
        let app = opened(s.clone(), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert_eq!(at.y + at.h, app.chrome.footer.y);
        // Por la vista de la app, con toda la pila.
        let pixels = render(app.view(), WINDOW);
        // El borde de arriba, en `LINE_STRONG`.
        assert!(
            any(&pixels, (at.x + 40.0, at.y, 20.0, 1.0), inked),
            "sin borde"
        );
        // Cada renglón deja tinta en su franja.
        let mut y = at.y + 1.0 + HEAD_H + LIST_TOP;
        for row in &s.rows {
            let h = row_h(row);
            let band = (at.x + 1.0, y, at.w - 2.0, h);
            assert!(any(&pixels, band, inked), "sin tinta: {row:?}");
            match row {
                // La línea agregada en verde y la quitada en óxido.
                Row::Diff { .. } => {
                    assert!(
                        any(&pixels, band, |p| p[1] > 60 && p[1] > p[0] + 5),
                        "sin verde"
                    );
                    assert!(
                        any(&pixels, band, |p| p[0] > 60 && p[0] > p[1] + 40),
                        "sin óxido"
                    );
                }
                // El fondo ámbar del permiso, a la izquierda, sin texto encima.
                Row::Ask { .. } => {
                    let bar = (at.x + 1.0, y + h / 2.0, 2.0, 1.0);
                    assert!(
                        any(&pixels, bar, |p| p[0] > 120 && p[2] < 120),
                        "sin borde ámbar"
                    );
                }
                _ => {}
            }
            y += h;
        }
        // El chip oprimido tiene fondo claro y el otro no: un px de su margen, sin letra.
        let chip_y = at.y + 1.0 + HEAD_PAD_Y + CHIP_H / 2.0;
        let right = at.x + at.w - 1.0 - PAD_X;
        let pasos = chip_w("Pasos", app.ui_advance);
        let todo_x = right - pasos - CHIP_GAP - chip_w("Todo", app.ui_advance);
        let px =
            |x: f32| &pixels[((chip_y as usize) * WINDOW.width as usize + x as usize) * 4..][..3];
        assert!(
            px(todo_x + 3.0)[0] > 150,
            "oprimido: {:?}",
            px(todo_x + 3.0)
        );
        assert!(
            px(right - pasos + 3.0)[0] < 60,
            "suelto: {:?}",
            px(right - pasos + 3.0)
        );
        // El encabezado de la ventana sigue dibujado, con sus fichas.
        let header = app.chrome.header;
        let fichas = app.header_layout(&Growth::default());
        assert_eq!(fichas.xs.len(), 2);
        for (&x, &fw) in fichas.xs.iter().zip(&fichas.widths) {
            let ficha = (
                header.x + x + 1.0,
                header.y + PILL_Y + 1.0,
                fw - 2.0,
                PILL_H - 2.0,
            );
            assert!(any(&pixels, ficha, inked), "sin ficha en {x}");
        }
    }

    /// Cuántos nodos tiene el árbol de estado de `element`: uno por widget.
    pub(crate) fn nodes(element: &Element<'_, Message>) -> usize {
        fn count(tree: &Tree) -> usize {
            1 + tree.children.iter().map(count).sum::<usize>()
        }
        count(&Tree::new(element.as_widget()))
    }

    #[test]
    fn long_sheets_draw_only_what_is_in_view() {
        let mut app = opened(sheet((0..5_000).map(step).collect()), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        // Lo que se ve, más dos tramos de 16 de cada lado; cada paso son menos de 16 widgets, más el encabezado.
        let seen = ((at.h - HEAD_H) / row_h(&step(0))).ceil() as usize + 1;
        let most = 16 * (seen + 4 * 16) + 60;
        let n = nodes(&app.layer_view(&agent()));
        assert!(n <= most, "{n} widgets, más de {most}");
        // Desplazada a la mitad y al final: igual.
        for y in [2_500.0 * row_h(&step(0)), 1e9] {
            let _ = app.update(Message::SheetScrolled("uno".into(), "agente".into(), y));
            let n = nodes(&app.layer_view(&agent()));
            assert!(n <= most, "{y}: {n} widgets, más de {most}");
        }
    }

    /// Lleva el `scrollable` de la capa de plugin de arriba adonde lo lleva `App::scroll_sheet`, en el árbol de la vista
    /// ya medida: al fondo con `snap_to_end`, o a donde lo dejó la persona. Sin nada guardado, no lo mueve.
    fn restore(
        app: &App,
        element: &mut Element<'_, Message>,
        tree: &mut Tree,
        node: &iced::advanced::layout::Node,
        renderer: &Renderer,
    ) {
        use iced::advanced::widget::operation::black_box;
        use iced::advanced::widget::operation::scrollable::{RelativeOffset, scroll_to, snap_to};

        let Some(Layer::Plugin(name, id)) = app.layers.top() else {
            return;
        };
        let Some(&y) = app.sheet_scroll.get(&(name.clone(), id.clone())) else {
            return;
        };
        let target = scroll_id(name, id);
        let place = Placement::new(node);
        if y == BOTTOM {
            let end = RelativeOffset {
                x: None,
                y: Some(1.0),
            };
            let mut to = snap_to::<()>(target, end);
            element
                .as_widget_mut()
                .operate(tree, place, renderer, &mut black_box(&mut to));
        } else {
            let mut to = scroll_to::<()>(
                target,
                AbsoluteOffset {
                    x: None,
                    y: Some(y),
                },
            );
            element
                .as_widget_mut()
                .operate(tree, place, renderer, &mut black_box(&mut to));
        }
    }

    /// Como `render`, con el `scrollable` de la capa donde lo deja `scroll_sheet` (`restore`).
    pub(crate) fn render_scrolled(app: &App) -> Vec<u8> {
        render_scrolled_in(app, WINDOW)
    }

    fn render_scrolled_in(app: &App, size: Size) -> Vec<u8> {
        use iced::advanced::renderer::{Headless, Style};

        let mut renderer = headless();
        let mut element = app.view();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        restore(app, &mut element, &mut tree, &node, &renderer);
        element.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Style::default(),
            Placement::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(size),
        );
        let shot = iced::Size::new(size.width as u32, size.height as u32);
        Headless::screenshot(&mut renderer, shot, 1.0, Color::BLACK)
    }

    #[test]
    fn a_long_line_ends_in_an_ellipsis_instead_of_being_cut_by_the_edge() {
        // Una ventana angosta: la línea de un diff y una nota que no caben se cortan a lo que entra, con «…» al final;
        // nada se recorta sin avisar en el borde del renglón.
        crate::palette::tests::space_mono();
        let long = "M".repeat(200);
        let s = sheet(vec![
            Row::Diff {
                lines: vec![(' ', long.clone())],
            },
            note(&long),
        ]);
        let mut app = opened(s.clone(), Anchor::Footer);
        let narrow = Size::new(640.0, 600.0);
        let _ = app.update(Message::Window(iced::window::Event::Resized(narrow)));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert!(at.w < 700.0, "{at:?}");
        let pixels = render(app.view(), narrow);
        let top = at.y + 1.0 + HEAD_H + LIST_TOP;
        let tops = tops(&s.rows);
        let grid = crate::font::advance(&app.family, TEXT);
        let rows = [(DIFF_PAD_Y, grid), (NOTE_PAD_Y, adv(app.ui_advance, TEXT))];
        for (i, (pad, advance)) in rows.into_iter().enumerate() {
            ends_in_ellipsis(&pixels, narrow, at, top + tops[i] + pad, advance, i);
        }
    }

    /// Que la línea de texto que empieza en `y` termina con «…» antes del margen derecho de la capa `at`: no la cortó el
    /// borde. `advance` es el de su letra; el texto es de «M».
    fn ends_in_ellipsis(pixels: &[u8], size: Size, at: Rect, y: f32, advance: f32, row: usize) {
        let width = size.width as usize;
        let inked_at = |x: usize, y0: f32, y1: f32| {
            (y0 as usize..y1 as usize)
                .any(|y| pixels[(y * width + x) * 4..][..3].iter().any(|&c| c > 60))
        };
        // La mitad de arriba de la línea (donde la «M» tiene tinta y los puntos de «…» no) y la línea entera.
        let (upper, line) = ((y + 2.0, y + LINE / 2.0), (y, y + LINE));
        let left = (at.x + 1.0) as usize;
        let edge = (at.x + at.w - 1.0) as usize;
        let last = (left..edge)
            .rev()
            .find(|&x| inked_at(x, line.0, line.1))
            .expect("el renglón sin tinta");
        // Termina antes del margen derecho: no lo cortó el borde.
        let margin = at.x + at.w - 1.0 - PAD_X;
        assert!(
            (last as f32) < margin,
            "renglón {row}: tinta hasta {last}, margen en {margin}"
        );
        // La última letra es «…» (sin tinta arriba) y la de antes, una «M». Se mira 3/4 de su celda: la «M» llena la
        // suya casi entera.
        let glyph = (advance * 0.75) as usize;
        let cell = advance.round() as usize;
        assert!(
            !(last + 1 - glyph..=last).any(|x| inked_at(x, upper.0, upper.1)),
            "renglón {row}: la última letra no es «…»"
        );
        assert!(
            (last + 1 - cell - glyph..=last - cell).any(|x| inked_at(x, upper.0, upper.1)),
            "renglón {row}: antes de «…» no hay letra"
        );
    }

    #[test]
    fn a_diff_line_fits_with_the_true_advance_of_its_font() {
        // Space Mono a 12 pt: su «M» avanza 7.34 px y la celda de la rejilla lo redondea a 7. Con el avance redondeado,
        // en 150 letras faltarían 50 px y el borde cortaría el final sin «…».
        crate::palette::tests::space_mono();
        let s = sheet(vec![Row::Diff {
            lines: vec![(' ', "M".repeat(300))],
        }]);
        let mut app = opened(s.clone(), Anchor::Footer);
        app.family = cosmic_text::FamilyOwned::Name(crate::look::UI_FONT_NAME.into());
        app.metrics = crate::metrics::Metrics::new(&app.family, 12.0, 1.0);
        let exact = crate::font::advance(&app.family, TEXT);
        let rounded = app.metrics.cell_w as f32 * TEXT / app.metrics.font_px;
        assert!(rounded < exact - 0.25, "{rounded} {exact}");
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let pixels = render(app.view(), WINDOW);
        let y = at.y + 1.0 + HEAD_H + LIST_TOP + DIFF_PAD_Y;
        ends_in_ellipsis(&pixels, WINDOW, at, y, exact, 0);
    }

    #[test]
    fn a_row_too_narrow_still_says_it_is_cut() {
        // Sin lugar ni para dos letras, el renglón muestra al menos «…»: no queda vacío sin aviso.
        assert_eq!(fit(3.0, 7.0), 1);
        assert_eq!(fit(f32::NAN, 7.0), MAX_CHARS);
        assert_eq!(fit(700.0, 7.0), 100);
        assert_eq!(cut("MMMM", fit(3.0, 7.0)), "…");
        assert_eq!(diff_line('+', "MMMM", 2), "+ …");
        assert_eq!(diff_line('+', "MMMM", 0), "+ …");
        assert_eq!(diff_line('+', "MMMM", 6), "+ MMMM");
        assert_eq!(diff_line('\u{1b}', "MM", 6), "  MM");
    }

    #[test]
    fn a_long_sheet_follows_its_scroll() {
        crate::palette::tests::space_mono();
        let mut app = opened(sheet((0..5_000).map(step).collect()), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let view = (
            at.x + 1.0,
            at.y + 1.0 + HEAD_H,
            at.w - 2.0,
            at.h - 2.0 - HEAD_H,
        );
        // Desplazada lejos del principio y casi al final: lo que se ve tiene tinta, no el espacio de arriba ni el de
        // abajo.
        for y in [2_500.0 * row_h(&step(0)) + 7.0, 4_990.0 * row_h(&step(0))] {
            let _ = app.update(Message::SheetScrolled("uno".into(), "agente".into(), y));
            // Un mensaje que no es un cuadro vuelve al reloj de verdad: la capa, ya entrada.
            let _ = app.update(Message::Frame(app.now + LENTO));
            let pixels = render_scrolled(&app);
            assert!(
                any(&pixels, view, |p| p.iter().any(|&c| c > 140)),
                "{y}: en blanco"
            );
        }
    }

    /// Un clic de verdad en `p`: primero a los widgets de la vista, con su apretar y su soltar, y sus mensajes a la app;
    /// luego, como lo reparte iced, al ratón de toda la ventana con el `Status` del apretar.
    ///
    /// Antes, las capas terminan de entrar: cualquier mensaje que no es un cuadro vuelve `App::now` al reloj de verdad,
    /// y con eso una capa recién abierta todavía sube (`rise`, hasta `LAYER_RISE` px). Sin esto, dónde cae el clic
    /// dependía de cuánto tardaba la prueba. Y el `scrollable` de la capa de arriba va adonde lo lleva `scroll_sheet`.
    pub(crate) fn click(app: &mut App, p: Point) {
        click_in(app, p, WINDOW);
    }

    /// `click` en una ventana de `size`.
    pub(crate) fn click_in(app: &mut App, p: Point, size: Size) {
        let (messages, status) = widgets_click(app, p, size);
        for m in messages {
            let _ = app.update(m);
        }
        let _ = app.update(Message::Pointer(
            mouse::Event::CursorMoved { position: p },
            event::Status::Ignored,
        ));
        let _ = app.update(Message::Pointer(
            mouse::Event::ButtonPressed(mouse::Button::Left),
            status,
        ));
        let _ = app.update(Message::Pointer(
            mouse::Event::ButtonReleased(mouse::Button::Left),
            status,
        ));
    }

    /// Lo que mandarían los widgets de la vista con un clic en `p`, sin dárselo a la app: lo que dice cada botón.
    pub(crate) fn sends(app: &mut App, p: Point) -> Vec<Message> {
        widgets_click(app, p, WINDOW).0
    }

    /// El clic de `click_in` a los widgets de la vista: sus mensajes y el `Status` del apretar.
    pub(crate) fn widgets_click(
        app: &mut App,
        p: Point,
        size: Size,
    ) -> (Vec<Message>, event::Status) {
        let _ = app.update(Message::Frame(app.now + LENTO));
        let mut messages = Vec::new();
        let status = {
            let renderer = headless();
            let mut element = app.view();
            let mut tree = Tree::new(element.as_widget());
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &Limits::new(Size::ZERO, size),
            );
            restore(app, &mut element, &mut tree, &node, &renderer);
            let mut status = event::Status::Ignored;
            for (i, ev) in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ]
            .into_iter()
            .enumerate()
            {
                let mut shell = Shell::new(&mut messages);
                element.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Mouse(ev),
                    Placement::new(&node),
                    mouse::Cursor::Available(p),
                    &renderer,
                    &mut clipboard::Null,
                    &mut shell,
                    &Rectangle::with_size(size),
                );
                if i == 0 {
                    status = shell.event_status();
                }
            }
            status
        };
        (messages, status)
    }

    /// Lo que se le mandó al plugin `uno`.
    pub(crate) fn to_uno(app: &App) -> Vec<ToPlugin> {
        app.plugins
            .sent
            .borrow()
            .iter()
            .filter(|(to, _)| to.as_deref() == Some("uno"))
            .map(|(_, m)| m.clone())
            .collect()
    }

    fn closed(app: &App) -> usize {
        to_uno(app)
            .iter()
            .filter(|m| matches!(m, ToPlugin::LayerClosed { layer } if layer == "agente"))
            .count()
    }

    fn esc() -> Message {
        Message::Key(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            modified_key: Key::Named(Named::Escape),
            physical_key: Physical::Code(Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        })
    }

    /// Un px de «src/lib.rs», el archivo del paso de `every_kind` que empieza en `step_y`: tras su marca, sus 8 px,
    /// «Editó» y un espacio.
    fn file_at(app: &App, at: Rect, step_y: f32) -> Point {
        let a = adv(app.ui_advance, 12.5);
        Point::new(
            at.x + 1.0 + PAD_X + STEP_INDENT + a + MARK_GAP + 6.0 * a + a + 10.0,
            step_y + crate::dossier::ROW_H / 2.0,
        )
    }

    #[test]
    fn a_click_lands_where_the_settled_layer_is() {
        // Con el reloj al abrir, la capa todavía está `LAYER_RISE` px más abajo: el archivo del paso caía bajo el
        // punto del clic y llegaba el botón del paso. `click` la deja entrar antes, como la ve la persona.
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["uno"], 0);
        let t0 = std::time::Instant::now();
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Layer {
                id: "agente".into(),
                anchor: Anchor::Footer,
                sheet: every_kind(),
            },
        ));
        app.now = t0;
        assert_eq!(
            app.layers.rise(&agent(), app.now, app.reducir),
            crate::look::LAYER_RISE
        );
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let rows = &every_kind().rows;
        let step_y = at.y + 1.0 + HEAD_H + LIST_TOP + row_h(&rows[0]);
        let file = file_at(&app, at, step_y);
        click(&mut app, file);
        assert_eq!(
            to_uno(&app),
            [ToPlugin::Clicked {
                layer: "agente".into(),
                button: "f-1".into(),
            }]
        );
    }

    #[test]
    fn clicks_reach_the_plugin() {
        crate::palette::tests::space_mono();
        let mut app = opened(every_kind(), Anchor::Footer);
        // La paleta, al final, se abre con ⌘K.
        app.en_os(Os::Mac);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        // El chip «Pasos», el último a la derecha.
        let pasos = chip_w("Pasos", app.ui_advance);
        let chip = Point::new(
            at.x + at.w - 1.0 - PAD_X - pasos / 2.0,
            at.y + 1.0 + HEAD_PAD_Y + CHIP_H / 2.0,
        );
        click(&mut app, chip);
        assert_eq!(
            app.layers.top(),
            Some(&agent()),
            "un clic adentro no la cierra"
        );
        let clicked = |button: &str| ToPlugin::Clicked {
            layer: "agente".into(),
            button: button.into(),
        };
        assert_eq!(to_uno(&app), [clicked("c-pasos")]);
        // El archivo del paso, que está dentro del botón del paso: llega el del archivo, no el del paso.
        let list = at.y + 1.0 + HEAD_H + LIST_TOP;
        let rows = &every_kind().rows;
        let step_y = list + row_h(&rows[0]);
        let file = file_at(&app, at, step_y);
        click(&mut app, file);
        assert_eq!(to_uno(&app)[1..], [clicked("f-1")]);
        // El paso, a la derecha de su texto.
        click(&mut app, Point::new(at.x + at.w / 2.0, step_y + 10.0));
        assert_eq!(to_uno(&app)[2..], [clicked("p-1")]);
        // Y el primer botón del permiso, el primero de los tres a la derecha.
        let ask_y = step_y + row_h(&rows[1]);
        let button = |t: &str| {
            t.chars().count() as f32 * app.ui_advance * 11.0 / crate::look::UI_SIZE + 22.0
        };
        let buttons = button("Sí") + button("Siempre") + button("No") + 2.0 * 6.0;
        let si = Point::new(
            at.x + at.w - 1.0 - PAD_X - buttons + button("Sí") / 2.0,
            ask_y + row_h(&rows[2]) / 2.0,
        );
        click(&mut app, si);
        assert_eq!(to_uno(&app)[3..], [clicked("si")]);
        assert_eq!(closed(&app), 0);

        // Esc la cierra y se lo dice una vez.
        let _ = app.update(esc());
        assert_eq!(app.layers.top(), None);
        assert_eq!(closed(&app), 1);
        // Un clic en un botón de la que se va no llega.
        let before = to_uno(&app).len();
        let _ = app.update(Message::PluginClick(
            "uno".into(),
            "agente".into(),
            "c-todo".into(),
        ));
        assert_eq!(to_uno(&app).len(), before);

        // Un clic fuera (en el encabezado de la ventana) también, una vez.
        let reopen = |app: &mut App| {
            let _ = app.update(Message::Plugin(
                "uno".into(),
                FromPlugin::Layer {
                    id: "agente".into(),
                    anchor: Anchor::Footer,
                    sheet: every_kind(),
                },
            ));
            let _ = app.update(Message::Frame(app.now + LENTO));
            assert_eq!(app.layers.top(), Some(&agent()));
        };
        reopen(&mut app);
        click(&mut app, Point::new(900.0, 20.0));
        assert_eq!(app.layers.top(), None);
        assert_eq!(closed(&app), 2);
        // Un clic en un panel, igual.
        reopen(&mut app);
        let pane = app.focused.expect("panel con foco");
        let _ = app.update(Message::Mouse {
            pane,
            input: MouseInput {
                action: MouseAction::Press,
                button: Some(MouseButton::Left),
                cell: (1, 1),
                px: (10.0, 10.0),
                mods: Mods::default(),
                clicks: 1,
            },
        });
        assert_eq!(app.layers.top(), None);
        assert_eq!(closed(&app), 3);
        // Si la cierra el plugin, no se le devuelve.
        reopen(&mut app);
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::CloseLayer {
                id: "agente".into(),
            },
        ));
        assert_eq!(app.layers.top(), None);
        assert_eq!(closed(&app), 3);
        // Ni si la reemplaza: sigue abierta.
        reopen(&mut app);
        reopen(&mut app);
        assert_eq!(closed(&app), 3);
        // Otra capa encima (la paleta) sí la cierra, y se lo dice.
        let _ = app.update(Message::Key(keyboard::Event::KeyPressed {
            key: Key::Character("k".into()),
            modified_key: Key::Character("k".into()),
            physical_key: Physical::Code(Code::KeyK),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::LOGO,
            text: None,
            repeat: false,
        }));
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        assert_eq!(closed(&app), 4);
    }

    /// Dónde se prueba el archivo de un paso: él en la esquina, sobre negro.
    const ENLACE: Size = Size::new(120.0, 30.0);
    /// Un px de su subrayado, en su último renglón de px, y uno de su letra, para apuntar.
    const SUBRAYADO: Point = Point::new(3.0, LINE - 1.0);
    const LETRA_ENLACE: Point = Point::new(10.0, LINE / 2.0);

    /// El archivo «mmmm» (sin trazos que bajen al subrayado) de un paso, en una capa abierta (`open`) o que se va, con
    /// su fundido.
    fn enlace<'a>(open: bool, alpha: f32) -> Viva<'a> {
        crate::palette::tests::space_mono();
        let p = Placed {
            alpha,
            ..colocada(ENLACE, open)
        };
        Viva::de(link("agente", "agente", "mmmm".into(), "f-1", &p), ENLACE)
    }

    #[test]
    fn a_link_underline_fills_on_hover() {
        let mut v = enlace(true, 1.0);
        let (fuera, encima) = (
            mouse::Cursor::Unavailable,
            mouse::Cursor::Available(LETRA_ENLACE),
        );
        let subrayado = |v: &mut Viva<'_>, c| {
            let pixeles = v.pixeles(c);
            px(&pixeles, ENLACE.width, SUBRAYADO.x, SUBRAYADO.y)
        };
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        // En reposo, fino: tinta al 40 % sobre lo de atrás.
        let reposo = subrayado(&mut v, fuera);
        let fino = look::sobre(look::tinta(), tocable::SUBRAYA, Color::BLACK);
        assert!(is(reposo, fino), "{reposo:?} contra {fino:?}");
        // Continuo: el px de al lado también.
        let pixeles = v.pixeles(fuera);
        let junto = px(&pixeles, ENLACE.width, SUBRAYADO.x + 1.0, SUBRAYADO.y);
        assert!(is(junto, fino), "{junto:?}");
        assert_eq!(mano(&v, encima), mouse::Interaction::Pointer);
        v.raton(
            mouse::Event::CursorMoved {
                position: LETRA_ENLACE,
            },
            encima,
        );
        v.cuadro(t0, encima);
        v.cuadro(t0 + crate::look::MEDIO / 2, encima);
        let medio = subrayado(&mut v, encima);
        assert!(
            !is(medio, fino) && !is(medio, look::tinta()),
            "se llena con tiempo: {medio:?}"
        );
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let lleno = subrayado(&mut v, encima);
        assert!(is(lleno, look::tinta()), "{lleno:?}");
        // Su clic es suyo.
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(&v.mensajes[..], [Message::PluginClick(n, i, b)]
                if n == "agente" && i == "agente" && b == "f-1"),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn while_its_layer_leaves_a_link_does_not_answer() {
        let encima = mouse::Cursor::Available(LETRA_ENLACE);
        let t0 = std::time::Instant::now();
        let mut v = enlace(false, 1.0);
        v.cuadro(t0, encima);
        assert_eq!(mano(&v, encima), mouse::Interaction::default());
        v.raton(
            mouse::Event::CursorMoved {
                position: LETRA_ENLACE,
            },
            encima,
        );
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        // Se funde con su hoja: a la mitad, nada queda más entero que su letra a la mitad (sobre su halo, que se
        // junta de sus copias), y su subrayado va a la mitad del suyo.
        let mut v = enlace(false, 0.5);
        v.cuadro(t0, encima);
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let hoja = look::sobre(look::tinta(), 0.5, look::alzado()).into_rgba8();
        let pixeles = v.pixeles(encima);
        let mas = pixeles
            .chunks(4)
            .filter(|p| p.iter().zip(hoja).any(|(&a, b)| a > b.saturating_add(3)))
            .count();
        assert_eq!(mas, 0, "{mas} px más opacos que la hoja");
        let subrayado = px(&pixeles, ENLACE.width, SUBRAYADO.x, SUBRAYADO.y);
        let medio = look::sobre(look::tinta(), tocable::SUBRAYA * 0.5, Color::BLACK);
        assert!(is(subrayado, medio), "{subrayado:?} contra {medio:?}");
    }

    /// Dónde se prueba un chip de una capa: él en la esquina, sobre negro.
    const CHIPS: Size = Size::new(120.0, 30.0);

    /// El chip `c` de una capa abierta.
    fn chip_vivo<'a>(c: &'a Chip) -> Viva<'a> {
        crate::palette::tests::space_mono();
        let p = Placed {
            at: Rect {
                x: 0.0,
                y: 0.0,
                w: CHIPS.width,
                h: CHIPS.height,
            },
            alpha: 1.0,
            rise: 0.0,
            advance: ui_advance(),
            font: iced::Font::MONOSPACE,
            grid_advance: 7.0,
            offset: 0.0,
            stick: false,
            open: true,
            top_only: false,
            momento: None,
            visto: None,
            reducir: false,
        };
        Viva::de(chip("agente", "agente", c, &p), CHIPS)
    }

    #[test]
    fn a_layer_chip_answers_with_time() {
        let (fuera, t0) = (mouse::Cursor::Unavailable, std::time::Instant::now());
        let centro = Point::new(20.0, CHIP_H / 2.0);
        let encima = mouse::Cursor::Available(centro);
        // Su orilla izquierda y un px de su fondo, en su margen antes de la letra.
        let (orilla, adentro) = (Point::new(0.0, CHIP_H / 2.0), Point::new(4.0, CHIP_H / 2.0));
        let en = |p: &[u8], q: Point| px(p, CHIPS.width, q.x, q.y);
        let tinta = look::tinta();
        // Sin oprimir: borde `linea_suave` y sin fondo.
        let pasos = Chip {
            text: "Pasos".into(),
            pressed: false,
            button: "c-pasos".into(),
        };
        let mut v = chip_vivo(&pasos);
        v.cuadro(t0, fuera);
        let reposo = v.pixeles(fuera);
        let suave = look::linea_suave();
        let orilla_reposo = look::sobre(suave, suave.a, Color::BLACK);
        assert!(
            is(en(&reposo, orilla), orilla_reposo),
            "{:?}",
            en(&reposo, orilla)
        );
        assert!(is(en(&reposo, adentro), Color::BLACK));
        assert_eq!(mano(&v, encima), mouse::Interaction::Pointer);
        // Encima, en `MEDIO`: el fondo al 6 % y el borde al 70 % (tiny-skia pinta el borde sobre el relleno).
        v.raton(mouse::Event::CursorMoved { position: centro }, encima);
        v.cuadro(t0, encima);
        v.cuadro(t0 + crate::look::MEDIO / 2, encima);
        let medio = v.pixeles(encima);
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let lit = v.pixeles(encima);
        let seis = look::sobre(tinta, tocable::FONDO_ENCIMA, Color::BLACK);
        assert!(is(en(&lit, adentro), seis), "{:?}", en(&lit, adentro));
        let setenta = look::sobre(tinta, tocable::BORDE_ENCIMA, seis);
        assert!(is(en(&lit, orilla), setenta), "{:?}", en(&lit, orilla));
        // A la mitad, el borde va entre los dos.
        let suma = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        let (q, m, l) = (
            suma(en(&reposo, orilla)),
            suma(en(&medio, orilla)),
            suma(en(&lit, orilla)),
        );
        assert!(q < m && m < l, "con tiempo: {q} {m} {l}");
        // Soltarlo encima manda su botón.
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(&v.mensajes[..], [Message::PluginClick(n, i, b)]
                if n == "agente" && i == "agente" && b == "c-pasos"),
            "{:?}",
            v.mensajes
        );
        // Oprimido: conserva el fondo de tinta y la letra del color de la placa, y encima no cambia.
        let todo = Chip {
            text: "Todo".into(),
            pressed: true,
            button: "c-todo".into(),
        };
        let mut v = chip_vivo(&todo);
        v.cuadro(t0, fuera);
        let reposo = v.pixeles(fuera);
        assert!(
            is(en(&reposo, adentro), tinta),
            "{:?}",
            en(&reposo, adentro)
        );
        let letra = Rectangle::new(
            Point::new(9.0, 4.0),
            Size::new(chip_w("Todo", ui_advance()) - 20.0, SMALL),
        );
        let mut oscuro = [255; 3];
        for y in letra.y as usize..(letra.y + letra.height) as usize {
            for x in letra.x as usize..(letra.x + letra.width) as usize {
                let p = px(&reposo, CHIPS.width, x as f32, y as f32);
                if suma(p) < suma(oscuro) {
                    oscuro = p;
                }
            }
        }
        // Su px más oscuro, salvo el suavizado de una letra de 11 px.
        let placa = look::sobre(look::alzado(), look::OPACIDAD, tinta).into_rgba8();
        assert!(
            oscuro.iter().zip(placa).all(|(&a, b)| a.abs_diff(b) <= 6),
            "{oscuro:?} contra {placa:?}"
        );
        assert_eq!(mano(&v, encima), mouse::Interaction::Pointer);
        v.raton(mouse::Event::CursorMoved { position: centro }, encima);
        v.cuadro(t0, encima);
        v.cuadro(t0 + crate::look::MEDIO, encima);
        assert!(reposo == v.pixeles(encima), "el oprimido se encendió");
    }

    /// Un permiso de Bash que aprueba `lines`, con «Sí · Siempre · No».
    fn card(lines: &[&str]) -> Row {
        Row::Ask {
            text: "¿Permito Bash?".into(),
            buttons: vec![
                ("Sí".into(), "si".into()),
                ("Siempre".into(), "siempre".into()),
                ("No".into(), "no".into()),
            ],
            done: None,
            detail: lines.iter().map(|l| (*l).to_owned()).collect(),
        }
    }

    fn key() -> (String, LayerId) {
        ("uno".into(), "agente".into())
    }

    pub(crate) fn bright(p: &[u8]) -> bool {
        p.iter().all(|&c| c > 170)
    }

    /// Dónde empieza en la ventana la fila `i` de la capa de `uno`, con su `scrollable` donde lo deja `scroll_sheet`.
    fn row_top(app: &App, i: usize) -> f32 {
        let (.., s, at) = app.sheet_at("uno", "agente").expect("su hoja");
        let tops = tops(&s.rows);
        let offset = app.sheet_scroll.get(&key()).copied().unwrap_or(0.0);
        let view = Seen::new(at, &lista(s, at), offset, 0.0, 1.0, tops[s.rows.len()]);
        at.y + 1.0 + HEAD_H + LIST_TOP + tops[i] - view.offset
    }

    /// El rect del botón «Sí» del permiso `i` (con renglones de lo que aprueba): abajo de esos renglones, bajo el texto
    /// de la pregunta.
    fn yes_rect(app: &App, i: usize) -> (f32, f32, f32, f32) {
        let (.., s, at) = app.sheet_at("uno", "agente").expect("su hoja");
        let Row::Ask { detail, .. } = &s.rows[i] else {
            panic!("la fila {i} no es un permiso");
        };
        let w = 2.0 * adv(app.ui_advance, SMALL) + 2.0 * (BUTTON_PAD_X + 1.0);
        let x = at.x + 1.0 + ASK_BAR + PAD_X + ASK_MARK_W;
        let y = row_top(app, i)
            + ASK_LINE
            + ASK_PAD_Y
            + LINE
            + 2.0 * ASK_GAP
            + detail.len() as f32 * LINE;
        (x, y, w, BUTTON_H)
    }

    fn center((x, y, w, h): (f32, f32, f32, f32)) -> Point {
        Point::new(x + w / 2.0, y + h / 2.0)
    }

    /// Si «Sí» se ve como un botón que responde: relleno de tinta clara (un apagado lleva su relleno al 40 %, que no
    /// llega a claro).
    fn lit(pixels: &[u8], rect: (f32, f32, f32, f32)) -> bool {
        lit_in(pixels, WINDOW.width, rect)
    }

    fn lit_in(pixels: &[u8], width: f32, (x, y, _, h): (f32, f32, f32, f32)) -> bool {
        any_in(pixels, width, (x + 2.0, y + 3.0, 3.0, h - 6.0), bright)
    }

    /// La primera línea de lo que aprueba el permiso `i`.
    fn detail_line(app: &App, i: usize) -> f32 {
        row_top(app, i) + ASK_LINE + ASK_PAD_Y + LINE + ASK_GAP
    }

    pub(crate) fn yes() -> ToPlugin {
        ToPlugin::Clicked {
            layer: "agente".into(),
            button: "si".into(),
        }
    }

    #[test]
    fn a_long_session_opens_at_its_end_with_the_card_whole() {
        // Ruling R32: la tarjeta va al final de una sesión larga. La capa se abre al fondo: se ven la pregunta, lo que
        // aprueba (en la letra de la rejilla y en tinta) y los botones, en una sola fila; «Sí» contesta.
        crate::palette::tests::space_mono();
        let mut rows: Vec<Row> = (0..200).map(step).collect();
        rows.push(card(&["cargo test --workspace", "echo listo"]));
        let mut app = with_tabs(&["uno"], 0);
        let task = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Layer {
                id: "agente".into(),
                anchor: Anchor::Footer,
                sheet: sheet(rows),
            },
        ));
        assert!(task.units() > 0, "no se lleva al fondo");
        assert_eq!(app.sheet_scroll.get(&key()), Some(&BOTTOM));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert_eq!(at.h, FOOTER_MAX_H);
        let pixels = render_scrolled(&app);
        // La fila entera dentro de la capa.
        let (_, top) = (at.x, row_top(&app, 200));
        let bottom = top + row_h(&card(&["", ""]));
        assert!(top >= at.y + 1.0 + HEAD_H, "{top} {at:?}");
        assert!(bottom <= at.y + at.h, "{bottom} {at:?}");
        let text_x = at.x + 1.0 + ASK_BAR + PAD_X + ASK_MARK_W;
        assert!(any(
            &pixels,
            (text_x, detail_line(&app, 200), 120.0, LINE),
            bright
        ));
        assert!(any(
            &pixels,
            (text_x, detail_line(&app, 200) + LINE, 60.0, LINE),
            bright
        ));
        let yes_at = yes_rect(&app, 200);
        assert!(lit(&pixels, yes_at), "«Sí» apagado");
        click(&mut app, center(yes_at));
        assert_eq!(to_uno(&app), [yes()]);
    }

    #[test]
    fn a_card_partly_out_of_view_does_not_answer() {
        // La pregunta quedó arriba, fuera de la vista, y los botones se ven: no responden hasta que se vea entera.
        crate::palette::tests::space_mono();
        let mut rows: Vec<Row> = (0..30).map(step).collect();
        rows.push(card(&["git push --force", "echo listo", "echo otra"]));
        rows.extend((30..60).map(step));
        let mut app = opened(sheet(rows), Anchor::Footer);
        let card_top = LIST_TOP + 30.0 * row_h(&step(0));
        let _ = app.update(Message::SheetScrolled(
            "uno".into(),
            "agente".into(),
            card_top + 20.0,
        ));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let yes_at = yes_rect(&app, 30);
        assert!(row_top(&app, 30) < at.y + 1.0 + HEAD_H, "se ve entera");
        assert!(yes_at.1 > at.y + 1.0 + HEAD_H, "«Sí» no se ve");
        let pixels = render_scrolled(&app);
        assert!(!lit(&pixels, yes_at), "«Sí» responde sin verse la fila");
        click(&mut app, center(yes_at));
        assert_eq!(to_uno(&app), []);
        // Un clic que llega junto con el desplazamiento (el mismo lote de eventos) tampoco.
        let _ = app.update(Message::PluginClick(
            "uno".into(),
            "agente".into(),
            "si".into(),
        ));
        assert_eq!(to_uno(&app), []);
        // Entera a la vista, sí.
        let _ = app.update(Message::SheetScrolled(
            "uno".into(),
            "agente".into(),
            card_top - 40.0,
        ));
        let yes_at = yes_rect(&app, 30);
        assert!(lit(&render_scrolled(&app), yes_at));
        click(&mut app, center(yes_at));
        assert_eq!(to_uno(&app), [yes()]);
    }

    #[test]
    fn a_card_with_a_cut_line_does_not_answer() {
        // Una ventana angosta: la línea de lo que aprueba no cabe y termina en «…»; los botones no responden y la fila
        // dice que se conteste en la terminal. A lo ancho cabe entera, y responde.
        crate::palette::tests::space_mono();
        let long = "M".repeat(100);
        let mut app = opened(sheet(vec![card(&[&long])]), Anchor::Footer);
        let narrow = Size::new(640.0, 600.0);
        let _ = app.update(Message::Window(iced::window::Event::Resized(narrow)));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let grid = crate::font::advance(&app.family, TEXT);
        assert!(
            detail_fit(&lista(&Sheet::default(), at), grid) < 100,
            "{at:?}"
        );
        let pixels = render_scrolled_in(&app, narrow);
        ends_in_ellipsis(&pixels, narrow, at, detail_line(&app, 0), grid, 0);
        let yes_at = yes_rect(&app, 0);
        assert!(
            !lit_in(&pixels, narrow.width, yes_at),
            "«Sí» responde con la línea cortada"
        );
        click_in(&mut app, center(yes_at), narrow);
        assert_eq!(to_uno(&app), []);

        let _ = app.update(Message::Window(iced::window::Event::Resized(WINDOW)));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert!(
            detail_fit(&lista(&Sheet::default(), at), grid) >= 100,
            "{at:?}"
        );
        let yes_at = yes_rect(&app, 0);
        assert!(lit(&render_scrolled(&app), yes_at));
        click(&mut app, center(yes_at));
        assert_eq!(to_uno(&app), [yes()]);
    }

    #[test]
    fn a_card_answers_only_whole_and_in_view() {
        // 300 px a la vista; los renglones de lo que aprueba caben en 104 letras de 7 px.
        let at = Rect {
            x: 0.0,
            y: 0.0,
            w: 800.0,
            h: 2.0 + HEAD_H + 300.0,
        };
        let l = lista(&Sheet::default(), at);
        let view = |offset: f32, rise: f32| Seen::new(at, &l, offset, rise, 7.0, 1_000.0);
        let ls = ["ls".to_owned()];
        assert_eq!(view(0.0, 0.0).fits, 104);
        assert_eq!(view(0.0, 0.0).ask(&ls, 0.0, 100.0), Ready::Yes);
        // Su borde de abajo justo en el de la vista, y un px más abajo.
        assert_eq!(view(0.0, 0.0).ask(&ls, 194.0, 100.0), Ready::Yes);
        assert_eq!(view(0.0, 0.0).ask(&ls, 195.0, 100.0), Ready::Scroll);
        // Desplazada más allá de su borde de arriba.
        assert_eq!(
            view(LIST_TOP + 1.0, 0.0).ask(&ls, 0.0, 100.0),
            Ready::Scroll
        );
        // Mientras la capa sube, su borde de abajo queda tapado.
        assert_eq!(view(0.0, 5.0).ask(&ls, 194.0, 100.0), Ready::Scroll);
        // Al fondo (`BOTTOM`) y con un desplazamiento que no es un número.
        assert_eq!(view(BOTTOM, 0.0).ask(&ls, 900.0, 100.0), Ready::Yes);
        assert_eq!(view(f32::NAN, 0.0).ask(&ls, 0.0, 100.0), Ready::Yes);
        // Lo que no se ve tal cual: se contesta en la terminal.
        let terminal = |detail: &[String], h: f32| view(0.0, 0.0).ask(detail, 0.0, h);
        assert_eq!(terminal(&["x".repeat(104)], 100.0), Ready::Yes);
        assert_eq!(terminal(&["x".repeat(105)], 100.0), Ready::Terminal);
        assert_eq!(terminal(&["ls\u{1b}[2K".into()], 100.0), Ready::Terminal);
        assert_eq!(terminal(&["ls\tx".into()], 100.0), Ready::Terminal);
        assert_eq!(
            terminal(&vec!["ls".into(); MAX_DIFF + 1], 100.0),
            Ready::Terminal
        );
        // Más alta que la vista: nunca se ve entera.
        assert_eq!(terminal(&ls, 301.0), Ready::Terminal);
    }

    /// La rueda del ratón sobre la lista de la capa, con `dy` px (positivo, hacia arriba): lo que publica su
    /// `scrollable`.
    fn wheel(app: &App, dy: f32) -> Vec<Message> {
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let renderer = headless();
        let mut element = app.view();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, WINDOW));
        restore(app, &mut element, &mut tree, &node, &renderer);
        let mut messages = Vec::new();
        let mut shell = Shell::new(&mut messages);
        let over = Point::new(at.x + at.w / 2.0, at.y + at.h - 40.0);
        element.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
            }),
            Placement::new(&node),
            mouse::Cursor::Available(over),
            &renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(WINDOW),
        );
        messages
    }

    fn scrolled_to(messages: &[Message]) -> f32 {
        let ys: Vec<f32> = messages
            .iter()
            .filter_map(|m| match m {
                Message::SheetScrolled(n, i, y) if n == "uno" && i == "agente" => Some(*y),
                _ => None,
            })
            .collect();
        *ys.last().expect("no se desplazó")
    }

    #[test]
    fn a_footer_sheet_follows_new_rows_until_the_person_scrolls_up() {
        crate::palette::tests::space_mono();
        let layer = |n: usize, anchor: Anchor| {
            Message::Plugin(
                "uno".into(),
                FromPlugin::Layer {
                    id: "agente".into(),
                    anchor,
                    sheet: sheet((0..n).map(step).collect()),
                },
            )
        };
        let mut app = with_tabs(&["uno"], 0);
        assert!(app.update(layer(100, Anchor::Footer)).units() > 0);
        let _ = app.update(Message::Frame(app.now + LENTO));
        // Llegan renglones: sigue al fondo.
        assert!(app.update(layer(120, Anchor::Footer)).units() > 0);
        assert_eq!(app.sheet_scroll.get(&key()), Some(&BOTTOM));
        // La persona sube: su `scrollable` dice dónde quedó, y ahí se queda aunque lleguen más.
        let up = wheel(&app, 200.0);
        let y = scrolled_to(&up);
        assert!(y.is_finite(), "{y}");
        for m in up {
            let _ = app.update(m);
        }
        assert_eq!(app.update(layer(140, Anchor::Footer)).units(), 0);
        assert_eq!(app.sheet_scroll.get(&key()), Some(&y));
        // Baja hasta el final: lo vuelve a seguir.
        let down = wheel(&app, -1e6);
        assert_eq!(scrolled_to(&down), BOTTOM);
        for m in down {
            let _ = app.update(m);
        }
        assert!(app.update(layer(160, Anchor::Footer)).units() > 0);
        // Un clic en un paso deja de seguir el fondo: el detalle que el plugin agrega debajo no se lo lleva de la vista.
        let task = app.update(Message::PluginClick(
            "uno".into(),
            "agente".into(),
            "p-159".into(),
        ));
        assert!(task.units() > 0, "no se fija donde está");
        let pinned =
            LIST_TOP + 160.0 * row_h(&step(0)) + LIST_BOTTOM - (FOOTER_MAX_H - 2.0 - HEAD_H);
        assert_eq!(app.sheet_scroll.get(&key()), Some(&pinned));
        assert_eq!(app.update(layer(170, Anchor::Footer)).units(), 0);
        assert_eq!(app.sheet_scroll.get(&key()), Some(&pinned));
        // Cerrada y abierta otra vez, se abre al fondo aunque la persona la haya dejado arriba.
        let _ = app.update(Message::SheetScrolled("uno".into(), "agente".into(), 0.0));
        let _ = app.update(esc());
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert!(app.update(layer(160, Anchor::Footer)).units() > 0);
        assert_eq!(app.sheet_scroll.get(&key()), Some(&BOTTOM));
        // Una al centro no: se abre arriba, y al fondo no se queda pegada.
        let _ = app.update(esc());
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert_eq!(app.update(layer(160, Anchor::Center)).units(), 0);
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert_eq!(app.sheet_scroll.get(&key()), None);
        let down = wheel(&app, -1e6);
        assert!(scrolled_to(&down).is_finite());
    }

    #[test]
    fn a_sheet_keeps_its_scroll_when_the_layer_below_leaves() {
        let mut app = with_tabs(&["uno"], 0);
        app.layers.open(Layer::Palette, app.now);
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Layer {
                id: "agente".into(),
                anchor: Anchor::Footer,
                sheet: sheet((0..200).map(step).collect()),
            },
        ));
        assert_eq!(app.layers.visible(app.now), [Layer::Palette, agent()]);
        let _ = app.update(Message::SheetScrolled("uno".into(), "agente".into(), 400.0));
        // La paleta termina de irse: la capa baja un lugar en la pila y toma el estado de los widgets de la paleta.
        // Se le devuelve su desplazamiento.
        let task = app.update(Message::Frame(app.now + LENTO));
        assert_eq!(app.layers.visible(app.now), [agent()]);
        assert!(task.units() > 0, "no se vuelve a desplazar");
        assert_eq!(
            app.sheet_scroll.get(&("uno".into(), "agente".into())),
            Some(&400.0)
        );
        // Cuando termina de irse, se olvida.
        let _ = app.update(esc());
        let _ = app.update(Message::Frame(app.now + LENTO));
        assert!(app.sheet_scroll.is_empty());
    }

    #[test]
    fn untrusted_sheets_never_break_the_view() {
        let huge = "x".repeat(1 << 20);
        let ticks = (0..5_000)
            .map(|i| Tick {
                width: [f32::NAN, f32::INFINITY, -3.0, 1e9, 4.0][i % 5],
                tone: Tone::Rust,
                hollow: i % 7 == 0,
                button: None,
            })
            .collect();
        let s = Sheet {
            label: huge.clone(),
            title: format!("{huge}\nsegunda"),
            ticks,
            chips: (0..100)
                .map(|i| Chip {
                    text: huge.clone(),
                    pressed: i == 0,
                    button: format!("c{i}"),
                })
                .collect(),
            rows: vec![
                Row::Diff {
                    lines: (0..20_000).map(|i| ('+', format!("{i}"))).collect(),
                },
                Row::Cells {
                    cells: (0..1_000).map(|_| (huge.clone(), Tone::Ink)).collect(),
                },
                Row::Ask {
                    text: huge.clone(),
                    buttons: (0..1_000)
                        .map(|i| (huge.clone(), format!("b{i}")))
                        .collect(),
                    done: None,
                    detail: std::iter::once(format!("{huge}\r\nrm -rf x"))
                        .chain((0..20_000).map(|i| i.to_string()))
                        .collect(),
                },
                note(&huge),
            ],
            max_h: f32::NAN,
            split: None,
            card: None,
            ledger: None,
        };
        let pane = with_tabs(&["uno"], 0).pane_ref(100);
        for anchor in [Anchor::Footer, Anchor::Center, Anchor::Pane(pane)] {
            let app = opened(s.clone(), anchor.clone());
            assert!(
                app.plugin_sheet_rect("uno", "agente").is_some(),
                "{anchor:?}: no se dibuja"
            );
            let n = nodes(&app.layer_view(&agent()));
            assert!(n < 2_000, "{anchor:?}: {n} widgets");
            let _ = render(app.view(), WINDOW);
        }
    }

    #[test]
    fn the_rust_tone_reads_danger() {
        let t = crate::look::tests::roles_distintos();
        let _hueso = crate::look::tests::poner(t);
        assert_eq!(tone(&Tone::Rust), t.peligro);
    }

    #[test]
    fn the_accent_tone_reads_the_text_accent() {
        let t = crate::look::tests::roles_distintos();
        let _hueso = crate::look::tests::poner(t);
        assert_eq!(tone(&Tone::Accent), t.acento_texto);
    }

    /// Dónde se prueba un botón de un permiso: él en la esquina, sobre negro, y lugar para apuntar afuera.
    const PERMISO: Size = Size::new(120.0, 40.0);
    /// Un px de su fondo: dentro de su margen, a la izquierda de la letra.
    const FONDO_PERMISO: Point = Point::new(4.0, BUTTON_H / 2.0);

    /// Una capa de `size` en la esquina, sin fundido, abierta (`open`) o que se va: donde se prueba una pieza suelta.
    fn colocada(size: Size, open: bool) -> Placed {
        Placed {
            at: Rect {
                x: 0.0,
                y: 0.0,
                w: size.width,
                h: size.height,
            },
            alpha: 1.0,
            rise: 0.0,
            advance: ui_advance(),
            font: iced::Font::MONOSPACE,
            grid_advance: 7.0,
            offset: 0.0,
            stick: false,
            open,
            top_only: false,
            momento: None,
            visto: None,
            reducir: false,
        }
    }

    /// El botón «Sí» (`si`) de un permiso del plugin `agente`, el primero, en una capa abierta.
    fn permiso<'a>(enabled: bool) -> Viva<'a> {
        permiso_en(enabled, true)
    }

    /// El mismo, en una capa abierta (`open`) o que se va.
    fn permiso_en<'a>(enabled: bool, open: bool) -> Viva<'a> {
        crate::palette::tests::space_mono();
        let p = colocada(PERMISO, open);
        let b = ask_button("agente", "agente", "Sí", "si", true, enabled, &p);
        Viva::de(b, PERMISO)
    }

    /// Su px de fondo con el puntero en `cursor`.
    fn fondo_permiso(v: &mut Viva<'_>, cursor: mouse::Cursor) -> [u8; 3] {
        let pixeles = v.pixeles(cursor);
        px(&pixeles, PERMISO.width, FONDO_PERMISO.x, FONDO_PERMISO.y)
    }

    #[test]
    fn while_its_layer_leaves_a_permission_button_does_not_answer() {
        let mut v = permiso_en(true, false);
        let (fuera, encima) = (
            mouse::Cursor::Unavailable,
            mouse::Cursor::Available(FONDO_PERMISO),
        );
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        // Se ve vivo, como lo deja el fundido de su hoja: en tinta y no al 40 %.
        let reposo = fondo_permiso(&mut v, fuera);
        assert!(is(reposo, look::tinta()), "{reposo:?}");
        assert_eq!(mano(&v, encima), mouse::Interaction::default());
        v.raton(
            mouse::Event::CursorMoved {
                position: FONDO_PERMISO,
            },
            encima,
        );
        v.cuadro(t0, encima);
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let encima_px = fondo_permiso(&mut v, encima);
        assert_eq!(encima_px, reposo, "no se enciende");
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    }

    #[test]
    fn a_permission_button_answers_with_time() {
        let mut v = permiso(true);
        let (fuera, encima) = (
            mouse::Cursor::Unavailable,
            mouse::Cursor::Available(FONDO_PERMISO),
        );
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        let reposo = fondo_permiso(&mut v, fuera);
        assert!(is(reposo, look::tinta()), "{reposo:?}");
        assert_eq!(mano(&v, encima), mouse::Interaction::Pointer);
        v.raton(
            mouse::Event::CursorMoved {
                position: FONDO_PERMISO,
            },
            encima,
        );
        v.cuadro(t0, encima);
        v.cuadro(t0 + crate::look::MEDIO / 2, encima);
        let medio = fondo_permiso(&mut v, encima);
        assert!(
            !is(medio, look::tinta()) && !is(medio, look::claro()),
            "{medio:?}"
        );
        // Encima y asentado: lo lleno pasa a `claro`.
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let lleno = fondo_permiso(&mut v, encima);
        assert!(is(lleno, look::claro()), "{lleno:?}");
        // Soltarlo encima contesta al plugin.
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(&v.mensajes[..], [Message::PluginClick(n, i, b)]
                if n == "agente" && i == "agente" && b == "si"),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn a_disabled_permission_is_off() {
        let mut v = permiso(false);
        let encima = mouse::Cursor::Available(FONDO_PERMISO);
        let t0 = std::time::Instant::now();
        v.cuadro(t0, encima);
        // Lo lleno, al 40 % sobre el negro de atrás.
        let fondo = fondo_permiso(&mut v, encima);
        let cuarenta = look::sobre(look::tinta(), crate::tocable::APAGADO, Color::BLACK);
        assert!(is(fondo, cuarenta), "{fondo:?}");
        // Sin mano, sin quedarse con el clic y sin mandar nada.
        assert_eq!(mano(&v, encima), mouse::Interaction::default());
        v.raton(
            mouse::Event::CursorMoved {
                position: FONDO_PERMISO,
            },
            encima,
        );
        let (_, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        assert_eq!(status, event::Status::Ignored);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        // Y no se enciende.
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let quieto = fondo_permiso(&mut v, encima);
        assert_eq!(quieto, fondo);
    }

    /// Un tick con botón, en el encabezado de una capa abierta (`open`) o que se va: con mano y su clic, o sin ninguno.
    #[test]
    fn a_tick_answers_only_while_its_layer_is_open() {
        let ticks = [Tick {
            width: 10.0,
            tone: Tone::Dim,
            hollow: false,
            button: Some("t-1".into()),
        }];
        let size = Size::new(60.0, 20.0);
        let encima = mouse::Cursor::Available(Point::new(TICKS_LEFT + 5.0, TICK_H / 2.0));
        for open in [true, false] {
            let p = colocada(size, open);
            let v = Viva::de(timeline("agente", "agente", &ticks, 40.0, &p), size);
            responde_si_abierta(v, encima, open);
        }
    }

    /// Con su capa abierta (`open`), `v` lleva mano en `encima`, se queda con el clic y manda un mensaje; si se va, nada.
    fn responde_si_abierta(mut v: Viva<'_>, encima: mouse::Cursor, open: bool) {
        let (mano_esperada, status) = if open {
            (mouse::Interaction::Pointer, event::Status::Captured)
        } else {
            (mouse::Interaction::default(), event::Status::Ignored)
        };
        assert_eq!(mano(&v, encima), mano_esperada, "open {open}");
        let (_, apretar) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        assert_eq!(apretar, status, "open {open}");
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert_eq!(v.mensajes.len(), usize::from(open), "{:?}", v.mensajes);
    }

    /// Un paso y un `Item` con botón, en una capa abierta (`open`) o que se va: su banda, con mano y su clic, o sin
    /// ninguno.
    #[test]
    fn a_row_band_answers_only_while_its_layer_is_open() {
        crate::palette::tests::space_mono();
        let paso = Row::Step {
            mark: "✓".into(),
            tone: Tone::Green,
            what: "Editó".into(),
            file: None,
            note: "+12 −3".into(),
            when: "14:01".into(),
            button: Some("p-1".into()),
            marked: false,
        };
        let item = Row::Item {
            icon: String::new(),
            text: "Pedir aprobación".into(),
            note: "3".into(),
            tone: Tone::Dim,
            button: Some("i-1".into()),
        };
        let size = Size::new(300.0, 40.0);
        for r in [paso, item] {
            let s = sheet(vec![r]);
            let encima =
                mouse::Cursor::Available(Point::new(size.width / 2.0, row_h(&s.rows[0]) / 2.0));
            for open in [true, false] {
                let p = colocada(size, open);
                let l = lista(&s, p.at);
                let fila = row_view("agente", "agente", &s.rows[0], &p, &l, &[], Ready::Yes);
                responde_si_abierta(Viva::de(fila, size), encima, open);
            }
        }
    }
}
