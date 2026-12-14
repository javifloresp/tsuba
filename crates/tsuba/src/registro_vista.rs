//! La hoja del consumo con su registro (boceto `consumo.html`, propuesta 1 «Registro», `.registro`). `sheet_view` la
//! dibuja cuando la hoja trae `Sheet.ledger`:
//! - alta: casi todo el alto del cuerpo, con 24 px arriba y abajo, y al menos de `ANCHO` (`sheet_spec::sheet_rect`);
//! - arriba, lo que no se desplaza: la cabeza, el título, el asiento, los días, los proyectos y los lados, y
//!   «録 · Sesiones» (`arriba`);
//! - abajo, la tabla: su primera fila (`Row::Cells`, sus nombres) fija con su raya, y lo demás en el `scrollable` de
//!   siempre (`sheet_spec::list_view`), que dibuja solo lo que se ve.
//!
//! Si lo de arriba no cabe, se recorta por abajo: la tabla conserva su encabezado y al menos un renglón (`alto`).
//!
//! Arriba va su propia cabeza (rótulo, atajo, «×», título, fechas y rango) en lugar de la de siempre; las columnas por
//! día, en su lienzo (`registro_dias`). Detrás de todo, el grabado (`Ledger.art`), con halo en los textos que caen
//! encima. El óxido es solo para el pico y lo elegido.
//!
//! Las medidas salen del CSS del boceto (px lógicos; la letra de `.hoja` es de 12 con `line-height: 1`, así que cada
//! texto mide lo que su letra).

use iced::widget::{button, canvas, column, container, pin, row, space, stack};
use iced::{Bottom, Center, Color, Element, Fill, Padding, Point, Rectangle, Right, Size};
use tsuba_plugin::{Chip, Ledger, Rest, Share, Sheet, Total};

use crate::app::Message;
use crate::dossier::{ROTULO, ROW_H, enmascarado, lamina_de, linea, raya, rotulo};
use crate::font::{ancho, cortado};
use crate::grabados::{Grabado, de_nombre};
use crate::header::{cells, cortar, text_width};
use crate::layout::Rect;
use crate::look::{self, DISPLAY_FONT, UI_FONT, UI_SIZE, fade};
use crate::registro_dias::Dias;
use crate::sheet_spec::{
    MAX_CHARS, MAX_CHIP, MAX_CHIPS, MAX_LABEL, Placed, bare, cabeza_h, cabeza_view, cut, list_view,
    lista, on, plate,
};

/// Lo ancho de la hoja (`.hoja { width: 820px }`): menos, si el cuerpo no da.
pub(crate) const ANCHO: f32 = 820.0;
/// El margen a los lados de todo, la tabla incluida (`padding: … 18px`, `.sesiones { margin: 16px 18px 0 }`).
pub(crate) const PAD_X: f32 = 18.0;

/// La cabeza (`.cabeza { padding: 14px 18px 0 }`): 14 arriba y su fila de 12. El «×» mide 24, pero sus márgenes de −6
/// arriba y abajo (`.ctl`) lo dejan en 12, más que los textos de 11.
const CABEZA_TOP: f32 = 14.0;
pub(crate) const CABEZA: f32 = CABEZA_TOP + 12.0;
/// El título (`.titulo { padding: 10px 18px 0 }`): 10 arriba y su fila de 30, lo que mide el rango (botones de 24, 2 de
/// padding y su borde); el título en Fraunces 24 con `line-height: 1.05` mide 25.2.
const TITULO_TOP: f32 = 10.0;
pub(crate) const TITULO: f32 = TITULO_TOP + 30.0;
/// El asiento (`.asiento`): 24 arriba; el rótulo de 11, 10, el gasto en Fraunces 48, 10 y el cambio de 11; 18 abajo y la
/// doble raya de 4.
pub(crate) const ASIENTO: f32 = 24.0 + 11.0 + 10.0 + 48.0 + 10.0 + 11.0 + 18.0 + 4.0;
/// El rótulo de una sección (`.seccion { padding: 22px 18px 0 }`), como «日 · Por día» o «録 · Sesiones»: 22 arriba y
/// su letra de 11.
pub(crate) const SECCION: f32 = 22.0 + 11.0;
/// Las columnas por día (`.dias { height: 160px }`), con sus márgenes adentro.
pub(crate) const DIAS: f32 = 160.0;
/// Los proyectos, bajo su rótulo: 10 arriba (`padding: 10px 0 0 18px`) y un renglón de 28 (`.proy`) por cada uno, hasta
/// `MAX_PROYECTOS`, y otro por el resto.
pub(crate) const PROY_TOP: f32 = 10.0;
pub(crate) const PROY_H: f32 = 28.0;
pub(crate) const MAX_PROYECTOS: usize = 4;
/// Los lados, a la derecha de los proyectos y bajo su rótulo: la barra partida de 8 con 14 arriba y 4 abajo
/// (`.partida`), y cada lado con 12 arriba y su monto en Fraunces 20 (`.lado`).
const PARTIDA_TOP: f32 = 14.0;
pub(crate) const PARTIDA: f32 = PARTIDA_TOP + BARRA_H + 4.0;
pub(crate) const LADO: f32 = 12.0 + 20.0;
/// Entre «録 · Sesiones» y la tabla (`.sesiones { margin-top: 16px }`).
pub(crate) const MESA_TOP: f32 = 16.0;

