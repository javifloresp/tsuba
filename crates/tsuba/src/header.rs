//! El encabezado: el bloque de marca (el samurái y «TSUBA») y las fichas de las pestañas, con el `+`
//! al final. La geometría es pura (`ficha_width`, `ficha_xs`, `layout`) y la usan el dibujo y los controles que no
//! arrastran la ventana (`controls`), así que un clic cae siempre donde se ve la ficha.
//!
//! Las fichas que nacen o se van (`motion::Grow`) ocupan en la fila la parte de su ancho que se ve, y la misma parte
//! de la separación: las de su derecha se corren poco a poco y nada salta cuando una termina de irse.

use iced::widget::canvas::{self, Path, Stroke};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    canvas as canvas_widget, container, mouse_area, pin, row, space, stack, text, text_input,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Padding, Point, Rectangle, Renderer, Theme,
    mouse,
};
use tsuba_plugin::RunState;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::agente_dibujo::{Agente, marca};
use crate::app::Message;
use crate::brillo::{Anillos, Haz};
use crate::chrome::{AXIS, Chrome, INSET};
use crate::grid::PaneId;
use crate::layout::Rect;
use crate::look::{self, UI_FONT, UI_SIZE, fade};
use crate::motion::Grow;
use crate::tabs::RENAME;
use crate::tocable::{self, FONDO_ENCIMA, Tocable};

/// El radio del marco de la ficha que apuntas (`HeaderState::marco`).
pub const MARCO_RADIO: f32 = 6.0;
/// Alto de una ficha; la fila va centrada en `AXIS`. La forma de la activa es más alta (`frame::Plate`).
pub const PILL_H: f32 = 26.0;
/// Lo que el aro del haz de una ficha va por fuera de ella (`brillo::pastilla`): su trazo de 1 px, a medio px.
const ARO_AFUERA: f32 = 1.0;
/// Dónde empieza la fila, desde arriba del encabezado: las fichas, la marca y el `+` van a esa altura.
pub const PILL_Y: f32 = AXIS - PILL_H / 2.0;
/// Lado de cada ranura: la del estado a la izquierda y la de la × a la derecha.
pub const SLOT: f32 = 14.0;
/// Margen de la ficha a cada lado.
pub const FICHA_PAD: f32 = 11.0;
/// Entre cada ranura y lo de en medio (boceto `.tab`, `gap: 7px`).
pub const SLOT_GAP: f32 = 7.0;
/// Entre dos fichas, y entre la última y el `+` (boceto `.tabs`, `gap: 2px`).
pub const FICHA_GAP: f32 = 2.0;
/// El texto de las fichas: Space Mono de 12 px.
pub const FICHA_SIZE: f32 = 12.0;
/// El lado de la marca que va antes de cada nombre: el logo del agente o una terminal (`agente_dibujo::marca`). Cuenta en
/// el ancho de la ficha (`ficha_width`).
const MARK: f32 = 14.0;
/// Entre la marca y el nombre: la separación menos 2 px, como en el boceto (`.mk`, `margin-right: -2px`).
const MARK_GAP: f32 = SLOT_GAP - 2.0;
/// Lo más que mide una ficha; el texto que no cabe se corta con «…».
pub const FICHA_MAX: f32 = 240.0;
/// Las celdas de texto de la ficha más angosta (`ficha_min`): unas 3 letras y «…».
pub const MIN_CELLS: usize = 4;
/// Lado del punto del estado de un agente (boceto `.st`).
pub const STATE_DOT: f32 = 6.0;
/// La marca de una pestaña con salida nueva que todavía no se ve (boceto `.tab .new`): Space Mono de 10 px, negra
/// sobre hueso, con 3 px arriba y abajo y 5 a los lados. Va tras el texto, a `SLOT_GAP`.
pub const NEW: &str = "NUEVO";
const NEW_SIZE: f32 = 10.0;
const NEW_PAD_X: f32 = 5.0;
const NEW_PAD_Y: f32 = 3.0;

/// Lado del samurái de la marca.
const SAMURAI: f32 = 24.0;
/// La mitad izquierda del samurái (boceto `icono-v4.html`), en trazos de SVG sobre un cuadro de 100 (`trazo`); la otra es
/// su reflejo. Los cuernos, el casco y los colmillos van en tinta, la máscara en el acento, y los ojos y la boca son huecos
/// de ella.
const TINTA: [&str; 3] = [
    "M 50 31 C 43 29 39 21 37 9 L 31 6 Q 29 12 24 5 L 5 1 C 17 12 18 27 30 35 Q 39 39 50 39 Z",
    "M 50 45 Q 34 45 21 50 L 4 43 L 2 62 L 14 66 L 12 86 L 24 82 L 23 59 Q 36 53 50 53 Z",
    "M 36 81 L 40 92 L 45 84 Z",
];
const MASCARA: &str = "M 50 57 Q 38 57 28 61 L 29 80 Q 34 94 50 99 Z \
    M 30 63 L 47 71 L 44 77 Q 32 76 30 63 Z \
    M 50 84 Q 41 84 33 80 Q 36 94 50 94 Z";
/// Entre el samurái y «TSUBA».
const BRAND_GAP: f32 = 9.0;
/// Después de «TSUBA», hasta la línea vertical que cierra la marca.
const BRAND_PAD: f32 = 16.0;
/// Entre la línea vertical de la marca y la primera ficha.
const BRAND_MARGIN: f32 = 12.0;
/// Lo que la línea vertical de la marca deja arriba y abajo en el alto de una ficha: mide 16 px.
const BRAND_LINE_INSET: f32 = 5.0;
const BRAND: &str = "TSUBA";
/// Lado del `+`.
const ADD: f32 = 40.0;
/// Lo que la fila tolera pasarse al sumar anchos animados: una que nace y otra que se va suman lo mismo, pero no
/// siempre en f32, y el tope no debe bajar un px por un cuadro. Lo que se pasa, se recorta (`layout`).
const ROUNDING: f32 = 0.01;
/// Ancho del campo con que se renombra, dentro de su ficha.
const RENAME_W: f32 = 160.0;

/// Lo que una ficha suma alrededor de lo de en medio: los dos márgenes, las dos ranuras y sus dos separaciones.
const AROUND: f32 = 2.0 * (FICHA_PAD + SLOT + SLOT_GAP);

/// El texto de una ficha y su ancho, para una etiqueta (`tab_label`) y el avance de la fuente de la interfaz: la
/// ficha entera, o cortada en `FICHA_MAX` (`ficha_cut`). El ancho cuenta la marca (`LEAD`).
pub fn ficha_width(label: &str, advance: f32) -> (String, f32) {
    ficha_cut(label, advance, FICHA_MAX)
}

/// El texto de una ficha y su ancho, si la ficha no pasa de `cap`. Cada cluster mide sus celdas (`unicode-width`): un
/// CJK o un emoji, dos. Si el texto no cabe, se corta entre clusters, nunca dentro de uno, y lleva «…»; la ficha mide
/// entonces `cap`. El ancho del texto se redondea hacia arriba al px: las fichas caen en px enteros y la pastilla no
/// se ve borrosa. `advance` es el de `UI_SIZE`; el texto va a `FICHA_SIZE`.
pub fn ficha_cut(label: &str, advance: f32, cap: f32) -> (String, f32) {
    let around = AROUND + LEAD;
    let room = cap - around;
    let advance = ficha_advance(advance);
    let all = cells(label);
    if text_width(all, advance) <= room {
        return (label.to_owned(), around + text_width(all, advance));
    }
    (cortar(label, advance, room), cap)
}

/// El avance de `FICHA_SIZE`, para el de `UI_SIZE`.
fn ficha_advance(advance: f32) -> f32 {
    advance * FICHA_SIZE / UI_SIZE
}

/// Lo que la marca le suma al texto de una ficha: su ancho y el hueco hasta el nombre.
const LEAD: f32 = MARK + MARK_GAP;

/// `label` entero si cabe en `room` px con `advance` por celda; si no, cortado entre clusters, nunca dentro de uno, con
/// «…». Cada cluster mide sus celdas (`unicode-width`).
pub fn cortar(label: &str, advance: f32, room: f32) -> String {
    let fits = |cells: usize| text_width(cells, advance) <= room;
    if fits(cells(label)) {
        return label.to_owned();
    }
    // Los clusters que caben dejando una celda para «…».
    let mut used = 0;
    let mut end = 0;
    for (at, cluster) in label.grapheme_indices(true) {
        let next = used + cluster.width();
        if !fits(next + 1) {
            break;
        }
        used = next;
        end = at + cluster.len();
    }
    format!("{}…", &label[..end])
}

/// Lo menos que mide una ficha recortada: sus ranuras y márgenes, su marca y `MIN_CELLS` celdas de texto. Una ficha
/// cuyo texto entero es más corto mide lo suyo.
pub fn ficha_min(advance: f32) -> f32 {
    AROUND + LEAD + text_width(MIN_CELLS, ficha_advance(advance))
}

/// El x de cada ficha, de izquierda a derecha desde `start`. Cada una llega como el ancho que se ve y la parte de
/// su ancho que se ve (de 0 a 1), y ocupa ese ancho más esa parte de `FICHA_GAP`: entera, su ancho y la separación; en
/// 0, nada.
pub fn ficha_xs(fichas: &[(f32, f32)], start: f32) -> Vec<f32> {
    let mut x = start;
    fichas
        .iter()
        .map(|(w, share)| {
            let at = x;
            x += w + FICHA_GAP * share;
            at
        })
        .collect()
}

/// Las celdas de un texto: la suma de las de cada cluster.
pub fn cells(text: &str) -> usize {
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

/// El ancho de un texto de `cells` celdas, redondeado hacia arriba al px.
pub fn text_width(cells: usize, advance: f32) -> f32 {
    (cells as f32 * advance).ceil()
}

/// Lo que la marca «NUEVO» le suma a una ficha: su ancho y el hueco que la separa del texto. `advance` es el de
/// `UI_SIZE`; la marca va a `NEW_SIZE`.
pub fn new_extra(advance: f32) -> f32 {
    SLOT_GAP + 2.0 * NEW_PAD_X + text_width(NEW.len(), advance * NEW_SIZE / UI_SIZE)
}

/// Una ficha cuya pestaña ya se cerró: se queda en el encabezado solo mientras se encoge. No es una pestaña: no se
/// elige ni se cierra, no es un control y no cuenta en los índices de las demás.
pub struct Leaving {
    /// Va antes de la pestaña con este índice; si no hay tantas, al final.
    pub slot: usize,
    /// El texto que tenía al cerrarse.
    pub text: String,
    pub grow: Grow,
}

/// Las fichas que nacen o se van, vistas en un instante. `Growth::default()` es la fila quieta: todas enteras.
#[derive(Default)]
pub struct Growth<'a> {
    /// La parte de cada pestaña que se ve, de 0 a 1, en su orden; la que falta va entera.
    pub born: Vec<f32>,
    /// Las que se van, en orden de `slot`.
    pub leaving: Vec<Gone<'a>>,
}

/// Una ficha que se va, en un instante.
pub struct Gone<'a> {
    pub slot: usize,
    pub text: &'a str,
    /// El ancho que se ve.
    pub width: f32,
    /// La parte de su ancho que se ve.
    pub share: f32,
}

/// Dónde cae cada pieza del encabezado, en px lógicos de la ventana.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// El texto que se ve en cada ficha, ya cortado.
    pub texts: Vec<String>,
    /// Si cada ficha lleva la marca «NUEVO».
    pub marks: Vec<bool>,
    /// El ancho que se ve de cada ficha: menos que el entero mientras nace.
    pub widths: Vec<f32>,
    pub xs: Vec<f32>,
    /// Las fichas que se van: su texto, su x y el ancho que se ve.
    pub gone: Vec<(String, f32, f32)>,
    /// El x del `+`.
    pub add_x: f32,
    /// El x y el ancho del bloque de marca.
    pub brand: (f32, f32),
}

