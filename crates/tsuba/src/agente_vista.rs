//! La capa del agente partida (boceto `agente-salir-cajon-v2.html`, parte 01, `.agente`; spec principal 6.5, «Desde el
//! 11-dic, como dossier»). `sheet_view` la dibuja cuando la hoja trae ficha (`Sheet.card`):
//! - a la izquierda, la ficha del agente (`FICHA_W`): el rótulo, el agente en grande, su proyecto y su modelo, el dato
//!   grande de lo que lleva el turno y su contexto. Dice en grande lo que el pie dice en chico;
//! - a la derecha, «Lo que hizo»: los filtros como grupo de botones, la línea de tiempo como una raya con un tramo por
//!   paso y un nodo donde va ahora, y la lista de siempre (`sheet_spec::list_view`); el último permiso va fijo al pie,
//!   fuera de la lista, si cabe dejando arriba un renglón de ella; si no, vuelve a la lista (Ruling R13 enmendado,
//!   `sheet_spec::fijos`);
//! - detrás, el grabado al 30 %, pegado a la derecha y con la máscara de `.arte` (`dossier::enmascarado`), y el kanji
//!   tenue detrás de la ficha.
//!
//! Con la capa más angosta que `MIN_W` no hay ficha: «Lo que hizo» ocupa todo. Lo que manda el plugin no es de fiar:
//! cada texto de la ficha se corta con «…» a lo que cabe, sus renglones se acotan (`MAX_FILAS`) y un grabado que la app
//! no conoce no dibuja nada.

use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{column, container, pin, row, space, stack, text};
use iced::{Background, Border, Center, Color, Element, Fill, Padding, Point, Rectangle, Size};
use serde::Deserialize;
use serde::de::IntoDeserializer;
use serde::de::value::{Error as NoEs, StrDeserializer};
use tsuba_plugin::{Big, Card, Chip, Sheet, Tick, Tone};

use crate::app::Message;
use crate::dossier::{
    LABEL, ROTULO, SEC_LABEL, VALOR, VALOR_H, con_halo, cortados, enmascarado, fantasma, fila,
    lamina_de, linea, raya, rotulo, seccion,
};
use crate::grabados::Grabado;
use crate::header::cortar;
use crate::look::{self, DISPLAY_FONT, UI_FONT, UI_SIZE, fade};
use crate::sheet_spec::{
    MAX_CHARS, MAX_CHIP, MAX_CHIPS, MAX_LABEL, Placed, bare, cut, fijos_view, list_view, lista, on,
    plate, tone,
};
use crate::tocable::{self, Tocable, nada};

/// Lo ancho de la ficha, con su raya a la derecha.
pub const FICHA_W: f32 = 280.0;
/// Con la capa más angosta que esto, la ficha no cabe junto a «Lo que hizo»: no se dibuja.
pub const MIN_W: f32 = 640.0;
/// Lo alto de la capa del agente al pie (`.agente { height: 380px }`).
pub const AGENTE_H: f32 = 380.0;

/// «Lo que hizo» (`.turnos`): 18 px arriba y 26 a los lados.
pub(crate) const PAD_X: f32 = 26.0;
pub(crate) const PAD_TOP: f32 = 18.0;
/// Los filtros (`.seg`): 26 px de alto, 11 a los lados de su letra de 11.
pub(crate) const SEG_H: f32 = 26.0;
const SEG_PAD_X: f32 = 11.0;
const SEG_SIZE: f32 = 11.0;
/// La línea de tiempo (`.tiempo`): 14 px arriba, 22 de alto y 4 abajo. Dentro, la raya a 11 px; los tramos de 7 a 8 px,
/// de al menos 2 de ancho y con el 1 % del ancho entre ellos; el nodo de 9 a 7 px; las horas de 9.5 px, 6 más arriba.
pub(crate) const TIEMPO_TOP: f32 = 14.0;
pub(crate) const TIEMPO_H: f32 = 22.0;
const TIEMPO_BOTTOM: f32 = 4.0;
pub(crate) const RAYA_Y: f32 = 11.0;
pub(crate) const TRAMO_Y: f32 = 8.0;
pub(crate) const TRAMO_H: f32 = 7.0;
pub(crate) const TRAMO_MIN: f32 = 2.0;
const HUECO: f32 = 0.01;
pub(crate) const NODO: f32 = 9.0;
pub(crate) const NODO_Y: f32 = 7.0;
const HORA: f32 = 9.5;
const HORA_H: f32 = 10.0;
pub(crate) const HORA_Y: f32 = -6.0;
/// Lo más que pesa un tramo: un ancho enorme no deja a los demás en nada ni hace infinita la suma.
const PESO_MAX: f32 = 1e6;
/// Lo que dice la línea de tiempo a la derecha.
const AHORA: &str = "ahora";
/// El rótulo de «Lo que hizo».
const LO_QUE_HIZO: &str = "Lo que hizo";
/// Lo que hay arriba de la lista de «Lo que hizo»: su margen, los filtros y la línea de tiempo.
pub(crate) const CABEZA_H: f32 = PAD_TOP + SEG_H + TIEMPO_TOP + TIEMPO_H + TIEMPO_BOTTOM;

/// La ficha (`.ficha`): 22 px arriba, 24 a la derecha, 20 abajo y 26 a la izquierda; sus textos caben en 280 − 50.
pub(crate) const FICHA_PAD: Padding = Padding {
    top: 22.0,
    right: 24.0,
    bottom: 20.0,
    left: 26.0,
};
pub(crate) const FICHA_ROOM: f32 = FICHA_W - 50.0;
/// El agente, de 40 px a 14 del rótulo; su proyecto y su modelo, de 12.5 a 10 de él.
pub(crate) const TITULO: f32 = 40.0;
pub(crate) const TITULO_TOP: f32 = 14.0;
pub(crate) const SUB: f32 = 12.5;
const SUB_H: f32 = 18.0;
const SUB_TOP: f32 = 10.0;
/// El dato grande (`.dato`), 20 px abajo: su etiqueta de 10.5, el valor de 40 y la nota de 11, a 6 px uno del otro.
const DATO_TOP: f32 = 20.0;
const DATO_LABEL: f32 = 10.5;
const DATO_LABEL_H: f32 = 11.0;
const DATO: f32 = 40.0;
const DATO_NOTA: f32 = 11.0;
const DATO_GAP: f32 = 6.0;
/// Lo que cabe a la derecha del título de una sección: su hueco y lo menos de su raya.
const SEC_RAYA: f32 = 30.0;
/// Los renglones de la ficha que se muestran: los que caben enteros en sus 380 px bajo el rótulo, el agente, su
/// proyecto, el dato grande y el título de la sección (unos 4.8).
const MAX_FILAS: usize = 4;
/// Lo más largo del título antes de medirlo: un título de un MB no se mide entero.
const MAX_TITULO: usize = 60;
/// Lo más largo de la hora de la izquierda de la línea de tiempo.
const MAX_HORA: usize = 12;

/// El grabado (`.agente .arte`): 360 px de alto, pegado a la derecha, a 10 px de arriba, al 30 %.
pub(crate) const ARTE_H: f32 = 360.0;
pub(crate) const ARTE_TOP: f32 = 10.0;
pub(crate) const ARTE_ALPHA: f32 = 0.3;
/// El kanji detrás de la ficha (`.agente .bk`): a 20 px de la izquierda y 110 de arriba, de 260.
const BK: [f32; 3] = [20.0, 110.0, 260.0];

/// La capa `id` del plugin `name` con la hoja `s` y su ficha `card`, como diga `p`.
pub fn vista<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Sheet,
    card: &'a Card,
    p: Placed,
) -> Element<'a, Message> {
    let l = lista(s, p.at);
    let alpha = p.alpha;
    let (w, h) = ((p.at.w - 2.0).max(0.0), (p.at.h - 2.0).max(0.0));
    let tw = (l.w - 2.0 * PAD_X).max(0.0);
    let arriba = column![
        cabeza(name, id, &s.chips, &p),
        tiempo(name, id, &s.ticks, &card.since, tw, &p),
    ];
    let derecha = column![
        container(arriba)
            .padding(Padding {
                top: PAD_TOP,
                right: PAD_X,
                bottom: 0.0,
                left: PAD_X,
            })
            .width(Fill),
        list_view(name, id, s, &p, &l),
        fijos_view(name, id, s, &p, &l),
    ]
    .width(l.w)
    .height(h);
    let partes: Element<'a, Message> = if l.ficha {
        row![
            ficha(card, &p),
            raya(1.0, Fill, fade(look::linea_suave(), alpha)),
            derecha
        ]
        .into()
    } else {
        derecha.into()
    };
    // Un `stack` mide lo que su primer hijo: la capa entera.
    let mut dentro = stack![space().width(w).height(h)];
    if l.ficha {
        dentro = dentro.push(fantasma(card.kanji, BK, alpha));
    }
    if let Some(g) = card.art.as_deref().and_then(grabado) {
        dentro = dentro.push(lamina_de(
            enmascarado(g, look::tinta()),
            lugar(g, w),
            ARTE_ALPHA * alpha,
        ));
    }
    plate(dentro.push(partes), &p)
}

/// El grabado que se llama `nombre`, como lo escribe `Grabado` en minúsculas (`"estoico"`). Uno que la app no conoce,
/// ninguno.
fn grabado(nombre: &str) -> Option<Grabado> {
    let d: StrDeserializer<'_, NoEs> = nombre.into_deserializer();
    Grabado::deserialize(d).ok()
}

/// Dónde va el grabado `g` en una capa de `w` de ancho, por dentro: `ARTE_H` de alto, pegado a la derecha.
fn lugar(g: Grabado, w: f32) -> Rectangle {
    let (iw, ih) = g.tamano();
    let aw = ARTE_H * iw / ih;
    Rectangle::new(Point::new(w - aw, ARTE_TOP), Size::new(aw, ARTE_H))
}