/// La letra de la hoja (`.hoja { font: 12px }`) y la de rótulos, notas y cambios (11 px); lo que separa lo de una fila
/// (`.cabeza`, `.titulo { gap: 14px }`).
const LETRA: f32 = 12.0;
const CHICA: f32 = 11.0;
const GAP: f32 = 14.0;
/// El «×» (`.ctl`): de 24 × 24, 6 px más allá del margen derecho.
const EQUIS: f32 = 24.0;
const EQUIS_FUERA: f32 = 6.0;
/// El título (`.titulo h3`): Fraunces 24 con `line-height: 1.05`.
const TITULO_LETRA: f32 = 24.0;
const TITULO_H: f32 = 25.2;
/// El rango (`.rango`): 2 de padding dentro de su borde de 1; botones de 24 con 12 a los lados; la pastilla del elegido
/// con fondo de tinta al 7 % y raya de 2 abajo (`.registro .rango .pastilla`).
const RANGO_PAD: f32 = 2.0;
const BOTON_H: f32 = 24.0;
const BOTON_X: f32 = 12.0;
const PASTILLA_RAYA: f32 = 2.0;
const PASTILLA_FONDO: f32 = 0.07;
/// El asiento (`.registro .asiento`, `.total`): 24 arriba; columnas 1.5 : 1 : 1 : 1 con 16 a los lados (la primera sin
/// el de la izquierda ni su raya); rótulo, valor y cambio con 10 entre ellos, el valor de 48 la primera y de 30 las
/// demás, alineados abajo; 18 abajo y la doble raya: dos de 1 con 2 de hueco.
const ASIENTO_TOP: f32 = 24.0;
const FRACCIONES: [f32; 4] = [1.5, 1.0, 1.0, 1.0];
const TOTAL_PAD: f32 = 16.0;
const TOTAL_GAP: f32 = 10.0;
const MAYOR: f32 = 48.0;
const MENOR: f32 = 30.0;
const ASIENTO_BOTTOM: f32 = 18.0;
const DOBLE_HUECO: f32 = 2.0;
/// El rótulo de una sección (`.seccion { padding: 22px 18px 0 }`).
const SECCION_TOP: f32 = 22.0;
/// Abajo (`.registro .abajo`): los lados en una columna de 240 a la derecha, con 40 de hueco.
const LADOS_W: f32 = 240.0;
const ABAJO_GAP: f32 = 40.0;
/// Un proyecto (`.registro .proy`): el nombre en 92, la barra en lo que queda, el monto en 64 y el porcentaje en 36,
/// con 12 de hueco. La barra, de 8 de alto, en marcas de 5 con 3 de hueco, de un ancho múltiplo de 8. Con uno
/// elegido, los otros al 42 % (`.proy.fuera`).
const PROY_COLS: [f32; 3] = [92.0, 64.0, 36.0];
const PROY_GAP: f32 = 12.0;
const BARRA_H: f32 = 8.0;
const MARCA: f32 = 5.0;
const MARCA_PASO: f32 = 8.0;
const TINTA_BARRA: f32 = 0.5;
const OTROS: f32 = 0.42;
/// Los lados (`.registro .partida`, `.lado`): la barra partida con 3 de hueco, el primero en tinta al 50 % y los demás
/// al 22 %; cada lado con su monto en Fraunces 20 y su porcentaje en 40 a la derecha, con 10 de hueco.
const PARTIDA_GAP: f32 = 3.0;
const PRIMERO: f32 = 0.5;
const SEGUNDOS: f32 = 0.22;
const MONTO: f32 = 20.0;
const PCT_W: f32 = 40.0;
const LADO_GAP: f32 = 10.0;
/// El grabado (`.registro .arte`): 520 de alto, 30 más allá del borde derecho y a 60 del de arriba, al 30 %.
const ARTE_H: f32 = 520.0;
const ARTE_FUERA: f32 = 30.0;
const ARTE_TOP: f32 = 60.0;
const ARTE_ALPHA: f32 = 0.3;

/// Lo que mide todo lo de arriba de la tabla (cabeza, título, asiento, días, abajo y «録 · Sesiones»), con o sin la
/// columna de los lados (que no se dibuja con menos de dos).
pub(crate) fn arriba(l: &Ledger) -> f32 {
    CABEZA + TITULO + ASIENTO + SECCION + DIAS + abajo(l) + SECCION + MESA_TOP
}

/// Los proyectos y, a su derecha, los lados (`.abajo`, en dos columnas): lo que mida la más alta.
fn abajo(l: &Ledger) -> f32 {
    let filas = l.projects.len().min(MAX_PROYECTOS) + usize::from(l.rest.is_some());
    let proyectos = SECCION + PROY_TOP + filas as f32 * PROY_H;
    if l.sides.len() < 2 {
        return proyectos;
    }
    proyectos.max(SECCION + PARTIDA + l.sides.len() as f32 * LADO)
}

/// Lo que se ve de lo de arriba en la capa `at`, sobre la tabla con su encabezado fijo de `fijo` px
/// (`sheet_spec::cabeza_h`): todo, o lo que deja a la tabla su encabezado y un renglón.
pub(crate) fn alto(l: &Ledger, at: Rect, fijo: f32) -> f32 {
    arriba(l).min(at.h - 2.0 - fijo - ROW_H).max(0.0)
}

/// La capa `id` del plugin `name` con la hoja `s` y su registro `l`, como diga `p`: lo de arriba en lo que le deja la
/// lista (`Lista::arriba` sin el encabezado fijo de la tabla: una sola cuenta para lo dibujado y para `Seen`), recortado
/// por abajo si no cabe; debajo, la tabla; detrás, el grabado.
pub(crate) fn vista<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Sheet,
    l: &'a Ledger,
    p: Placed,
) -> Element<'a, Message> {
    let t = lista(s, p.at);
    let fijo = cabeza_h(&s.rows[..t.cabeza]);
    let (w, h) = ((p.at.w - 2.0).max(0.0), (p.at.h - 2.0).max(0.0));
    // Un elegido que no se dibuja no marca nada.
    let sel = l
        .selected
        .filter(|&i| i < l.projects.len().min(MAX_PROYECTOS));
    let dias = Dias {
        columnas: &l.columns,
        elegido: sel,
        advance: p.advance,
        alpha: p.alpha,
    };
    let arriba = column![
        cabeza(s, l, w, &p),
        titulo(name, id, s, l, w, &p),
        asiento(l, w, &p),
        seccion(&l.axis, &l.average, w, PAD_X, &p),
        canvas(dias).width(w).height(DIAS),
        abajo_view(name, id, l, sel, w, &p),
        seccion(&l.rows_label, "", w, PAD_X, &p),
    ];
    let content = column![
        container(arriba)
            .width(w)
            .height((t.arriba - fijo).max(0.0))
            .clip(true),
        cabeza_view(name, id, s, &p, &t),
        list_view(name, id, s, &p, &t),
    ];
    // Un `stack` mide lo que su primer hijo: la capa entera. El grabado va detrás de todo y no recibe clics.
    let mut dentro = stack![space().width(w).height(h)];
    if let Some(g) = l.art.as_deref().and_then(de_nombre) {
        dentro = dentro.push(lamina_de(
            enmascarado(g, look::tinta()),
            lugar(g, w),
            ARTE_ALPHA * p.alpha,
        ));
    }
    plate(dentro.push(content), &p)
}

/// Dónde va el grabado `g` en una hoja de `w` por dentro: `ARTE_H` de alto, `ARTE_FUERA` más allá del borde derecho.
fn lugar(g: Grabado, w: f32) -> Rectangle {
    let (iw, ih) = g.tamano();
    let aw = ARTE_H * iw / ih;
    Rectangle::new(
        Point::new(w + ARTE_FUERA - aw, ARTE_TOP),
        Size::new(aw, ARTE_H),
    )
}

/// El avance de Space Mono a `size`, con el de `UI_SIZE`.
fn adv(advance: f32, size: f32) -> f32 {
    advance * size / UI_SIZE
}

/// Lo que mide `s` en Space Mono a `size`.
fn mono_w(s: &str, advance: f32, size: f32) -> f32 {
    text_width(cells(s), adv(advance, size))
}

/// `s` en `room` px de Space Mono a `size`: los controles como espacios y, si no cabe, cortado con «…».
fn cabe(s: &str, advance: f32, size: f32, room: f32) -> String {
    cortar(&cut(s, MAX_CHARS), adv(advance, size), room.max(0.0))
}

/// Un texto de un renglón en Space Mono a `size`, con su halo: puede caer sobre el grabado.
fn texto<'a>(s: String, size: f32, color: Color, alpha: f32) -> Element<'a, Message> {
    linea(s, UI_FONT, size, size, color, alpha)
}