/// Reparte el encabezado: la marca en `chrome.brand_x`, las fichas tras ella y el `+` al final. La ficha que se
/// renombra (`renaming`) mide lo que su campo, `RENAME_W`, más sus ranuras. La de una pestaña con salida nueva
/// (`marks`; la que falta, sin marca) mide además su «NUEVO» (`new_extra`), que no se corta: el texto se corta antes.
/// Las que nacen o se van (`growth`) ocupan la parte que se ve de ellas (`ficha_xs`); las que se van, en su lugar
/// entre las pestañas.
///
/// La fila va del final de la marca al borde derecho menos `INSET`, y el `+` cabe en ella. Si no cabe, las fichas
/// largas bajan todas a un mismo tope, el más grande con que cabe todo, y cortan su texto con «…»; las cortas
/// conservan su ancho. El tope no baja de `ficha_min`: si ni así caben, se ocultan fichas enteras desde la derecha,
/// las que no caben en el mínimo, y el `+` va tras la última que se ve; en una ventana sin lugar ni para él, va solo
/// tras la marca. Las ocultas no están en el `Layout`: sus vectores llegan hasta la última pestaña que se ve y cada
/// índice sigue siendo el de su pestaña.
///
/// Cuáles se ven lo decide la fila quieta, con todas enteras y sin las que se van: una ficha que nace oculta no se ve
/// crecer, y una que se verá se ve desde el principio. El tope se reparte entre las que se ven con su ancho de este
/// instante: mientras una nace las demás se encogen poco a poco, y mientras una se va crecen. Si en algún instante no
/// caben ni así, lo que pasa del borde se recorta: la fila nunca se sale.
pub fn layout(
    labels: &[String],
    marks: &[bool],
    renaming: Option<usize>,
    chrome: &Chrome,
    advance: f32,
    growth: &Growth,
) -> Layout {
    enum Seat<'g, 'a> {
        Tab(usize),
        Gone(&'g Gone<'a>),
    }

    let brand_w = SAMURAI + BRAND_GAP + text_width(BRAND.len(), advance) + BRAND_PAD;
    let start = chrome.header.x + chrome.brand_x + brand_w + BRAND_MARGIN;
    let right = chrome.header.x + chrome.header.w - INSET;
    let min = ficha_min(advance);
    let marks: Vec<bool> = (0..labels.len())
        .map(|i| renaming != Some(i) && marks.get(i).copied().unwrap_or(false))
        .collect();
    let extra = |i: usize| if marks[i] { new_extra(advance) } else { 0.0 };
    let (mut texts, full): (Vec<String>, Vec<f32>) = labels
        .iter()
        .enumerate()
        .map(|(i, label)| match renaming {
            Some(r) if r == i => (String::new(), AROUND + RENAME_W),
            _ => {
                let (text, w) = ficha_width(label, advance);
                (text, w + extra(i))
            }
        })
        .unzip();

    // El ancho que se ve de cada lugar con el tope `cap`, y la parte de la separación que ocupa. La que se renombra
    // no se recorta; la que se va mide lo que le queda.
    let measure = |seats: &[Seat], born: &[f32], cap: f32| -> Vec<(f32, f32)> {
        seats
            .iter()
            .map(|seat| match seat {
                Seat::Tab(i) => {
                    let share = born.get(*i).copied().unwrap_or(1.0);
                    let w = if renaming == Some(*i) {
                        full[*i]
                    } else {
                        full[*i].min(cap)
                    };
                    (w * share, share)
                }
                Seat::Gone(gone) => (gone.width, gone.share),
            })
            .collect()
    };
    // Cuántos lugares caben desde la izquierda, enteros, con el `+` tras el último.
    let fit = |row: &[(f32, f32)]| {
        let mut x = start;
        row.iter()
            .take_while(|(w, share)| {
                x += w + FICHA_GAP * share;
                x + ADD <= right + ROUNDING
            })
            .count()
    };

    // Se ven las que caben en el mínimo en la fila quieta.
    let still: Vec<Seat> = (0..labels.len()).map(Seat::Tab).collect();
    let shown = fit(&measure(&still, &[], min));
    texts.truncate(shown);

    // La fila de este instante: las que se ven, con las que se van entre ellas o tras la última. Una que se va tras
    // una oculta no se ve.
    let all = shown == labels.len();
    let mut leaving = growth
        .leaving
        .iter()
        .filter(|g| all || g.slot <= shown)
        .peekable();
    let mut seats = Vec::with_capacity(shown + growth.leaving.len());
    for i in 0..shown {
        while let Some(gone) = leaving.next_if(|g| g.slot <= i) {
            seats.push(Seat::Gone(gone));
        }
        seats.push(Seat::Tab(i));
    }
    seats.extend(leaving.map(Seat::Gone));

    let cap = largest(min, FICHA_MAX, |cap| {
        fit(&measure(&seats, &growth.born, cap)) == seats.len()
    });
    for (i, text) in texts.iter_mut().enumerate() {
        if renaming != Some(i) && full[i] > cap {
            *text = ficha_cut(&labels[i], advance, cap - extra(i)).0;
        }
    }

    let row = measure(&seats, &growth.born, cap);
    let at = ficha_xs(&row, start);
    let add_x = match (at.last(), row.last()) {
        (Some(&x), Some(&(w, share))) => x + w + FICHA_GAP * share,
        _ => start,
    };
    // Lo que pase del lugar del `+` se recorta: con la fila quieta nunca pasa.
    let end = (right - ADD).max(start);
    let (mut xs, mut widths, mut gone) = (Vec::new(), Vec::new(), Vec::new());
    for ((seat, &(w, share)), x) in seats.iter().zip(&row).zip(at) {
        let x = x.min(end);
        let w = w.min(end - FICHA_GAP * share - x).max(0.0);
        match seat {
            Seat::Tab(_) => {
                xs.push(x);
                widths.push(w);
            }
            Seat::Gone(g) => gone.push((g.text.to_owned(), x, w)),
        }
    }
    Layout {
        texts,
        marks: marks[..shown].to_vec(),
        widths,
        xs,
        gone,
        add_x: add_x.min(end),
        brand: (chrome.header.x + chrome.brand_x, brand_w),
    }
}

/// El px entero más grande entre `low` y `high` que cumple `fits`, que solo se cumple de cierto valor hacia abajo; si
/// ninguno, `low`.
fn largest(low: f32, high: f32, fits: impl Fn(f32) -> bool) -> f32 {
    if fits(high) {
        return high;
    }
    // `low` cumple o es el piso; `high` no cumple.
    let (mut low, mut high) = (low.floor(), high.floor());
    while high - low > 1.0 {
        let mid = ((low + high) / 2.0).floor();
        if fits(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

/// Los controles del encabezado, en px lógicos de la ventana: la marca, cada ficha (también la que se renombra) y
/// el `+`, a lo alto de la pastilla. Ahí un clic no arrastra la ventana (`frame::zone_at`).
pub fn controls(layout: &Layout, chrome: &Chrome) -> Vec<Rect> {
    let y = chrome.header.y + PILL_Y;
    let rect = |x: f32, w: f32| Rect { x, y, w, h: PILL_H };
    let (brand_x, brand_w) = layout.brand;
    std::iter::once(rect(brand_x, brand_w))
        .chain(
            layout
                .xs
                .iter()
                .zip(&layout.widths)
                .map(|(&x, &w)| rect(x, w)),
        )
        .chain(std::iter::once(rect(layout.add_x, ADD)))
        .collect()
}

pub struct HeaderState<'a> {
    /// La fila en este instante (`layout`).
    pub layout: &'a Layout,
    /// El panel con foco de cada pestaña, en su orden: la × cierra la pestaña de ese panel (`Message::CloseTab`).
    pub panes: &'a [PaneId],
    /// El estado de cada pestaña, en su orden: el más urgente de sus paneles (`urgent`), en la ranura izquierda.
    pub badges: &'a [Option<RunState>],
    /// El agente de cada pestaña, en su orden, si corre alguno (`App::agente_de`).
    pub agentes: &'a [Option<Agente>],
    /// El haz de cada ficha de la fila, en su orden, si va en una pastilla (`brillo::Anillos`).
    pub brillos: &'a [Option<Haz>],
    /// La ficha que se lleva con el mouse: va encima de las demás, que pasan por debajo.
    pub levantada: Option<usize>,
    /// La pestaña que se renombra y lo escrito hasta ahora.
    pub renaming: Option<(usize, &'a str)>,
    pub chrome: &'a Chrome,
    /// El x y el ancho de la forma de la activa, que va hacia ella (`motion::Slide`). `None` si está oculta.
    pub slide: Option<(f32, f32)>,
    /// El x, el ancho y el alfa del marco de la ficha que apuntas (`motion::Marco`). `None` si no se ve.
    pub marco: Option<(f32, f32, f32)>,
    /// El avance de la fuente de la interfaz (`font::ui_advance`).
    pub advance: f32,
    /// «Reducir movimiento»: la × de cada ficha y el «+» llegan a su estado en el primer cuadro.
    pub reducir: bool,
}

/// El encabezado: un `stack` del tamaño de `chrome.header` con la marca, las fichas y el `+`, cada uno en su x de
/// `state.layout`, y encima los aros del haz de las que trabajan (`brillo::Anillos`, cada uno en su lienzo) y la línea
/// de la marca. La forma de la activa va en la placa, que es parte de la terminal. Lo que dibuja no le pide prestado nada
/// a `state`: la fila se calcula en cada vista y no vive tanto como ella.
///
/// Una ficha va en tinta mientras la forma de la activa (`frame::Plate`) cubre su centro, también al deslizarse. Las
/// demás suben un escalón con lo que el marco cubre de ellas (`encendida`): su letra de `apagado` a `suave` y su ×
/// de `tenue` a `apagado`.
pub fn header<'a>(state: HeaderState<'_>) -> Element<'a, Message> {
    let chrome = state.chrome;
    let header = chrome.header;
    let geometry = state.layout;
    let (brand_x, brand_w) = geometry.brand;
    let at = |x: f32| Point::new(x - header.x, PILL_Y);
    let arriba = state
        .levantada
        .and_then(|r| Some((*geometry.xs.get(r)?, *geometry.widths.get(r)?)));
    let al_frente = |x: f32, w: f32| {
        let center = x + w / 2.0;
        state
            .slide
            .is_some_and(|(sx, sw)| sx <= center && center < sx + sw)
    };

    // El marco, bajo todas las fichas. Su lugar es fijo, vacío si no se ve: si entrara y saliera, las fichas se
    // correrían en el árbol de widgets y el campo del renombrado perdería su estado.
    let (marco_x, marco_w, marco_alfa) = state.marco.unwrap_or((header.x, 0.0, 0.0));
    let mut fichas: Vec<Element<'a, Message>> = vec![
        pin(container(space())
            .width(marco_w)
            .height(PILL_H)
            .style(move |_| container::Style {
                background: Some(Background::Color(fade(
                    look::tinta(),
                    FONDO_ENCIMA * marco_alfa,
                ))),
                border: Border {
                    radius: MARCO_RADIO.into(),
                    width: 0.0,
                    ..Border::default()
                },
                ..container::Style::default()
            }))
        .position(at(marco_x))
        .into(),
    ];
    for (i, ((label, &width), &x)) in geometry
        .texts
        .iter()
        .zip(&geometry.widths)
        .zip(&geometry.xs)
        .enumerate()
    {
        let renaming = state.renaming.filter(|(r, _)| *r == i).map(|(_, v)| v);
        let close = state.panes.get(i).copied();
        let badge = state.badges.get(i).copied().flatten();
        let new = geometry.marks.get(i).copied().unwrap_or(false);
        let es_la_levantada = state.levantada == Some(i);
        let frente = match state.levantada {
            Some(_) => es_la_levantada,
            None => al_frente(x, width),
        };
        let agente = state.agentes.get(i).copied().flatten();
        let e = encendida(state.marco, x, width);
        let (letra, tono_marca) = tonos(frente, e);
        let body = ficha_body(
            marca(agente, MARK, tono_marca),
            label,
            width,
            (letra, tono_marca),
            new,
            renaming,
            state.advance,
        );
        let cruz = if frente {
            look::tinta()
        } else {
            look::mezcla(look::tenue(), look::apagado(), e)
        };
        let cross = Tocable::new(
            container(
                text("×")
                    .font(UI_FONT)
                    .size(FICHA_SIZE)
                    .line_height(LineHeight::Absolute(FICHA_SIZE.into()))
                    .wrapping(Wrapping::None),
            )
            .center(SLOT),
            tocable::cruz(cruz),
        )
        .on_press(close.map(Message::CloseTab))
        .reducir(state.reducir);
        let ficha = ficha(i, body, width, Element::new(cross), badge, es_la_levantada);
        // Lo que la levantada tapa de esta no se dibuja: sus textos se leerían encimados.
        let (x0, x1) = match arriba {
            Some((lx, lw)) if !es_la_levantada => a_la_vista((x, x + width), (lx, lx + lw)),
            _ => (x, x + width),
        };
        let cortada = container(pin(ficha).x(x - x0))
            .width(x1 - x0)
            .height(PILL_H)
            .clip(true);
        fichas.push(pin(cortada).position(at(x0)).into());
    }
    fichas.push(pin(mas(state.reducir)).position(at(geometry.add_x)).into());
    // Las que se van, al final: las de las pestañas no cambian de lugar en el árbol de widgets y el campo del
    // renombrado conserva su estado.
    for (label, x, width) in &geometry.gone {
        let tono = tonos(al_frente(*x, *width), encendida(state.marco, *x, *width));
        let ficha = gone_ficha(label, *width, tono, state.advance);
        fichas.push(pin(ficha).position(at(*x)).into());
    }

    let items = pin(row![brand(brand_w, state.advance)]
        .height(PILL_H)
        .align_y(Center))
    .position(at(brand_x));

    // Cada aro en su lienzo, del tamaño de lo que se ve de su ficha más el px que el aro va por fuera: lo que la
    // levantada tapa de una ficha tampoco lleva aro. El lienzo lo recorta igual en wgpu y en tiny-skia.
    let anillos: Vec<Element<'a, Message>> = geometry
        .xs
        .iter()
        .zip(&geometry.widths)
        .zip(state.brillos)
        .enumerate()
        .filter_map(|(i, ((&x, &width), haz))| {
            let haz = (*haz)?;
            let (x0, x1) = match arriba {
                Some((lx, lw)) if state.levantada != Some(i) => {
                    a_la_vista((x, x + width), (lx, lx + lw))
                }
                _ => (x, x + width),
            };
            if x1 <= x0 {
                return None;
            }
            // Por el lado que tapa la levantada, el aro se corta en su orilla.
            let izquierda = if x0 == x { x0 - ARO_AFUERA } else { x0 };
            let derecha = if x1 == x + width { x1 + ARO_AFUERA } else { x1 };
            let r = Rectangle {
                x: x - izquierda,
                y: ARO_AFUERA,
                width,
                height: PILL_H,
            };
            Some(
                pin(canvas_widget(Anillos(vec![(r, haz)]))
                    .width(derecha - izquierda)
                    .height(PILL_H + 2.0 * ARO_AFUERA))
                .position(Point::new(izquierda - header.x, PILL_Y - ARO_AFUERA))
                .into(),
            )
        })
        .collect();
    let lines = Lines {
        brand_end: brand_x + brand_w - header.x,
    };
    // El tamaño va en el `stack` mismo: si no, lo toma de su primera capa, la marca, y las de encima (las
    // fichas, el `+` y la línea) quedan recortadas al final de ella.
    stack![
        items,
        stack(fichas).width(Fill).height(Fill),
        stack(anillos).width(Fill).height(Fill),
        canvas_widget(lines).width(Fill).height(Fill),
    ]
    .width(header.w)
    .height(header.h)
    .into()
}