/// El avance de Space Mono a `size`, con el de `UI_SIZE`.
fn adv(advance: f32, size: f32) -> f32 {
    advance * size / UI_SIZE
}

/// `s` en `room` px de Space Mono a `size`: los controles como espacios y, si no cabe, cortado con «…».
fn cabe(s: &str, advance: f32, size: f32, room: f32) -> String {
    cortar(&cut(s, MAX_CHARS), adv(advance, size), room)
}

/// El agente, en grande: cortado con «…» a lo que cabe en la ficha.
pub(crate) fn titulo(card: &Card) -> String {
    crate::font::cortado(
        &cut(&card.title, MAX_TITULO),
        DISPLAY_FONT,
        TITULO,
        FICHA_ROOM,
    )
}

/// Su proyecto y su modelo: cortados con «…» a lo que cabe en la ficha.
pub(crate) fn sub(card: &Card, advance: f32) -> String {
    cabe(&card.sub, advance, SUB, FICHA_ROOM)
}

/// La ficha del agente (`.ficha`), con los textos sobre el kanji con su halo.
fn ficha<'a>(card: &'a Card, p: &Placed) -> Element<'a, Message> {
    let (alpha, a) = (p.alpha, p.advance);
    let label = cut(&card.label, MAX_LABEL).to_uppercase();
    let mut c = column![
        rotulo(cortar(&label, adv(a, ROTULO), FICHA_ROOM), alpha),
        space().height(TITULO_TOP),
        linea(
            titulo(card),
            DISPLAY_FONT,
            TITULO,
            TITULO,
            look::tinta(),
            alpha
        ),
        space().height(SUB_TOP),
        linea(sub(card, a), UI_FONT, SUB, SUB_H, look::apagado(), alpha),
    ];
    if let Some(b) = &card.big {
        c = c.push(space().height(DATO_TOP)).push(dato(b, p));
    }
    if !card.section.is_empty() || !card.rows.is_empty() {
        let titulo = cut(&card.section, MAX_LABEL).to_uppercase();
        let titulo = cortar(&titulo, adv(a, SEC_LABEL), FICHA_ROOM - SEC_RAYA);
        c = c.push(seccion(titulo, alpha));
    }
    for (label, valor, t) in card.rows.iter().take(MAX_FILAS) {
        let (label, valor) = cortados(
            a,
            (&cut(label, MAX_CHARS), VALOR),
            (&cut(valor, MAX_CHARS), LABEL),
            FICHA_ROOM,
        );
        c = c.push(fila(
            linea(label, UI_FONT, VALOR, VALOR_H, look::tinta(), alpha),
            linea(valor, UI_FONT, LABEL, VALOR_H, tone(t), alpha),
            FICHA_ROOM,
            alpha,
        ));
    }
    container(c)
        .padding(FICHA_PAD)
        .width(FICHA_W)
        .height(Fill)
        .clip(true)
        .into()
}

/// El dato grande (`.dato`, como el del panel del proyecto): lo que hace el agente, cuánto lleva y sus pasos.
fn dato<'a>(b: &Big, p: &Placed) -> Element<'a, Message> {
    let (alpha, a) = (p.alpha, p.advance);
    column![
        linea(
            cabe(&b.label, a, DATO_LABEL, FICHA_ROOM),
            UI_FONT,
            DATO_LABEL,
            DATO_LABEL_H,
            look::tenue(),
            alpha
        ),
        space().height(DATO_GAP),
        linea(
            cabe(&b.value, a, DATO, FICHA_ROOM),
            UI_FONT,
            DATO,
            DATO,
            look::tinta(),
            alpha
        ),
        space().height(DATO_GAP),
        linea(
            cabe(&b.note, a, DATO_NOTA, FICHA_ROOM),
            UI_FONT,
            DATO_NOTA,
            DATO_NOTA,
            look::apagado(),
            alpha
        ),
    ]
    .into()
}

/// La cabeza de «Lo que hizo» (`.cabeza`): su rótulo y, a la derecha, los filtros.
fn cabeza<'a>(name: &'a str, id: &'a str, chips: &'a [Chip], p: &Placed) -> Element<'a, Message> {
    let fila = row![
        rotulo(LO_QUE_HIZO.into(), p.alpha),
        space().width(Fill),
        filtros(name, id, chips, p)
    ]
    .align_y(Center);
    container(fila).width(Fill).height(SEG_H).clip(true).into()
}

/// Los filtros como grupo de botones (`.seg`): cada uno con su borde de 1 px, pisando el del anterior, siempre en su
/// orden, que el estado de cada uno va con él al cambiar de elegido. El elegido, con letra `look::tinta` y su borde
/// `look::linea_fuerte` en una capa aparte, encima de los de sus vecinos y sin eventos. Esquinas rectas, como todos los
/// botones de la app.
fn filtros<'a>(name: &'a str, id: &'a str, chips: &'a [Chip], p: &Placed) -> Element<'a, Message> {
    let chips: Vec<&'a Chip> = chips.iter().take(MAX_CHIPS).collect();
    let a = adv(p.advance, SEG_SIZE);
    let anchos: Vec<f32> = chips
        .iter()
        .map(|c| cut(&c.text, MAX_CHIP).chars().count() as f32 * a + 2.0 * SEG_PAD_X + 2.0)
        .collect();
    let mut xs = Vec::with_capacity(anchos.len());
    let mut x = 0.0;
    for w in &anchos {
        xs.push(x);
        x += w - 1.0;
    }
    let total = (x + 1.0).max(0.0);
    let mut grupo = stack![space().width(total).height(SEG_H)];
    for (i, c) in chips.iter().enumerate() {
        grupo =
            grupo.push(pin(segmento(name, id, c, anchos[i], p)).position(Point::new(xs[i], 0.0)));
    }
    let borde = fade(look::linea_fuerte(), p.alpha);
    for (i, _) in chips.iter().enumerate().filter(|(_, c)| c.pressed) {
        let marco = container(space().width(anchos[i]).height(SEG_H)).style(move |_| {
            container::Style::default().border(Border {
                color: borde,
                width: if borde.a > 0.0 { 1.0 } else { 0.0 },
                radius: 0.0.into(),
            })
        });
        grupo = grupo.push(pin(marco).position(Point::new(xs[i], 0.0)));
    }
    grupo.into()
}

/// Un filtro de `w` de ancho, que se enciende como una `opcion`: borde al 36 % y letra `apagado` (`suave` encima). El
/// elegido no se enciende, con la letra en tinta y sin borde propio (el suyo lo pone `filtros`), y se cruza a él en
/// `MEDIO` (`Tocable::elegida`). Su letra va sin color: toma la del estado. Mientras su capa se va, no responde.
fn segmento<'a>(
    name: &'a str,
    id: &'a str,
    c: &'a Chip,
    w: f32,
    p: &Placed,
) -> Element<'a, Message> {
    let label = text(cut(&c.text, MAX_CHIP))
        .font(UI_FONT)
        .size(SEG_SIZE)
        .line_height(LineHeight::Absolute(SEG_SIZE.into()))
        .wrapping(Wrapping::None);
    Element::new(
        Tocable::new(
            container(label).padding(Padding {
                top: (SEG_H - 2.0 - SEG_SIZE) / 2.0,
                bottom: 0.0,
                left: SEG_PAD_X,
                right: SEG_PAD_X,
            }),
            tocable::opcion(look::borde(), look::apagado(), look::suave()),
        )
        .elegida(tocable::quieto(nada(), nada(), look::tinta()), c.pressed)
        .width(w)
        .height(SEG_H)
        .alfa(p.alpha)
        .on_press(Some(on(name, id, &c.button)()))
        .inerte(!p.open)
        .reducir(p.reducir),
    )
}

/// Dónde va cada tramo de la línea de tiempo en `room` px: el índice de su tick, su x y su ancho. Reparten el ancho en
/// proporción a `Tick.width` (uno que no es un número o no es positivo pesa 0; ninguno más que `PESO_MAX`), con
/// `TRAMO_MIN` cada uno y el `HUECO` del ancho entre ellos. Si no caben todos, los últimos. Sin lugar, ninguno.
pub(crate) fn tramos(widths: &[f32], room: f32) -> Vec<(usize, f32, f32)> {
    // Un `room` que no es un número tampoco deja lugar.
    if widths.is_empty() || room.is_nan() || room < TRAMO_MIN {
        return Vec::new();
    }
    let hueco = room * HUECO;
    let caben = ((room + hueco) / (TRAMO_MIN + hueco)).floor() as usize;
    let n = widths.len().min(caben.max(1));
    let first = widths.len() - n;
    let peso = |w: f32| {
        if w.is_finite() && w > 0.0 {
            w.min(PESO_MAX)
        } else {
            0.0
        }
    };
    let total: f32 = widths[first..].iter().map(|&w| peso(w)).sum();
    let libre = (room - hueco * (n - 1) as f32 - TRAMO_MIN * n as f32).max(0.0);
    let mut x = 0.0;
    widths[first..]
        .iter()
        .enumerate()
        .map(|(k, &w)| {
            let extra = if total > 0.0 {
                libre * peso(w) / total
            } else {
                libre / n as f32
            };
            let tramo = (first + k, x, TRAMO_MIN + extra);
            x += TRAMO_MIN + extra + hueco;
            tramo
        })
        .collect()
}

/// El color de un tramo: el que espera, ámbar; los hechos, `look::linea_fuerte`; los demás, en su tono.
fn color_de(t: &Tick) -> Color {
    match t.tone {
        _ if t.hollow => look::ambar(),
        Tone::Dim => look::linea_fuerte(),
        _ => tone(&t.tone),
    }
}