/// La cabeza (`.cabeza`): «費 · CONSUMO», el atajo y el «×», que cierra la capa como Esc. El «×» se sale de la fila,
/// como en el boceto: va encima, en su lugar.
fn cabeza<'a>(s: &Sheet, l: &Ledger, w: f32, p: &Placed) -> Element<'a, Message> {
    let alpha = p.alpha;
    let fila_h = CABEZA - CABEZA_TOP;
    let equis_x = w - PAD_X + EQUIS_FUERA - EQUIS;
    let fin = (equis_x - GAP).max(PAD_X);
    let hint = cabe(&l.hint, p.advance, CHICA, w / 3.0);
    let hint_w = mono_w(&hint, p.advance, CHICA);
    let label = cut(&s.label, MAX_LABEL);
    let label = match l.kanji {
        Some(k) => format!("{k} · {label}"),
        None => label.into_owned(),
    }
    .to_uppercase();
    let label = cortar(&label, adv(p.advance, ROTULO), fin - PAD_X - hint_w - GAP);
    let fila = row![
        container(rotulo(label, alpha)).width(Fill),
        texto(hint, CHICA, look::apagado(), alpha),
    ]
    .spacing(GAP)
    .align_y(Center)
    .height(fila_h);
    let equis = button(container(texto("×".into(), LETRA, look::suave(), alpha)).center(EQUIS))
        .padding(0)
        .width(EQUIS)
        .height(EQUIS)
        .on_press_maybe(p.open.then_some(Message::CloseLayer))
        .style(|_, _| button::Style::default());
    stack![
        container(fila)
            .padding(Padding {
                top: CABEZA_TOP,
                left: PAD_X,
                right: (w - fin).max(0.0),
                bottom: 0.0,
            })
            .width(w)
            .height(CABEZA),
        pin(equis).position(Point::new(equis_x, CABEZA_TOP + (fila_h - EQUIS) / 2.0)),
    ]
    .width(w)
    .height(CABEZA)
    .into()
}

/// El título (`.titulo`): `Sheet.title` en Fraunces, las fechas y, a la derecha, el rango. Si no caben, se corta el
/// título, dejando a las fechas al menos la mitad de lo que queda.
fn titulo<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Sheet,
    l: &Ledger,
    w: f32,
    p: &Placed,
) -> Element<'a, Message> {
    let alpha = p.alpha;
    let (rango, rango_w) = rango(name, id, &s.chips, p);
    let libre = (w - 2.0 * PAD_X - rango_w - 2.0 * GAP).max(0.0);
    let fechas_w = mono_w(&cut(&l.dates, MAX_CHARS), p.advance, CHICA);
    let room = libre - fechas_w.min(libre / 2.0);
    let titulo = cortado(&cut(&s.title, MAX_CHARS), DISPLAY_FONT, TITULO_LETRA, room);
    let titulo_w = ancho(&titulo, DISPLAY_FONT, TITULO_LETRA);
    let fechas = cabe(&l.dates, p.advance, CHICA, libre - titulo_w);
    let fila = row![
        linea(
            titulo,
            DISPLAY_FONT,
            TITULO_LETRA,
            TITULO_H,
            look::tinta(),
            alpha
        ),
        container(texto(fechas, CHICA, look::apagado(), alpha)).width(Fill),
        rango,
    ]
    .spacing(GAP)
    .align_y(Center);
    container(fila)
        .padding(Padding {
            top: TITULO_TOP,
            left: PAD_X,
            right: PAD_X,
            bottom: 0.0,
        })
        .width(w)
        .height(TITULO)
        .into()
}

/// El rango (`.rango`): los chips como un control de un borde, la letra `apagado` y la del elegido en tinta, con su
/// pastilla detrás. Cada uno manda su `Chip.button`. Con lo que mide.
fn rango<'a>(
    name: &'a str,
    id: &'a str,
    chips: &'a [Chip],
    p: &Placed,
) -> (Element<'a, Message>, f32) {
    let chips: Vec<&'a Chip> = chips.iter().take(MAX_CHIPS).collect();
    if chips.is_empty() {
        return (space().into(), 0.0);
    }
    let alpha = p.alpha;
    let textos: Vec<String> = chips
        .iter()
        .map(|c| cut(&c.text, MAX_CHIP).into_owned())
        .collect();
    let anchos: Vec<f32> = textos
        .iter()
        .map(|t| mono_w(t, p.advance, LETRA) + 2.0 * BOTON_X)
        .collect();
    let dentro: f32 = anchos.iter().sum();
    let botones = row(chips.iter().zip(textos).zip(&anchos).map(|((c, t), &bw)| {
        let color = if c.pressed {
            look::tinta()
        } else {
            look::apagado()
        };
        bare(
            container(texto(t, LETRA, color, alpha))
                .center_x(bw)
                .center_y(BOTON_H),
        )
        .width(bw)
        .height(BOTON_H)
        .on_press_with(on(name, id, &c.button))
        .into()
    }));
    let mut capa = stack![space().width(dentro).height(BOTON_H)];
    if let Some(i) = chips.iter().position(|c| c.pressed) {
        let x: f32 = anchos[..i].iter().sum();
        let fondo = Color {
            a: PASTILLA_FONDO,
            ..look::tinta()
        };
        let pastilla = column![
            raya(anchos[i], BOTON_H - PASTILLA_RAYA, fade(fondo, alpha)),
            raya(anchos[i], PASTILLA_RAYA, fade(look::tinta(), alpha)),
        ];
        capa = capa.push(pin(pastilla).position(Point::new(x, 0.0)));
    }
    let borde = fade(look::linea_suave(), alpha);
    let control = container(capa.push(botones))
        .padding(RANGO_PAD + 1.0)
        .style(move |_| {
            container::Style::default().border(iced::Border {
                color: borde,
                width: 1.0,
                radius: 0.0.into(),
            })
        });
    (control.into(), dentro + 2.0 * (RANGO_PAD + 1.0))
}

/// El asiento (`.registro .asiento`): hasta cuatro totales y la doble raya que los cierra.
fn asiento<'a>(l: &Ledger, w: f32, p: &Placed) -> Element<'a, Message> {
    let alpha = p.alpha;
    let ancho = (w - 2.0 * PAD_X).max(0.0);
    let total_h = CHICA + TOTAL_GAP + MAYOR + TOTAL_GAP + CHICA;
    let orilla = |i: usize| if i == 0 { 0.0 } else { 1.0 + TOTAL_PAD };
    let minimos: [f32; 4] = std::array::from_fn(|i| {
        let t = l
            .totals
            .get(i)
            .map_or(0.0, |t| total_w(t, i == 0, p.advance));
        orilla(i) + t + TOTAL_PAD
    });
    let anchos = pistas(minimos, ancho);
    let columnas = anchos.into_iter().enumerate().map(|(i, cw)| {
        let (izq, raya_w) = if i == 0 { (0.0, 0.0) } else { (TOTAL_PAD, 1.0) };
        let room = (cw - raya_w - izq - TOTAL_PAD).max(0.0);
        let dentro: Element<'a, Message> = match l.totals.get(i) {
            Some(t) => total(t, i == 0, room, p),
            None => space().into(),
        };
        let mut c = row![];
        if i > 0 {
            c = c.push(raya(1.0, total_h, fade(look::linea_suave(), alpha)));
        }
        c.push(container(dentro).padding(Padding {
            left: izq,
            right: TOTAL_PAD,
            ..Padding::ZERO
        }))
        .width(cw)
        .into()
    });
    let fuerte = fade(look::linea_fuerte(), alpha);
    let doble = column![
        raya(Fill, 1.0, fuerte),
        space().height(DOBLE_HUECO),
        raya(Fill, 1.0, fuerte),
    ];
    container(column![
        row(columnas),
        space().height(ASIENTO_BOTTOM),
        doble
    ])
    .padding(Padding {
        top: ASIENTO_TOP,
        left: PAD_X,
        right: PAD_X,
        bottom: 0.0,
    })
    .width(w)
    .height(ASIENTO)
    .into()
}