/// Lo que se ve de una ficha que va de `ficha.0` a `ficha.1` con otra encima, en `tapa`: el lado que queda más grande.
fn a_la_vista(ficha: (f32, f32), tapa: (f32, f32)) -> (f32, f32) {
    if tapa.1 <= ficha.0 || ficha.1 <= tapa.0 {
        return ficha;
    }
    let (izquierda, derecha) = (tapa.0 - ficha.0, ficha.1 - tapa.1);
    if izquierda >= derecha {
        (ficha.0, ficha.0 + izquierda.max(0.0))
    } else {
        (tapa.1, ficha.1)
    }
}

/// El bloque de marca: el samurái y «TSUBA», en la línea de las fichas.
fn brand<'a>(width: f32, advance: f32) -> Element<'a, Message> {
    container(
        row![
            canvas_widget(Samurai).width(SAMURAI).height(SAMURAI),
            text(BRAND)
                .font(UI_FONT)
                .size(UI_SIZE)
                .wrapping(Wrapping::None)
                .color(look::tinta())
                .width(text_width(BRAND.len(), advance)),
        ]
        .spacing(BRAND_GAP)
        .align_y(Center),
    )
    .padding(Padding {
        right: BRAND_PAD,
        ..Padding::ZERO
    })
    .width(width)
    .height(PILL_H)
    .align_y(Center)
    .into()
}

/// El estado más urgente de una pestaña entre los de sus paneles: `blocked` > `error` > `working` > `done`. `idle`,
/// o ninguno, no se marca.
pub fn urgent(states: impl IntoIterator<Item = RunState>) -> Option<RunState> {
    let rank = |s: &RunState| match s {
        RunState::Idle => 0,
        RunState::Done => 1,
        RunState::Working => 2,
        RunState::Error => 3,
        RunState::Blocked => 4,
    };
    states
        .into_iter()
        .filter(|s| *s != RunState::Idle)
        .max_by_key(rank)
}

/// El color de la marca de un estado, en las fichas, el riel, el cajón y la barra de abajo. `idle`, o ninguno, no lleva.
pub fn state_color(state: Option<RunState>) -> Option<Color> {
    match state? {
        RunState::Working => Some(look::trabajando()),
        RunState::Done => Some(look::verde()),
        RunState::Blocked => Some(look::ambar()),
        RunState::Error => Some(look::peligro()),
        RunState::Idle => None,
    }
}

/// El punto de 6 px de un estado (boceto `.st`): `working` en `look::trabajando` y `done` en verde, rellenos; `blocked`
/// en ámbar y `error` en `look::peligro`, en contorno de 1 px. `idle`, o ninguno, no dibuja nada y ocupa su lugar.
pub fn state_dot<'a>(state: Option<RunState>) -> Element<'a, Message> {
    faded_dot(state, 1.0)
}

/// `state_dot` fundido con `alpha`, para una capa que entra o se va (el cajón).
pub fn faded_dot<'a>(state: Option<RunState>, alpha: f32) -> Element<'a, Message> {
    let color = state_color(state).map(|c| fade(c, alpha));
    let (fill, edge) = match state {
        Some(RunState::Working | RunState::Done) => (color, None),
        _ => (None, color),
    };
    container(space())
        .width(STATE_DOT)
        .height(STATE_DOT)
        .style(move |_| container::Style {
            background: fill.map(Background::Color),
            border: edge.map_or_else(Border::default, |color| Border {
                color,
                width: 1.0,
                radius: 0.0.into(),
            }),
            ..container::Style::default()
        })
        .into()
}

/// Los tonos de una ficha: el de su texto y el de su marca. En la activa (`al_frente`), tinta y `look::apagado`; en las
/// demás, el texto va de `look::apagado` a `look::suave` con lo que el marco la `enciende` (`encendida`), y la marca en
/// `look::tenue`.
fn tonos(al_frente: bool, enciende: f32) -> (Color, Color) {
    if al_frente {
        (look::tinta(), look::apagado())
    } else {
        (
            look::mezcla(look::apagado(), look::suave(), enciende),
            look::tenue(),
        )
    }
}

/// Lo que el marco `(x, w, alfa)` cubre de la ficha `(x, w)`, por su alfa: de 0 a 1.
pub fn encendida(marco: Option<(f32, f32, f32)>, x: f32, w: f32) -> f32 {
    let Some((mx, mw, alfa)) = marco else {
        return 0.0;
    };
    if w <= 0.0 {
        return 0.0;
    }
    let cubre = ((mx + mw).min(x + w) - mx.max(x)).max(0.0);
    (cubre / w).min(1.0) * alfa
}

/// La x de la ranura de la × de una ficha en `x` de ancho `w`: la última, antes del margen. Mide `SLOT`.
pub(crate) fn ranura_de_la_cruz(x: f32, w: f32) -> f32 {
    x + w - FICHA_PAD - SLOT
}

/// Si `p`, en px lógicos de la ventana, cae en la ranura de la × de la ficha `r` de `layout`: el cuadro de `SLOT` al
/// centro de su alto, donde la × recibe el clic.
pub fn sobre_la_cruz(layout: &Layout, r: usize, p: Point, chrome: &Chrome) -> bool {
    let (Some(&x), Some(&w)) = (layout.xs.get(r), layout.widths.get(r)) else {
        return false;
    };
    let x0 = ranura_de_la_cruz(x, w);
    let y0 = chrome.header.y + PILL_Y + (PILL_H - SLOT) / 2.0;
    (x0..x0 + SLOT).contains(&p.x) && (y0..y0 + SLOT).contains(&p.y)
}

/// Lo de en medio de una ficha de ancho `width`: el campo del renombrado, o la `marca` y el texto, con la
/// marca «NUEVO» detrás si lleva `new`. El texto y el campo van en los `tonos` de la ficha. `advance` es el de la fuente
/// de la interfaz.
fn ficha_body<'a>(
    marca: Element<'a, Message>,
    label: &str,
    width: f32,
    (ink, faint): (Color, Color),
    new: bool,
    renaming: Option<&str>,
    advance: f32,
) -> Element<'a, Message> {
    match renaming {
        Some(value) => text_input("nombre", value)
            .id(RENAME)
            .on_input(Message::RenameInput)
            .on_paste(Message::RenamePaste)
            .on_submit(Message::RenameDone)
            .font(UI_FONT)
            .size(FICHA_SIZE)
            .padding(0)
            .width(RENAME_W)
            .style(move |_, _| text_input::Style {
                background: Background::Color(Color::TRANSPARENT),
                border: Border::default(),
                icon: faint,
                placeholder: faint,
                value: look::tinta(),
                selection: look::oxido(),
            })
            .into(),
        None => {
            let room = width - AROUND - LEAD;
            let label = if new {
                row![
                    label_text(label, room - new_extra(advance), ink),
                    new_mark()
                ]
                .spacing(SLOT_GAP)
                .align_y(Center)
                .into()
            } else {
                label_text(label, room, ink)
            };
            row![marca, label].spacing(MARK_GAP).align_y(Center).into()
        }
    }
}

/// Una ficha: la ranura del estado con el punto de `badge`, lo de en medio (`ficha_body`) y la × (`cross`), que se
/// queda con el clic que le cae: cierra al soltarla y no elige la ficha. Mientras nace mide menos que su contenido: lo
/// que no cabe se corta a la derecha.
fn ficha<'a>(
    i: usize,
    body: Element<'a, Message>,
    width: f32,
    cross: Element<'a, Message>,
    badge: Option<RunState>,
    levantada: bool,
) -> Element<'a, Message> {
    mouse_area(
        container(
            row![container(state_dot(badge)).center(SLOT), body, cross]
                .spacing(SLOT_GAP)
                .align_y(Center),
        )
        .padding([0.0, FICHA_PAD])
        .width(width)
        .height(PILL_H)
        .align_y(Center)
        .clip(true),
    )
    .on_press(Message::SelectTab(i))
    .on_double_click(Message::RenombrarFicha(i))
    .on_enter(Message::HoverTab(i))
    .on_exit(Message::LeaveTab(i))
    .interaction(if levantada {
        mouse::Interaction::Grabbing
    } else {
        mouse::Interaction::Pointer
    })
    .into()
}

/// La marca «NUEVO» (boceto `.tab .new`): `look::negro` sobre la tinta.
fn new_mark<'a>() -> Element<'a, Message> {
    container(
        text(NEW)
            .font(UI_FONT)
            .size(NEW_SIZE)
            .line_height(LineHeight::Absolute(NEW_SIZE.into()))
            .wrapping(Wrapping::None)
            .color(look::negro()),
    )
    .padding([NEW_PAD_Y, NEW_PAD_X])
    .style(|_| container::Style::default().background(look::tinta()))
    .into()
}

/// Una ficha que se va, en los `tonos` que le tocan como a cualquiera (los de la activa si su forma la cubre; si no, con
/// lo que el marco la enciende), sin × y sin `mouse_area`, porque ya no es de ninguna pestaña.
fn gone_ficha<'a>(
    label: &str,
    width: f32,
    tonos: (Color, Color),
    advance: f32,
) -> Element<'a, Message> {
    container(
        row![
            space().width(SLOT).height(SLOT),
            ficha_body(
                space().width(MARK).into(),
                label,
                width,
                tonos,
                false,
                None,
                advance
            )
        ]
        .spacing(SLOT_GAP)
        .align_y(Center),
    )
    .padding([0.0, FICHA_PAD])
    .width(width)
    .height(PILL_H)
    .align_y(Center)
    .clip(true)
    .into()
}