/// Un rectángulo liso de `color` de `w` × `h` con las puntas redondas.
fn pastilla<'a>(w: f32, h: f32, color: Color) -> container::Container<'a, Message> {
    container(space())
        .width(w)
        .height(h)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: (h / 2.0).into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
}

/// La línea de tiempo de `w` (`.tiempo`): la raya de lado a lado, un tramo por tick (`tramos`), el nodo al final, y
/// `since` y «ahora» en los extremos. Un clic en un tramo hace lo que hacía un clic en su tick; mientras su capa se va,
/// no responde.
fn tiempo<'a>(
    name: &'a str,
    id: &'a str,
    ticks: &'a [Tick],
    since: &str,
    w: f32,
    p: &Placed,
) -> Element<'a, Message> {
    let alpha = p.alpha;
    let alto = TIEMPO_TOP + TIEMPO_H + TIEMPO_BOTTOM;
    let en = |x: f32, y: f32| Point::new(x, TIEMPO_TOP + y);
    let mut capa = stack![
        space().width(w).height(alto),
        pin(raya(w, 1.0, fade(look::linea_suave(), alpha))).position(en(0.0, RAYA_Y)),
    ];
    let pesos: Vec<f32> = ticks.iter().map(|t| t.width).collect();
    for (i, x, tw) in tramos(&pesos, w - NODO) {
        let t = &ticks[i];
        let tramo = pastilla(tw, TRAMO_H, fade(color_de(t), alpha));
        let tramo: Element<'a, Message> = match &t.button {
            Some(b) => bare(tramo)
                .on_press_maybe(p.open.then(on(name, id, b)))
                .into(),
            None => tramo.into(),
        };
        capa = capa.push(pin(tramo).position(en(x, TRAMO_Y)));
    }
    let nodo = pastilla(NODO, NODO, fade(look::tinta(), alpha));
    capa = capa.push(pin(nodo).position(en(w - NODO, NODO_Y)));
    let (color, fondo) = (fade(look::tenue(), alpha), fade(look::alzado(), alpha));
    let hora = |s: String| con_halo(s, UI_FONT, HORA, HORA_H, color, fondo);
    let since = cut(since, MAX_HORA).into_owned();
    if !since.is_empty() {
        capa = capa.push(pin(hora(since)).position(en(0.0, HORA_Y)));
    }
    let ahora_w = AHORA.chars().count() as f32 * adv(p.advance, HORA);
    capa = capa.push(pin(hora(AHORA.into())).position(en(w - ahora_w, HORA_Y)));
    capa.into()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cosmic_text::FamilyOwned;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    use iced::widget::{container, pin};
    use iced::{Color, Fill, Font, Point, Size};
    use tsuba_plugin::{Anchor, Big, Chip, Row, Tick, ToPlugin, Tone};

    use super::*;
    use crate::bindings::Os;
    use crate::chrome::Chrome;
    use crate::dossier::tests::casi;
    use crate::dossier::{
        LABEL, ROW_H, SEC_BOTTOM, SEC_LABEL_H, SEC_TOP, con_halo, con_halo_fuerte, fila, mascara,
    };
    use crate::font::ui_advance;
    use crate::grabados::Grabado;
    use crate::header::tests::{headless, px, render};
    use crate::layout::Rect;
    use crate::look::{
        ALZADO, AMBER, DIM, DISPLAY_FONT, INK, LAYER, LEMA_FONT, LINE_SOFT, LINE_STRONG, UI_FONT,
        UI_FONT_NAME, UI_SIZE,
    };
    use crate::palette::tests::{fraunces, space_mono};
    use crate::preview::grid_font;
    use crate::sheet_spec::tests::{any_in, bright, click, opened, render_scrolled, to_uno, yes};
    use crate::sheet_spec::{
        ASK_BACK, ASK_BAR, ASK_EDGE, ASK_LINE, ASK_MARK_W, ASK_PAD_Y, BUTTON_GAP, BUTTON_H,
        BUTTON_PAD_X, Lista, MARK_GAP, Ready, STEP_INDENT, Seen, TURN_GAP, TURN_LINE, TURN_SIZE,
        TURN_TOP, WHO_SIZE, WHO_W, lista, row_h, row_view, sheet_rect, tops,
    };

    /// Una capa al pie de una ventana ancha, sola en su imagen.
    const AT: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1000.0,
        h: AGENTE_H,
    };
    const SIZE: Size = Size::new(1000.0, AGENTE_H);

    /// La ficha del boceto, sin grabado: así los px de la derecha son los del fondo.
    fn ficha() -> Card {
        Card {
            kanji: Some('言'),
            label: "言 · Agente".into(),
            title: "claude".into(),
            sub: "notas · Opus 5.5".into(),
            big: Some(Big {
                label: "Trabajando".into(),
                value: "2 min".into(),
                note: "5 pasos · desde las 17:50".into(),
            }),
            section: "Contexto".into(),
            rows: vec![
                ("usado".into(), "55 %".into(), Tone::Dim),
                ("7 días".into(), "62 % · $9.90".into(), Tone::Dim),
            ],
            since: "17:42".into(),
            art: None,
        }
    }

    fn paso(mark: &str, tone: Tone, what: &str, file: Option<&str>, when: &str) -> Row {
        Row::Step {
            mark: mark.into(),
            tone,
            what: what.into(),
            file: file.map(|f| (f.into(), format!("f-{f}"))),
            note: String::new(),
            when: when.into(),
            button: Some(format!("p-{what}")),
            marked: false,
        }
    }

    fn turno(text: &str, meta: &str) -> Row {
        Row::Turn {
            who: "TÚ".into(),
            text: text.into(),
            meta: meta.into(),
        }
    }

    fn permiso() -> Row {
        Row::Ask {
            text: "¿Permito editar crates/tsuba/src/app.rs?".into(),
            buttons: vec![
                ("Sí".into(), "si".into()),
                ("Siempre".into(), "siempre".into()),
                ("No".into(), "no".into()),
            ],
            done: None,
            detail: Vec::new(),
        }
    }

    /// Los renglones del boceto: dos turnos, cinco pasos y el permiso.
    fn del_boceto() -> Vec<Row> {
        vec![
            turno(
                "agrega la transición de las fichas a la fila de pestañas",
                "▸ 17:42 · 5 pasos · 2 min",
            ),
            turno("la × no tiene espacio para cerrarla", "17:50 · 5 pasos"),
            paso("✓", Tone::Green, "Leer", Some("tabs.rs"), "17:50 · 0:02"),
            paso("✓", Tone::Green, "Editar", Some("tabs.rs"), "17:51 · 0:06"),
            paso("✓", Tone::Green, "cargo test", None, "17:51 · 0:41"),
            paso("!", Tone::Amber, "cargo clippy", None, "17:52 · 0:12"),
            paso("?", Tone::Amber, "Editar app.rs", None, "esperando · 0:20"),
            permiso(),
        ]
    }

    fn hoja(card: Card, ticks: Vec<Tick>, rows: Vec<Row>) -> Sheet {
        Sheet {
            label: "AGENTE".into(),
            title: String::new(),
            ticks,
            chips: ["Todo", "Pasos", "Archivos", "Errores"]
                .iter()
                .enumerate()
                .map(|(i, t)| Chip {
                    text: (*t).into(),
                    pressed: i == 0,
                    button: format!("c-{i}"),
                })
                .collect(),
            rows,
            max_h: 390.0,
            split: None,
            card: Some(Box::new(card)),
            ledger: None,
        }
    }

    fn tick(width: f32, tone: Tone, hollow: bool) -> Tick {
        Tick {
            width,
            tone,
            hollow,
            button: Some(format!("t-{width}")),
        }
    }

    fn placed(at: Rect) -> Placed {
        let family = FamilyOwned::Name(UI_FONT_NAME.into());
        Placed {
            at,
            alpha: 1.0,
            rise: 0.0,
            advance: ui_advance(),
            font: grid_font(&family),
            grid_advance: crate::font::advance(&family, 12.0),
            offset: 0.0,
            stick: false,
            open: false,
            top_only: true,
            momento: None,
            visto: None,
            reducir: false,
        }
    }

    /// La capa `s` dibujada en `at`, en una imagen de `size`.
    fn dibujada(s: &Sheet, at: Rect, size: Size) -> Vec<u8> {
        let card = s.card.as_deref().expect("con ficha");
        render(vista("uno", "agente", s, card, placed(at)), size)
    }

    /// `c`, con su alfa, sobre el opaco `fondo`.
    fn sobre(c: Color, fondo: Color) -> Color {
        Color {
            r: c.r * c.a + fondo.r * (1.0 - c.a),
            g: c.g * c.a + fondo.g * (1.0 - c.a),
            b: c.b * c.a + fondo.b * (1.0 - c.a),
            a: 1.0,
        }
    }

    /// El fondo de la capa en las pruebas: `LAYER` sobre el negro de `render`.
    fn fondo() -> Color {
        sobre(LAYER, Color::BLACK)
    }

    /// El avance de Space Mono a `size`.
    fn adv(size: f32) -> f32 {
        ui_advance() * size / UI_SIZE
    }

    /// El ancho de un botón de un permiso con `t`.
    fn boton(t: &str) -> f32 {
        t.chars().count() as f32 * adv(11.0) + 2.0 * (BUTTON_PAD_X + 1.0)
    }

    /// Los tres botones del permiso, con sus huecos.
    fn botones() -> f32 {
        boton("Sí") + boton("Siempre") + boton("No") + 2.0 * BUTTON_GAP
    }

    /// Una lista de la capa del agente de `w`, sola.
    fn sola(w: f32) -> Lista {
        Lista {
            arriba: 0.0,
            w,
            pad: PAD_X,
            top: 0.0,
            bottom: 0.0,
            ficha: false,
            agente: true,
            fijos: 0,
            abajo: 0.0,
            cabeza: 0,
        }
    }

    /// El renglón `r` en una lista de `w`, sobre el fondo de la capa.
    fn renglon(r: &Row, w: f32) -> Element<'_, Message> {
        let h = row_h(r);
        let p = placed(Rect {
            x: 0.0,
            y: 0.0,
            w: w + 2.0,
            h,
        });
        let bg = fondo();
        container(row_view("uno", "agente", r, &p, &sola(w), &[], Ready::Yes))
            .width(w)
            .height(h)
            .style(move |_| container::Style::default().background(bg))
            .into()
    }

    /// Los px del rect `(x, y, w, h)` de una imagen de `width` de ancho.
    fn bloque(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32)) -> Vec<[u8; 3]> {
        (y as usize..(y + h) as usize)
            .flat_map(|yy| (x as usize..(x + w) as usize).map(move |xx| (xx, yy)))
            .map(|(xx, yy)| px(pixels, width, xx as f32, yy as f32))
            .collect()
    }

    /// Si dos bloques son iguales salvo el redondeo.
    fn iguales(a: &[[u8; 3]], b: &[[u8; 3]]) -> bool {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(p, q)| p.iter().zip(q).all(|(x, y)| x.abs_diff(*y) <= 3))
    }

    fn inked(p: &[u8]) -> bool {
        p.iter().any(|&c| c > 60)
    }

    #[test]
    fn the_card_sits_left() {
        space_mono();
        fraunces();
        let s = hoja(ficha(), Vec::new(), del_boceto());
        assert!(lista(&s, AT).ficha);
        let pixels = dibujada(&s, AT, SIZE);
        // La raya `LINE_SOFT` en x = 280, de arriba abajo.
        let raya = sobre(LINE_SOFT, fondo());
        for y in [10.0, 150.0, 300.0, 370.0] {
            let p = px(&pixels, SIZE.width, 1.0 + FICHA_W, y);
            assert!(casi(p, raya), "{y}: {p:?}");
        }
        // El título, en tinta, en los primeros 280 px.
        let titulo_y = 1.0 + FICHA_PAD.top + 11.0 + TITULO_TOP;
        let titulo = (1.0 + FICHA_PAD.left, titulo_y, FICHA_ROOM, TITULO);
        assert!(any_in(&pixels, SIZE.width, titulo, bright), "sin título");
    }

    #[test]
    fn a_narrow_window_drops_the_card() {
        // Review Focus 1: con el cuerpo de 600 px no hay ficha; «Lo que hizo» ocupa todo y el permiso va entero.
        space_mono();
        fraunces();
        let at = Rect { w: 600.0, ..AT };
        let size = Size::new(at.w, at.h);
        let s = hoja(ficha(), Vec::new(), del_boceto());
        let l = lista(&s, at);
        assert!(!l.ficha);
        assert_eq!(l.w, at.w - 2.0);
        let pixels = dibujada(&s, at, size);
        let raya = sobre(LINE_SOFT, fondo());
        let rayados = (90..370)
            .filter(|&y| casi(px(&pixels, size.width, 1.0 + FICHA_W, y as f32), raya))
            .count();
        assert!(rayados < 100, "una raya en 280: {rayados} px");
        // El permiso, fijo abajo (Ruling R13): entero dentro de la capa y respondiendo.
        let i = s.rows.len() - 1;
        let h = row_h(&s.rows[i]);
        assert_eq!((l.fijos, l.abajo), (1, h));
        let top = at.h - 1.0 - h;
        let seen = Seen::new(at, &l, 0.0, 0.0, 7.0, tops(&s.rows)[i]);
        let Row::Ask { detail, .. } = &s.rows[i] else {
            unreachable!()
        };
        assert_eq!(seen.fijo(detail), Ready::Yes);
        let bar = px(&pixels, size.width, 1.5, top + h / 2.0);
        assert!(casi(bar, AMBER), "{bar:?}");
        let si = (1.0 + l.w - PAD_X - botones(), top + ASK_LINE + ASK_PAD_Y);
        assert!(si.0 + botones() <= at.w - 1.0);
        let lleno = px(&pixels, size.width, si.0 + 2.0, si.1 + 2.0);
        assert!(casi(lleno, INK), "«Sí» sin relleno: {lleno:?}");
    }

    /// Dónde empieza la línea de tiempo de la capa en `at` y cuánto mide: x, y de su caja (con su margen de arriba) y
    /// ancho.
    fn tiempo(l: &Lista) -> (f32, f32, f32) {
        let x = 1.0 + if l.ficha { FICHA_W + 1.0 } else { 0.0 } + PAD_X;
        (x, 1.0 + PAD_TOP + SEG_H, l.w - 2.0 * PAD_X)
    }

    #[test]
    fn the_timeline_is_a_rule_with_nodes() {
        space_mono();
        fraunces();
        let ticks = vec![
            tick(10.0, Tone::Dim, false),
            tick(30.0, Tone::Dim, false),
            tick(20.0, Tone::Amber, true),
        ];
        let s = hoja(ficha(), ticks, Vec::new());
        let l = lista(&s, AT);
        let (x0, y0, tw) = tiempo(&l);
        let pixels = dibujada(&s, AT, SIZE);
        let p = |x: f32, y: f32| px(&pixels, SIZE.width, x, y);
        let raya_y = y0 + TIEMPO_TOP + RAYA_Y;
        let tramo_y = y0 + TIEMPO_TOP + TRAMO_Y;
        let t = tramos(&[10.0, 30.0, 20.0], tw - NODO);
        assert_eq!(t.len(), 3);
        // De su ancho proporcional: lo que pasa de 2 px va como 10 : 30 : 20.
        assert!(((t[1].2 - TRAMO_MIN) / (t[0].2 - TRAMO_MIN) - 3.0).abs() < 0.01);
        assert!(((t[2].2 - TRAMO_MIN) / (t[0].2 - TRAMO_MIN) - 2.0).abs() < 0.01);
        let fondo = fondo();
        for (i, (_, x, w)) in t.iter().enumerate() {
            let color = if i == 2 {
                AMBER
            } else {
                sobre(LINE_STRONG, fondo)
            };
            let cx = x0 + x + w / 2.0;
            // 7 px de alto, de su color.
            for y in [tramo_y, tramo_y + TRAMO_H - 1.0] {
                assert!(casi(p(cx, y), color), "tramo {i} en {y}: {:?}", p(cx, y));
            }
            assert!(casi(p(cx, tramo_y - 1.0), fondo), "tramo {i} arriba");
            assert!(casi(p(cx, tramo_y + TRAMO_H), fondo), "tramo {i} abajo");
        }
        // Entre los tramos, la raya.
        let entre = x0 + t[0].1 + t[0].2 + (t[1].1 - t[0].1 - t[0].2) / 2.0;
        assert!(casi(p(entre, raya_y), sobre(LINE_SOFT, fondo)));
        // El nodo de 9 px, en tinta, al final.
        let nodo = p(x0 + tw - NODO / 2.0, y0 + TIEMPO_TOP + NODO_Y + NODO / 2.0);
        assert!(casi(nodo, INK), "{nodo:?}");
        // «17:42» a la izquierda y «ahora» a la derecha.
        let hora_y = y0 + TIEMPO_TOP + HORA_Y;
        assert!(any_in(&pixels, SIZE.width, (x0, hora_y, 40.0, 10.0), inked));
        assert!(any_in(
            &pixels,
            SIZE.width,
            (x0 + tw - 40.0, hora_y, 40.0, 10.0),
            inked
        ));
    }

    #[test]
    fn a_click_on_a_segment_is_a_click_on_its_tick() {
        space_mono();
        let ticks = vec![tick(10.0, Tone::Dim, false), tick(30.0, Tone::Dim, false)];
        let s = hoja(ficha(), ticks, del_boceto());
        let mut app = opened(s.clone(), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let (x0, y0, tw) = tiempo(&lista(&s, at));
        let t = tramos(&[10.0, 30.0], tw - NODO);
        let (_, x, w) = t[1];
        let sent = crate::sheet_spec::tests::sends(
            &mut app,
            Point::new(
                at.x + x0 + x + w / 2.0,
                at.y + y0 + TIEMPO_TOP + TRAMO_Y + TRAMO_H / 2.0,
            ),
        );
        assert!(
            matches!(&sent[..], [Message::PluginClick(n, l, b)] if n == "uno" && l == "agente" && b == "t-30"),
            "{sent:?}"
        );
    }

    /// Mientras su capa se va (o queda bajo otra), un tramo es solo dibujo: sin mano y sin quedarse con el clic.
    #[test]
    fn a_segment_answers_only_while_its_layer_is_open() {
        use crate::tocable::tests::{Viva, mano};
        use iced::{event, mouse};
        space_mono();
        let ticks = vec![tick(10.0, Tone::Dim, false)];
        let (w, size) = (200.0, Size::new(200.0, 60.0));
        let (_, x, tw) = tramos(&[10.0], w - NODO)[0];
        let encima = mouse::Cursor::Available(Point::new(
            x + tw / 2.0,
            TIEMPO_TOP + TRAMO_Y + TRAMO_H / 2.0,
        ));
        for open in [true, false] {
            let p = Placed {
                open,
                ..placed(Rect {
                    x: 0.0,
                    y: 0.0,
                    w: size.width,
                    h: size.height,
                })
            };
            let mut v = Viva::de(super::tiempo("uno", "agente", &ticks, "", w, &p), size);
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
    }

    #[test]
    fn the_timeline_survives_odd_durations() {
        // Review Focus 4: duraciones 0, NaN, infinitas, negativas o enormes; cada tramo mide al menos 2 px y la suma
        // cabe.
        let raros = [
            vec![0.0, f32::NAN, f32::INFINITY],
            vec![f32::NEG_INFINITY, -3.0, 1e30, f32::MAX, 5.0],
            vec![f32::NAN; 5_000],
            vec![f32::MAX; 300],
        ];
        for widths in &raros {
            for room in [665.0, 100.0, 3.0] {
                let t = tramos(widths, room);
                assert!(!t.is_empty(), "{room}: ninguno");
                assert!(t.iter().all(|&(_, _, w)| w >= TRAMO_MIN - 1e-3), "{t:?}");
                let (last, x, w) = *t.last().expect("uno");
                assert!(x + w <= room + 0.01, "{room}: termina en {}", x + w);
                // Los últimos, en orden y sin pisarse.
                assert_eq!(last, widths.len() - 1);
                for par in t.windows(2) {
                    assert_eq!(par[1].0, par[0].0 + 1);
                    assert!(par[1].1 >= par[0].1 + par[0].2);
                }
            }
        }
        assert!(tramos(&[1.0], f32::NAN).is_empty());
        assert!(tramos(&[1.0], 0.0).is_empty());
        assert!(tramos(&[], 600.0).is_empty());
        // Sin pasos, la raya va sola con su nodo.
        space_mono();
        let s = hoja(ficha(), Vec::new(), Vec::new());
        let (x0, y0, tw) = tiempo(&lista(&s, AT));
        let pixels = dibujada(&s, AT, SIZE);
        let raya = sobre(LINE_SOFT, fondo());
        for x in [x0 + 1.0, x0 + tw / 2.0, x0 + tw - NODO - 2.0] {
            let p = px(&pixels, SIZE.width, x, y0 + TIEMPO_TOP + RAYA_Y);
            assert!(casi(p, raya), "{x}: {p:?}");
        }
        let nodo = px(
            &pixels,
            SIZE.width,
            x0 + tw - NODO / 2.0,
            y0 + TIEMPO_TOP + NODO_Y + NODO / 2.0,
        );
        assert!(casi(nodo, INK));
        // Y con los raros, se dibuja.
        for widths in raros {
            let ticks = widths
                .into_iter()
                .map(|w| tick(w, Tone::Rust, false))
                .collect();
            let _ = dibujada(&hoja(ficha(), ticks, Vec::new()), AT, SIZE);
        }
    }

    /// `texto` en `font` a `size` y `color` con su halo, a mano en `(x, TURN_TOP)`, como en un turno de `w`.
    fn a_mano(texto: &str, font: Font, size: f32, color: Color, x: f32, w: f32) -> Vec<u8> {
        let bg = fondo();
        let h = TURN_TOP + TURN_LINE + 3.0;
        render(
            container(
                pin(con_halo(texto.into(), font, size, TURN_LINE, color, ALZADO))
                    .position(Point::new(x, TURN_TOP)),
            )
            .width(w)
            .height(h)
            .style(move |_| container::Style::default().background(bg))
            .into(),
            Size::new(w, h),
        )
    }

    #[test]
    fn you_say_it_in_italics() {
        space_mono();
        fraunces();
        let w = 700.0;
        let dijo = "la × no tiene espacio";
        let r = turno(dijo, "17:50 · 5 pasos");
        let h = row_h(&r);
        assert_eq!(h, TURN_TOP + TURN_LINE + 3.0);
        let fila = render(renglon(&r, w), Size::new(w, h));
        // «TÚ», en mono de 10 px.
        let tu = (PAD_X, TURN_TOP, WHO_W, TURN_LINE);
        let mono = a_mano("TÚ", UI_FONT, WHO_SIZE, DIM, PAD_X, w);
        assert!(
            iguales(&bloque(&fila, w, tu), &bloque(&mono, w, tu)),
            "«TÚ»"
        );
        // Tu mensaje, en Fraunces cursiva de 15 px: no en la derecha.
        let x = PAD_X + WHO_W + TURN_GAP;
        let dicho = (x, TURN_TOP, 160.0, TURN_LINE);
        let entre = format!("«{dijo}»");
        let cursiva = a_mano(&entre, LEMA_FONT, TURN_SIZE, INK, x, w);
        let derecha = a_mano(&entre, DISPLAY_FONT, TURN_SIZE, INK, x, w);
        assert!(
            !iguales(&bloque(&cursiva, w, dicho), &bloque(&derecha, w, dicho)),
            "la prueba no distingue la cursiva"
        );
        assert!(iguales(
            &bloque(&fila, w, dicho),
            &bloque(&cursiva, w, dicho)
        ));
    }

    fn verde(p: &[u8]) -> bool {
        i16::from(p[1]) > i16::from(p[0]) + 5 && i16::from(p[1]) > i16::from(p[2]) + 20
    }

    fn ambar(p: &[u8]) -> bool {
        p[0] > 120 && i16::from(p[0]) > i16::from(p[2]) + 50
    }

    #[test]
    fn steps_are_data_rows() {
        space_mono();
        let w = 700.0;
        let leer = paso("✓", Tone::Green, "Leer", Some("tabs.rs"), "17:50 · 0:02");
        assert_eq!(row_h(&leer), ROW_H);
        let pixels = render(renglon(&leer, w), Size::new(w, ROW_H));
        let a = adv(12.5);
        let left = PAD_X + STEP_INDENT;
        // La marca, en verde.
        assert!(any_in(&pixels, w, (left, 0.0, a, ROW_H), verde), "sin ✓");
        // «Leer tabs.rs», en tinta, después de la marca y sus 8 px.
        let texto = (left + a + MARK_GAP, 0.0, 12.0 * a, ROW_H);
        assert!(any_in(&pixels, w, texto, bright), "sin «Leer tabs.rs»");
        // La raya, a media altura, en `LINE_SOFT`.
        let raya = px(&pixels, w, w / 2.0, (ROW_H / 2.0).floor());
        assert!(casi(raya, sobre(LINE_SOFT, fondo())), "{raya:?}");
        // La hora y la duración, a la derecha, en tenue; nada pasa del margen.
        let v = "17:50 · 0:02".chars().count() as f32 * adv(LABEL);
        assert!(any_in(&pixels, w, (w - PAD_X - v, 0.0, v, ROW_H), inked));
        assert!(!any_in(
            &pixels,
            w,
            (w - PAD_X + 3.0, 0.0, PAD_X - 3.0, ROW_H),
            inked
        ));
        // «!» y «?», en ámbar.
        for mark in ["!", "?"] {
            let r = paso(mark, Tone::Amber, "cargo clippy", None, "17:52 · 0:12");
            let pixels = render(renglon(&r, w), Size::new(w, ROW_H));
            assert!(any_in(&pixels, w, (left, 0.0, a, ROW_H), ambar), "«{mark}»");
        }
    }

    #[test]
    fn the_permission_is_an_amber_band() {
        space_mono();
        let w = 700.0;
        let ask = permiso();
        let h = row_h(&ask);
        assert_eq!(h, ASK_LINE + 2.0 * ASK_PAD_Y + BUTTON_H);
        let pixels = render(renglon(&ask, w), Size::new(w, h));
        let p = |x: f32, y: f32| px(&pixels, w, x, y);
        let banda = sobre(
            Color {
                a: ASK_BACK,
                ..AMBER
            },
            fondo(),
        );
        // La barra de 2 px, en ámbar, y la banda al 14 %.
        for x in 0..ASK_BAR as usize {
            assert!(
                casi(p(x as f32, h / 2.0), AMBER),
                "{x}: {:?}",
                p(x as f32, h / 2.0)
            );
        }
        assert!(
            casi(p(ASK_BAR, h - 2.0), banda),
            "{:?}",
            p(ASK_BAR, h - 2.0)
        );
        let hueco = w - PAD_X - botones() - 7.0;
        assert!(casi(p(hueco, h / 2.0), banda), "{:?}", p(hueco, h / 2.0));
        // Arriba, su raya al 45 %.
        let raya = sobre(
            Color {
                a: ASK_EDGE,
                ..AMBER
            },
            banda,
        );
        assert!(casi(p(w / 2.0, 0.0), raya), "{:?}", p(w / 2.0, 0.0));
        // «Sí», relleno de tinta.
        let si = w - PAD_X - botones();
        let lleno = p(si + 2.0, ASK_LINE + ASK_PAD_Y + 2.0);
        assert!(casi(lleno, INK), "{lleno:?}");
    }

    /// El rect de «Sí» del permiso fijo al pie de la capa de `uno` con la hoja `s` (Ruling R13).
    fn si_rect(app: &crate::app::App, s: &Sheet) -> (f32, f32, f32, f32) {
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let l = lista(s, at);
        let top = at.y + at.h - 1.0 - l.abajo;
        let x = at.x + 1.0 + FICHA_W + 1.0 + l.w - PAD_X - botones();
        (x, top + ASK_LINE + ASK_PAD_Y, boton("Sí"), BUTTON_H)
    }

    fn lit(pixels: &[u8], (x, y, _, h): (f32, f32, f32, f32)) -> bool {
        crate::sheet_spec::tests::any(pixels, (x + 2.0, y + 3.0, 3.0, h - 6.0), bright)
    }

    fn centro((x, y, w, h): (f32, f32, f32, f32)) -> Point {
        Point::new(x + w / 2.0, y + h / 2.0)
    }

    #[test]
    fn the_permission_stays_pinned_and_answers() {
        // Ruling R13: en la capa partida el permiso va fijo al pie de «Lo que hizo», fuera de la lista, como en el
        // boceto. La lista se desplaza arriba de él; el permiso siempre se ve entero, así que siempre responde.
        space_mono();
        fraunces();
        let mut rows: Vec<Row> = (0..30)
            .map(|i| paso("✓", Tone::Green, &format!("paso {i}"), None, "17:50 · 0:02"))
            .collect();
        rows.push(permiso());
        let s = hoja(ficha(), Vec::new(), rows);
        let mut app = opened(s.clone(), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert_eq!(at.h, AGENTE_H);
        let l = lista(&s, at);
        assert!(l.ficha);
        assert_eq!(l.fijos, 1);
        let si = si_rect(&app, &s);
        assert!(si.1 + BUTTON_H <= at.y + at.h - 1.0, "{si:?} {at:?}");
        // Al fondo: «Sí» responde, y el último paso queda justo arriba del permiso, no debajo.
        let pixels = render_scrolled(&app);
        assert!(lit(&pixels, si), "«Sí» apagado");
        let banda = at.y + at.h - 1.0 - l.abajo;
        let ultimo = (
            at.x + 1.0 + FICHA_W + 1.0 + PAD_X + STEP_INDENT + 12.0,
            banda - ROW_H,
            60.0,
            ROW_H,
        );
        assert!(
            crate::sheet_spec::tests::any(&pixels, ultimo, bright),
            "el último paso tapado"
        );
        click(&mut app, centro(si));
        assert_eq!(to_uno(&app), [yes()]);
        // La lista arriba del todo, lejos del fondo: el permiso sigue entero abajo, y responde.
        let _ = app.update(Message::SheetScrolled("uno".into(), "agente".into(), 0.0));
        assert!(lit(&render_scrolled(&app), si), "«Sí» apagado arriba");
        click(&mut app, centro(si));
        assert_eq!(to_uno(&app), [yes(), yes()]);
    }

    /// El permiso del boceto con `n` líneas de lo que aprueba.
    fn permiso_alto(n: usize) -> Row {
        let mut ask = permiso();
        if let Row::Ask { detail, .. } = &mut ask {
            *detail = (0..n).map(|i| format!("echo {i}")).collect();
        }
        ask
    }

    /// Dónde van los botones de un permiso con lo que aprueba que termina al fondo de la capa en `at`: a la izquierda,
    /// bajo lo que aprueba; a su derecha, lo que dicen cuando no responden.
    fn botones_al_fondo(at: Rect) -> (f32, f32) {
        let x = at.x + 1.0 + FICHA_W + 1.0 + ASK_BAR + PAD_X + ASK_MARK_W;
        (x, at.y + at.h - 1.0 - ASK_PAD_Y - BUTTON_H)
    }

    /// Dónde va el aviso de esos botones: 12 px a su derecha.
    fn aviso_al_fondo(at: Rect) -> (f32, f32, f32, f32) {
        let (x, y) = botones_al_fondo(at);
        (x + botones() + 12.0, y, 120.0, BUTTON_H)
    }

    #[test]
    fn a_permission_taller_than_the_layer_does_not_answer() {
        // Ruling R13 enmendado: lo que no cabe fijo vuelve a la lista, con la regla de siempre (Ruling R32). Lo que
        // aprueba no se ve entero, así que se contesta en la terminal, y lo dice.
        space_mono();
        let s = hoja(
            ficha(),
            Vec::new(),
            vec![paso("✓", Tone::Green, "Leer", None, ""), permiso_alto(30)],
        );
        let mut app = opened(s.clone(), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let l = lista(&s, at);
        assert_eq!((l.fijos, l.abajo), (0, 0.0), "{l:?}");
        // Al fondo, sus botones y «No cabe entero: contesta en la terminal».
        let pixels = render_scrolled(&app);
        let aviso = aviso_al_fondo(at);
        assert!(
            crate::sheet_spec::tests::any(&pixels, aviso, inked),
            "sin aviso"
        );
        let _ = app.update(Message::PluginClick(
            "uno".into(),
            "agente".into(),
            "si".into(),
        ));
        assert_eq!(to_uno(&app), []);
    }

    #[test]
    fn a_tall_permission_leaves_the_list_and_its_hint_in_view() {
        // Ruling R13 enmendado: un permiso de 16 líneas no cabe fijo dejando un renglón de la lista (fijo, tapaba la
        // lista y sus botones quedaban fuera de la capa), así que vuelve a ella. La lista se ve arriba, y al fondo se
        // ven sus botones y su aviso: nunca una banda sin botones.
        space_mono();
        fraunces();
        let mut rows: Vec<Row> = (0..3)
            .map(|i| paso("✓", Tone::Green, &format!("paso {i}"), None, "17:50 · 0:02"))
            .collect();
        rows.push(permiso_alto(16));
        let s = hoja(ficha(), Vec::new(), rows);
        let mut app = opened(s.clone(), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let l = lista(&s, at);
        assert_eq!(l.fijos, 0, "{l:?}");
        // Al fondo: los botones y el aviso, dentro de la capa.
        let pixels = render_scrolled(&app);
        let (x, y) = botones_al_fondo(at);
        let any = |px: &[u8], r| crate::sheet_spec::tests::any(px, r, inked);
        assert!(any(&pixels, (x, y, botones(), BUTTON_H)), "sin botones");
        assert!(any(&pixels, aviso_al_fondo(at)), "sin aviso");
        // Arriba: la lista, con la marca verde de su primer paso donde la banda no tiene nada verde.
        let _ = app.update(Message::SheetScrolled("uno".into(), "agente".into(), 0.0));
        let pixels = render_scrolled(&app);
        let marca = (
            at.x + 1.0 + FICHA_W + 1.0 + PAD_X + STEP_INDENT,
            at.y + 1.0 + CABEZA_H,
            adv(12.5),
            ROW_H,
        );
        assert!(
            crate::sheet_spec::tests::any(&pixels, marca, verde),
            "la lista tapada"
        );
    }

    #[test]
    fn only_the_last_permission_is_pinned() {
        // Ruling R13 enmendado: con dos permisos sin contestar al final, solo el último va fijo; el otro va en la lista
        // y responde solo mientras se ve entero.
        space_mono();
        fraunces();
        let mut rows: Vec<Row> = (0..30)
            .map(|i| paso("✓", Tone::Green, &format!("paso {i}"), None, "17:50 · 0:02"))
            .collect();
        rows.push(Row::Ask {
            text: "¿Permito leer crates/tsuba/src/app.rs?".into(),
            buttons: vec![("Sí".into(), "otro-si".into())],
            done: None,
            detail: Vec::new(),
        });
        rows.push(permiso());
        let s = hoja(ficha(), Vec::new(), rows);
        let mut app = opened(s.clone(), Anchor::Footer);
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let l = lista(&s, at);
        assert_eq!((l.fijos, l.abajo), (1, row_h(&permiso())), "{l:?}");
        let otro = || Message::PluginClick("uno".into(), "agente".into(), "otro-si".into());
        let otro_si = ToPlugin::Clicked {
            layer: "agente".into(),
            button: "otro-si".into(),
        };
        // Al fondo, el otro se ve entero justo arriba del fijo, con su barra ámbar: responde.
        let pixels = render_scrolled(&app);
        let barra = at.y + at.h - 1.0 - l.abajo - row_h(&s.rows[30]) / 2.0;
        let ancho = crate::sheet_spec::tests::WINDOW.width;
        let p = px(&pixels, ancho, at.x + 1.0 + FICHA_W + 1.0 + 0.5, barra);
        assert!(casi(p, AMBER), "{p:?}");
        let _ = app.update(otro());
        assert_eq!(to_uno(&app), std::slice::from_ref(&otro_si));
        // Arriba del todo, el otro sale de la vista con la lista y ya no responde; el fijo, sí.
        let _ = app.update(Message::SheetScrolled("uno".into(), "agente".into(), 0.0));
        let _ = app.update(otro());
        assert_eq!(to_uno(&app), std::slice::from_ref(&otro_si));
        let si = si_rect(&app, &s);
        click(&mut app, centro(si));
        assert_eq!(to_uno(&app), [otro_si, yes()]);
    }

    /// La columna más a la derecha que no es el fondo rojo, con `e` a lo ancho de `w`.
    fn hasta(e: Element<'_, Message>, w: f32, h: f32) -> usize {
        let size = Size::new(w + 20.0, h);
        let pixels = render(
            container(container(e).width(w))
                .width(Fill)
                .height(Fill)
                .style(|_| container::Style::default().background(Color::from_rgb(1.0, 0.0, 0.0)))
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
    }

    #[test]
    fn the_bust_stays_behind_the_values() {
        space_mono();
        fraunces();
        let s = hoja(
            Card {
                art: Some("estoico".into()),
                ..ficha()
            },
            Vec::new(),
            Vec::new(),
        );
        let pixels = dibujada(&s, AT, SIZE);
        let (iw, ih) = Grabado::Estoico.tamano();
        let aw = ARTE_H * iw / ih;
        let x0 = 1.0 + (AT.w - 2.0) - aw;
        // Bajo la línea de tiempo, en su lugar, solo el grabado: hay trazos, y ninguno pasa del hueso al 30 %.
        let base = fondo();
        let techo = sobre(
            Color {
                a: ARTE_ALPHA,
                ..INK
            },
            base,
        )
        .into_rgba8();
        let ys = (1.0 + CABEZA_H + 4.0) as usize..(1.0 + ARTE_TOP + ARTE_H) as usize;
        let mut trazos = 0;
        let mut derecha = 0;
        for y in ys.clone() {
            for x in x0.ceil() as usize..(AT.w - 1.0) as usize {
                let p = px(&pixels, SIZE.width, x as f32, y as f32);
                assert!(
                    p.iter().zip(techo).all(|(&c, t)| c <= t.saturating_add(4)),
                    "({x}, {y}): {p:?} más claro que {techo:?}"
                );
                if !casi(p, base) {
                    trazos += 1;
                    derecha = derecha.max(x);
                }
            }
        }
        assert!(trazos > 500, "sin grabado: {trazos}");
        // Pegado a la derecha: llega cerca del borde, y a su izquierda no hay nada.
        assert!(derecha as f32 > AT.w - 1.0 - aw / 4.0, "{derecha}");
        for y in ys {
            let p = px(&pixels, SIZE.width, x0 - 3.0, y as f32);
            assert!(casi(p, base), "a la izquierda del grabado: {p:?}");
        }
        // Las horas y duraciones de la derecha llevan el halo fuerte: el de 2 px.
        let w = 600.0;
        for (r, valor) in [
            (
                paso("✓", Tone::Green, "Leer", None, "17:50 · 0:02"),
                "17:50 · 0:02",
            ),
            (turno("hola", "17:50 · 5 pasos"), "17:50 · 5 pasos"),
        ] {
            let h = row_h(&r);
            let p = placed(Rect {
                x: 0.0,
                y: 0.0,
                w: w + 2.0,
                h,
            });
            let solo = |fuerte: bool| {
                let halo = if fuerte { con_halo_fuerte } else { con_halo };
                hasta(
                    container(fila(
                        space(),
                        halo(valor.into(), UI_FONT, LABEL, LABEL, DIM, ALZADO),
                        w - 2.0 * PAD_X,
                        1.0,
                    ))
                    .padding([0.0, PAD_X])
                    .into(),
                    w,
                    h,
                )
            };
            let (fuerte, normal) = (solo(true), solo(false));
            assert_eq!(fuerte, normal + 1, "la prueba distingue los halos");
            let dibujado = hasta(
                row_view("uno", "agente", &r, &p, &sola(w), &[], Ready::Yes),
                w,
                h,
            );
            assert_eq!(dibujado, fuerte, "«{valor}»");
        }
    }

    /// El tiempo de CPU de este hilo.
    fn cpu() -> Duration {
        let mut t = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `clock_gettime` solo escribe en `t`, que vive aquí.
        let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
        assert_eq!(ok, 0, "clock_gettime");
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }

    /// Si en el rect de `pixels` (de `width` de ancho) hay halo: px del color de `ALZADO`, que sobre el rojo de `hasta`
    /// solo pone el halo.
    fn con_halo_en(pixels: &[u8], width: f32, rect: (f32, f32, f32, f32)) -> bool {
        any_in(pixels, width, rect, |p| casi([p[0], p[1], p[2]], ALZADO))
    }

    /// `e` a lo ancho de `w` y alto `h`, sobre rojo.
    fn en_rojo(e: Element<'_, Message>, w: f32, h: f32) -> Vec<u8> {
        render(
            container(e)
                .width(w)
                .height(h)
                .style(|_| container::Style::default().background(Color::from_rgb(1.0, 0.0, 0.0)))
                .into(),
            Size::new(w, h),
        )
    }

    #[test]
    fn texts_over_the_bust_keep_their_halo() {
        // `.lista.encima` y `.permiso.encima`: el archivo de un paso y la pregunta de un permiso también llevan halo.
        space_mono();
        let w = 700.0;
        let a = adv(12.5);
        let leer = paso("✓", Tone::Green, "Leer", Some("tabs.rs"), "17:50 · 0:02");
        let p = placed(Rect {
            x: 0.0,
            y: 0.0,
            w: w + 2.0,
            h: ROW_H,
        });
        let pixels = en_rojo(
            row_view("uno", "agente", &leer, &p, &sola(w), &[], Ready::Yes),
            w,
            ROW_H,
        );
        // «tabs.rs», tras la marca, sus 8 px, «Leer» y un espacio.
        let archivo = (
            PAD_X + STEP_INDENT + a + MARK_GAP + 5.0 * a,
            0.0,
            7.0 * a,
            ROW_H,
        );
        assert!(con_halo_en(&pixels, w, archivo), "el archivo sin halo");
        // Y la de «Leer», que ya lo tenía: la prueba ve el halo.
        let leer_x = (PAD_X + STEP_INDENT + a + MARK_GAP, 0.0, 4.0 * a, ROW_H);
        assert!(con_halo_en(&pixels, w, leer_x));
        let ask = permiso();
        let h = row_h(&ask);
        let pixels = en_rojo(
            row_view("uno", "agente", &ask, &p, &sola(w), &[], Ready::Yes),
            w,
            h,
        );
        let pregunta = (ASK_BAR + PAD_X + ASK_MARK_W, 0.0, 20.0 * a, h);
        assert!(con_halo_en(&pixels, w, pregunta), "la pregunta sin halo");
    }

    #[test]
    fn the_bust_fades_at_its_edges() {
        // La máscara de `.arte`: a la izquierda y abajo el busto se va, sin orilla dura.
        space_mono();
        let s = hoja(
            Card {
                art: Some("estoico".into()),
                ..ficha()
            },
            Vec::new(),
            Vec::new(),
        );
        let pixels = dibujada(&s, AT, SIZE);
        let (iw, ih) = Grabado::Estoico.tamano();
        let aw = ARTE_H * iw / ih;
        let (ax, ay) = (1.0 + (AT.w - 2.0) - aw, 1.0 + ARTE_TOP);
        let (base, tinta) = (fondo().into_rgba8(), INK.into_rgba8());
        // Lo más que deja la máscara alrededor de un px: el grabado se escala, y cada px mezcla los de su vecindad.
        let deja = |fx: f32, fy: f32| {
            let (dx, dy) = (1.5 / aw, 1.5 / ARTE_H);
            [(-dx, -dy), (-dx, dy), (dx, -dy), (dx, dy), (0.0, 0.0)]
                .iter()
                .map(|(a, b)| mascara((fx + a).clamp(0.0, 1.0), (fy + b).clamp(0.0, 1.0)))
                .fold(0.0, f32::max)
        };
        let desde = 1.0 + CABEZA_H + 4.0;
        for y in desde as usize..(ay + ARTE_H) as usize {
            for x in ax.ceil() as usize..(AT.w - 1.0) as usize {
                let fx = (x as f32 + 0.5 - ax) / aw;
                let fy = (y as f32 + 0.5 - ay) / ARTE_H;
                let m = deja(fx, fy);
                let p = px(&pixels, SIZE.width, x as f32, y as f32);
                for c in 0..3 {
                    let tope = f32::from(base[c])
                        + ARTE_ALPHA * m * (f32::from(tinta[c]) - f32::from(base[c]))
                        + 4.0;
                    assert!(
                        f32::from(p[c]) <= tope,
                        "({x}, {y}) con máscara {m}: {p:?} pasa de {tope}"
                    );
                }
            }
        }
        // No es en vano: sin la máscara, el grabado tiene línea donde ella lo apaga.
        let crudo = ::image::load_from_memory(Grabado::Estoico.png())
            .expect("se decodifica")
            .to_rgba8();
        let (w, h) = crudo.dimensions();
        let desde = (desde - ay) / ARTE_H;
        let apagado = crudo
            .enumerate_pixels()
            .filter(|(x, y, p)| {
                let (fx, fy) = ((*x as f32 + 0.5) / w as f32, (*y as f32 + 0.5) / h as f32);
                p[3] > 128 && fy > desde && mascara(fx, fy) < 0.3
            })
            .count();
        assert!(apagado > 1_000, "{apagado}");
    }

    #[test]
    fn the_card_shows_the_rows_that_fit() {
        // Con el dato grande y la sección, en los 380 px de la capa caben 4 renglones enteros (unos 4.8), no 5.
        let alto = AGENTE_H - 2.0 - FICHA_PAD.top - FICHA_PAD.bottom;
        let arriba = ROTULO
            + TITULO_TOP
            + TITULO
            + SUB_TOP
            + SUB_H
            + DATO_TOP
            + DATO_LABEL_H
            + DATO_GAP
            + DATO
            + DATO_GAP
            + DATO_NOTA
            + SEC_TOP
            + SEC_LABEL_H
            + SEC_BOTTOM;
        assert_eq!(((alto - arriba) / ROW_H).floor() as usize, MAX_FILAS);
    }

    #[test]
    fn a_huge_card_is_bounded() {
        // Review Focus 3: lo que manda el plugin no es de fiar.
        space_mono();
        fraunces();
        // 10 000 letras, con un salto en medio.
        let largo = format!("{}\n{}", "x".repeat(5_000), "M".repeat(4_999));
        let card = Card {
            kanji: Some('言'),
            label: largo.clone(),
            title: largo.clone(),
            sub: largo.clone(),
            big: Some(Big {
                label: largo.clone(),
                value: largo.clone(),
                note: largo.clone(),
            }),
            section: largo.clone(),
            rows: (0..500)
                .map(|_| (largo.clone(), largo.clone(), Tone::Rust))
                .collect(),
            since: largo.clone(),
            art: Some(largo.clone()),
        };
        let ticks = (0..5_000)
            .map(|i| tick([f32::NAN, 1e9, 0.0, 4.0][i % 4], Tone::Rust, i % 7 == 0))
            .collect();
        let s = hoja(card, ticks, del_boceto());
        let at = Rect {
            x: 50.0,
            y: 50.0,
            ..AT
        };
        let size = Size::new(1100.0, 480.0);
        let card = s.card.as_deref().expect("con ficha");
        // Armarla y acomodarla: menos de 50 ms.
        let renderer = headless();
        // Antes, una ficha de verdad: la primera vez que se arma texto se cargan las fuentes (unos 100 ms en debug), y
        // eso no es de esta ficha.
        let normal = hoja(ficha(), Vec::new(), del_boceto());
        let mut e = vista(
            "uno",
            "agente",
            &normal,
            normal.card.as_deref().expect("con ficha"),
            placed(at),
        );
        let mut tree = Tree::new(e.as_widget());
        let _ = e
            .as_widget_mut()
            .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        // En tiempo de CPU de este hilo: lo que trabajó armándola, sin lo que esperó a las demás pruebas, que corren en
        // paralelo y comparten el candado de las fuentes de iced.
        let t0 = cpu();
        let mut e = vista("uno", "agente", &s, card, placed(at));
        let mut tree = Tree::new(e.as_widget());
        let _ = e
            .as_widget_mut()
            .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let took = cpu() - t0;
        assert!(took < Duration::from_millis(50), "{took:?}");
        // Nada pasa del borde de la capa, ni de la ficha a «Lo que hizo».
        let pixels = render(vista("uno", "agente", &s, card, placed(at)), size);
        let fuera = |rect| {
            any_in(&pixels, size.width, rect, |p: &[u8]| {
                p.iter().any(|&c| c > 0)
            })
        };
        assert!(!fuera((0.0, 0.0, size.width, at.y)));
        assert!(!fuera((
            0.0,
            at.y + at.h,
            size.width,
            size.height - at.y - at.h
        )));
        assert!(!fuera((0.0, 0.0, at.x, size.height)));
        assert!(!fuera((
            at.x + at.w,
            0.0,
            size.width - at.x - at.w,
            size.height
        )));
        let margen = (
            at.x + 1.0 + FICHA_W + 2.0,
            at.y + 2.0,
            PAD_X - 3.0,
            CABEZA_H - 2.0,
        );
        assert!(
            !any_in(&pixels, size.width, margen, inked),
            "la ficha pasa su raya"
        );
    }

    #[test]
    fn long_names_cut_not_wrap() {
        // Review Focus 2: el título y `sub` se cortan con «…» en 280 − 50 px.
        space_mono();
        fraunces();
        let largo = "una-carpeta-con-un-nombre-muy-largo-de-verdad";
        let card = Card {
            title: largo.into(),
            sub: format!("{largo} · Opus 5.5"),
            ..ficha()
        };
        let (t, s) = (titulo(&card), sub(&card, ui_advance()));
        assert!(t.ends_with('…') && s.ends_with('…'), "{t} · {s}");
        assert!(crate::font::ancho(&t, DISPLAY_FONT, TITULO) <= FICHA_ROOM);
        assert!(s.chars().count() as f32 * adv(SUB) <= FICHA_ROOM);
        let s = hoja(card, Vec::new(), del_boceto());
        let pixels = dibujada(&s, AT, SIZE);
        let margen = (
            1.0 + FICHA_PAD.left + FICHA_ROOM + 2.0,
            1.0,
            FICHA_PAD.right - 3.0,
            AT.h - 2.0,
        );
        assert!(
            !any_in(&pixels, SIZE.width, margen, inked),
            "pasa del margen"
        );
    }

    #[test]
    fn a_footer_card_measures_380() {
        let chrome = Chrome::new(crate::sheet_spec::tests::WINDOW, Os::Mac);
        let s = hoja(ficha(), Vec::new(), vec![permiso()]);
        let at = sheet_rect(
            &Anchor::Footer,
            &s,
            chrome.body,
            chrome.footer,
            None,
            ui_advance(),
        );
        assert_eq!((at.h, at.y + at.h), (AGENTE_H, chrome.footer.y));
        // Si no cabe, lo que haya.
        let small = Chrome::new(Size::new(700.0, 300.0), Os::Mac);
        let at = sheet_rect(
            &Anchor::Footer,
            &s,
            small.body,
            small.footer,
            None,
            ui_advance(),
        );
        assert_eq!(at.h, small.footer.y - small.body.y);
    }

    #[test]
    fn an_unknown_engraving_draws_nothing() {
        space_mono();
        let sin = dibujada(&hoja(ficha(), Vec::new(), Vec::new()), AT, SIZE);
        let otro = Card {
            art: Some("kitsune".into()),
            ..ficha()
        };
        let con = dibujada(&hoja(otro, Vec::new(), Vec::new()), AT, SIZE);
        assert!(sin == con);
    }

    /// Dónde se prueban los filtros de «Lo que hizo»: ellos en la esquina, sobre negro.
    const FILTROS: Size = Size::new(300.0, 40.0);

    /// «Todo», «Pasos» y «Errores», con el `elegido` oprimido.
    fn tres(elegido: usize) -> Vec<Chip> {
        ["Todo", "Pasos", "Errores"]
            .iter()
            .enumerate()
            .map(|(i, t)| Chip {
                text: (*t).into(),
                pressed: i == elegido,
                button: format!("c-{i}"),
            })
            .collect()
    }

    /// Los filtros `chips` de una capa abierta, con un avance que los deja en px enteros: cada letra, `SEG_SIZE`.
    fn filtros_de(chips: &[Chip]) -> Element<'_, Message> {
        space_mono();
        let p = Placed {
            open: true,
            advance: UI_SIZE,
            ..placed(Rect {
                x: 0.0,
                y: 0.0,
                w: FILTROS.width,
                h: FILTROS.height,
            })
        };
        filtros("uno", "agente", chips, &p)
    }

    /// La x y el ancho de cada filtro de `chips`: cada uno pisa el borde del anterior.
    fn lugares(chips: &[Chip]) -> Vec<(f32, f32)> {
        let mut x = 0.0;
        chips
            .iter()
            .map(|c| {
                let w = c.text.chars().count() as f32 * SEG_SIZE + 2.0 * SEG_PAD_X + 2.0;
                let lugar = (x, w);
                x += w - 1.0;
                lugar
            })
            .collect()
    }

    #[test]
    fn an_agent_segment_answers_with_time() {
        use crate::header::tests::is;
        use crate::look::MEDIO;
        use crate::tocable::tests::{Viva, mano};
        use iced::mouse;
        let (antes, despues) = (tres(1), tres(2));
        let l = lugares(&antes);
        let (fuera, t0) = (mouse::Cursor::Unavailable, std::time::Instant::now());
        let en = |p: &[u8], x: f32, y: f32| px(p, FILTROS.width, x, y);
        let mut v = Viva::de(filtros_de(&antes), FILTROS);
        v.cuadro(t0, fuera);
        let reposo = v.pixeles(fuera);
        // El elegido, «Pasos», conserva su borde `linea_fuerte`, encima del de su vecino de la derecha.
        let ((x1, w1), (x2, w2)) = (l[1], l[2]);
        let (fuerte, borde) = (look::linea_fuerte(), look::borde());
        let solo = look::sobre(fuerte, fuerte.a, Color::BLACK);
        assert!(is(en(&reposo, x1 + w1 / 2.0, 0.0), solo));
        let pisado = look::sobre(fuerte, fuerte.a, look::sobre(borde, borde.a, Color::BLACK));
        let junta = en(&reposo, x1 + w1 - 1.0, SEG_H / 2.0);
        assert!(is(junta, pisado), "{junta:?} contra {pisado:?}");
        let otro = look::sobre(borde, borde.a, Color::BLACK);
        assert!(is(en(&reposo, x2 + w2 / 2.0, 0.0), otro));
        // Con mano los dos.
        let (p1, p2) = (
            Point::new(x1 + w1 / 2.0, SEG_H / 2.0),
            Point::new(x2 + w2 / 2.0, SEG_H / 2.0),
        );
        let (sobre1, sobre2) = (mouse::Cursor::Available(p1), mouse::Cursor::Available(p2));
        assert_eq!(mano(&v, sobre1), mouse::Interaction::Pointer);
        assert_eq!(mano(&v, sobre2), mouse::Interaction::Pointer);
        // Encima del elegido, nada cambia.
        v.raton(mouse::Event::CursorMoved { position: p1 }, sobre1);
        v.cuadro(t0, sobre1);
        v.cuadro(t0 + MEDIO, sobre1);
        assert!(reposo == v.pixeles(sobre1), "el elegido se encendió");
        // Encima de «Errores», en `MEDIO`: el fondo al 6 % y el borde al 70 %.
        v.raton(mouse::Event::CursorMoved { position: p2 }, sobre2);
        v.cuadro(t0 + MEDIO, sobre2);
        v.cuadro(t0 + MEDIO * 2, sobre2);
        let lit = v.pixeles(sobre2);
        let seis = look::sobre(look::tinta(), crate::tocable::FONDO_ENCIMA, Color::BLACK);
        let setenta = look::sobre(look::tinta(), crate::tocable::BORDE_ENCIMA, seis);
        let arriba = en(&lit, x2 + w2 / 2.0, 0.0);
        assert!(is(arriba, setenta), "{arriba:?} contra {setenta:?}");
        assert!(is(en(&lit, x2 + 3.0, SEG_H / 2.0), seis));
        // Se elige «Errores» bajo el puntero: «Pasos», que deja de serlo, no se lleva su realce.
        v.element = filtros_de(&despues);
        v.tree.diff(v.element.as_widget());
        v.node = v.element.as_widget_mut().layout(
            &mut v.tree,
            &v.renderer,
            &Limits::new(Size::ZERO, FILTROS),
        );
        v.cuadro(t0 + MEDIO * 2 + Duration::from_millis(10), sobre2);
        let ya = v.pixeles(sobre2);
        let dentro = en(&ya, x1 + 3.0, SEG_H / 2.0);
        assert!(is(dentro, Color::BLACK), "realce fantasma: {dentro:?}");
        // Y, asentado, el borde `linea_fuerte` es de «Errores», encima del de su vecino de la izquierda.
        v.cuadro(t0 + MEDIO * 3 + Duration::from_millis(10), sobre2);
        let ya = v.pixeles(sobre2);
        let arriba = en(&ya, x2 + w2 / 2.0, 0.0);
        assert!(is(arriba, solo), "{arriba:?} contra {solo:?}");
        let junta = en(&ya, x2, SEG_H / 2.0);
        assert!(is(junta, pisado), "{junta:?} contra {pisado:?}");
    }
}