/// Lo que mide a lo ancho un total entero: lo más ancho de su rótulo, su valor y su cambio.
fn total_w(t: &Total, mayor: bool, advance: f32) -> f32 {
    let size = if mayor { MAYOR } else { MENOR };
    let label = mono_w(&cut(&t.label, MAX_LABEL).to_uppercase(), advance, ROTULO);
    let valor = ancho(&cut(&t.value, MAX_CHARS), DISPLAY_FONT, size);
    let mut cambio = mono_w(&cut(&t.change, MAX_CHARS), advance, CHICA);
    if !t.note.is_empty() {
        cambio += adv(advance, CHICA) + mono_w(&cut(&t.note, MAX_CHARS), advance, CHICA);
    }
    label.max(valor).max(cambio)
}

/// Lo ancho de las columnas del asiento en `ancho`, como las reparte la rejilla del boceto (`1.5fr 1fr 1fr 1fr`): en
/// proporción a `FRACCIONES`, pero ninguna menos que su `minimo` (un `fr` no baja de lo que mide su contenido); las que
/// lo necesitan se quedan en él y las demás se reparten lo que queda. Si los mínimos no caben, en proporción: lo que no
/// quepa se corta con «…» en vez de salirse de la hoja.
fn pistas(minimos: [f32; 4], ancho: f32) -> [f32; 4] {
    let suma: f32 = FRACCIONES.iter().sum();
    if minimos.iter().sum::<f32>() > ancho {
        return FRACCIONES.map(|f| ancho * f / suma);
    }
    let mut fijas = [false; 4];
    loop {
        let libre = ancho
            - (0..4)
                .filter(|&i| fijas[i])
                .map(|i| minimos[i])
                .sum::<f32>();
        let partes: f32 = (0..4).filter(|&i| !fijas[i]).map(|i| FRACCIONES[i]).sum();
        let fr = if partes > 0.0 {
            (libre / partes).max(0.0)
        } else {
            0.0
        };
        let crecen: Vec<usize> = (0..4)
            .filter(|&i| !fijas[i] && FRACCIONES[i] * fr < minimos[i])
            .collect();
        if crecen.is_empty() {
            return std::array::from_fn(|i| {
                if fijas[i] {
                    minimos[i]
                } else {
                    FRACCIONES[i] * fr
                }
            });
        }
        for i in crecen {
            fijas[i] = true;
        }
    }
}

/// Un total (`.total`) en `room`: su rótulo, su valor en Fraunces (grande, el `mayor`) alineado abajo y su cambio, con
/// el signo en `suave` y la nota en `apagado`.
fn total<'a>(t: &Total, mayor: bool, room: f32, p: &Placed) -> Element<'a, Message> {
    let alpha = p.alpha;
    let size = if mayor { MAYOR } else { MENOR };
    let label = cortar(
        &cut(&t.label, MAX_LABEL).to_uppercase(),
        adv(p.advance, ROTULO),
        room,
    );
    let valor = cortado(&cut(&t.value, MAX_CHARS), DISPLAY_FONT, size, room);
    let cambio = cabe(&t.change, p.advance, CHICA, room);
    let espacio = adv(p.advance, CHICA);
    let nota = cabe(
        &t.note,
        p.advance,
        CHICA,
        room - mono_w(&cambio, p.advance, CHICA) - espacio,
    );
    let mut linea_cambio = row![texto(cambio, CHICA, look::suave(), alpha)].spacing(espacio);
    if !nota.is_empty() {
        linea_cambio = linea_cambio.push(texto(nota, CHICA, look::apagado(), alpha));
    }
    column![
        rotulo(label, alpha),
        space().height(TOTAL_GAP),
        container(linea(valor, DISPLAY_FONT, size, size, look::tinta(), alpha)).align_bottom(MAYOR),
        space().height(TOTAL_GAP),
        linea_cambio,
    ]
    .into()
}

/// El rótulo de una sección (`.seccion`) en `w`, a `izq` del borde izquierdo y `PAD_X` del derecho, con su `nota` a la
/// derecha (como el promedio de «Por día»).
fn seccion<'a>(titulo: &str, nota: &str, w: f32, izq: f32, p: &Placed) -> Element<'a, Message> {
    let alpha = p.alpha;
    let room = (w - izq - PAD_X).max(0.0);
    let nota = cabe(nota, p.advance, CHICA, room / 2.0);
    let nota_w = mono_w(&nota, p.advance, CHICA);
    let titulo = cortar(
        &cut(titulo, MAX_CHARS).to_uppercase(),
        adv(p.advance, ROTULO),
        room - nota_w - GAP,
    );
    let mut fila = row![container(rotulo(titulo, alpha)).width(Fill)].align_y(Bottom);
    if !nota.is_empty() {
        fila = fila.push(texto(nota, CHICA, look::apagado(), alpha));
    }
    container(fila)
        .padding(Padding {
            top: SECCION_TOP,
            left: izq,
            right: PAD_X,
            bottom: 0.0,
        })
        .width(w)
        .height(SECCION)
        .into()
}

/// Abajo (`.registro .abajo`): los proyectos y, a su derecha, los lados si son dos o más.
fn abajo_view<'a>(
    name: &'a str,
    id: &'a str,
    l: &'a Ledger,
    sel: Option<usize>,
    w: f32,
    p: &Placed,
) -> Element<'a, Message> {
    let izq = (w - LADOS_W - ABAJO_GAP).max(0.0);
    let room = (izq - PAD_X).max(0.0);
    let filas = l
        .projects
        .iter()
        .take(MAX_PROYECTOS)
        .enumerate()
        .map(|(i, s)| proyecto(name, id, s, sel.map(|e| e == i), room, p));
    let mut renglones = column(filas);
    if let Some(r) = &l.rest {
        renglones = renglones.push(resto(r, sel.is_some(), room, p));
    }
    let proyectos = column![
        seccion(&l.projects_label, "", izq, PAD_X, p),
        container(renglones).padding(Padding {
            top: PROY_TOP,
            left: PAD_X,
            ..Padding::ZERO
        }),
    ]
    .width(izq);
    let lados: Element<'a, Message> = if l.sides.len() >= 2 {
        lados(l, p)
    } else {
        space().width(LADOS_W).into()
    };
    row![proyectos, space().width(ABAJO_GAP), lados]
        .width(w)
        .height(abajo(l))
        .into()
}