/// El texto de una ficha en `room` px, cortado a ellos.
fn label_text<'a>(label: &str, room: f32, color: Color) -> Element<'a, Message> {
    container(
        text(label.to_owned())
            .font(UI_FONT)
            .size(FICHA_SIZE)
            .wrapping(Wrapping::None)
            .color(color),
    )
    .width(room.max(0.0))
    .clip(true)
    .into()
}

/// La línea vertical que cierra la marca, en px del encabezado, a medio px de un px entero: se ve nítida a escala 1 y
/// 2. No hay línea base: el tono separa el encabezado de la terminal (`frame::Plate`).
struct Lines {
    /// Donde termina el bloque de marca.
    brand_end: f32,
}

impl canvas::Program<Message> for Lines {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let soft = Stroke::default()
            .with_width(1.0)
            .with_color(look::linea_suave());
        let x = self.brand_end - 0.5;
        frame.stroke(
            &Path::line(
                Point::new(x, PILL_Y + BRAND_LINE_INSET),
                Point::new(x, PILL_Y + PILL_H - BRAND_LINE_INSET),
            ),
            soft,
        );
        vec![frame.into_geometry()]
    }
}

/// El samurái de la marca, en los colores del tema.
struct Samurai;

impl canvas::Program<Message> for Samurai {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let k = bounds.width / 100.0;
        let mitades = [|x: f32| x, |x: f32| 100.0 - x];
        for de in mitades {
            frame.fill(
                &Path::new(|b| trazo(b, MASCARA, |x, y| Point::new(de(x) * k, y * k))),
                canvas::Fill {
                    rule: canvas::fill::Rule::EvenOdd,
                    ..look::acento().into()
                },
            );
            for d in TINTA {
                let pieza = Path::new(|b| trazo(b, d, |x, y| Point::new(de(x) * k, y * k)));
                frame.fill(&pieza, look::tinta());
            }
        }
        vec![frame.into_geometry()]
    }
}

/// Agrega a `b` el trazo de SVG `d`, con cada punto donde diga `en`. Solo entiende `M`, `L`, `Q`, `C` y `Z`, absolutos y
/// con todo separado por espacios: es para los trazos de este archivo.
fn trazo(b: &mut canvas::path::Builder, d: &str, en: impl Fn(f32, f32) -> Point) {
    let mut piezas = d.split_whitespace();
    while let Some(orden) = piezas.next() {
        let mut punto = || {
            let mut n = || {
                piezas
                    .next()
                    .and_then(|n| n.parse().ok())
                    .expect("un número")
            };
            en(n(), n())
        };
        match orden {
            "M" => b.move_to(punto()),
            "L" => b.line_to(punto()),
            "Q" => b.quadratic_curve_to(punto(), punto()),
            "C" => b.bezier_curve_to(punto(), punto(), punto()),
            "Z" => b.close(),
            otra => unreachable!("{otra}"),
        }
    }
}