/// Un proyecto (`.registro .proy`) en `room`: nombre, barra en marcas, monto y porcentaje. `elegido` dice si hay uno
/// elegido y si es este: el elegido va en óxido, los otros al 42 %. El renglón entero es su botón.
fn proyecto<'a>(
    name: &'a str,
    id: &'a str,
    s: &'a Share,
    elegido: Option<bool>,
    room: f32,
    p: &Placed,
) -> Element<'a, Message> {
    let alpha = p.alpha * if elegido == Some(false) { OTROS } else { 1.0 };
    let (tinta, marcas) = if elegido == Some(true) {
        (look::oxido(), look::oxido())
    } else {
        let t = look::tinta();
        (
            t,
            Color {
                a: TINTA_BARRA,
                ..t
            },
        )
    };
    let [nombre_w, monto_w, pct_w] = PROY_COLS;
    let barra_w = (room - nombre_w - monto_w - pct_w - 3.0 * PROY_GAP).max(0.0);
    let fila = row![
        container(texto(
            cabe(&s.name, p.advance, LETRA, nombre_w),
            LETRA,
            tinta,
            alpha
        ))
        .width(nombre_w),
        container(barra(s.ratio, barra_w, fade(marcas, alpha))).width(barra_w),
        container(texto(
            cabe(&s.value, p.advance, LETRA, monto_w),
            LETRA,
            tinta,
            alpha
        ))
        .width(monto_w)
        .align_x(Right),
        container(texto(
            cabe(&s.pct, p.advance, LETRA, pct_w),
            LETRA,
            look::apagado(),
            alpha
        ))
        .width(pct_w)
        .align_x(Right),
    ]
    .spacing(PROY_GAP)
    .align_y(Center)
    .width(room)
    .height(PROY_H);
    match &s.button {
        Some(b) => bare(fila).on_press_with(on(name, id, b)).into(),
        None => fila.into(),
    }
}

/// La barra de un proyecto de `w`: `ratio` de ella, redondeado hacia abajo a `MARCA_PASO`, en marcas de `MARCA`. Un
/// `ratio` que no es un número, ninguna.
fn barra<'a>(ratio: f32, w: f32, color: Color) -> Element<'a, Message> {
    let r = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let n = (r * w / MARCA_PASO).floor() as usize;
    row((0..n).map(|_| raya(MARCA, BARRA_H, color)))
        .spacing(MARCA_PASO - MARCA)
        .into()
}

/// El resto (`.proy.resto`) en `room`: todo en `apagado`, sus nombres en lugar de la barra y sin botón; al 42 % si hay
/// un proyecto elegido.
fn resto<'a>(r: &Rest, hay_elegido: bool, room: f32, p: &Placed) -> Element<'a, Message> {
    let alpha = p.alpha * if hay_elegido { OTROS } else { 1.0 };
    let c = look::apagado();
    let [nombre_w, monto_w, pct_w] = PROY_COLS;
    let nombres_w = (room - nombre_w - monto_w - pct_w - 3.0 * PROY_GAP).max(0.0);
    row![
        container(texto(
            cabe(&r.text, p.advance, LETRA, nombre_w),
            LETRA,
            c,
            alpha
        ))
        .width(nombre_w),
        container(texto(
            cabe(&r.names, p.advance, CHICA, nombres_w),
            CHICA,
            c,
            alpha
        ))
        .width(nombres_w),
        container(texto(
            cabe(&r.value, p.advance, LETRA, monto_w),
            LETRA,
            c,
            alpha
        ))
        .width(monto_w)
        .align_x(Right),
        container(texto(
            cabe(&r.pct, p.advance, LETRA, pct_w),
            LETRA,
            c,
            alpha
        ))
        .width(pct_w)
        .align_x(Right),
    ]
    .spacing(PROY_GAP)
    .align_y(Center)
    .width(room)
    .height(PROY_H)
    .into()
}

/// Los lados (`.registro .partida`, `.lado`): su rótulo, la barra partida en proporción a cada `ratio` y un renglón por
/// lado con su monto y su porcentaje.
fn lados<'a>(l: &Ledger, p: &Placed) -> Element<'a, Message> {
    let alpha = p.alpha;
    let room = LADOS_W - PAD_X;
    let n = l.sides.len();
    let libre = (room - PARTIDA_GAP * n.saturating_sub(1) as f32).max(0.0);
    let pesos: Vec<f32> = l
        .sides
        .iter()
        .map(|s| {
            if s.ratio.is_finite() {
                s.ratio.max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let suma: f32 = pesos.iter().sum();
    let partes = pesos.iter().enumerate().map(|(i, &v)| {
        let parte = if suma > 0.0 && suma.is_finite() {
            libre * v / suma
        } else {
            libre / n as f32
        };
        let a = if i == 0 { PRIMERO } else { SEGUNDOS };
        let color = Color { a, ..look::tinta() };
        raya(parte, BARRA_H, fade(color, alpha))
    });
    let mut c = column![
        seccion(&l.sides_label, "", LADOS_W, 0.0, p),
        space().height(PARTIDA_TOP),
        row(partes).spacing(PARTIDA_GAP),
        space().height(PARTIDA - PARTIDA_TOP - BARRA_H),
    ];
    for s in &l.sides {
        c = c.push(lado(s, room, p));
    }
    c.width(LADOS_W).into()
}

/// Un lado (`.lado`) en `room`: su nombre, su monto en Fraunces 20 y su porcentaje en `apagado`, alineados abajo.
fn lado<'a>(s: &Share, room: f32, p: &Placed) -> Element<'a, Message> {
    let alpha = p.alpha;
    let monto = cortado(&cut(&s.value, MAX_CHARS), DISPLAY_FONT, MONTO, room / 2.0);
    let monto_w = ancho(&monto, DISPLAY_FONT, MONTO);
    let nombre = cabe(
        &s.name,
        p.advance,
        LETRA,
        room - monto_w - PCT_W - 2.0 * LADO_GAP,
    );
    let fila = row![
        container(texto(nombre, LETRA, look::tinta(), alpha)).width(Fill),
        linea(monto, DISPLAY_FONT, MONTO, MONTO, look::tinta(), alpha),
        container(texto(
            cabe(&s.pct, p.advance, LETRA, PCT_W),
            LETRA,
            look::apagado(),
            alpha
        ))
        .width(PCT_W)
        .align_x(Right),
    ]
    .spacing(LADO_GAP)
    .align_y(Bottom);
    container(fila)
        .padding(Padding {
            top: LADO - MONTO,
            ..Padding::ZERO
        })
        .width(room)
        .height(LADO)
        .into()
}

#[cfg(test)]
mod tests {
    use iced::advanced::Layout as Placement;
    use iced::advanced::layout::Limits;
    use iced::advanced::renderer::{Headless, Style};
    use iced::advanced::widget::Tree;
    use iced::{Color, Point, Rectangle, Size, Theme, mouse};
    use tsuba_plugin::{Anchor, Chip, Column, Rest, Row, Share, ToPlugin, Tone, Total};

    use super::*;
    use crate::header::tests::{headless, is, px};
    use crate::look::{self, SWAP};
    use crate::panel_proyecto::tests::{donde, hay, textos};
    use crate::registro_dias::{self, columna_x};
    use crate::sheet_spec::lista;
    use crate::sheet_spec::tests::{bright, click_in, opened, to_uno};

    /// Una ventana alta: lo de arriba cabe entero sobre la tabla.
    const ALTA: Size = Size::new(1200.0, 1000.0);

    /// El gasto por día del boceto (`MES`), del dom 15 nov al lun 14 dic: el pico, el jue 3 dic.
    const MES: [f32; 30] = [
        2.84, 8.31, 11.39, 7.83, 10.68, 9.63, 2.02, 3.41, 7.61, 10.05, 7.81, 7.94, 10.0, 4.39,
        2.23, 8.76, 11.24, 13.22, 19.8, 9.82, 4.85, 1.99, 12.68, 10.66, 9.63, 9.44, 10.8, 5.07,
        2.8, 9.8,
    ];
    const PICO: usize = 18;
    /// Las partes de cada columna: los cuatro proyectos y el resto.
    const PARTES: [f32; 5] = [0.4, 0.25, 0.2, 0.1, 0.05];

    fn parte(name: &str, value: &str, pct: &str, ratio: f32) -> Share {
        Share {
            name: name.into(),
            value: value.into(),
            pct: pct.into(),
            ratio,
            button: Some(format!("proyecto:{name}")),
        }
    }

    fn total(label: &str, value: &str, change: &str, note: &str) -> Total {
        Total {
            label: label.into(),
            value: value.into(),
            change: change.into(),
            note: note.into(),
        }
    }

    /// El registro del boceto en «Mes», con sus datos inventados.
    fn registro() -> Ledger {
        let columns = MES
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                // Los lunes llevan su fecha bajo la base: el 16, 23 y 30 nov, y el 7 y 14 dic.
                let dia = 15 + i;
                let fecha = if dia <= 30 {
                    format!("{dia} nov")
                } else {
                    format!("{} dic", dia - 30)
                };
                Column {
                    label: if i % 7 == 1 {
                        fecha.clone()
                    } else {
                        String::new()
                    },
                    when: fecha,
                    value: format!("${v:.2}"),
                    height: v / MES[PICO],
                    parts: PARTES.to_vec(),
                    mark: if i == PICO {
                        "pico · jue 3 dic · $19.80".into()
                    } else {
                        String::new()
                    },
                    future: false,
                }
            })
            .collect();
        Ledger {
            kanji: Some('費'),
            hint: "⌘⇧U".into(),
            dates: "15 nov – 14 dic".into(),
            totals: vec![
                total("Gasto", "$246.70", "+21 %", "vs. mes previo"),
                total("Tokens", "61.3 M", "+27 %", ""),
                total("Con agente", "88 h 20 min", "+14 %", ""),
                total("Sesiones", "152", "−6 %", ""),
            ],
            axis: "日 · Por día".into(),
            average: "prom. $8.22 al día".into(),
            columns,
            projects_label: "陣 · Por proyecto".into(),
            projects: vec![
                parte("tsuba", "$118.40", "48 %", 1.0),
                parte("kandy", "$52.10", "21 %", 0.44),
                parte("kiosko-api", "$38.60", "16 %", 0.326),
                parte("dojo-web", "$21.90", "9 %", 0.185),
            ],
            rest: Some(Rest {
                text: "+2 más".into(),
                names: "notas, cartas".into(),
                value: "$15.70".into(),
                pct: "6 %".into(),
            }),
            sides_label: "側 · Por lado".into(),
            sides: vec![
                Share {
                    button: None,
                    ..parte("Personal", "$186.20", "75 %", 0.755)
                },
                Share {
                    button: None,
                    ..parte("Trabajo", "$60.50", "25 %", 0.245)
                },
            ],
            rows_label: "録 · Sesiones".into(),
            selected: None,
            art: Some("taisho".into()),
        }
    }

    /// La hoja del consumo con `l`: el rango, los nombres de las columnas, unas sesiones y el pie.
    fn hoja(l: Ledger) -> Sheet {
        let fila = |cells: &[&str], tone: Tone| Row::Cells {
            cells: cells.iter().map(|c| ((*c).into(), tone.clone())).collect(),
        };
        let mut rows = vec![fila(
            &[
                "proyecto",
                "rama",
                "título",
                "modelo",
                "duración",
                "tokens",
                "$",
            ],
            Tone::Dim,
        )];
        rows.extend((0..6).map(|i| {
            fila(
                &[
                    "kandy",
                    "main",
                    "Reloj con segundos",
                    "sonnet",
                    "18 min",
                    "210 k",
                    "$0.90",
                ][..]
                    .iter()
                    .map(|c| if i % 2 == 0 { *c } else { "notas" })
                    .collect::<Vec<_>>(),
                Tone::Ink,
            )
        }));
        rows.push(Row::Note {
            text: "152 sesiones · 19 sin costo".into(),
            tone: Tone::Dim,
        });
        Sheet {
            label: "CONSUMO".into(),
            title: "los últimos 30 días".into(),
            chips: ["Hoy", "Semana", "Mes"]
                .iter()
                .map(|t| Chip {
                    text: (*t).into(),
                    pressed: *t == "Mes",
                    button: format!("rango:{}", t.to_lowercase()),
                })
                .collect(),
            rows,
            max_h: 520.0,
            ledger: Some(Box::new(l)),
            ..Sheet::default()
        }
    }

    /// La hoja `s` abierta al centro de una ventana `ALTA`, ya entrada, y su rect.
    fn abierta(s: Sheet) -> (crate::app::App, Rect) {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let mut app = opened(s, Anchor::Center);
        let _ = app.update(Message::Window(iced::window::Event::Resized(ALTA)));
        let _ = app.update(Message::Frame(app.now + SWAP));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        (app, at)
    }

    /// La vista de `app` dibujada en una ventana `ALTA` con el puntero en `cursor`.
    fn dibujada(app: &crate::app::App, cursor: mouse::Cursor) -> Vec<u8> {
        let mut renderer = headless();
        let mut element = app.view();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, ALTA));
        element.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Style::default(),
            Placement::new(&node),
            cursor,
            &Rectangle::with_size(ALTA),
        );
        let shot = iced::Size::new(ALTA.width as u32, ALTA.height as u32);
        Headless::screenshot(&mut renderer, shot, 1.0, Color::BLACK)
    }

    fn oxido(p: [u8; 3]) -> bool {
        is(p, look::oxido())
    }

    /// Dónde están en la ventana el lienzo de los días de la hoja en `at` y su base.
    fn dias_en(at: Rect) -> (f32, f32) {
        let y = at.y + 1.0 + CABEZA + TITULO + ASIENTO + SECCION;
        (y, y + DIAS - registro_dias::ABAJO)
    }

    /// Los px óxido de `[x, x + w) × [y, y + h)`.
    fn oxidos(pixels: &[u8], (x, y, w, h): (f32, f32, f32, f32)) -> usize {
        let mut n = 0;
        for row in y as usize..(y + h) as usize {
            for col in x as usize..(x + w) as usize {
                n += usize::from(oxido(px(pixels, ALTA.width, col as f32, row as f32)));
            }
        }
        n
    }

    /// El px del medio de la columna `i`, `arriba` px sobre la base.
    fn en_columna(pixels: &[u8], at: Rect, i: usize, n: usize, arriba: f32) -> [u8; 3] {
        let (_, base) = dias_en(at);
        let x = at.x + 1.0 + columna_x(i, n, at.w - 2.0) + 1.0;
        px(pixels, ALTA.width, x, base - arriba)
    }

    #[test]
    fn the_peak_is_rust_and_nothing_else_is() {
        let l = registro();
        let n = l.columns.len();
        let (app, at) = abierta(hoja(l.clone()));
        let pixels = dibujada(&app, mouse::Cursor::Unavailable);
        // En el pico, óxido; en las demás, no.
        for i in 0..n {
            let p = en_columna(&pixels, at, i, n, 2.0);
            assert_eq!(oxido(p), i == PICO, "columna {i}: {p:?}");
        }
        // Fuera de los días no hay óxido; en ellos, solo cerca del pico (su columna y su marca).
        let (dias, _) = dias_en(at);
        let hoja_entera = (at.x, at.y, at.w, at.h);
        let banda = (at.x, dias, at.w, DIAS);
        let pico_x = at.x + 1.0 + columna_x(PICO, n, at.w - 2.0);
        let cerca = (pico_x - 200.0, dias, 400.0, DIAS);
        assert!(oxidos(&pixels, cerca) > 0);
        assert_eq!(oxidos(&pixels, hoja_entera), oxidos(&pixels, banda));
        assert_eq!(oxidos(&pixels, banda), oxidos(&pixels, cerca));
        // Con un proyecto elegido, su parte en cada columna y su renglón van en óxido; lo demás no.
        let (app, at) = abierta(hoja(Ledger {
            selected: Some(1),
            ..l.clone()
        }));
        let pixels = dibujada(&app, mouse::Cursor::Unavailable);
        let i = 17;
        let alto = MES[i] / MES[PICO] * (DIAS - registro_dias::ARRIBA - registro_dias::ABAJO);
        let medio_de = |k: usize| {
            let antes: f32 = PARTES[..k].iter().sum();
            alto * (antes + PARTES[k] / 2.0)
        };
        assert!(oxido(en_columna(&pixels, at, i, n, medio_de(1))));
        assert!(!oxido(en_columna(&pixels, at, i, n, medio_de(0))));
        assert!(!oxido(en_columna(&pixels, at, PICO, n, 2.0)));
        let textos = textos(&app);
        let renglon = |t: &str| {
            let r = donde(&textos, t);
            (at.x, r.y - 8.0, at.w, r.height + 16.0)
        };
        assert!(oxidos(&pixels, renglon("kandy")) > 0, "su renglón");
        assert_eq!(oxidos(&pixels, renglon("tsuba")), 0);
    }

    #[test]
    fn a_day_tells_its_value_under_the_pointer() {
        let l = registro();
        let n = l.columns.len();
        let (app, at) = abierta(hoja(l));
        let (_, base) = dias_en(at);
        let i = 10;
        let x = at.x + 1.0 + columna_x(i, n, at.w - 2.0) + 1.0;
        let quieta = dibujada(&app, mouse::Cursor::Unavailable);
        let encima = dibujada(&app, mouse::Cursor::Available(Point::new(x, base - 4.0)));
        // La columna se enciende en tinta y, sobre ella, sale lo que dice.
        assert!(!bright(&en_columna(&quieta, at, i, n, 2.0)));
        assert!(bright(&en_columna(&encima, at, i, n, 2.0)));
        let alto = MES[i] / MES[PICO] * (DIAS - registro_dias::ARRIBA - registro_dias::ABAJO);
        let arriba = (x - 60.0, base - alto - 8.0 - 11.0, 120.0, 11.0);
        let claros = |p: &[u8]| {
            let (x, y, w, h) = arriba;
            (y as usize..(y + h) as usize)
                .flat_map(|r| (x as usize..(x + w) as usize).map(move |c| (c, r)))
                .filter(|&(c, r)| bright(&px(p, ALTA.width, c as f32, r as f32)))
                .count()
        };
        assert_eq!(claros(&quieta), 0);
        assert!(claros(&encima) > 0);
    }

    #[test]
    fn the_ledger_reads_like_the_mock() {
        let l = registro();
        let s = hoja(l.clone());
        let (app, at) = abierta(s.clone());
        let t = lista(&s, at);
        let fijo = crate::sheet_spec::cabeza_h(&s.rows[..t.cabeza]);
        assert_eq!(t.arriba - fijo, arriba(&l), "lo de arriba cabe entero");
        let textos = textos(&app);
        // Cada grupo, entero debajo del anterior.
        let grupos: [&[&str]; 6] = [
            &["費 · CONSUMO", "⌘⇧U", "×"],
            &[
                "los últimos 30 días",
                "15 nov – 14 dic",
                "Hoy",
                "Semana",
                "Mes",
            ],
            &[
                "GASTO",
                "$246.70",
                "+21 %",
                "vs. mes previo",
                "TOKENS",
                "61.3 M",
                "CON AGENTE",
                "88 h 20 min",
                "SESIONES",
                "152",
                "−6 %",
            ],
            &["日 · POR DÍA", "prom. $8.22 al día"],
            &[
                "陣 · POR PROYECTO",
                "tsuba",
                "$118.40",
                "48 %",
                "kandy",
                "dojo-web",
                "+2 más",
                "notas, cartas",
                "側 · POR LADO",
                "Personal",
                "$186.20",
                "Trabajo",
            ],
            &["録 · SESIONES"],
        ];
        let mut sobre = at.y;
        for g in grupos {
            let rects: Vec<_> = g.iter().map(|t| donde(&textos, t)).collect();
            let arriba = rects.iter().map(|r| r.y).fold(f32::INFINITY, f32::min);
            let abajo = rects.iter().map(|r| r.y + r.height).fold(0.0, f32::max);
            assert!(
                arriba >= sobre - 0.5,
                "{g:?} empieza en {arriba}, sobre {sobre}"
            );
            sobre = abajo;
            // Y dentro de la hoja.
            for r in rects {
                assert!(r.x >= at.x && r.x + r.width <= at.x + at.w, "{g:?}: {r:?}");
            }
        }
        // Los proyectos, de arriba abajo, y los totales, de izquierda a derecha.
        let y = |t: &str| donde(&textos, t).y;
        assert!(
            y("tsuba") < y("kandy") && y("kandy") < y("dojo-web") && y("dojo-web") < y("+2 más")
        );
        let x = |t: &str| donde(&textos, t).x;
        assert!(
            x("GASTO") < x("TOKENS")
                && x("TOKENS") < x("CON AGENTE")
                && x("CON AGENTE") < x("SESIONES")
        );
        // La tabla sigue abajo, con su encabezado.
        assert!(y("proyecto") > y("録 · SESIONES"));
        // La cabeza de siempre ya no está: el rango va una vez.
        assert_eq!(textos.iter().filter(|(t, _)| t == "Mes").count(), 1);
        if let Ok(out) = std::env::var("TSUBA_REGISTRO_PNG") {
            guardar(&app, at, &out);
        }
    }

    /// La hoja en `at` a 2x, en PNG en `out`, para compararla a ojo con el boceto:
    /// `TSUBA_REGISTRO_PNG=registro.png cargo test -p tsuba the_ledger_reads_like_the_mock`.
    fn guardar(app: &crate::app::App, at: Rect, out: &str) {
        const ZOOM: u32 = 2;
        let vista = app.view();
        let mut tree = Tree::new(vista.as_widget());
        let pixels = crate::header::tests::render_a(ZOOM, &Theme::Dark, &mut tree, vista, ALTA);
        let ancho = ALTA.width as u32 * ZOOM;
        let (x, y) = (at.x as u32 * ZOOM, at.y as u32 * ZOOM);
        let (w, h) = (at.w as u32 * ZOOM, at.h as u32 * ZOOM);
        let recorte: Vec<u8> = pixels
            .chunks_exact(ancho as usize * 4)
            .skip(y as usize)
            .take(h as usize)
            .flat_map(|fila| &fila[x as usize * 4..(x + w) as usize * 4])
            .copied()
            .collect();
        ::image::save_buffer(out, &recorte, w, h, ::image::ExtendedColorType::Rgba8).unwrap();
    }

    #[test]
    fn the_totals_share_the_width_like_the_grid() {
        // Sin mínimos, 1.5 : 1 : 1 : 1.
        assert_eq!(pistas([0.0; 4], 450.0), [150.0, 100.0, 100.0, 100.0]);
        // Una que no cabe se queda en lo suyo y las demás se reparten lo que queda.
        assert_eq!(
            pistas([0.0, 135.0, 0.0, 0.0], 450.0),
            [135.0, 135.0, 90.0, 90.0]
        );
        // Si los mínimos no caben, en proporción.
        assert_eq!(pistas([200.0; 4], 450.0), [150.0, 100.0, 100.0, 100.0]);
    }

    #[test]
    fn a_narrow_sheet_cuts_instead_of_spilling() {
        let (mut app, _) = abierta(hoja(registro()));
        let angosta = Size::new(700.0, ALTA.height);
        let _ = app.update(Message::Window(iced::window::Event::Resized(angosta)));
        let _ = app.update(Message::Frame(app.now + SWAP));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert!(at.w < ANCHO, "{at:?}");
        let textos = textos(&app);
        for (t, r) in textos
            .iter()
            .filter(|(_, r)| r.y > at.y && r.y < at.y + arriba(&registro()))
        {
            assert!(
                r.x >= at.x && r.x + r.width <= at.x + at.w + 0.5,
                "«{t}»: {r:?} en {at:?}"
            );
        }
    }

    #[test]
    fn sides_need_two() {
        // Con dos proyectos, la columna de los lados es la más alta: con uno solo, lo de arriba mide menos.
        let dos = Ledger {
            projects: registro().projects[..2].to_vec(),
            rest: None,
            ..registro()
        };
        let uno = Ledger {
            sides: dos.sides[..1].to_vec(),
            ..dos.clone()
        };
        assert!(arriba(&uno) < arriba(&dos));
        let (app, _) = abierta(hoja(dos));
        assert!(hay(&textos(&app), "側 · POR LADO"));
        assert!(hay(&textos(&app), "Trabajo"));
        let (app, _) = abierta(hoja(uno));
        assert!(!hay(&textos(&app), "側 · POR LADO"));
        assert!(!hay(&textos(&app), "Personal"));
    }

    #[test]
    fn an_empty_ledger_draws_without_marks() {
        let vacio = Ledger {
            columns: (0..24)
                .map(|h| Column {
                    label: if h % 6 == 0 {
                        format!("{h} h")
                    } else {
                        String::new()
                    },
                    when: format!("{h}:00"),
                    value: "sin uso".into(),
                    future: h > 20,
                    ..Column::default()
                })
                .collect(),
            projects: Vec::new(),
            rest: None,
            sides: Vec::new(),
            selected: Some(0),
            ..registro()
        };
        let (app, at) = abierta(hoja(vacio));
        let pixels = dibujada(&app, mouse::Cursor::Unavailable);
        assert_eq!(oxidos(&pixels, (at.x, at.y, at.w, at.h)), 0);
        // Lo que no es un número tampoco rompe nada.
        let raro = Ledger {
            columns: vec![Column {
                height: f32::NAN,
                parts: vec![f32::INFINITY, -1.0, f32::NAN],
                ..Column::default()
            }],
            projects: vec![Share {
                ratio: f32::NAN,
                ..parte("kandy", "$1.00", "100 %", 0.0)
            }],
            ..registro()
        };
        let (app, _) = abierta(hoja(raro));
        let _ = dibujada(&app, mouse::Cursor::Unavailable);
    }

    #[test]
    fn a_click_on_a_project_goes_to_the_plugin() {
        let (mut app, _) = abierta(hoja(registro()));
        let medio = |r: Rectangle| Point::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
        let kandy = medio(donde(&textos(&app), "kandy"));
        click_in(&mut app, kandy, ALTA);
        let semana = medio(donde(&textos(&app), "Semana"));
        click_in(&mut app, semana, ALTA);
        // El resto no es botón.
        let resto = medio(donde(&textos(&app), "+2 más"));
        click_in(&mut app, resto, ALTA);
        let clicked = |button: &str| ToPlugin::Clicked {
            layer: "agente".into(),
            button: button.into(),
        };
        assert_eq!(
            to_uno(&app),
            [clicked("proyecto:kandy"), clicked("rango:semana")]
        );
        // «×» cierra la capa, como Esc.
        let equis = medio(donde(&textos(&app), "×"));
        click_in(&mut app, equis, ALTA);
        assert_eq!(app.layers.top(), None);
        assert!(
            to_uno(&app)
                .iter()
                .any(|m| matches!(m, ToPlugin::LayerClosed { layer } if layer == "agente"))
        );
    }

    fn lado(name: &str) -> Share {
        Share {
            name: name.into(),
            ..Share::default()
        }
    }

    #[test]
    fn the_top_counts_its_bands() {
        let solo = Ledger::default();
        let sin_lados =
            CABEZA + TITULO + ASIENTO + SECCION + DIAS + SECCION + PROY_TOP + SECCION + MESA_TOP;
        assert_eq!(arriba(&solo), sin_lados);
        // Hasta cuatro proyectos y el resto: un renglón cada uno.
        let llenos = Ledger {
            projects: (0..6).map(|i| lado(&format!("p{i}"))).collect(),
            rest: Some(Rest::default()),
            ..Ledger::default()
        };
        assert_eq!(arriba(&llenos), sin_lados + 5.0 * PROY_H);
        // Un lado no se dibuja; dos, sí, junto a los proyectos: cuenta el más alto.
        let uno = Ledger {
            sides: vec![lado("casa")],
            ..Ledger::default()
        };
        assert_eq!(arriba(&uno), sin_lados);
        let dos = Ledger {
            sides: vec![lado("casa"), lado("trabajo")],
            ..Ledger::default()
        };
        let lados = SECCION + PARTIDA + 2.0 * LADO;
        assert_eq!(arriba(&dos), sin_lados - SECCION - PROY_TOP + lados);
        assert_eq!(
            arriba(&Ledger {
                sides: dos.sides.clone(),
                ..llenos.clone()
            }),
            arriba(&llenos)
        );
    }

    #[test]
    fn a_short_layer_cuts_the_top_not_the_table() {
        let l = Ledger::default();
        let at = |h: f32| Rect {
            x: 0.0,
            y: 0.0,
            w: ANCHO,
            h,
        };
        assert_eq!(alto(&l, at(2_000.0), 26.0), arriba(&l));
        assert_eq!(alto(&l, at(300.0), 26.0), 300.0 - 2.0 - 26.0 - ROW_H);
        assert_eq!(alto(&l, at(20.0), 26.0), 0.0);
    }
}