/// El «+», que abre una pestaña: un texto en la letra de la × de las fichas, que se mueve como ella (`tocable::cruz`, D5):
/// sin caja, en `tenue` en reposo, en tinta encima, con tiempo, y en `suave` y encogido al presionarlo.
fn mas<'a>(reducir: bool) -> Element<'a, Message> {
    let mas = container(
        text("+")
            .font(UI_FONT)
            .size(FICHA_SIZE)
            .line_height(LineHeight::Absolute(FICHA_SIZE.into()))
            .wrapping(Wrapping::None),
    )
    .center_x(ADD)
    .center_y(PILL_H);
    Element::new(
        Tocable::new(mas, tocable::cruz(look::tenue()))
            .on_press(Some(Message::NewTab))
            .reducir(reducir),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use iced::Size;
    use iced::advanced::widget::Tree;
    use proptest::prelude::*;

    use super::*;
    use crate::bindings::Os;
    use crate::chrome::BAR;
    use crate::look::tests::poner;
    use crate::look::{AMBER, DIM, GREEN, INK, MUTED, NEGRO, RUST, SOFT_INK};
    use crate::tema::tests::tema;

    const EPS: f32 = 1e-4;

    #[test]
    fn ficha_width_is_symmetric() {
        let (text, width) = ficha_width("HTOP", 7.0);
        assert_eq!(text, "HTOP");
        // A 12 px el avance es 7 × 12 / 11.5: «HTOP» mide 30 px, redondeado hacia arriba; la marca, 14, y entre ella y
        // el nombre van 5.
        assert_eq!(width, 2.0 * (11.0 + 14.0 + 7.0) + 14.0 + 5.0 + 30.0);
        // El mismo aire a cada lado: margen, ranura y separación.
        assert_eq!(AROUND / 2.0, FICHA_PAD + SLOT + SLOT_GAP);
        // La marca cuenta en el ancho aunque no haya nombre.
        assert_eq!(ficha_width("", 7.0).1, AROUND + LEAD);
    }

    #[test]
    fn ficha_width_caps_with_ellipsis() {
        let (text, width) = ficha_width(&"A".repeat(60), 7.0);
        assert_eq!(width, FICHA_MAX);
        assert!(text.ends_with('…'), "{text}");
        // Lo que se ve cabe en la ficha: 240 − 64 − 20 = 156 px, 21 celdas de 7.3 px; la última es «…».
        assert_eq!(cells(&text), 21, "{text}");
        assert!(text_width(cells(&text), ficha_advance(7.0)) <= FICHA_MAX - AROUND - LEAD);
    }

    #[test]
    fn ficha_width_counts_wide_chars() {
        let advance = 7.0;
        let text_w = |label: &str| ficha_width(label, advance).1 - AROUND - LEAD;
        let cells_w = |cells: usize| text_width(cells, ficha_advance(advance));
        assert_eq!(text_w("界界界"), cells_w(6));
        assert_eq!(text_w("👨\u{200d}👩\u{200d}👧"), cells_w(2));
        // Una fila larga de emoji de familia: se corta entre clusters y la ficha no pasa del tope.
        let family = "👨\u{200d}👩\u{200d}👧";
        let long = family.repeat(40);
        let (text, width) = ficha_width(&long, advance);
        assert!(width <= FICHA_MAX, "{width}");
        let kept = text.strip_suffix('…').expect("termina en «…»");
        assert!(!kept.is_empty());
        assert!(kept.graphemes(true).all(|g| g == family), "{kept:?}");
        // Lo mismo con CJK: caben 21 celdas y «…» usa una, así que entran diez caracteres anchos; el undécimo
        // pediría dos celdas más.
        let (text, width) = ficha_width(&"界".repeat(40), advance);
        assert_eq!(width, FICHA_MAX);
        assert_eq!(text, format!("{}…", "界".repeat(10)));
    }

    #[test]
    fn ficha_xs_leave_the_gap() {
        assert_eq!(
            ficha_xs(&[(100.0, 1.0), (80.0, 1.0)], 200.0),
            vec![200.0, 302.0]
        );
        assert!(ficha_xs(&[], 200.0).is_empty());
        // A la mitad, una ficha ocupa la mitad de su ancho y de la separación; en 0, nada.
        assert_eq!(
            ficha_xs(&[(50.0, 0.5), (0.0, 0.0), (80.0, 1.0)], 200.0),
            vec![200.0, 251.0, 251.0]
        );
    }

    #[test]
    fn growing_fichas_never_jump() {
        let chrome = chrome(Os::Mac);
        let advance = 7.0;
        let still = Growth::default();
        let three = ["A".to_owned(), "BB".to_owned(), "CCC".to_owned()];
        let whole = layout(&three, &[], None, &chrome, advance, &still);

        // La que nace, en 0, no ocupa nada: el `+` está donde estaba sin ella; entera, todo queda como quieto.
        let two = layout(&three[..2], &[], None, &chrome, advance, &still);
        let born = |share: f32| Growth {
            born: vec![1.0, 1.0, share],
            ..Growth::default()
        };
        let newborn = layout(&three, &[], None, &chrome, advance, &born(0.0));
        assert_eq!(newborn.widths[2], 0.0);
        assert_eq!(newborn.xs[..2], two.xs[..]);
        assert_eq!(newborn.add_x, two.add_x);
        assert_eq!(
            layout(&three, &[], None, &chrome, advance, &born(1.0)),
            whole
        );

        // La que se va, entera y en su lugar, deja todo donde estaba; en 0, como si ya no estuviera.
        let rest = ["A".to_owned(), "CCC".to_owned()];
        let (text, width) = ficha_width("BB", advance);
        let leaving = |share: f32| Growth {
            leaving: vec![Gone {
                slot: 1,
                text: &text,
                width: width * share,
                share,
            }],
            ..Growth::default()
        };
        let just_closed = layout(&rest, &[], None, &chrome, advance, &leaving(1.0));
        assert_eq!(just_closed.xs, vec![whole.xs[0], whole.xs[2]]);
        assert_eq!(just_closed.add_x, whole.add_x);
        assert_eq!(just_closed.gone, vec![(text.clone(), whole.xs[1], width)]);
        let gone = layout(&rest, &[], None, &chrome, advance, &leaving(0.0));
        let settled = layout(&rest, &[], None, &chrome, advance, &still);
        assert_eq!(gone.xs, settled.xs);
        assert_eq!(gone.add_x, settled.add_x);
        // A medio camino, la de su derecha va entre las dos.
        let half = layout(&rest, &[], None, &chrome, advance, &leaving(0.5));
        assert!(half.xs[1] > settled.xs[1] && half.xs[1] < whole.xs[2]);
        // Ni la que se va ni las que nacen son controles: solo la marca, las pestañas y el `+`.
        assert_eq!(controls(&half, &chrome).len(), 1 + rest.len() + 1);

        // Una que se va tras la última pestaña queda antes del `+`.
        let after = Growth {
            leaving: vec![Gone {
                slot: 9,
                text: &text,
                width,
                share: 1.0,
            }],
            ..Growth::default()
        };
        let tail = layout(&three[..2], &[], None, &chrome, advance, &after);
        assert_eq!(tail.gone[0].1, whole.xs[2]);
        assert_eq!(tail.add_x, whole.xs[2] + width + FICHA_GAP);
    }

    fn chrome(os: Os) -> Chrome {
        Chrome::new(Size::new(1200.0, 800.0), os)
    }

    #[test]
    fn controls_cover_brand_fichas_and_plus() {
        let advance = 7.0;
        let labels = ["TSUBA".to_owned(), "界界界".to_owned(), "~".to_owned()];
        for os in [Os::Mac, Os::Linux] {
            let chrome = chrome(os);
            let layout = layout(&labels, &[], None, &chrome, advance, &Growth::default());
            let rects = controls(&layout, &chrome);
            assert_eq!(rects.len(), 1 + labels.len() + 1);
            // La marca empieza en `brand_x`.
            assert_eq!(rects[0].x, chrome.brand_x);
            // Cada ficha, con su ancho por celdas: los CJK cuentan dos.
            for (r, label) in rects[1..=labels.len()].iter().zip(&labels) {
                let (_, w) = ficha_width(label, advance);
                assert_eq!(r.w, w, "{label}");
                assert_eq!((r.y, r.h), (PILL_Y, PILL_H));
            }
            assert_eq!(
                rects[2].w,
                AROUND + LEAD + text_width(6, ficha_advance(advance))
            );
            // Ninguno se encima con el siguiente, y el `+` va al final.
            for pair in rects.windows(2) {
                assert!(pair[0].x + pair[0].w <= pair[1].x, "{pair:?}");
            }
            assert_eq!(rects.last().unwrap().x, layout.add_x);
            assert_eq!(rects.last().unwrap().w, ADD);
        }
    }

    #[test]
    fn the_plus_lights_with_time() {
        use std::time::Instant;

        use crate::look::MEDIO;
        use crate::tema::Tema;
        use crate::tocable::tests::{Viva, mano};

        crate::palette::tests::space_mono();
        let _hueso = poner(Tema::hueso());
        let size = Size::new(ADD, PILL_H);
        let centro = Point::new(ADD / 2.0, PILL_H / 2.0);
        let mut v = Viva::de(mas(false), size);
        let t0 = Instant::now();
        let [reposo, medio, lit] = v.llega(centro, t0);
        assert_eq!(
            mano(&v, mouse::Cursor::Available(centro)),
            mouse::Interaction::Pointer
        );
        // La letra es lo más claro: en `tenue` en reposo, como la × de las fichas, y en tinta al llegar; a medio `MEDIO`,
        // entre las dos.
        let letra = |p: &[u8]| {
            p.chunks(4)
                .map(|c| [c[0], c[1], c[2]])
                .max_by_key(|c| c.iter().map(|&x| u32::from(x)).sum::<u32>())
                .expect("hay px")
        };
        let luz = |c: [u8; 3]| c.iter().map(|&x| u32::from(x)).sum::<u32>();
        let (q, m, l) = (letra(&reposo), letra(&medio), letra(&lit));
        assert!(luz(q) < luz(m) && luz(m) < luz(l), "{q:?} {m:?} {l:?}");
        // El trazo del «+» no cubre entero ningún px: queda en algo más del 90 % de su color.
        let cerca = |p: [u8; 3], c: Color| {
            let [r, g, b, _] = c.into_rgba8();
            let k = luz(p) as f32 / luz([r, g, b]) as f32;
            (0.9..=1.0).contains(&k)
        };
        assert!(cerca(q, look::tenue()), "{q:?}");
        assert!(cerca(l, look::tinta()), "{l:?}");
        // Sin caja, como la ×: a su orilla izquierda, lejos de la letra y de las esquinas, sigue negro encima y
        // presionado (aun encogido, ese px cae dentro).
        let esquina = |p: &[u8]| px(p, size.width, 2.0, PILL_H / 2.0);
        assert!(is(esquina(&lit), Color::BLACK), "{:?}", esquina(&lit));
        // Asentado, no pide cuadros; un clic abre una pestaña al soltar.
        assert_eq!(
            v.cuadro(t0 + MEDIO, mouse::Cursor::Available(centro)).0,
            iced::window::RedrawRequest::Wait
        );
        let apretado = v.aprieta(centro, t0 + MEDIO * 2);
        assert!(
            is(esquina(&apretado), Color::BLACK),
            "{:?}",
            esquina(&apretado)
        );
        v.raton(
            mouse::Event::ButtonReleased(mouse::Button::Left),
            mouse::Cursor::Available(centro),
        );
        assert!(
            v.mensajes.iter().any(|m| matches!(m, Message::NewTab)),
            "{:?}",
            v.mensajes
        );
    }

    /// Donde termina lo que puede ocupar la fila: el borde derecho del encabezado menos su margen.
    fn right(chrome: &Chrome) -> f32 {
        chrome.header.x + chrome.header.w - INSET
    }

    /// Un encabezado cuya fila, del final de la marca al borde menos `INSET`, mide `room`.
    fn room_for(room: f32) -> Chrome {
        let start = layout(&[], &[], None, &chrome(Os::Linux), 7.0, &Growth::default()).add_x;
        Chrome::new(Size::new(start + room + INSET, 800.0), Os::Linux)
    }

    fn still(labels: &[String], chrome: &Chrome) -> Layout {
        layout(labels, &[], None, chrome, 7.0, &Growth::default())
    }

    #[test]
    fn fichas_shrink_to_a_common_cap() {
        // Enteras miden 92 + 240 + 240 más tres separaciones y el `+`: 618 px que no caben en 500.
        let labels = ["~".to_owned(), "A".repeat(30), "B".repeat(40)];
        let chrome = room_for(500.0);
        let row = still(&labels, &chrome);
        assert_eq!(row.xs.len(), 3, "caben todas");
        // La corta conserva su ancho y su texto; las largas bajan al mismo tope, con «…».
        assert_eq!(row.widths[0], ficha_width("~", 7.0).1);
        assert_eq!(row.texts[0], "~");
        assert_eq!(row.widths[1], row.widths[2]);
        assert!(row.widths[1] < FICHA_MAX && row.widths[1] >= ficha_min(7.0));
        for i in 1..3 {
            assert!(row.texts[i].ends_with('…'), "{}", row.texts[i]);
            let room = row.widths[i] - AROUND - LEAD;
            assert!(text_width(cells(&row.texts[i]), ficha_advance(7.0)) <= room);
        }
        // Todo cabe, y el tope es el más grande: un px más en cada larga ya no cabría.
        let end = row.add_x + ADD;
        assert!(end <= right(&chrome), "{end}");
        assert!(end + 2.0 > right(&chrome), "sobra {}", right(&chrome) - end);
        assert_eq!(row.xs[1], row.xs[0] + row.widths[0] + FICHA_GAP);
    }

    #[test]
    fn fichas_never_go_below_the_minimum() {
        let min = ficha_min(7.0);
        let labels: Vec<String> = (0..30)
            .map(|i| {
                if i % 3 == 0 {
                    "~".to_owned()
                } else {
                    format!("PESTAÑA LARGA {i}")
                }
            })
            .collect();
        let chrome = chrome(Os::Mac);
        let row = still(&labels, &chrome);
        assert!(row.xs.len() < labels.len(), "no caben todas");
        for (label, &w) in labels.iter().zip(&row.widths) {
            let natural = ficha_width(label, 7.0).1;
            assert!(w >= min.min(natural), "{label}: {w}");
        }
    }

    #[test]
    fn overflow_hides_whole_fichas_from_the_right() {
        let min = ficha_min(7.0);
        let labels: Vec<String> = (0..40).map(|i| format!("PESTAÑA {i}")).collect();
        let chrome = chrome(Os::Mac);
        let row = still(&labels, &chrome);
        let shown = row.xs.len();
        assert!(shown > 0 && shown < labels.len(), "{shown}");
        assert_eq!((row.widths.len(), row.texts.len()), (shown, shown));
        // Las que se ven son las primeras, enteras y en un mismo tope desde el mínimo: lo que sobra de la que no cupo
        // se reparte entre ellas, menos de una ficha mínima.
        let cap = row.widths[0];
        assert!(
            cap >= min && (cap - min) * (shown as f32) < min + FICHA_GAP,
            "{cap}"
        );
        for (i, (&w, text)) in row.widths.iter().zip(&row.texts).enumerate() {
            assert_eq!(w, cap);
            assert!(
                text.starts_with("PES") && text.ends_with('…'),
                "{i}: {text}"
            );
        }
        // El `+` va tras la última que se ve y queda dentro del encabezado; otra ficha en el mínimo ya no cabría.
        assert_eq!(row.add_x, row.xs[shown - 1] + cap + FICHA_GAP);
        assert!(row.add_x + ADD <= right(&chrome));
        let at_min = row.xs[0] + (min + FICHA_GAP) * (shown as f32 + 1.0);
        assert!(at_min + ADD > right(&chrome));
        // Las ocultas no son controles: la marca, las que se ven y el `+`.
        let rects = controls(&row, &chrome);
        assert_eq!(rects.len(), 1 + shown + 1);
        assert_eq!(rects.last().unwrap().x, row.add_x);
    }

    #[test]
    fn wide_labels_shrink_by_cells() {
        let min = ficha_min(7.0);
        let family = "👨\u{200d}👩\u{200d}👧";
        // En el mínimo caben 4 celdas: un CJK o un emoji (2) y «…» (1); el segundo ya no entra.
        assert_eq!(
            ficha_cut(&"界".repeat(4), 7.0, min),
            ("界…".to_owned(), min)
        );
        assert_eq!(
            ficha_cut(&family.repeat(4), 7.0, min),
            (format!("{family}…"), min)
        );
        // Cortas que caben quedan enteras.
        assert_eq!(ficha_cut("界", 7.0, min).0, "界");

        // En la fila apretada: cada ficha corta su texto por celdas, sin partir clusters.
        let labels: Vec<String> = (0..30)
            .map(|i| {
                if i % 2 == 0 {
                    "界".repeat(20)
                } else {
                    family.repeat(20)
                }
            })
            .collect();
        let chrome = room_for(1000.0);
        let row = still(&labels, &chrome);
        assert!(row.xs.len() < labels.len());
        for (i, (text, &w)) in row.texts.iter().zip(&row.widths).enumerate() {
            let kept = text.strip_suffix('…').expect("termina en «…»");
            let unit = if i % 2 == 0 { "界" } else { family };
            assert!(
                !kept.is_empty() && kept.graphemes(true).all(|g| g == unit),
                "{text:?}"
            );
            assert!(
                text_width(cells(text), ficha_advance(7.0)) <= w - AROUND - LEAD,
                "{text:?} en {w}"
            );
        }
    }

    proptest! {
        #[test]
        fn the_row_never_passes_the_right_edge(
            labels in prop::collection::vec(
                prop::collection::vec(
                    prop::sample::select(vec!["~", "NVIM", "界", "👨\u{200d}👩\u{200d}👧", "a", " "]),
                    0..30,
                ).prop_map(|parts| parts.concat()),
                0..60,
            ),
            width in 0f32..4000.,
            mac in any::<bool>(),
            renaming in any::<prop::sample::Index>(),
            rename in any::<bool>(),
            born in prop::collection::vec(0f32..=1.0, 0..60),
            leaving in prop::collection::vec((0usize..70, 0f32..=FICHA_MAX, 0f32..=1.0), 0..4),
        ) {
            let os = if mac { Os::Mac } else { Os::Linux };
            let chrome = Chrome::new(Size::new(width, 800.0), os);
            let renaming = (rename && !labels.is_empty()).then(|| renaming.index(labels.len()));
            let mut leaving = leaving;
            leaving.sort_by_key(|&(slot, _, _)| slot);
            let leaving = leaving
                .into_iter()
                .map(|(slot, width, share)| Gone { slot, text: "x", width, share })
                .collect();
            let growth = Growth { born, leaving };
            let row = layout(&labels, &[], renaming, &chrome, 7.0, &growth);
            let still = layout(&labels, &[], renaming, &chrome, 7.0, &Growth::default());
            let right = right(&chrome);
            let start = layout(&[], &[], None, &chrome, 7.0, &Growth::default()).add_x;
            prop_assert!(row.xs.len() <= labels.len());
            prop_assert_eq!(row.widths.len(), row.xs.len());
            prop_assert_eq!(row.texts.len(), row.xs.len());
            // Las que se ven en este instante son las de la fila quieta.
            prop_assert_eq!(row.xs.len(), still.xs.len());
            // Ninguna, ni de las que se van, se encima con la siguiente ni pasa del borde, y la última deja su lugar
            // al `+`.
            let mut drawn: Vec<(f32, f32)> = row.xs.iter().copied().zip(row.widths.iter().copied())
                .chain(row.gone.iter().map(|&(_, x, w)| (x, w)))
                .collect();
            drawn.sort_by(|a, b| a.0.total_cmp(&b.0));
            // En una ventana sin lugar ni para el `+`, todo empieza tras la marca, ya pasado el borde: sin ancho.
            let room = start + ADD <= right;
            let mut end = start;
            for (x, w) in drawn {
                prop_assert!(w >= 0.0, "{w}");
                prop_assert!(x >= end - EPS, "{x} antes de {end}");
                if room {
                    prop_assert!(x + w <= right + EPS, "{x} + {w} pasa de {right}");
                } else {
                    prop_assert_eq!(w, 0.0);
                }
                end = x + w;
            }
            prop_assert!(row.add_x >= end - EPS);
            // El `+` queda dentro cada vez que hay lugar para él.
            if room {
                prop_assert!(row.add_x + ADD <= right + EPS, "+ en {} pasa de {right}", row.add_x);
            }
        }
    }

    #[test]
    fn a_growing_ficha_is_capped() {
        // Tres largas en 500 px: van al tope; la que nace mide su parte del tope, no de su ancho entero.
        let labels = ["A".repeat(30), "B".repeat(30), "C".repeat(30)];
        let chrome = room_for(500.0);
        let growth = Growth {
            born: vec![1.0, 1.0, 0.5],
            ..Growth::default()
        };
        let row = layout(&labels, &[], None, &chrome, 7.0, &growth);
        let cap = row.widths[0];
        assert!(cap < FICHA_MAX && row.widths[1] == cap, "{:?}", row.widths);
        assert_eq!(row.widths[2], cap * 0.5);
        // Mientras nace, las demás todavía no bajan al tope de la fila quieta.
        assert!(cap > still(&labels, &chrome).widths[0]);
    }

    #[test]
    fn a_ficha_born_hidden_moves_nothing() {
        // Nueve largas caben con un tope mayor que el mínimo; diez no caben ni en el mínimo.
        let labels: Vec<String> = (0..10).map(|i| format!("PESTAÑA LARGA {i}")).collect();
        let nine = &labels[..9];
        let min = ficha_min(7.0);
        let room = 9.0 * (min + FICHA_GAP) + min / 2.0 + ADD;
        let chrome = room_for(room);
        let before = still(nine, &chrome);
        assert_eq!(before.xs.len(), 9);
        assert!(before.widths[0] > min);
        // La décima nace: en ningún instante se ve, ni las otras se mueven.
        for share in [0.0, 0.3, 0.7, 1.0] {
            let mut born = vec![1.0; 9];
            born.push(share);
            let row = layout(
                &labels,
                &[],
                None,
                &chrome,
                7.0,
                &Growth {
                    born,
                    ..Growth::default()
                },
            );
            assert_eq!(row, before, "en {share}");
        }
    }

    #[test]
    fn a_revealed_ficha_is_drawn_from_the_start() {
        let labels: Vec<String> = (0..40).map(|i| format!("PESTAÑA {i}")).collect();
        let chrome = chrome(Os::Mac);
        let before = still(&labels, &chrome);
        let shown = before.xs.len();
        let last = shown - 1;
        // Se cierra la última que se ve: la primera oculta ocupa su lugar. Mientras una se encoge, la otra nace con
        // la misma curva (`App::close`).
        let mut rest = labels.clone();
        rest.remove(last);
        let after = still(&rest, &chrome);
        assert_eq!(after.xs.len(), shown, "se ve una que estaba oculta");
        let cap = after.widths[0];
        let text = before.texts[last].clone();
        for e in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let mut born = vec![1.0; rest.len()];
            born[last] = e;
            let growth = Growth {
                born,
                leaving: vec![Gone {
                    slot: last,
                    text: &text,
                    width: before.widths[last] * (1.0 - e),
                    share: 1.0 - e,
                }],
            };
            let row = layout(&rest, &[], None, &chrome, 7.0, &growth);
            // La que aparece se dibuja desde el principio, donde va la pastilla; las demás no se mueven.
            assert_eq!(row.xs.len(), shown, "en {e}");
            assert_eq!(
                row.xs[last],
                after.xs[last] + before.widths[last] * (1.0 - e) + FICHA_GAP * (1.0 - e)
            );
            assert_eq!(row.widths[last], cap * e, "en {e}");
            assert!(
                row.widths[..last].iter().all(|&w| w == cap),
                "en {e}: {:?}",
                row.widths
            );
            assert_eq!(row.add_x, after.add_x, "el `+` no se mueve en {e}");
        }
    }

    #[test]
    fn the_brand_draws_the_samurai_in_the_theme_colors() {
        for nombre in ["timbre", "aztlan"] {
            let t = crate::tema::tests::tema(nombre);
            let _hueso = crate::look::tests::poner(t);
            let size = Size::new(120.0, PILL_H);
            let marca = container(brand(size.width, 7.0))
                .style(move |_| container::Style::default().background(t.superficie));
            let pixels = render(marca.into(), size);
            let y0 = (PILL_H - SAMURAI) / 2.0;
            // En fracciones del cuadro de 100, hacia los dos lados.
            let en = |x: f32, y: f32| {
                let at = |x: f32| px(&pixels, size.width, x * 0.24, y0 + y * 0.24);
                [at(x), at(100.0 - x)]
            };
            let es = |de: [[u8; 3]; 2], color: Color| de.iter().all(|&p| is(p, color));
            // Los cuernos y el casco, en tinta; la frente de la máscara, en el acento; la boca, un hueco.
            assert!(es(en(31.0, 23.0), t.tinta), "{nombre}: cuernos");
            assert!(es(en(18.5, 60.5), t.tinta), "{nombre}: casco");
            assert!(es(en(48.0, 64.5), t.acento), "{nombre}: máscara");
            assert!(es(en(48.0, 89.5), t.superficie), "{nombre}: boca");
        }
    }

    /// Dibuja `element` sin ventana, con el renderer de iced en tiny-skia (ya viene con iced, sin crates nuevos): la
    /// misma disposición y el mismo dibujo que en la app, a escala 1. Da los px en RGBA, fila por fila.
    pub(crate) fn render(element: Element<'_, Message>, size: iced::Size) -> Vec<u8> {
        render_en(&mut Tree::new(element.as_widget()), element, size)
    }

    /// `render` con el estado de los widgets en `tree`: dibujar dos veces con el mismo guarda los cachés, como la app.
    pub(crate) fn render_en(
        tree: &mut Tree,
        element: Element<'_, Message>,
        size: iced::Size,
    ) -> Vec<u8> {
        render_con(&Theme::Dark, tree, element, size)
    }

    /// `render_en` con el tema de iced de la app.
    pub(crate) fn render_con(
        theme: &Theme,
        tree: &mut Tree,
        element: Element<'_, Message>,
        size: iced::Size,
    ) -> Vec<u8> {
        render_a(1, theme, tree, element, size)
    }

    /// `render_con` a `escala` px por cada uno de `size`, como en una pantalla Retina: para las imágenes que se miran.
    pub(crate) fn render_a(
        escala: u32,
        theme: &Theme,
        tree: &mut Tree,
        mut element: Element<'_, Message>,
        size: iced::Size,
    ) -> Vec<u8> {
        use iced::advanced::Layout as Placed;
        use iced::advanced::layout::Limits;
        use iced::advanced::renderer::{Headless, Style};

        let mut renderer = headless();
        tree.diff(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(tree, &renderer, &Limits::new(iced::Size::ZERO, size));
        element.as_widget().draw(
            tree,
            &mut renderer,
            theme,
            &Style::default(),
            Placed::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(size),
        );
        Headless::screenshot(
            &mut renderer,
            iced::Size::new(size.width as u32 * escala, size.height as u32 * escala),
            escala as f32,
            Color::BLACK,
        )
    }

    /// El renderer de iced en tiny-skia, sin ventana.
    pub(crate) fn headless() -> Renderer {
        use std::task::{Context, Poll, Waker};

        use iced::advanced::renderer::Headless;

        let new = <Renderer as Headless>::new(
            iced::Font::default(),
            iced::Pixels(UI_SIZE),
            Some("tiny-skia"),
        );
        // tiny-skia se crea sin esperar nada: el futuro está listo al primer intento.
        let Poll::Ready(Some(renderer)) =
            std::pin::pin!(new).poll(&mut Context::from_waker(Waker::noop()))
        else {
            panic!("sin renderer tiny-skia");
        };
        renderer
    }

    /// Si algo se dibujó en el rect `[x, x + w) × [y, y + h)` de una imagen de `width` px de ancho sobre negro.
    pub(crate) fn inked(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        let width = width as usize;
        (y as usize..(y + h) as usize).any(|row| {
            (x as usize..(x + w) as usize).any(|col| {
                let at = (row * width + col) * 4;
                pixels[at..at + 3].iter().any(|&c| c > 0)
            })
        })
    }

    #[test]
    fn the_header_draws_fichas_and_plus_without_a_baseline() {
        // La ventana de la captura de Javier en la Mac, en px lógicos.
        let size = iced::Size::new(1078.0, 811.0);
        let chrome = Chrome::new(size, Os::Mac);
        let advance = 7.0;
        for count in [1, 3] {
            let labels: Vec<String> = (0..count).map(|i| format!("~/tab{i}")).collect();
            let panes: Vec<PaneId> = (0..count as u64).collect();
            let row = layout(&labels, &[], None, &chrome, advance, &Growth::default());
            assert_eq!(row.xs.len(), count, "caben todas");
            let pixels = render(
                header(HeaderState {
                    layout: &row,
                    panes: &panes,
                    badges: &[],
                    agentes: &[],
                    brillos: &[],
                    reducir: false,
                    levantada: None,
                    renaming: None,
                    chrome: &chrome,
                    slide: Some((row.xs[0], row.widths[0])),
                    marco: None,
                    advance,
                }),
                iced::Size::new(chrome.header.w, chrome.header.h),
            );
            let w = chrome.header.w;
            let brand_end = row.brand.0 + row.brand.1;
            let top = PILL_Y;
            // La línea vertical que cierra la marca: lo que ya se veía en la Mac.
            assert!(
                inked(
                    &pixels,
                    w,
                    (brand_end - 1.0, top + BRAND_LINE_INSET, 1.0, 1.0)
                ),
                "{count} fichas: sin la línea de la marca"
            );
            // Cada ficha: su texto (la activa, en su pastilla).
            for (&x, &fw) in row.xs.iter().zip(&row.widths) {
                assert!(x > brand_end);
                assert!(
                    inked(&pixels, w, (x + 1.0, top + 1.0, fw - 2.0, PILL_H - 2.0)),
                    "{count} fichas: sin texto en {x}"
                );
            }
            // El `+`, en su cuadro.
            assert!(
                inked(
                    &pixels,
                    w,
                    (row.add_x + 1.0, top + 1.0, ADD - 2.0, PILL_H - 2.0)
                ),
                "{count} fichas: sin `+` en {}",
                row.add_x
            );
            // Sin línea base: el tono de la terminal separa el encabezado.
            assert!(
                !inked(&pixels, w, (0.0, BAR - 1.0, w, 1.0)),
                "{count} fichas: queda una línea base"
            );
        }
    }

    /// El color del px `(x, y)` de una imagen de `width` px de ancho.
    pub(crate) fn px(pixels: &[u8], width: f32, x: f32, y: f32) -> [u8; 3] {
        let at = (y as usize * width as usize + x as usize) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }

    /// Si `p` es `c`, salvo el redondeo.
    pub(crate) fn is(p: [u8; 3], c: Color) -> bool {
        let [r, g, b, _] = c.into_rgba8();
        p.iter().zip([r, g, b]).all(|(&a, b)| a.abs_diff(b) <= 3)
    }

    /// Tres fichas en la Mac con `badges`, la 0 activa y la pastilla quieta en ella, dibujadas con Space Mono: la
    /// fila, los px del encabezado y su ancho.
    fn pill_row(badges: &[Option<RunState>]) -> (Layout, Vec<u8>, f32) {
        pill_row_con(badges, None)
    }

    /// Lo mismo, con el marco en la ficha `marco.0` con alfa `marco.1`.
    fn pill_row_con(
        badges: &[Option<RunState>],
        marco: Option<(usize, f32)>,
    ) -> (Layout, Vec<u8>, f32) {
        crate::palette::tests::space_mono();
        let chrome = chrome(Os::Mac);
        let advance = crate::font::ui_advance();
        let labels = ["htop".to_owned(), "nvim".to_owned(), "cargo".to_owned()];
        let row = layout(&labels, &[], None, &chrome, advance, &Growth::default());
        let pixels = render(
            header(HeaderState {
                layout: &row,
                panes: &[0, 1, 2],
                badges,
                agentes: &[],
                brillos: &[],
                reducir: false,
                levantada: None,
                renaming: None,
                chrome: &chrome,
                slide: Some((row.xs[0], row.widths[0])),
                marco: marco.map(|(i, alfa)| (row.xs[i], row.widths[i], alfa)),
                advance,
            }),
            Size::new(chrome.header.w, chrome.header.h),
        );
        (row, pixels, chrome.header.w)
    }

    #[test]
    fn the_lifted_ficha_covers_the_rings_under_it() {
        crate::palette::tests::space_mono();
        let chrome = chrome(Os::Mac);
        let advance = crate::font::ui_advance();
        let labels = ["htop", "nvim", "cargo"].map(str::to_owned);
        let mut row = layout(&labels, &[], None, &chrome, advance, &Growth::default());
        // La 1, levantada, tapa la mitad izquierda de la 2, que trabaja. Con «reducir» su aro va entero.
        row.xs[1] = row.xs[2] - row.widths[1] / 2.0;
        let (lx, lw) = (row.xs[1], row.widths[1]);
        let (x2, w2) = (row.xs[2], row.widths[2]);
        assert!(lx + lw < x2 + w2, "la 2 se ve en parte");
        let quieto = Haz {
            giro: None,
            alfa: 1.0,
        };
        let dibuja = |brillos: &[Option<Haz>]| {
            render(
                header(HeaderState {
                    layout: &row,
                    panes: &[0, 1, 2],
                    badges: &[],
                    agentes: &[],
                    brillos,
                    reducir: true,
                    levantada: Some(1),
                    renaming: None,
                    chrome: &chrome,
                    slide: Some((lx, lw)),
                    marco: None,
                    advance,
                }),
                Size::new(chrome.header.w, chrome.header.h),
            )
        };
        let sin = dibuja(&[]);
        let con = dibuja(&[None, None, Some(quieto)]);
        let (w, hx) = (chrome.header.w, chrome.header.x);
        let en = |pixels: &[u8], x: f32, y: f32| px(pixels, w, x - hx, y);
        // Sobre la levantada no pasa el aro de la 2: ni por su orilla de arriba ni por la de abajo.
        for col in (lx.ceil() as usize)..((lx + lw).floor() as usize) {
            for fila in [PILL_Y - 1.0, PILL_Y + PILL_H] {
                let c = col as f32;
                assert_eq!(en(&con, c, fila), en(&sin, c, fila), "({col}, {fila})");
            }
        }
        // Lo que se ve de la 2 sí lo lleva: arriba, a tres cuartos de su ancho.
        let (x, y) = ((x2 + w2 * 0.75).floor(), PILL_Y - 1.0);
        let p = en(&con, x, y);
        let fondo = en(&sin, x, y);
        let fondo = Color::from_rgb8(fondo[0], fondo[1], fondo[2]);
        assert!(
            is(p, look::sobre(INK, crate::brillo::QUIETO, fondo)),
            "{p:?}"
        );
    }

    #[test]
    fn a_closing_ficha_keeps_the_tone_the_frame_gives_it() {
        crate::palette::tests::space_mono();
        let chrome = chrome(Os::Mac);
        let advance = crate::font::ui_advance();
        let (text, width) = ficha_width("nvim", advance);
        let rest = ["htop".to_owned(), "cargo".to_owned()];
        let growth = Growth {
            leaving: vec![Gone {
                slot: 1,
                text: &text,
                width,
                share: 1.0,
            }],
            ..Growth::default()
        };
        let row = layout(&rest, &[], None, &chrome, advance, &growth);
        let (_, x, w) = row.gone[0].clone();
        let dibuja = |marco| {
            render(
                header(HeaderState {
                    layout: &row,
                    panes: &[0, 2],
                    badges: &[],
                    agentes: &[],
                    brillos: &[],
                    reducir: false,
                    levantada: None,
                    renaming: None,
                    chrome: &chrome,
                    slide: Some((row.xs[0], row.widths[0])),
                    marco,
                    advance,
                }),
                Size::new(chrome.header.w, chrome.header.h),
            )
        };
        // Su texto: tras la ranura vacía y la de la marca, hasta el margen.
        let antes = FICHA_PAD + SLOT + SLOT_GAP + LEAD;
        let texto = (x + antes, PILL_Y, w - antes - FICHA_PAD, PILL_H);
        // Sin marco, en `apagado`, como una inactiva.
        let (_, bright) = extremes(&dibuja(None), chrome.header.w, texto);
        assert!(stroke_of(bright, MUTED, NEGRO), "sin marco: {bright:?}");
        // Cerrada con su × mientras se apuntaba, el marco sigue encima y se funde: su texto no salta, va en `suave`.
        let fondo = look::sobre(INK, FONDO_ENCIMA, NEGRO);
        let (_, bright) = extremes(&dibuja(Some((x, w, 1.0))), chrome.header.w, texto);
        assert!(stroke_of(bright, SOFT_INK, fondo), "con marco: {bright:?}");
    }

    #[test]
    fn the_frame_is_drawn_under_the_ficha_at_six_percent() {
        let fondo = |alfa: f32| look::sobre(INK, FONDO_ENCIMA * alfa, NEGRO);
        // Un px dentro de la ficha 1, fuera de su texto y de su marca: a 2 px de su orilla izquierda, a media altura.
        let dentro = |row: &Layout| (row.xs[1] + 2.0, PILL_Y + PILL_H / 2.0);
        for (marco, tono) in [
            (Some((1, 1.0)), fondo(1.0)),
            (Some((1, 0.5)), fondo(0.5)),
            (None, NEGRO),
        ] {
            let (row, pixels, w) = pill_row_con(&[], marco);
            let (x, y) = dentro(&row);
            let p = px(&pixels, w, x, y);
            assert!(is(p, tono), "{marco:?}: {p:?}");
        }
        // Sin borde: fuera de la ficha 1 no hay marco.
        let (row, pixels, w) = pill_row_con(&[], Some((1, 1.0)));
        let (_, y) = dentro(&row);
        assert!(is(px(&pixels, w, row.xs[1] - 1.0, y), NEGRO));
        assert!(is(
            px(&pixels, w, row.xs[1] + row.widths[1] + 1.0, y),
            NEGRO
        ));
        // El texto de la ficha 1 se sigue leyendo, sobre el tono del marco, y sube un escalón: de `apagado` a `suave`.
        let [_, _, text, _] = parts(&row, 1);
        let (_, bright) = extremes(&pixels, w, text);
        assert!(stroke_of(bright, SOFT_INK, fondo(1.0)), "{bright:?}");
    }

    /// Las partes de la ficha `i`, cada una `(x, y, w, h)` a lo alto de la pastilla: la ranura del estado, la marca,
    /// el texto y la ranura de la ×.
    fn parts(row: &Layout, i: usize) -> [(f32, f32, f32, f32); 4] {
        let advance = crate::font::ui_advance() * FICHA_SIZE / UI_SIZE;
        let (x, w) = (row.xs[i], row.widths[i]);
        let mark_x = x + FICHA_PAD + SLOT + SLOT_GAP;
        let mark_w = MARK;
        let text_x = mark_x + LEAD;
        let text_w = text_width(cells(&row.texts[i]), advance);
        let tall = |x: f32, w: f32| (x, PILL_Y, w, PILL_H);
        [
            tall(x + FICHA_PAD, SLOT),
            tall(mark_x, mark_w),
            tall(text_x, text_w),
            tall(ranura_de_la_cruz(x, w), SLOT),
        ]
    }

    /// Los px de `(x, y, w, h)` en una imagen de `width` de ancho.
    fn region(
        pixels: &[u8],
        width: f32,
        (x, y, w, h): (f32, f32, f32, f32),
    ) -> impl Iterator<Item = [u8; 3]> {
        (y as usize..(y + h) as usize).flat_map(move |row| {
            (x as usize..(x + w) as usize).map(move |col| px(pixels, width, col as f32, row as f32))
        })
    }

    fn light(p: [u8; 3]) -> u32 {
        p.iter().map(|&c| u32::from(c)).sum()
    }

    /// Si `p` es el trazo de un texto en `c` sobre `paper`: en cada canal va de `paper` hacia `c`, sin pasarse, y
    /// llega a casi todo `c` (un trazo suavizado no siempre cubre un px entero). Así se distinguen `DIM` y `MUTED`,
    /// que se llevan 21 por canal.
    pub(crate) fn stroke_of(p: [u8; 3], c: Color, paper: Color) -> bool {
        let [r, g, b, _] = c.into_rgba8();
        let [pr, pg, pb, _] = paper.into_rgba8();
        p.iter()
            .zip([r, g, b])
            .zip([pr, pg, pb])
            .all(|((&a, c), paper)| {
                let (a, c, paper) = (f32::from(a), f32::from(c), f32::from(paper));
                let reached = (a - paper) / (c - paper);
                (0.85..=1.0 + 3.0 / (c - paper).abs()).contains(&reached)
            })
    }

    /// El px más oscuro y el más claro de `r`.
    pub(crate) fn extremes(
        pixels: &[u8],
        width: f32,
        r: (f32, f32, f32, f32),
    ) -> ([u8; 3], [u8; 3]) {
        let dark = region(pixels, width, r).min_by_key(|&p| light(p)).unwrap();
        let bright = region(pixels, width, r).max_by_key(|&p| light(p)).unwrap();
        (dark, bright)
    }

    #[test]
    fn the_active_ficha_is_ink_text() {
        // Su forma es de la placa (`view::tests::the_active_tab_joins_the_terminal`): aquí solo va su texto, en tinta.
        let (row, pixels, w) = pill_row(&[]);
        let [_, _, text, _] = parts(&row, 0);
        let (_, bright) = extremes(&pixels, w, text);
        assert!(stroke_of(bright, INK, NEGRO), "{bright:?}");
        let x = row.xs[0];
        assert!(!inked(&pixels, w, (x, 0.0, FICHA_PAD, BAR)), "un fondo");
    }

    #[test]
    fn inactive_fichas_are_bare_text() {
        let (row, pixels, w) = pill_row(&[]);
        for i in 1..3 {
            let (x, fw) = (row.xs[i], row.widths[i]);
            let [_, mark, text, cross] = parts(&row, i);
            // Ni borde ni fondo: fuera del texto, de su marca y de su × no hay nada, a todo lo alto del encabezado.
            let before = mark.0 - x;
            let after = cross.0 - (text.0 + text.2);
            assert!(
                !inked(&pixels, w, (x, 0.0, before, BAR)),
                "{i}: algo a la izquierda"
            );
            assert!(
                !inked(&pixels, w, (text.0 + text.2, 0.0, after, BAR)),
                "{i}: algo a la derecha"
            );
            let tras = x + fw - (cross.0 + cross.2);
            assert!(
                !inked(&pixels, w, (cross.0 + cross.2, 0.0, tras, BAR)),
                "{i}: algo tras la ×"
            );
            assert!(!inked(&pixels, w, (x, PILL_Y, fw, 1.0)), "{i}: algo arriba");
            assert!(
                !inked(&pixels, w, (x, PILL_Y + PILL_H - 1.0, fw, 1.0)),
                "{i}: algo abajo"
            );
            // El texto, en `MUTED`.
            let (_, bright) = extremes(&pixels, w, text);
            assert!(stroke_of(bright, MUTED, NEGRO), "{i}: {bright:?}");
        }
    }

    #[test]
    fn the_mark_leads_each_label() {
        let (row, pixels, w) = pill_row(&[]);
        // Va antes del texto y es más tenue que él, en la activa y en las demás.
        for i in 0..3 {
            let [_, mark, text, _] = parts(&row, i);
            assert!(mark.0 + mark.2 < text.0);
            assert!(inked(&pixels, w, mark), "{i}");
            let (_, marca) = extremes(&pixels, w, mark);
            let (_, texto) = extremes(&pixels, w, text);
            assert!(light(marca) < light(texto), "{i}: {marca:?} {texto:?}");
        }
    }

    /// Una fila con cada marca, a 3x: `TSUBA_FICHAS_PNG=fichas.png cargo test -p tsuba paints_the_tabs -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_tabs() {
        const ZOOM: u32 = 3;
        crate::palette::tests::space_mono();
        let out = std::env::var("TSUBA_FICHAS_PNG").expect("falta TSUBA_FICHAS_PNG");
        let (mut chrome, advance) = (chrome(Os::Mac), crate::font::ui_advance());
        chrome.header.w = 1140.0;
        let labels = ["caja", "pagos", "recibos", "docs", "bocetos", "zsh"].map(str::to_owned);
        let row = layout(&labels, &[], None, &chrome, advance, &Growth::default());
        let size = Size::new(chrome.header.w, chrome.header.h);
        let vista = header(HeaderState {
            layout: &row,
            panes: &[0, 1, 2, 3, 4, 5],
            badges: &[Some(RunState::Working), Some(RunState::Blocked)],
            agentes: &[
                Some(Agente::Claude),
                Some(Agente::Codex),
                Some(Agente::Antigravity),
                Some(Agente::Gemini),
                Some(Agente::OpenCode),
            ],
            brillos: &[],
            reducir: false,
            levantada: None,
            renaming: None,
            chrome: &chrome,
            slide: Some((row.xs[0], row.widths[0])),
            marco: None,
            advance,
        });
        let mut tree = iced::advanced::widget::Tree::new(vista.as_widget());
        let pixels = render_a(ZOOM, &Theme::Dark, &mut tree, vista, size);
        let (w, h) = (size.width as u32 * ZOOM, size.height as u32 * ZOOM);
        let color = ::image::ExtendedColorType::Rgba8;
        ::image::save_buffer(out, &pixels, w, h, color).unwrap();
    }

    #[test]
    fn what_the_lifted_one_covers_is_not_drawn() {
        let ve = |x, w, tapa| a_la_vista((x, x + w), tapa);
        assert_eq!(ve(0.0, 100.0, (100.0, 200.0)), (0.0, 100.0), "al lado");
        assert_eq!(ve(0.0, 100.0, (60.0, 160.0)), (0.0, 60.0), "por la derecha");
        assert_eq!(
            ve(0.0, 100.0, (-60.0, 40.0)),
            (40.0, 100.0),
            "por la izquierda"
        );
        let (x0, x1) = ve(0.0, 100.0, (-10.0, 110.0));
        assert!(x1 <= x0, "entera");
        assert_eq!(
            ve(0.0, 100.0, (10.0, 40.0)),
            (40.0, 100.0),
            "en medio: el lado grande"
        );
    }

    #[test]
    fn the_frame_lights_what_it_covers() {
        assert_eq!(encendida(None, 100.0, 80.0), 0.0);
        assert_eq!(encendida(Some((100.0, 80.0, 1.0)), 100.0, 80.0), 1.0);
        assert_eq!(encendida(Some((140.0, 80.0, 1.0)), 100.0, 80.0), 0.5);
        assert_eq!(encendida(Some((100.0, 80.0, 0.5)), 100.0, 80.0), 0.5);
        assert_eq!(encendida(Some((300.0, 80.0, 1.0)), 100.0, 80.0), 0.0);
        assert_eq!(encendida(Some((100.0, 80.0, 1.0)), 100.0, 0.0), 0.0);
    }

    #[test]
    fn the_close_x_shows_at_forty_percent_on_the_inactive() {
        // Sin marco: la × de la activa en tinta y la de las demás en `tenue` (el `--faint` del boceto).
        let (row, pixels, w) = pill_row(&[]);
        let [.., cross] = parts(&row, 0);
        let (_, bright) = extremes(&pixels, w, cross);
        assert!(stroke_of(bright, INK, NEGRO), "activa: {bright:?}");
        for i in 1..3 {
            let [.., cross] = parts(&row, i);
            let (_, bright) = extremes(&pixels, w, cross);
            assert!(stroke_of(bright, DIM, NEGRO), "{i}: {bright:?}");
        }
        // Con el marco entero en la 1, su × sube a `apagado` y su texto a `suave`; la 2 no cambia.
        let fondo = look::sobre(INK, FONDO_ENCIMA, NEGRO);
        let (row, pixels, w) = pill_row_con(&[], Some((1, 1.0)));
        let [_, _, text, cross] = parts(&row, 1);
        let (_, bright) = extremes(&pixels, w, cross);
        assert!(stroke_of(bright, MUTED, fondo), "× de la 1: {bright:?}");
        let (_, bright) = extremes(&pixels, w, text);
        assert!(stroke_of(bright, SOFT_INK, fondo), "texto: {bright:?}");
        let [_, _, text, cross] = parts(&row, 2);
        let (_, bright) = extremes(&pixels, w, cross);
        assert!(stroke_of(bright, DIM, NEGRO), "× de la 2: {bright:?}");
        let (_, bright) = extremes(&pixels, w, text);
        assert!(stroke_of(bright, MUTED, NEGRO), "texto de la 2: {bright:?}");
    }

    /// Solo el cuadro que acepta el clic: `sobre_la_cruz` y `parts` toman la ranura de `ranura_de_la_cruz`, así que
    /// esto no prueba que la × se dibuje ahí. Eso lo prueban `the_close_x_shows_at_forty_percent_on_the_inactive`, que
    /// halla los px de la × en esa ranura, y `tab_life::the_x_of_an_inactive_ficha_closes_it`, que la toca en la vista.
    #[test]
    fn the_x_takes_the_click_only_in_its_slot_of_its_ficha() {
        let chrome = chrome(Os::Mac);
        let labels = ["htop".to_owned(), "nvim".to_owned()];
        let row = layout(&labels, &[], None, &chrome, 7.0, &Growth::default());
        let [.., cross] = parts(&row, 1);
        let y = chrome.header.y + PILL_Y + PILL_H / 2.0;
        let centro = Point::new(cross.0 + SLOT / 2.0, y);
        assert!(sobre_la_cruz(&row, 1, centro, &chrome));
        assert!(!sobre_la_cruz(&row, 0, centro, &chrome), "es de la 1");
        let (antes, arriba) = (Point::new(cross.0 - 1.0, y), Point::new(centro.x, y - SLOT));
        assert!(
            !sobre_la_cruz(&row, 1, antes, &chrome),
            "antes de la ranura"
        );
        assert!(!sobre_la_cruz(&row, 1, arriba, &chrome), "sobre la ranura");
        assert!(!sobre_la_cruz(&row, 2, centro, &chrome), "no hay ficha 2");
    }

    #[test]
    fn the_agent_dot_sits_in_its_slot() {
        let (row, pixels, w) = pill_row(&[Some(RunState::Working)]);
        // El punto de 6 px al centro de su ranura, en óxido, y nada alrededor.
        let [slot, ..] = parts(&row, 0);
        let (x, y) = (
            slot.0 + (SLOT - STATE_DOT) / 2.0,
            PILL_Y + (PILL_H - STATE_DOT) / 2.0,
        );
        assert!(is(px(&pixels, w, x + 3.0, y + 3.0), RUST));
        assert!(is(px(&pixels, w, x - 2.0, y + 3.0), NEGRO));
        assert!(is(px(&pixels, w, x + STATE_DOT + 1.0, y + 3.0), NEGRO));
    }

    #[test]
    fn the_active_tab_slides() {
        use crate::look::{MEDIO, sale};
        use crate::tab_life::tests::with_tabs;

        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        let still = app.header_layout(&Growth::default());
        let (from, to) = (
            (still.xs[0], still.widths[0]),
            (still.xs[2], still.widths[2]),
        );
        assert_eq!(app.slide.as_ref().map(|s| s.at(app.now)), Some(from));
        let _ = app.update(Message::SelectTab(2));
        let t0 = app.now;
        // A la mitad de los 180 ms, la pastilla va entre las dos, con `sale`.
        let _ = app.update(Message::Frame(t0 + MEDIO / 2));
        let e = sale(0.5);
        let (x, pw) = app.slide.as_ref().expect("hay pastilla").at(app.now);
        assert!((x - (from.0 + (to.0 - from.0) * e)).abs() < 0.05, "x = {x}");
        assert!(
            (pw - (from.1 + (to.1 - from.1) * e)).abs() < 0.05,
            "w = {pw}"
        );
        assert!(x > from.0 + from.1 && x + pw < to.0 + to.1, "{x} + {pw}");
        // Y se dibuja ahí: el tono de la terminal en su borde izquierdo, y el del marco donde estaba.
        let size = Size::new(app.window.width, app.window.height);
        let w = size.width;
        let middle = app.chrome.header.y + PILL_Y + PILL_H / 2.0;
        let pixels = render(app.view(), size);
        let de_terminal = |pixels: &[u8], x: f32| is(px(pixels, w, x, middle), NEGRO);
        assert!(de_terminal(&pixels, x.ceil() + 1.0));
        assert!(!de_terminal(&pixels, from.0 + 1.0));
        // A los 180 ms, en la nueva.
        let _ = app.update(Message::Frame(t0 + MEDIO));
        assert_eq!(app.slide.as_ref().map(|s| s.at(app.now)), Some(to));
        let pixels = render(app.view(), size);
        assert!(de_terminal(&pixels, to.0 + 1.0));
        assert!(de_terminal(&pixels, to.0 + to.1 - 2.0));
    }

    #[test]
    fn the_slot_shows_the_most_urgent_state() {
        use tsuba_plugin::{FromPlugin, RunState};

        use crate::app::App;
        use crate::layout::{Dir, Node};
        use crate::tab_life::tests::with_tabs;

        crate::palette::tests::space_mono();
        // La pestaña 0 tiene dos paneles, el 100 y el 200; las demás, uno cada una (101 a 104).
        let mut app = with_tabs(&["a", "b", "c", "d", "e"], 0);
        app.tabs[0].root = Node::Split {
            dir: Dir::Right,
            ratio: 0.5,
            a: Box::new(Node::Leaf(100)),
            b: Box::new(Node::Leaf(200)),
        };
        let badge = |app: &mut App, pane: PaneId, state: RunState| {
            let _ = app.update(Message::Plugin(
                "agentes".into(),
                FromPlugin::Badge {
                    pane: app.pane_ref(pane),
                    state: Some(state),
                },
            ));
        };
        badge(&mut app, 100, RunState::Working);
        badge(&mut app, 200, RunState::Blocked);
        badge(&mut app, 101, RunState::Done);
        badge(&mut app, 103, RunState::Done);
        badge(&mut app, 103, RunState::Error);
        badge(&mut app, 104, RunState::Idle);
        // La 102 no tiene marca.

        let size = Size::new(app.window.width, app.window.height);
        let pixels = render(app.view(), size);
        let row = app.header_layout(&Growth::default());
        assert_eq!(row.xs.len(), 5, "caben todas");
        let w = size.width;
        // El punto: 6 px al centro de la ranura de 14 px, que empieza tras el margen de la ficha.
        let top = app.chrome.header.y + PILL_Y + PILL_H / 2.0 - 3.0;
        let dot = |i: usize| (row.xs[i] + FICHA_PAD + (SLOT - 6.0) / 2.0, top);
        // A media arista: tiny-skia suaviza un poco las esquinas.
        let edge = |i: usize| {
            let (x, y) = dot(i);
            px(&pixels, w, x + 2.0, y)
        };
        let middle = |i: usize| {
            let (x, y) = dot(i);
            px(&pixels, w, x + 3.0, y + 3.0)
        };
        let blank = |i: usize| {
            let (x, y) = dot(i);
            (0..6).all(|dy| {
                (0..6).all(|dx| {
                    let p = px(&pixels, w, x + dx as f32, y + dy as f32);
                    [AMBER, RUST, GREEN, INK].iter().all(|&c| !is(p, c))
                })
            })
        };
        // [working, blocked]: ámbar en contorno, hueco al centro.
        assert!(is(edge(0), AMBER), "{:?}", edge(0));
        assert!(!is(middle(0), AMBER), "{:?}", middle(0));
        // [done]: verde relleno.
        assert!(
            is(edge(1), GREEN) && is(middle(1), GREEN),
            "{:?}",
            middle(1)
        );
        // Sin marca: nada.
        assert!(blank(2));
        // [error] gana a [done]: óxido en contorno.
        assert!(is(edge(3), RUST), "{:?}", edge(3));
        assert!(!is(middle(3), RUST), "{:?}", middle(3));
        // [idle]: nada.
        assert!(blank(4));

        // Con solo `working`, óxido relleno.
        badge(&mut app, 200, RunState::Idle);
        let pixels = render(app.view(), size);
        let (x, y) = dot(0);
        assert!(is(px(&pixels, w, x + 2.0, y), RUST));
        assert!(is(px(&pixels, w, x + 3.0, y + 3.0), RUST));
    }

    #[test]
    fn working_and_error_part_ways() {
        // En hueso los dos son óxido; en apple-light, el acento azul y el rojo del tema.
        let _hueso = poner(tema("apple-light"));
        let dot = |state| {
            let pixels = render(state_dot(Some(state)), Size::new(STATE_DOT, STATE_DOT));
            // El medio y una media arista.
            [(3.0, 3.0), (2.0, 0.0)].map(|(x, y)| px(&pixels, STATE_DOT, x, y))
        };
        let [middle, edge] = dot(RunState::Working);
        let azul = Color::from_rgb8(0x0a, 0x6a, 0xe6);
        assert!(is(middle, azul) && is(edge, azul), "{middle:?} {edge:?}");
        let [middle, edge] = dot(RunState::Error);
        assert!(is(edge, Color::from_rgb8(0xbb, 0x01, 0x16)), "{edge:?}");
        assert_eq!(middle, [0; 3], "en contorno");
    }

    #[test]
    fn renaming_ficha_holds_the_field() {
        let chrome = chrome(Os::Mac);
        let labels = ["~".to_owned(), "HTOP".to_owned()];
        let layout = layout(&labels, &[], Some(0), &chrome, 7.0, &Growth::default());
        assert_eq!(layout.widths[0], AROUND + RENAME_W);
        assert!(layout.widths[0] <= FICHA_MAX);
        assert_eq!(layout.xs[1], layout.xs[0] + layout.widths[0] + FICHA_GAP);
    }
}
