//! La hoja del consumo con su registro (boceto `consumo.html`, propuesta 1 «Registro», `.registro`). `sheet_view` la
//! dibuja cuando la hoja trae `Sheet.ledger`:
//! - tan alta como lo que lleva, hasta casi todo el cuerpo (24 px arriba y abajo), y tan ancha como su tabla, al menos
//!   `ANCHO` (`sheet_spec::sheet_rect`);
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
//!
//! La tabla (`mesa`) va con aire: renglones de `FILA_H` con su raya y `MESA_GAP` entre columnas; cada columna a lo que
//! mida su texto más largo, las cifras a la derecha, y el título (`Fit::Wide`) en lo que sobra, cortado con «…» solo si
//! no cabe. La hoja mide lo que todo esto (`sheet_spec::sheet_rect`), hasta casi todo el cuerpo; si no cabe, la tabla
//! se desplaza.
//!
//! «Tinta que se asienta»: con los tiempos de Javier (`look::RAPIDO`, `MEDIO` y `LENTO`), lo que se mueve con
//! `look::sale` y los colores con `look::ease`, nunca con rebote. Al abrir la hoja, las columnas y las marcas suben, y
//! los totales, los proyectos y la tabla entran fundiéndose; al cambiar de rango, igual, y además la pastilla se desliza
//! al elegido (y su letra se enciende a su paso) y los totales ruedan como odómetro; al cambiar de proyecto elegido, las
//! filas de la tabla se asientan; los botones responden al pasar y al presionar (`Tecla`). Lo que se mueve de cada capa
//! va en su `Asiento`; la vista lo lee en un `Momento`. Con «reducir movimiento», nada.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, layout, renderer};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{canvas, column, container, pin, row, space, stack, text};
use iced::{
    Border, Bottom, Center, Color, Element, Event, Fill, Length, Padding, Point, Rectangle,
    Renderer, Right, Size, Theme, Vector, mouse, touch, window,
};
use tsuba_plugin::{Chip, Fit, LayerId, Ledger, Rest, Row, Share, Sheet, Tone, Total};

use crate::app::{App, Message};
use crate::dossier::{ROTULO, enmascarado, lamina_de, linea, raya, rotulo};
use crate::font::{ancho, cortado};
use crate::grabados::{Grabado, de_nombre};
use crate::header::{cells, cortar, text_width};
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{self, DISPLAY_FONT, LENTO, MEDIO, RAPIDO, UI_FONT, UI_SIZE, ease, fade, sale};
use crate::motion::{Slide, Tramo, paso_con};
use crate::registro_dias::{self, Dias, asienta, fin_de};
use crate::sheet_spec::{
    MAX_CELL, MAX_CELLS, MAX_CHARS, MAX_CHIP, MAX_CHIPS, MAX_LABEL, Placed, cabeza_view, cut, line,
    list_view, lista, on, plate, tone,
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
/// Lo más de lados que se dibujan: la entrada del plugin no es de fiar, y cada uno es un renglón.
pub(crate) const MAX_LADOS: usize = 8;
/// Los lados, a la derecha de los proyectos y bajo su rótulo: la barra partida de 8 con 14 arriba y 4 abajo
/// (`.partida`), y cada lado con 12 arriba y su monto en Fraunces 20 (`.lado`).
const PARTIDA_TOP: f32 = 14.0;
pub(crate) const PARTIDA: f32 = PARTIDA_TOP + BARRA_H + 4.0;
pub(crate) const LADO: f32 = 12.0 + 20.0;
/// Entre «録 · Sesiones» y la tabla (`.sesiones { margin-top: 16px }`).
pub(crate) const MESA_TOP: f32 = 16.0;
/// Un renglón de la tabla: su texto de 17 con 7 arriba, y abajo su raya `linea_suave` de 1 (`.sesiones td { padding: 8px
/// 10px 8px 0; border-bottom }`); entre columnas, 20.
pub(crate) const FILA_H: f32 = 32.0;
const FILA_LINEA: f32 = 17.0;
const FILA_TOP: f32 = 7.0;
const MESA_GAP: f32 = 20.0;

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

/// La pastilla del rango se desliza en `LENTO` (`.rango .pastilla { transition }`).
const PASTILLA: Duration = LENTO;
/// Cada cifra de un total rueda en `LENTO`, la i-ésima 18 ms después (`.rueda > span`).
const RUEDA: Duration = LENTO;
/// Los totales, los proyectos y los lados entran fundiéndose en `MEDIO` al abrir y al cambiar de rango.
const FUNDIDO: Duration = MEDIO;
const RUEDA_PASO: Duration = Duration::from_millis(18);
/// Las marcas de cada proyecto suben como las columnas, el n-ésimo 30 ms después (`.proy .barra i`).
const MARCAS_PASO: Duration = Duration::from_millis(30);
/// Las filas de la tabla se funden y bajan 3 px a su lugar en `MEDIO`, la n-ésima 24 ms después (`@keyframes entra`).
const FILAS: Duration = MEDIO;
const FILA_PASO: Duration = Duration::from_millis(24);
pub(crate) const FILA_BAJA: f32 = 3.0;
/// Hasta cuántas filas se cuentan para saber cuándo terminan de asentarse: más no caben en una ventana.
const FILAS_MAX: usize = 40;
/// Un botón (`.hoja button`): al pasar y al soltar, `MEDIO`; al presionar, `RAPIDO`, y se hunde 1 px. Presionado, el
/// fondo en tinta al 8 %.
const PULSO: Duration = MEDIO;
const HUNDE: Duration = RAPIDO;
const HUNDE_PX: f32 = 1.0;
const PRESIONADO: f32 = 0.08;
/// «quitar filtro» (`.quitar`): 24 de alto, 8 a los lados y su borde.
pub(crate) const QUITAR_X: f32 = 8.0;
pub(crate) const QUITAR_H: f32 = 24.0;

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
    proyectos.max(SECCION + PARTIDA + l.sides.len().min(MAX_LADOS) as f32 * LADO)
}

/// Lo que se ve de lo de arriba en la capa `at`, sobre la tabla con su encabezado fijo de `fijo` px (`cabeza_h`): todo,
/// o lo que deja a la tabla su encabezado y un renglón.
pub(crate) fn alto(l: &Ledger, at: Rect, fijo: f32) -> f32 {
    arriba(l).min(at.h - 2.0 - fijo - FILA_H).max(0.0)
}

/// Lo que mide `r` en la tabla del registro: una fila de tabla, `FILA_H`; lo demás, lo de siempre.
pub(crate) fn fila_h(r: &Row) -> f32 {
    match r {
        Row::Cells { .. } => FILA_H,
        _ => crate::sheet_spec::row_h(r),
    }
}

/// Lo que miden los renglones fijos arriba de la tabla (`Lista::cabeza`) con su raya de abajo; sin ninguno, nada.
pub(crate) fn cabeza_h(rows: &[Row]) -> f32 {
    if rows.is_empty() {
        return 0.0;
    }
    rows.iter().map(fila_h).sum::<f32>() + 1.0
}

/// Cómo va la tabla en un renglón de `room` px: lo ancho de cada columna, si va a la derecha, y cuántas se dibujan (las
/// primeras `cuantas`; las demás no caben).
pub(crate) struct Mesa {
    anchos: Vec<f32>,
    derecha: Vec<bool>,
    cuantas: usize,
}

/// Lo menos que se ve del título antes de cortar otra columna, en letras (con su «…»).
const TITULO_MIN: usize = 12;
/// Lo menos que se ve de una columna de texto cortada, en letras (con su «…»).
const TEXTO_MIN: usize = 4;

/// Lo que mide cada columna de la tabla de `rows`: su texto más largo, entero.
fn medidas(rows: &[Row], advance: f32) -> Vec<f32> {
    let mut most: Vec<f32> = Vec::new();
    for r in rows {
        if let Row::Cells { cells } = r {
            for (i, (t, _)) in cells.iter().take(MAX_CELLS).enumerate() {
                if most.len() <= i {
                    most.push(0.0);
                }
                most[i] = most[i].max(mono_w(&cut(t, MAX_CELL), advance, LETRA));
            }
        }
    }
    most
}

/// Cómo va la columna `i` según `l.table`.
fn fit_de(l: &Ledger, i: usize) -> Fit {
    l.table.get(i).copied().unwrap_or_default()
}

/// La columna que toma lo que sobra: la primera `Fit::Wide`.
fn ancha_de(l: &Ledger, n: usize) -> Option<usize> {
    (0..n).find(|&i| fit_de(l, i) == Fit::Wide)
}

/// Lo que pide de ancho la tabla de `rows` con cada columna entera y sus huecos. La que toma lo que sobra se cuenta con
/// lo más que dibuja la app en una celda (`MAX_CELL`), sea cual sea su texto: así el ancho de la hoja no cambia con el
/// rango.
pub(crate) fn mesa_w(rows: &[Row], l: &Ledger, advance: f32) -> f32 {
    let mut m = medidas(rows, advance);
    if let Some(i) = ancha_de(l, m.len()) {
        m[i] = adv(advance, LETRA) * MAX_CELL as f32;
    }
    m.iter().sum::<f32>() + MESA_GAP * m.len().saturating_sub(1) as f32
}

/// La tabla de `rows` en `room`, como diga `l.table`: cada columna a lo que mida, las `Fit::Number` a la derecha, y la
/// primera `Fit::Wide` en lo que sobra. Si no cabe: primero se encoge el título hasta `TITULO_MIN` letras; luego las
/// columnas de texto, de la más ancha a la más angosta, hasta `TEXTO_MIN`, cortadas con «…»; y si aún no cabe, se
/// sueltan columnas enteras por la derecha. Una cifra nunca se corta.
pub(crate) fn mesa(rows: &[Row], l: &Ledger, advance: f32, room: f32) -> Mesa {
    let mut anchos = medidas(rows, advance);
    let n = anchos.len();
    let a = adv(advance, LETRA);
    let derecha: Vec<bool> = (0..n).map(|i| fit_de(l, i) == Fit::Number).collect();
    let total = |anchos: &[f32], k: usize| {
        anchos[..k].iter().sum::<f32>() + MESA_GAP * k.saturating_sub(1) as f32
    };
    let ancha = ancha_de(l, n);
    if let Some(i) = ancha {
        let sin = total(&anchos, n) - anchos[i];
        let minimo = anchos[i].min(a * TITULO_MIN as f32);
        anchos[i] = (room - sin).max(minimo);
    }
    // Las de texto, de la más ancha a la más angosta, cada una hasta lo que mide la que le sigue.
    let texto: Vec<usize> = (0..n)
        .filter(|&i| Some(i) != ancha && !derecha[i])
        .collect();
    let piso = a * TEXTO_MIN as f32;
    loop {
        let sobra = total(&anchos, n) - room;
        if sobra <= 0.0 {
            break;
        }
        let mut orden: Vec<usize> = texto
            .iter()
            .copied()
            .filter(|&i| anchos[i] > piso)
            .collect();
        orden.sort_by(|&x, &y| anchos[y].total_cmp(&anchos[x]));
        let Some(&mayor) = orden.first() else {
            break;
        };
        let siguiente = orden.get(1).map_or(piso, |&i| anchos[i].max(piso));
        let hasta = if anchos[mayor] - siguiente > 0.0 {
            siguiente
        } else {
            piso
        };
        anchos[mayor] = (anchos[mayor] - sobra).max(hasta);
    }
    let mut cuantas = n;
    while cuantas > 1 && total(&anchos, cuantas) > room {
        cuantas -= 1;
    }
    Mesa {
        anchos,
        derecha,
        cuantas,
    }
}

/// Un renglón de la tabla en `mesa`, de `FILA_H`, entre los márgenes de `pad`: cada celda en su tono, cortada con «…»
/// si no cabe en su columna; con `con_raya`, la suya abajo.
pub(crate) fn celdas<'a>(
    cells: &[(String, Tone)],
    mesa: &Mesa,
    pad: f32,
    con_raya: bool,
    p: &Placed,
) -> Element<'a, Message> {
    let alpha = p.alpha;
    let a = adv(p.advance, LETRA);
    let fila = row(cells
        .iter()
        .take(mesa.cuantas.min(MAX_CELLS))
        .zip(mesa.anchos.iter().zip(&mesa.derecha))
        .map(|((t, c), (&w, &derecha))| {
            let t = cortar(&cut(t, MAX_CELL), a, w);
            let celda = container(line(t.into(), LETRA, FILA_LINEA, fade(tone(c), alpha)))
                .width(w)
                .clip(true);
            if derecha {
                celda.align_x(Right).into()
            } else {
                celda.into()
            }
        }))
    .spacing(MESA_GAP);
    let dentro = container(fila)
        .padding(Padding {
            top: FILA_TOP,
            left: pad,
            right: pad,
            bottom: 0.0,
        })
        .width(Fill)
        .height(FILA_H - 1.0)
        .clip(true);
    let abajo: Element<'a, Message> = if con_raya {
        container(raya(Fill, 1.0, fade(look::linea_suave(), alpha)))
            .padding(Padding {
                left: pad,
                right: pad,
                ..Padding::ZERO
            })
            .into()
    } else {
        space().height(1.0).into()
    };
    column![dentro, abajo].width(Fill).height(FILA_H).into()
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
    let m = p.momento.clone().unwrap_or_default();
    // Un elegido que no se dibuja no marca nada.
    let sel = l
        .selected
        .filter(|&i| i < l.projects.len().min(MAX_PROYECTOS));
    let dias = Dias {
        columnas: &l.columns,
        elegido: sel,
        advance: p.advance,
        alpha: p.alpha,
        subida: m.columnas,
        reducir: m.reducir,
    };
    // El «×» se sale de la cabeza hacia el título, como en el boceto: va encima de las dos, en su lugar.
    let (equis, equis_en) = equis(w, &p, &m);
    let arriba = column![
        stack![
            column![cabeza(s, l, w, &p), titulo(name, id, s, l, w, &p, &m)],
            pin(equis).position(equis_en),
        ]
        .width(w)
        .height(CABEZA + TITULO),
        asiento(l, w, &p, &m),
        seccion(&l.axis, &l.average, w, PAD_X, &p),
        canvas(dias).width(w).height(DIAS),
        abajo_view(name, id, l, sel, w, &p, &m),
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

/// El «×» de la cabeza (`.ctl`), que cierra la capa como Esc, y dónde va: 24 × 24 centrado en la fila de la cabeza,
/// `EQUIS_FUERA` más allá del margen derecho. Al pasar, su letra en tinta y su borde; presionado, se hunde y se tiñe.
fn equis<'a>(w: f32, p: &Placed, m: &Momento) -> (Element<'a, Message>, Point) {
    let alpha = p.alpha;
    let fila_h = CABEZA - CABEZA_TOP;
    let x = w - PAD_X + EQUIS_FUERA - EQUIS;
    // Arriba a la derecha el grabado aún no empieza (su máscara lo funde arriba): su letra va sin halo y toma el color
    // de la tecla.
    let tecla = Tecla::new(container(sin_color("×".into(), LETRA)).center(EQUIS))
        .width(EQUIS)
        .height(EQUIS)
        .on_press(p.open.then_some(Message::CloseLayer))
        .letra(fade(look::suave(), alpha), fade(look::tinta(), alpha))
        .borde(Color::TRANSPARENT, fade(look::linea_suave(), alpha))
        .fondo(fade(look::tinta(), PRESIONADO * alpha))
        .reducir(m.reducir);
    (
        Element::new(tecla),
        Point::new(x, CABEZA_TOP + (fila_h - EQUIS) / 2.0),
    )
}

/// La cabeza (`.cabeza`): «費 · CONSUMO» y el atajo, sin pisar el «×» (`equis`), que va encima.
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
    container(fila)
        .padding(Padding {
            top: CABEZA_TOP,
            left: PAD_X,
            right: (w - fin).max(0.0),
            bottom: 0.0,
        })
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
    m: &Momento,
) -> Element<'a, Message> {
    let alpha = p.alpha;
    let (rango, rango_w) = rango(name, id, &s.chips, p, m);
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

/// Lo ancho de cada chip del rango (los primeros `MAX_CHIPS`): su texto y 12 a los lados.
fn anchos_de<'c>(chips: impl IntoIterator<Item = &'c Chip>, advance: f32) -> Vec<f32> {
    chips
        .into_iter()
        .take(MAX_CHIPS)
        .map(|c| mono_w(&cut(&c.text, MAX_CHIP), advance, LETRA) + 2.0 * BOTON_X)
        .collect()
}

/// Dónde va la pastilla dentro del rango: la x y el ancho del chip oprimido; sin ninguno, ninguna.
pub(crate) fn pastilla_de(chips: &[Chip], advance: f32) -> Option<(f32, f32)> {
    let anchos = anchos_de(chips, advance);
    let i = chips.iter().take(MAX_CHIPS).position(|c| c.pressed)?;
    Some((anchos[..i].iter().sum(), anchos[i]))
}

/// El rango (`.rango`): los chips como un control de un borde, la letra `apagado` (`suave` al pasar) y la del elegido
/// en tinta, con su pastilla detrás, donde diga `m` mientras se desliza: la letra de cada chip se enciende en lo que la
/// pastilla lo cubre. Cada uno manda su `Chip.button` y se hunde al presionarlo. Con lo que mide.
fn rango<'a>(
    name: &'a str,
    id: &'a str,
    chips: &'a [Chip],
    p: &Placed,
    m: &Momento,
) -> (Element<'a, Message>, f32) {
    let chips: Vec<&'a Chip> = chips.iter().take(MAX_CHIPS).collect();
    if chips.is_empty() {
        return (space().into(), 0.0);
    }
    let alpha = p.alpha;
    let anchos = anchos_de(chips.iter().copied(), p.advance);
    let dentro: f32 = anchos.iter().sum();
    let quieta = chips
        .iter()
        .position(|c| c.pressed)
        .map(|i| (anchos[..i].iter().sum(), anchos[i]));
    let pastilla = m.pastilla.or(quieta);
    let mut x = 0.0;
    let botones = row(chips.iter().zip(&anchos).map(|(c, &bw)| {
        let t = cut(&c.text, MAX_CHIP).into_owned();
        let cubre = pastilla.map_or(0.0, |p| cubierto(p, (x, bw)));
        x += bw;
        let reposo = mezcla(look::apagado(), look::tinta(), cubre);
        let encima = mezcla(look::suave(), look::tinta(), cubre);
        // El rango cae arriba del grabado, donde su máscara lo funde: sin halo.
        let tecla = Tecla::new(
            container(sin_color(t, LETRA))
                .center_x(bw)
                .center_y(BOTON_H),
        )
        .width(bw)
        .height(BOTON_H)
        .on_press(Some(on(name, id, &c.button)()))
        .letra(fade(reposo, alpha), fade(encima, alpha))
        .reducir(m.reducir);
        Element::new(tecla)
    }));
    let mut capa = stack![space().width(dentro).height(BOTON_H)];
    if let Some((x, pw)) = pastilla {
        let fondo = Color {
            a: PASTILLA_FONDO,
            ..look::tinta()
        };
        let pastilla = column![
            raya(pw, BOTON_H - PASTILLA_RAYA, fade(fondo, alpha)),
            raya(pw, PASTILLA_RAYA, fade(look::tinta(), alpha)),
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

/// Lo que cubre la pastilla `(x, w)` del chip `(cx, cw)`, de 0 a 1.
fn cubierto((x, w): (f32, f32), (cx, cw): (f32, f32)) -> f32 {
    if cw <= 0.0 {
        return 0.0;
    }
    ((x + w).min(cx + cw) - x.max(cx)).clamp(0.0, cw) / cw
}

/// El asiento (`.registro .asiento`): hasta cuatro totales, que entran fundiéndose (`Momento::tinta`), y la doble raya
/// que los cierra.
fn asiento<'a>(l: &Ledger, w: f32, p: &Placed, m: &Momento) -> Element<'a, Message> {
    let alpha = p.alpha;
    let q = Placed {
        alpha: alpha * m.tinta(),
        ..p.clone()
    };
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
        // Al cambiar de rango, cada valor rueda desde el de antes en su lugar.
        let antes = m
            .totales
            .as_ref()
            .and_then(|(v, pasado)| Some((v.get(i)?.as_str(), *pasado)));
        let dentro: Element<'a, Message> = match l.totals.get(i) {
            Some(t) => total(t, i == 0, room, &q, antes),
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
/// el signo en `suave` y la nota en `apagado`. Con `antes` (el valor de antes y lo que lleva rodando), sus cifras ruedan
/// desde las de antes (`odometro`).
fn total<'a>(
    t: &Total,
    mayor: bool,
    room: f32,
    p: &Placed,
    antes: Option<(&str, Duration)>,
) -> Element<'a, Message> {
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
        container(valor_view(valor, size, alpha, antes)).align_bottom(MAYOR),
        space().height(TOTAL_GAP),
        linea_cambio,
    ]
    .into()
}

/// Las cifras de un total, de izquierda a derecha: lo que no es cifra va fijo; cada cifra rueda de la de antes a la de
/// ahora.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cifra {
    Fija(char),
    /// De la cifra `de` a la `a`, con `va` del camino (de 0 a 1, ya con `sale`).
    Rueda {
        de: u8,
        a: u8,
        va: f32,
    },
}

/// Las cifras de `ahora` rodando desde las de `antes`, cuando han pasado `pasado` desde el cambio (`odometro` del
/// boceto): se alinean por la derecha; una cifra frente a otra rueda de ella, frente a otra cosa o a nada no rueda. La
/// i-ésima cifra empieza `RUEDA_PASO` después de la anterior y tarda `RUEDA`.
pub(crate) fn odometro(antes: &str, ahora: &str, pasado: Duration) -> Vec<Cifra> {
    let viejo: Vec<char> = antes.chars().collect();
    let nuevo: Vec<char> = ahora.chars().collect();
    let corre = viejo.len() as isize - nuevo.len() as isize;
    let mut i = 0;
    nuevo
        .iter()
        .enumerate()
        .map(|(k, &c)| {
            let Some(a) = c.to_digit(10) else {
                return Cifra::Fija(c);
            };
            let de = usize::try_from(k as isize + corre)
                .ok()
                .and_then(|j| viejo.get(j)?.to_digit(10))
                .unwrap_or(a);
            let va = paso_con(pasado, RUEDA_PASO * i, RUEDA, sale);
            i += 1;
            Cifra::Rueda {
                de: de as u8,
                a: a as u8,
                va,
            }
        })
        .collect()
}

/// El valor de un total en Fraunces a `size`: de una pieza, o, mientras sus cifras ruedan, letra por letra, cada cifra
/// en su ventana de una letra de alto (`.rueda`) con la de antes saliendo y la nueva entrando.
fn valor_view<'a>(
    valor: String,
    size: f32,
    alpha: f32,
    antes: Option<(&str, Duration)>,
) -> Element<'a, Message> {
    let cifras = antes.map(|(a, pasado)| odometro(&cut(a, MAX_CHARS), &valor, pasado));
    let rueda = cifras.as_ref().is_some_and(|c| {
        c.iter()
            .any(|c| matches!(c, Cifra::Rueda { de, a, va } if de != a && *va < 1.0))
    });
    let (Some(cifras), true) = (cifras, rueda) else {
        return linea(valor, DISPLAY_FONT, size, size, look::tinta(), alpha);
    };
    let letra = |c: String| linea(c, DISPLAY_FONT, size, size, look::tinta(), alpha);
    row(cifras.into_iter().map(|c| match c {
        Cifra::Fija(c) => letra(c.to_string()),
        Cifra::Rueda { de, a, va } if de == a || va >= 1.0 => letra(a.to_string()),
        Cifra::Rueda { de, a, va } => {
            // La ventana pasa del ancho de la cifra de antes al de la nueva; cada cifra, centrada en ella.
            let ancho_de = |d: u8| ancho(&d.to_string(), DISPLAY_FONT, size);
            let w = ancho_de(de) + (ancho_de(a) - ancho_de(de)) * va;
            let donde = f32::from(de) + (f32::from(a) - f32::from(de)) * va;
            let abajo = donde.floor();
            let corrido = donde - abajo;
            let cifra = |d: u8| container(letra(d.to_string())).center_x(w);
            let d = abajo as u8;
            let mut ventana = stack![
                space().width(w).height(size),
                pin(cifra(d)).position(Point::new(0.0, -corrido * size)),
            ];
            if corrido > 0.0 && d < 9 {
                ventana = ventana
                    .push(pin(cifra(d + 1)).position(Point::new(0.0, (1.0 - corrido) * size)));
            }
            container(ventana).width(w).height(size).clip(true).into()
        }
    }))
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

/// Abajo (`.registro .abajo`): los proyectos y, a su derecha, los lados si son dos o más. Sus textos y la barra partida
/// entran fundiéndose (`Momento::tinta`); las marcas de los proyectos, con su subida.
fn abajo_view<'a>(
    name: &'a str,
    id: &'a str,
    l: &'a Ledger,
    sel: Option<usize>,
    w: f32,
    p: &Placed,
    m: &Momento,
) -> Element<'a, Message> {
    let izq = (w - LADOS_W - ABAJO_GAP).max(0.0);
    let room = (izq - PAD_X).max(0.0);
    let filas = l
        .projects
        .iter()
        .take(MAX_PROYECTOS)
        .enumerate()
        .map(|(i, s)| proyecto(name, id, i, s, sel.map(|e| e == i), room, p, m));
    let mut renglones = column(filas);
    let q = Placed {
        alpha: p.alpha * m.tinta(),
        ..p.clone()
    };
    if let Some(r) = &l.rest {
        renglones = renglones.push(resto(r, sel.is_some(), room, &q));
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
        lados(l, &q)
    } else {
        space().width(LADOS_W).into()
    };
    row![proyectos, space().width(ABAJO_GAP), lados]
        .width(w)
        .height(abajo(l))
        .into()
}

/// Cuánto miden (en partes de su alto) y cuánto se ven las marcas del proyecto `n` (`.proy .barra i`).
pub(crate) fn asienta_marcas(n: usize, pasado: Option<Duration>) -> (f32, f32) {
    asienta(MARCAS_PASO * u32::try_from(n).unwrap_or(u32::MAX), pasado)
}

/// El proyecto `n` (`.registro .proy`) en `room`: nombre, barra en marcas, monto y porcentaje. `elegido` dice si hay
/// uno elegido y si es este: el elegido va en óxido, los otros al 42 %. El renglón entero es su botón: al pasar, sus
/// marcas se encienden en tinta (las del elegido siguen en óxido); presionado, se hunde.
#[allow(clippy::too_many_arguments)]
fn proyecto<'a>(
    name: &'a str,
    id: &'a str,
    n: usize,
    s: &'a Share,
    elegido: Option<bool>,
    room: f32,
    p: &Placed,
    m: &Momento,
) -> Element<'a, Message> {
    let alpha = p.alpha * if elegido == Some(false) { OTROS } else { 1.0 };
    let letra = alpha * m.tinta();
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
    // Las marcas las pinta la tecla, que sabe cuánto está encima; suben al abrir y al cambiar de rango.
    let (alto, se_ve) = asienta_marcas(n, m.columnas);
    let marcas_en = barra(s.ratio, barra_w, alto)
        .into_iter()
        .map(|r| Rectangle {
            x: r.x + nombre_w + PROY_GAP,
            ..r
        })
        .collect();
    let encendidas = if elegido == Some(true) {
        marcas
    } else {
        look::tinta()
    };
    let fila = row![
        container(texto(
            cabe(&s.name, p.advance, LETRA, nombre_w),
            LETRA,
            tinta,
            letra
        ))
        .width(nombre_w),
        space().width(barra_w),
        container(texto(
            cabe(&s.value, p.advance, LETRA, monto_w),
            LETRA,
            tinta,
            letra
        ))
        .width(monto_w)
        .align_x(Right),
        container(texto(
            cabe(&s.pct, p.advance, LETRA, pct_w),
            LETRA,
            look::apagado(),
            letra
        ))
        .width(pct_w)
        .align_x(Right),
    ]
    .spacing(PROY_GAP)
    .align_y(Center)
    .width(room)
    .height(PROY_H);
    let a = alpha * se_ve;
    let tecla = Tecla::new(fila)
        .width(room)
        .height(PROY_H)
        .on_press(s.button.as_deref().map(|b| on(name, id, b)()))
        .marcas(marcas_en, fade(marcas, a), fade(encendidas, a))
        .reducir(m.reducir);
    Element::new(tecla)
}

/// Las marcas de la barra de un proyecto de `w`, en un renglón de `PROY_H`: `ratio` de ella, redondeado hacia abajo a
/// `MARCA_PASO`, en marcas de `MARCA` de `alto` partes de su alto, centradas. Un `ratio` que no es un número, ninguna.
fn barra(ratio: f32, w: f32, alto: f32) -> Vec<Rectangle> {
    let r = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let n = (r * w / MARCA_PASO).floor() as usize;
    let h = BARRA_H * alto;
    (0..n)
        .map(|k| Rectangle {
            x: k as f32 * MARCA_PASO,
            y: (PROY_H - h) / 2.0,
            width: MARCA,
            height: h,
        })
        .collect()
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
    // Los mismos que cuenta `abajo`.
    let lados = &l.sides[..l.sides.len().min(MAX_LADOS)];
    let n = lados.len();
    let libre = (room - PARTIDA_GAP * n.saturating_sub(1) as f32).max(0.0);
    let pesos: Vec<f32> = lados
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
    for s in lados {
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

/// `s` en Space Mono a `size`, de un renglón, sin color propio: toma el de la `Tecla` que lo lleva.
fn sin_color<'a>(s: String, size: f32) -> Element<'a, Message> {
    text(s)
        .font(UI_FONT)
        .size(size)
        .line_height(LineHeight::Absolute(size.into()))
        .wrapping(Wrapping::None)
        .into()
}

/// «quitar filtro» (`.quitar`) con su texto `nota`, que mide `nota_w`: una caja de `QUITAR_H` con su borde, que manda
/// `al_presionar`. Al pasar, su letra y su borde se avivan; presionado, se hunde y se tiñe. Con lo que mide.
pub(crate) fn quitar<'a>(
    nota: String,
    nota_w: f32,
    size: f32,
    al_presionar: Message,
    alpha: f32,
    reducir: bool,
) -> (Element<'a, Message>, f32) {
    let w = nota_w + 2.0 * QUITAR_X + 2.0;
    let caja = Tecla::new(
        container(sin_color(nota, size))
            .center_y(QUITAR_H)
            .padding(Padding::from([0.0, QUITAR_X + 1.0])),
    )
    .width(w)
    .height(QUITAR_H)
    .on_press(Some(al_presionar))
    .letra(fade(look::suave(), alpha), fade(look::tinta(), alpha))
    .borde(
        fade(look::linea_suave(), alpha),
        fade(look::linea_fuerte(), alpha),
    )
    .fondo(fade(look::tinta(), PRESIONADO * alpha))
    .reducir(reducir);
    (Element::new(caja), w)
}

/// Lo que lleva de asentarse la fila `n` de las que se ven, de 0 a 1, cuando han pasado `pasado` desde que entró la
/// tabla: lo que bajó (con `sale`) y lo que se ve (con `ease`). Las de `FILAS_MAX` en adelante, enteras: los cuadros se
/// piden solo hasta que se asienta la anterior.
pub(crate) fn asienta_fila(n: usize, pasado: Duration) -> (f32, f32) {
    if n >= FILAS_MAX {
        return (1.0, 1.0);
    }
    let retraso = FILA_PASO * u32::try_from(n).unwrap_or(u32::MAX);
    (
        paso_con(pasado, retraso, FILAS, sale),
        paso_con(pasado, retraso, FILAS, ease),
    )
}

/// La fila `fila` de `h` de alto, con `va` de bajar: `FILA_BAJA` px más arriba al empezar, en su lugar al terminar. Su
/// tinta ya la fundió quien la dibujó.
pub(crate) fn fila_asentada<'a>(
    fila: Element<'a, Message>,
    h: f32,
    va: f32,
) -> Element<'a, Message> {
    container(stack![
        space().width(Fill).height(h),
        pin(fila).position(Point::new(0.0, -FILA_BAJA * (1.0 - va))),
    ])
    .width(Fill)
    .height(h)
    .clip(true)
    .into()
}

/// Lo que se mueve del registro de una capa, con el instante en que empezó cada cosa. Se guarda por capa
/// (`App::registros`) y se suelta cuando la capa se va: al volver a abrirse, sube otra vez.
pub(crate) struct Asiento {
    /// La pastilla del rango: su x y su ancho dentro del control. Sin chip oprimido, ninguna.
    pastilla: Option<Slide>,
    /// Los valores de los totales de antes del cambio de rango y desde cuándo ruedan.
    totales: Option<(Vec<String>, Instant)>,
    /// Desde cuándo suben las columnas y las marcas de los proyectos.
    columnas: Option<Instant>,
    /// Desde cuándo se asientan las filas de la tabla.
    filas: Option<Instant>,
    /// Desde cuándo entran fundiéndose los totales, los proyectos y los lados.
    fundido: Option<Instant>,
    /// Dónde estaba la hoja cuando cambió lo que lleva, adónde va y desde cuándo.
    marco: Option<Marco>,
    /// Cuándo queda quieto lo último que se mueve, sin la pastilla.
    hasta: Option<Instant>,
}

impl Asiento {
    /// Dónde va la pastilla en `now`.
    pub(crate) fn pastilla_en(&self, now: Instant) -> Option<(f32, f32)> {
        self.pastilla.as_ref().map(|p| p.at(now))
    }

    /// Dónde va la hoja en `now`, si le toca `meta`: desde donde estaba, en `LENTO` con `sale`. Si `meta` ya no es
    /// adonde iba (cambió la ventana), de golpe en `meta`.
    pub(crate) fn marco_en(&self, meta: Rect, now: Instant) -> Rect {
        match self.marco {
            Some(m) if m.a == meta => {
                let va = paso_con(
                    now.saturating_duration_since(m.desde),
                    Duration::ZERO,
                    LENTO,
                    sale,
                );
                let entre = |de: f32, a: f32| de + (a - de) * va;
                Rect {
                    x: entre(m.de.x, m.a.x),
                    y: entre(m.de.y, m.a.y),
                    w: entre(m.de.w, m.a.w),
                    h: entre(m.de.h, m.a.h),
                }
            }
            _ => meta,
        }
    }

    fn moving(&self, now: Instant) -> bool {
        self.pastilla.as_ref().is_some_and(|p| p.moving(now)) || self.hasta.is_some_and(|h| now < h)
    }

    /// Lo que se mueve en `now`, como lo dibuja la vista.
    fn momento(&self, now: Instant, reducir: bool) -> Momento {
        let desde = |t: Instant| now.saturating_duration_since(t);
        Momento {
            pastilla: self.pastilla_en(now),
            totales: self.totales.as_ref().map(|(v, t)| (v.clone(), desde(*t))),
            columnas: self.columnas.map(desde),
            filas: self.filas.map(desde),
            fundido: self.fundido.map(desde),
            reducir,
        }
    }
}

/// La hoja del registro yendo de `de` a `a` desde `desde`, cuando cambia lo que lleva: otro rango, otras sesiones.
#[derive(Clone, Copy, Debug)]
struct Marco {
    de: Rect,
    a: Rect,
    desde: Instant,
}

/// Lo que se mueve de un registro en el instante del último cuadro, como lo lee la vista (`Placed::momento`): sin nada,
/// todo quieto en su lugar.
#[derive(Clone, Debug, Default)]
pub(crate) struct Momento {
    /// Dónde va la pastilla del rango; sin ella, en el chip oprimido.
    pub(crate) pastilla: Option<(f32, f32)>,
    /// Los valores de antes de los totales y lo que llevan rodando hacia los de ahora.
    pub(crate) totales: Option<(Vec<String>, Duration)>,
    /// Lo que llevan subiendo las columnas y las marcas.
    pub(crate) columnas: Option<Duration>,
    /// Lo que llevan asentándose las filas de la tabla.
    pub(crate) filas: Option<Duration>,
    /// Lo que llevan entrando los totales, los proyectos y los lados.
    pub(crate) fundido: Option<Duration>,
    /// «Reducir movimiento»: los botones y el valor de un día, sin transición.
    pub(crate) reducir: bool,
}

impl Momento {
    /// Cuánto se ve lo que entra fundiéndose, de 0 a 1: en `FUNDIDO` con `ease` desde que empezó; sin fundido, entero.
    pub(crate) fn tinta(&self) -> f32 {
        self.fundido.map_or(1.0, |pasado| {
            paso_con(pasado, Duration::ZERO, FUNDIDO, ease)
        })
    }
}

/// El texto del chip oprimido: cambiarlo es cambiar de rango.
fn oprimido(s: &Sheet) -> Option<&str> {
    s.chips.iter().find(|c| c.pressed).map(|c| c.text.as_str())
}

/// El registro de `s`, si se dibuja como registro: lo trae y no trae ficha (con ficha, manda la del agente). La única
/// cuenta de «hoja con registro», para el rect, la lista, la vista y lo que se mueve.
pub(crate) fn registro_de(s: &Sheet) -> Option<&Ledger> {
    s.ledger.as_deref().filter(|_| s.card.is_none())
}

impl App {
    /// Compara el registro que había en la capa `key` con el de la hoja `ahora` que llega y echa a andar lo que cambió.
    /// Va antes de guardarla. Si la capa no estaba abierta, o no traía registro, se abre: suben las columnas y las
    /// marcas, entran los totales, lo de abajo y las filas, y la pastilla empieza en su lugar. Si cambió el chip
    /// oprimido, igual, y además rueda el asiento y se desliza la pastilla; si cambió el elegido, se asientan las filas.
    /// Con «reducir movimiento», nada se mueve.
    pub(crate) fn registro_llega(&mut self, key: &(String, LayerId), ahora: &Sheet) {
        let sheets = &self.sheets;
        self.registros.retain(|k, _| sheets.contains_key(k));
        let Some(l) = registro_de(ahora) else {
            self.registros.remove(key);
            return;
        };
        let abierta = self.layers.top() == Some(&Layer::Plugin(key.0.clone(), key.1.clone()));
        let antes = self
            .sheets
            .get(key)
            .map(|(_, s)| s)
            // Un registro sin columnas es el de «Leyendo…»: lo que llega después se abre y sube.
            .filter(|s| abierta && registro_de(s).is_some_and(|l| !l.columns.is_empty()));
        let (now, reducir) = (self.now, self.reducir);
        let destino = pastilla_de(&ahora.chips, self.ui_advance);
        // La hoja abierta que ya era registro va de su alto de ahora al que le toque (`App::sheet_at`).
        let era = abierta
            && self
                .sheets
                .get(key)
                .is_some_and(|(_, s)| registro_de(s).is_some());
        // Adónde va con lo que llega y dónde se ve ahora (`App::sheet_at`).
        let meta = self
            .sheets
            .get(key)
            .filter(|_| era && !reducir)
            .map(|(anchor, _)| self.sheet_meta(anchor, ahora));
        let visto = era
            .then(|| self.plugin_sheet_rect(&key.0, &key.1))
            .flatten();
        let marco = match (visto, meta) {
            (Some(de), Some(a)) if de != a => Some(Marco { de, a, desde: now }),
            _ => None,
        };
        let Some(antes) = antes else {
            let desde = (!reducir).then_some(now);
            self.registros.insert(
                key.clone(),
                Asiento {
                    pastilla: destino.map(|(x, w)| Slide::en(x, w, PASTILLA, sale)),
                    totales: None,
                    columnas: desde,
                    filas: desde,
                    fundido: desde,
                    marco,
                    hasta: desde.map(|t| {
                        t + subida(l)
                            .max(FUNDIDO)
                            .max(entrada(ahora))
                            .max(if marco.is_some() {
                                LENTO
                            } else {
                                Duration::ZERO
                            })
                    }),
                },
            );
            return;
        };
        let viejo = registro_de(antes).expect("con registro");
        let cambia_rango = oprimido(antes) != oprimido(ahora);
        let filtra = viejo.selected != l.selected;
        let valores: Vec<String> = viejo.totals.iter().map(|t| t.value.clone()).collect();
        let a = self
            .registros
            .entry(key.clone())
            .or_insert_with(|| Asiento {
                pastilla: None,
                totales: None,
                columnas: None,
                filas: None,
                fundido: None,
                marco: None,
                hasta: None,
            });
        a.pastilla = match (a.pastilla.take(), destino) {
            (Some(mut p), Some((x, w))) if !reducir => {
                p.go(x, w, now);
                Some(p)
            }
            (_, d) => d.map(|(x, w)| Slide::en(x, w, PASTILLA, sale)),
        };
        if reducir {
            a.marco = None;
            return;
        }
        let mut hasta = a.hasta.unwrap_or(now);
        // Si va al mismo lugar, sigue su camino; si no, sale desde donde se ve.
        if a.marco.is_none_or(|m| Some(m.a) != meta) {
            a.marco = marco;
            if marco.is_some() {
                hasta = hasta.max(now + LENTO);
            }
        }
        if cambia_rango {
            let cifras = l
                .totals
                .iter()
                .map(|t| t.value.chars().filter(char::is_ascii_digit).count())
                .max()
                .unwrap_or(0);
            a.totales = Some((valores, now));
            a.columnas = Some(now);
            a.fundido = Some(now);
            let rueda = RUEDA_PASO * u32::try_from(cifras.saturating_sub(1)).unwrap_or(0) + RUEDA;
            hasta = hasta
                .max(now + rueda)
                .max(now + subida(l))
                .max(now + FUNDIDO);
        }
        if cambia_rango || filtra {
            a.filas = Some(now);
            hasta = hasta.max(now + entrada(ahora));
        }
        a.hasta = Some(hasta);
    }

    /// Si algo de algún registro se mueve en `now`: mientras tanto se piden cuadros.
    pub(crate) fn registro_moving(&self) -> bool {
        self.registros.values().any(|a| a.moving(self.now))
    }

    /// Lo que se mueve del registro de la capa `key` en el instante del último cuadro.
    pub(crate) fn registro_momento(&self, key: &(String, LayerId)) -> Momento {
        self.registros
            .get(key)
            .map(|a| a.momento(self.now, self.reducir))
            .unwrap_or(Momento {
                reducir: self.reducir,
                ..Momento::default()
            })
    }
}

/// Lo que tardan en asentarse las filas de tabla de `s` que cuentan (`FILAS_MAX`), desde que empiezan.
fn entrada(s: &Sheet) -> Duration {
    let n = s
        .rows
        .iter()
        .filter(|r| matches!(r, Row::Cells { .. }))
        .count()
        .min(FILAS_MAX);
    FILA_PASO * u32::try_from(n.saturating_sub(1)).unwrap_or(0) + FILAS
}

/// Lo que tardan en subir las columnas y las marcas de `l`, desde que empiezan.
fn subida(l: &Ledger) -> Duration {
    fin_de(
        l.columns.len().min(registro_dias::MAX_COLUMNAS),
        registro_dias::retraso(1),
    )
    .max(fin_de(l.projects.len().min(MAX_PROYECTOS), MARCAS_PASO))
}

/// Las capas que guardan su registro.
pub(crate) type Registros = HashMap<(String, LayerId), Asiento>;

/// Un botón del registro que responde con su tiempo (`.hoja button` del boceto): al pasar el puntero, su letra, su
/// borde y sus marcas pasan de las de reposo a las de encima en `PULSO`; al presionarlo se hunde `HUNDE_PX` y se tiñe
/// su fondo en `HUNDE`, y vuelve en `PULSO` al soltarlo. Su letra es la del contenido que no trae color propio
/// (`renderer::Style::text_color`). El estilo de un `button` de iced no sabe del tiempo ni mueve su contenido: este lo
/// corre al dibujarlo (`with_translation`), sin cambiar dónde recibe el clic, como un `transform` en CSS. Cada cambio
/// arranca en el cuadro siguiente (`RedrawRequested`), con su instante.
///
/// Se vuelve `Element` con `Element::new`, como los demás widgets propios, y no con un `impl From<Tecla> for
/// Element<Message>`: rustc tomaría ese `impl` (un rasgo y un tipo públicos de iced) por alcanzable desde fuera, y con
/// él `Message` y todas sus variantes, que dejarían de contar como código muerto (`expect(dead_code)` de Linux).
pub(crate) struct Tecla<'a> {
    content: Element<'a, Message>,
    on_press: Option<Message>,
    width: Length,
    height: Length,
    letra: [Color; 2],
    borde: Option<[Color; 2]>,
    fondo: Option<Color>,
    marcas: Vec<Rectangle>,
    marca: [Color; 2],
    reducir: bool,
}

/// Lo que recuerda una `Tecla` entre cuadros.
struct Pulso {
    apretado: bool,
    /// Lo encendido y lo hundido, de 0 a 1.
    encima: Tramo,
    hundido: Tramo,
    /// A dónde van desde el último evento: arrancan en el siguiente cuadro.
    quiere: (f32, f32),
    now: Option<Instant>,
}

impl<'a> Tecla<'a> {
    fn new(content: impl Into<Element<'a, Message>>) -> Tecla<'a> {
        Tecla {
            content: content.into(),
            on_press: None,
            width: Length::Shrink,
            height: Length::Shrink,
            letra: [Color::TRANSPARENT; 2],
            borde: None,
            fondo: None,
            marcas: Vec::new(),
            marca: [Color::TRANSPARENT; 2],
            reducir: false,
        }
    }

    fn on_press(mut self, m: Option<Message>) -> Self {
        self.on_press = m;
        self
    }

    fn width(mut self, w: impl Into<Length>) -> Self {
        self.width = w.into();
        self
    }

    fn height(mut self, h: impl Into<Length>) -> Self {
        self.height = h.into();
        self
    }

    /// La letra del contenido en reposo y encima.
    fn letra(mut self, reposo: Color, encima: Color) -> Self {
        self.letra = [reposo, encima];
        self
    }

    /// Su borde de 1 px en reposo y encima.
    fn borde(mut self, reposo: Color, encima: Color) -> Self {
        self.borde = Some([reposo, encima]);
        self
    }

    /// Su fondo, presionado.
    fn fondo(mut self, c: Color) -> Self {
        self.fondo = Some(c);
        self
    }

    /// Rectángulos (desde su esquina) que pinta en `reposo` y, encima, en `encima`: las marcas de un proyecto.
    fn marcas(mut self, r: Vec<Rectangle>, reposo: Color, encima: Color) -> Self {
        self.marcas = r;
        self.marca = [reposo, encima];
        self
    }

    fn reducir(mut self, r: bool) -> Self {
        self.reducir = r;
        self
    }
}

/// De `a` a `b` en `t`, canal por canal.
pub(crate) fn mezcla(a: Color, b: Color, t: f32) -> Color {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Color {
        r: m(a.r, b.r),
        g: m(a.g, b.g),
        b: m(a.b, b.b),
        a: m(a.a, b.a),
    }
}

impl Widget<Message, Theme, Renderer> for Tecla<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Pulso>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Pulso {
            apretado: false,
            encima: Tramo::new(0.0).con(ease),
            hundido: Tramo::new(0.0),
            quiere: (0.0, 0.0),
            now: None,
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::padded(limits, self.width, self.height, Padding::ZERO, |limits| {
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits)
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout.children().next().expect("su contenido"),
                renderer,
                operation,
            );
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().expect("su contenido"),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if shell.is_event_captured() {
            return;
        }
        let pulso = tree.state.downcast_mut::<Pulso>();
        let sobre = self.on_press.is_some() && cursor.is_over(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if sobre =>
            {
                pulso.apretado = true;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. })
                if pulso.apretado =>
            {
                pulso.apretado = false;
                if let Some(m) = self.on_press.clone().filter(|_| sobre) {
                    shell.publish(m);
                }
                shell.capture_event();
            }
            Event::Touch(touch::Event::FingerLost { .. }) => pulso.apretado = false,
            _ => {}
        }
        pulso.quiere = (
            f32::from(u8::from(sobre)),
            f32::from(u8::from(sobre && pulso.apretado)),
        );
        if let Event::Window(window::Event::RedrawRequested(at)) = event {
            let at = *at;
            pulso.now = Some(at);
            let (encima, hundido) = pulso.quiere;
            let dura = |d: Duration| if self.reducir { Duration::ZERO } else { d };
            pulso.encima.ir(encima, dura(PULSO), at);
            let baja = hundido > pulso.hundido.destino();
            pulso
                .hundido
                .ir(hundido, dura(if baja { HUNDE } else { PULSO }), at);
            if pulso.encima.moving(at) || pulso.hundido.moving(at) {
                shell.request_redraw();
            }
        } else if pulso.quiere != (pulso.encima.destino(), pulso.hundido.destino()) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let pulso = tree.state.downcast_ref::<Pulso>();
        let (encima, hundido) = match pulso.now {
            Some(now) => (pulso.encima.at(now), pulso.hundido.at(now)),
            None => (pulso.encima.destino(), pulso.hundido.destino()),
        };
        let b = layout.bounds();
        if let Some(f) = self.fondo.filter(|_| hundido > 0.0) {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: b,
                    ..renderer::Quad::default()
                },
                fade(f, hundido),
            );
        }
        if let Some([reposo, sobre]) = self.borde {
            let c = mezcla(reposo, sobre, encima);
            if c.a > 0.0 {
                renderer.fill_quad(
                    renderer::Quad {
                        bounds: b,
                        border: Border {
                            color: c,
                            width: 1.0,
                            radius: 0.0.into(),
                        },
                        ..renderer::Quad::default()
                    },
                    Color::TRANSPARENT,
                );
            }
        }
        let letra = mezcla(self.letra[0], self.letra[1], encima);
        let marca = mezcla(self.marca[0], self.marca[1], encima);
        renderer.with_translation(Vector::new(0.0, hundido * HUNDE_PX), |r| {
            self.content.as_widget().draw(
                &tree.children[0],
                r,
                theme,
                &renderer::Style { text_color: letra },
                layout.children().next().expect("su contenido"),
                cursor,
                viewport,
            );
            for m in &self.marcas {
                r.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle {
                            x: b.x + m.x,
                            y: b.y + m.y,
                            ..*m
                        },
                        ..renderer::Quad::default()
                    },
                    marca,
                );
            }
        });
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if self.on_press.is_some() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::Layout as Placement;
    use iced::advanced::layout::Limits;
    use iced::advanced::renderer::{Headless, Style};
    use iced::advanced::widget::Tree;
    use std::time::{Duration, Instant};

    use iced::advanced::{Shell, clipboard};
    use iced::{Color, Point, Rectangle, Size, Theme, mouse};
    use tsuba_plugin::{Anchor, Chip, Column, FromPlugin, Rest, Row, Share, ToPlugin, Tone, Total};

    use super::*;
    use crate::header::tests::{headless, is, px};
    use crate::look::{self, LENTO, MEDIO};
    use crate::panel_proyecto::tests::{donde, entintado, hay, textos};
    use crate::registro_dias::{self, columna_x};
    use crate::sheet_spec::lista;
    use crate::sheet_spec::tests::{bright, click_in, opened, to_uno};
    use crate::tab_life::tests::with_tabs;

    /// Una ventana alta: lo de arriba cabe entero sobre la tabla.
    const ALTA: Size = Size::new(1400.0, 1200.0);
    /// Lo que tarda en quedar quieto todo lo que se mueve de una hoja recién abierta, con margen.
    const ASENTADA: Duration = Duration::from_millis(1000);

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
            table: vec![
                Fit::Text,
                Fit::Text,
                Fit::Wide,
                Fit::Text,
                Fit::Number,
                Fit::Number,
                Fit::Number,
                Fit::Number,
            ],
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
        // Ya entrada y ya asentada: las columnas y las marcas terminaron de subir.
        let _ = app.update(Message::Frame(app.now + ASENTADA));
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
    fn the_peak_mark_rises_with_its_column() {
        let l = registro();
        let n = l.columns.len();
        let (mut app, at) = abierta(hoja(l));
        let quieta = dibujada(&app, mouse::Cursor::Unavailable);
        // Otro rango, con la capa ya entrada: las columnas suben otra vez. A media subida del pico.
        llega(&mut app, hoja_en(semana(), "Semana"));
        let t0 = app.now;
        let pasado = registro_dias::retraso(PICO) + ms(25);
        cuadro(&mut app, t0 + pasado);
        let (escala, se_ve) = registro_dias::asienta(registro_dias::retraso(PICO), Some(pasado));
        assert!(escala < 0.95 && se_ve < 0.6, "{escala} {se_ve}");
        let subiendo = dibujada(&app, mouse::Cursor::Unavailable);
        // Lo rojizo cerca del pico: la marca y, debajo, su columna.
        let (dias, base) = dias_en(at);
        let pico_x = at.x + 1.0 + columna_x(PICO, n, at.w - 2.0);
        let rojo = |p: [u8; 3]| i32::from(p[0]) - i32::from(p[2]);
        let fila = |pixels: &[u8], y: usize| {
            ((pico_x - 120.0) as usize..(pico_x + 120.0) as usize)
                .map(|x| rojo(px(pixels, ALTA.width, x as f32, y as f32)))
                .max()
                .unwrap_or(0)
        };
        let tope = |pixels: &[u8]| {
            (dias as usize..base as usize)
                .find(|&y| fila(pixels, y) > 20)
                .expect("la marca")
        };
        let (arriba, abajo) = (tope(&quieta), tope(&subiendo));
        // Baja lo que le falta a su columna, con la misma escala.
        let falta = registro_dias::columna_h(1.0, DIAS) * (1.0 - escala);
        assert!(
            ((abajo - arriba) as f32 - falta).abs() <= 2.0,
            "{arriba} → {abajo}, faltan {falta}"
        );
        // Y se ve lo que su columna.
        let mas_rojo = |pixels: &[u8], desde: usize| {
            (desde..desde + 11)
                .map(|y| fila(pixels, y))
                .max()
                .unwrap_or(0)
        };
        let (entera, media) = (mas_rojo(&quieta, arriba), mas_rojo(&subiendo, abajo));
        assert!(
            (media as f32) < entera as f32 * (se_ve + 0.15),
            "{media} contra {entera}"
        );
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
        let fijo = cabeza_h(&s.rows[..t.cabeza]);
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
        let _ = app.update(Message::Frame(app.now + LENTO));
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
    fn what_the_plugin_sends_has_a_ceiling() {
        // La entrada del plugin no es de fiar: 300 lados y 1000 columnas de 50 partes se dibujan sin pánico, lo de
        // arriba cuenta 8 lados y el árbol no crece con ellos.
        let muchos = |lados: usize| Ledger {
            sides: (0..lados)
                .map(|i| Share {
                    ratio: 0.5,
                    ..lado(&format!("l{i}"))
                })
                .collect(),
            columns: (0..1000)
                .map(|_| Column {
                    height: 0.5,
                    parts: vec![0.02; 50],
                    ..Column::default()
                })
                .collect(),
            ..registro()
        };
        let ocho = CABEZA
            + TITULO
            + ASIENTO
            + SECCION
            + DIAS
            + SECCION
            + PARTIDA
            + MAX_LADOS as f32 * LADO
            + SECCION
            + MESA_TOP;
        assert_eq!(arriba(&muchos(MAX_LADOS)), ocho);
        assert_eq!(arriba(&muchos(300)), ocho);
        fn nodos(t: &Tree) -> usize {
            1 + t.children.iter().map(nodos).sum::<usize>()
        }
        let arbol = |l: Ledger| {
            let (app, at) = abierta(hoja(l));
            let pixels = dibujada(&app, mouse::Cursor::Unavailable);
            (nodos(&Tree::new(app.view().as_widget())), pixels, at)
        };
        let (pocos, _, _) = arbol(muchos(MAX_LADOS));
        let (n, pixels, at) = arbol(muchos(300));
        assert_eq!(n, pocos);
        // En el lienzo, a lo más `MAX_COLUMNAS`, cada una con su hueco a los lados.
        let k = registro_dias::MAX_COLUMNAS;
        let suma = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        let en = suma(en_columna(&pixels, at, k / 2, k, 2.0));
        let (_, base) = dias_en(at);
        let hueco_x = at.x + 1.0 + columna_x(k / 2, k, at.w - 2.0) + 8.0;
        let fuera = suma(px(&pixels, ALTA.width, hueco_x, base - 2.0));
        assert!(en > fuera + 60, "{en} {fuera}");
        assert_eq!(
            registro_dias::partes(&muchos(1).columns[0]).len(),
            registro_dias::MAX_PARTES
        );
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
        assert_eq!(alto(&l, at(300.0), 26.0), 300.0 - 2.0 - 26.0 - FILA_H);
        assert_eq!(alto(&l, at(20.0), 26.0), 0.0);
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn clave() -> (String, String) {
        ("uno".into(), "agente".into())
    }

    /// Las sesiones como las manda el plugin: ocho columnas, títulos largos y el tono de cada una.
    const SESIONES: [[&str; 8]; 6] = [
        [
            "tsuba",
            "consumo-aire",
            "La hoja de consumo con gráficas y transiciones",
            "opus-4-5",
            "1 h 20 min",
            "12.3 M",
            "$12.34",
            "+412 −96",
        ],
        [
            "kandy",
            "escaner",
            "Claude Code con cuenta incorrecta en el lado de trabajo",
            "sonnet-4-5",
            "18 min",
            "210.4 k",
            "$0.90",
            "+12 −3",
        ],
        [
            "kiosko-api",
            "main",
            "Revisar los pagos que se quedan colgados",
            "opus-4-5",
            "42 min",
            "4.1 M",
            "$5.12",
            "—",
        ],
        [
            "dojo-web",
            "lados-cuentas",
            "Una cuenta por proyecto",
            "haiku-4-5",
            "45 s",
            "950",
            "$0.01",
            "—",
        ],
        [
            "notas",
            "—",
            "Resumen de la semana",
            "gpt-5-codex",
            "7 min",
            "88.0 k",
            "—",
            "—",
        ],
        [
            "tsuba",
            "avisos",
            "Cerrar la ventana de avisos ya no tumba Tsuba",
            "opus-4-5",
            "2 h 5 min",
            "20.8 M",
            "$24.10",
            "+1204 −387",
        ],
    ];

    /// La hoja del consumo con `l` y las `SESIONES`, como la arma el plugin: el encabezado, una fila por sesión y el pie.
    fn hoja_de_sesiones(l: Ledger) -> Sheet {
        const TONOS: [Tone; 8] = [
            Tone::Ink,
            Tone::Dim,
            Tone::Ink,
            Tone::Dim,
            Tone::Dim,
            Tone::Ink,
            Tone::Ink,
            Tone::Dim,
        ];
        let cabeza = [
            "proyecto",
            "rama",
            "título",
            "modelo",
            "duración",
            "tokens",
            "$",
            "+/−",
        ];
        let mut rows = vec![Row::Cells {
            cells: cabeza.iter().map(|t| ((*t).into(), Tone::Dim)).collect(),
        }];
        rows.extend(SESIONES.iter().map(|fila| {
            Row::Cells {
                cells: fila
                    .iter()
                    .zip(TONOS)
                    .map(|(t, tono)| ((*t).into(), tono))
                    .collect(),
            }
        }));
        rows.push(Row::Note {
            text: "6 sesiones · $42.47 · 1 sin costo".into(),
            tone: Tone::Dim,
        });
        Sheet { rows, ..hoja(l) }
    }

    /// La hoja de las sesiones como se ve, en PNG en `TSUBA_CONSUMO_PNG`, para comparar a ojo antes y después de un
    /// cambio: `TSUBA_CONSUMO_PNG=consumo.png cargo test -p tsuba the_sessions_sheet_paints`.
    #[test]
    fn the_sessions_sheet_paints() {
        let (app, at) = abierta(hoja_de_sesiones(registro()));
        // Cada celda, entera y entintada.
        let t = textos(&app);
        let pixels = dibujada(&app, mouse::Cursor::Unavailable);
        for c in SESIONES.iter().flatten().filter(|c| **c != "—") {
            assert!(entintado(&pixels, ALTA.width, donde(&t, c)), "{c}");
        }
        if let Ok(out) = std::env::var("TSUBA_CONSUMO_PNG") {
            guardar(&app, at, &out);
        }
    }

    /// La hoja `s` abierta al centro de una ventana de `size`, ya entrada, y su rect.
    fn abierta_en(s: Sheet, size: Size) -> (crate::app::App, Rect) {
        let (mut app, _) = abierta(s);
        let _ = app.update(Message::Window(iced::window::Event::Resized(size)));
        let _ = app.update(Message::Frame(app.now + ASENTADA));
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        (app, at)
    }

    /// Dónde acaba a lo ancho lo que dibuja `r`.
    fn fin(r: Rectangle) -> f32 {
        r.x + r.width
    }

    #[test]
    fn the_sheet_is_as_tall_as_what_it_holds() {
        // En una ventana donde todo cabe, la hoja acaba bajo el pie de la tabla: su renglón, la lista y el borde.
        let alta = Size::new(1400.0, 1600.0);
        let (app, at) = abierta_en(hoja_de_sesiones(registro()), alta);
        let pie = donde(&textos(&app), "6 sesiones · $42.47 · 1 sin costo");
        let sobra = at.y + at.h - fin_y(pie);
        assert!(sobra <= 18.0, "sobran {sobra} px bajo el pie: {at:?}");
        // Y empieza donde siempre, arriba del cuerpo.
        assert_eq!(at.y, app.body().y + 24.0);
        // Con muchas sesiones, hasta el cuerpo menos sus márgenes, y la tabla se desplaza.
        let mut s = hoja_de_sesiones(registro());
        let pie = s.rows.pop().expect("el pie");
        let fila = s.rows[1].clone();
        s.rows.extend(std::iter::repeat_n(fila, 80));
        s.rows.push(pie);
        let (app, at) = abierta_en(s, alta);
        let body = app.body();
        assert_eq!(at.y + at.h, body.y + body.h - 24.0, "{at:?}");
        assert!(!hay(&textos(&app), "6 sesiones · $42.47 · 1 sin costo"));
    }

    #[test]
    fn the_sheet_grows_to_its_new_height_in_lento() {
        let alta = Size::new(1400.0, 1600.0);
        let (mut app, antes) = abierta_en(hoja_de_sesiones(registro()), alta);
        // Otro rango con dos sesiones menos: la hoja se encoge desde donde estaba, con `sale`, sin saltar.
        let mut menos = hoja_de_sesiones(semana());
        menos.rows.drain(1..3);
        for c in &mut menos.chips {
            c.pressed = c.text == "Semana";
        }
        llega(&mut app, menos.clone());
        let t0 = app.now;
        let rect = |app: &crate::app::App| app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert_eq!((rect(&app).y, rect(&app).h), (antes.y, antes.h));
        assert!(app.registro_moving());
        cuadro(&mut app, t0 + LENTO / 2);
        let medio = rect(&app);
        let falta = 2.0 * FILA_H;
        let esperado = antes.h - falta * look::sale(0.5);
        assert!(
            (medio.h - esperado).abs() < 0.5,
            "{} contra {esperado}",
            medio.h
        );
        assert_eq!(medio.y, antes.y, "arriba no se mueve");
        // La misma hoja otra vez, a medio camino: va al mismo lugar, así que sigue sin volver a empezar.
        let desde = |app: &crate::app::App| app.registros[&clave()].marco.map(|m| m.desde);
        let empezo = desde(&app);
        assert!(empezo.is_some());
        llega(&mut app, menos.clone());
        assert_eq!(desde(&app), empezo);
        cuadro(&mut app, t0 + LENTO);
        assert_eq!(rect(&app).h, antes.h - falta);
        // Con «reducir movimiento», de golpe.
        let (mut app, antes) = abierta_en(hoja_de_sesiones(registro()), alta);
        app.reducir = true;
        llega(&mut app, menos);
        assert_eq!(rect(&app).h, antes.h - falta);
    }

    /// La hoja de las sesiones con `filas` en vez de las `SESIONES`.
    fn hoja_con(l: Ledger, filas: &[[&str; 8]]) -> Sheet {
        let mut s = hoja_de_sesiones(l);
        let pie = s.rows.pop().expect("el pie");
        s.rows.truncate(1);
        s.rows.extend(filas.iter().map(|f| Row::Cells {
            cells: f.iter().map(|t| ((*t).into(), Tone::Ink)).collect(),
        }));
        s.rows.push(pie);
        s
    }

    #[test]
    fn the_sheet_keeps_its_width_when_only_the_titles_change() {
        let (mut app, antes) = abierta(hoja_de_sesiones(registro()));
        // La semana: las mismas columnas, títulos más cortos. El título se mide con su tope: la hoja no cambia.
        let cortos: Vec<[&str; 8]> = SESIONES
            .iter()
            .map(|f| {
                let mut f = *f;
                f[2] = "Corto";
                f
            })
            .collect();
        let mut sem = hoja_con(semana(), &cortos);
        for c in &mut sem.chips {
            c.pressed = c.text == "Semana";
        }
        llega(&mut app, sem);
        let rect = |app: &crate::app::App| app.plugin_sheet_rect("uno", "agente").expect("su rect");
        assert_eq!((rect(&app).x, rect(&app).w), (antes.x, antes.w));
        despues(&mut app, ASENTADA);
        assert_eq!((rect(&app).x, rect(&app).w), (antes.x, antes.w));
        // Con columnas más anchas sí cambia, pero se desliza: en `LENTO` con `sale`, centrada siempre.
        let mut anchas = cortos.clone();
        anchas[0][1] = "una-rama-mucho-mas-larga";
        let mut mes = hoja_con(registro(), &anchas);
        for c in &mut mes.chips {
            c.pressed = c.text == "Mes";
        }
        let (x0, w0) = (rect(&app).x, rect(&app).w);
        llega(&mut app, mes);
        let t0 = app.now;
        assert_eq!((rect(&app).x, rect(&app).w), (x0, w0));
        cuadro(&mut app, t0 + LENTO);
        let (x1, w1) = (rect(&app).x, rect(&app).w);
        assert!(w1 > w0 && x1 < x0, "{w0} → {w1}, {x0} → {x1}");
        // A la mitad, donde dice `sale`, y el centro no se mueve.
        let (mut app, _) = abierta(hoja_con(semana(), &cortos));
        llega(&mut app, hoja_con(registro(), &anchas));
        let t0 = app.now;
        cuadro(&mut app, t0 + LENTO / 2);
        let r = rect(&app);
        assert!(
            (r.w - (w0 + (w1 - w0) * look::sale(0.5))).abs() < 0.5,
            "{r:?}"
        );
        assert!(((r.x + r.w / 2.0) - (x0 + w0 / 2.0)).abs() < 1.0, "{r:?}");
    }

    #[test]
    fn a_narrow_window_never_splits_a_number() {
        // Celdas al tope del plugin, en una ventana de 800: el título se encoge y no desaparece, las de texto se cortan
        // con «…», y una cifra se ve entera o no se ve.
        let tope = [
            "proyecto-larguis",
            "rama-muy-larga-de-prueba",
            "Un título de sesión que llega al tope de lo que manda el plugin.",
            "claude-opus-4-5x",
            "12 h 30 min",
            "123.4 M",
            "$124.10",
            "+12345 −6789",
        ];
        let (app, at) = abierta_en(hoja_con(registro(), &[tope; 3]), Size::new(800.0, 1200.0));
        let t = textos(&app);
        let dentro = at.x + at.w - PAD_X + 0.5;
        let titulo = t
            .iter()
            .find(|(s, _)| s.starts_with("Un título"))
            .expect("el título se ve");
        assert!(
            titulo.0.ends_with('…') && titulo.0.chars().count() >= 8,
            "{titulo:?}"
        );
        for cifra in &tope[4..] {
            let partida = t
                .iter()
                .any(|(s, _)| s.ends_with('…') && cifra.starts_with(s.trim_end_matches('…')));
            assert!(
                !partida,
                "«{cifra}» partida: {:?}",
                t.iter().map(|(s, _)| s).collect::<Vec<_>>()
            );
        }
        if let Ok(out) = std::env::var("TSUBA_CONSUMO_ANGOSTA_PNG") {
            guardar(&app, at, &out);
        }
        let primera = donde(&t, "título").y;
        for (s, r) in t
            .iter()
            .filter(|(_, r)| r.y >= primera && r.y < at.y + at.h)
        {
            assert!(fin(*r) <= dentro, "«{s}» se sale: {r:?} en {at:?}");
        }
    }

    #[test]
    fn a_table_from_an_old_plugin_stays_inside() {
        // Un plugin de antes no dice cómo van las columnas: todas a la izquierda, a lo que midan, dentro de la hoja.
        let (app, at) = abierta(hoja_de_sesiones(Ledger {
            table: Vec::new(),
            ..registro()
        }));
        let t = textos(&app);
        for c in SESIONES.iter().flatten().filter(|c| **c != "—") {
            let r = donde(&t, c);
            assert!(fin(r) <= at.x + at.w - PAD_X + 0.5, "{c}: {r:?} en {at:?}");
        }
    }

    #[test]
    fn growing_from_reading_does_not_cut_the_top() {
        // «Leyendo…» es más baja; al llegar las sesiones, la hoja crece desde su alto, y lo de adentro se acomoda en el
        // alto adonde va: lo de arriba no se recorta mientras crece.
        let mut app = sin_abrir();
        let mut leyendo = hoja(Ledger {
            totals: Vec::new(),
            columns: Vec::new(),
            projects: Vec::new(),
            rest: None,
            sides: Vec::new(),
            ..registro()
        });
        leyendo.rows = vec![Row::Note {
            text: "Leyendo…".into(),
            tone: Tone::Dim,
        }];
        llega(&mut app, leyendo);
        despues(&mut app, ASENTADA);
        llega(&mut app, hoja_de_sesiones(registro()));
        let t0 = app.now;
        cuadro(&mut app, t0 + ms(1));
        let (anchor, s) = &app.sheets[&clave()];
        let at = app.plugin_sheet_rect("uno", "agente").expect("su rect");
        let (lugar, visto) = app.sheet_lugar(anchor, s, at);
        assert_eq!(visto, Some(at.h));
        assert!(at.h < lugar.h, "{at:?} {lugar:?}");
        let l = registro_de(s).expect("con registro");
        let fijo = cabeza_h(&s.rows[..1]);
        assert!(
            lista(s, at).arriba - fijo < arriba(l),
            "con el alto de ahora se recortaría"
        );
        assert_eq!(lista(s, lugar).arriba - fijo, arriba(l));
    }

    /// Dónde acaba a lo alto lo que dibuja `r`.
    fn fin_y(r: Rectangle) -> f32 {
        r.y + r.height
    }

    #[test]
    fn the_title_takes_the_width_left_and_numbers_align_right() {
        let (app, at) = abierta(hoja_de_sesiones(registro()));
        let t = textos(&app);
        // Cabe entera: cada celda, sin «…», dentro de la hoja.
        for fila in SESIONES {
            for c in fila.iter().filter(|c| **c != "—") {
                let r = donde(&t, c);
                assert!(fin(r) <= at.x + at.w - PAD_X + 0.5, "{c}: {r:?} en {at:?}");
            }
        }
        // Renglones con aire: de una sesión a la siguiente, al menos 32 px.
        let y = |c: &str| donde(&t, c).y;
        assert!(y("escaner") - y("consumo-aire") >= 32.0);
        // Entre columnas, al menos 20 px: la rama más larga y su título, el título y su modelo.
        let (rama, titulo, modelo) = (
            donde(&t, "lados-cuentas"),
            donde(&t, "Una cuenta por proyecto"),
            donde(&t, "haiku-4-5"),
        );
        assert!(titulo.x - fin(rama) >= 20.0, "{rama:?} {titulo:?}");
        // El título toma lo que sobra: el modelo empieza donde lo deja el más largo, no a su lado.
        let largo = donde(&t, SESIONES[1][2]);
        assert!(modelo.x - fin(largo) >= 20.0, "{largo:?} {modelo:?}");
        assert!(modelo.x - fin(titulo) > 200.0);
        // Las cifras, a la derecha de su columna, como su nombre: «$12.34», «$0.90» y «$» acaban juntos.
        for c in ["$12.34", "$0.90", "$"] {
            assert!(
                (fin(donde(&t, c)) - fin(donde(&t, "$5.12"))).abs() < 0.5,
                "{c}"
            );
        }
        assert!((fin(donde(&t, "950")) - fin(donde(&t, "tokens"))).abs() < 0.5);
        // La última columna acaba en el margen derecho.
        assert!((fin(donde(&t, "+/−")) - (at.x + at.w - 1.0 - PAD_X)).abs() < 0.5);
    }

    #[test]
    fn a_narrow_sheet_cuts_only_the_title() {
        // Una ventana angosta: el título se corta con «…» y lo demás se ve entero, sin salirse.
        let (app, at) = abierta_en(hoja_de_sesiones(registro()), Size::new(1100.0, 1200.0));
        let t = textos(&app);
        let cortado = t
            .iter()
            .find(|(s, _)| s.starts_with("Claude Code con"))
            .unwrap_or_else(|| panic!("el título: {at:?} {t:?}"));
        assert!(cortado.0.ends_with('…'), "{cortado:?}");
        for c in ["sonnet-4-5", "18 min", "210.4 k", "$0.90", "+12 −3"] {
            let r = donde(&t, c);
            assert!(fin(r) <= at.x + at.w - PAD_X + 0.5, "{c}: {r:?} en {at:?}");
        }
        assert!(donde(&t, "sonnet-4-5").x - fin(cortado.1) >= 20.0);
    }

    #[test]
    fn the_pill_takes_lento_to_slide() {
        let s = hoja(registro());
        let (mut app, _) = abierta(s.clone());
        let (mes, sem) = (
            pastilla_en(&app, &s, "Mes"),
            pastilla_en(&app, &s, "Semana"),
        );
        llega(&mut app, hoja_en(semana(), "Semana"));
        let t0 = app.now;
        // A la mitad, lo que dice `sale`: ya recorrió casi todo, sin pasarse.
        cuadro(&mut app, t0 + LENTO / 2);
        let (x, _) = app.registros[&clave()].pastilla_en(app.now).unwrap();
        let esperado = mes.0 + (sem.0 - mes.0) * look::sale(0.5);
        assert!((x - esperado).abs() < 0.5, "{x} contra {esperado}");
        cuadro(&mut app, t0 + ms(210));
        let moving = |app: &crate::app::App| {
            app.registros[&clave()]
                .pastilla
                .as_ref()
                .is_some_and(|p| p.moving(app.now))
        };
        assert!(moving(&app));
        cuadro(&mut app, t0 + LENTO);
        assert_eq!(app.registros[&clave()].pastilla_en(app.now), Some(sem));
        assert!(!moving(&app));
    }

    #[test]
    fn the_chip_letter_lights_as_the_pill_covers_it() {
        assert_eq!(cubierto((0.0, 50.0), (0.0, 50.0)), 1.0);
        assert_eq!(cubierto((0.0, 50.0), (50.0, 60.0)), 0.0);
        assert_eq!(cubierto((25.0, 50.0), (50.0, 50.0)), 0.5);
        assert_eq!(cubierto((0.0, 10.0), (0.0, 0.0)), 0.0);
        // A media pastilla entre «Mes» y «Semana», las dos letras van entre `apagado` y tinta.
        let s = hoja(registro());
        let (mut app, _) = abierta(s.clone());
        let mes = donde(&textos(&app), "Mes");
        let quieta = dibujada(&app, mouse::Cursor::Unavailable);
        llega(&mut app, hoja_en(semana(), "Semana"));
        let t0 = app.now;
        cuadro(&mut app, t0 + ms(40));
        let medio = dibujada(&app, mouse::Cursor::Unavailable);
        cuadro(&mut app, t0 + ASENTADA);
        let ya = dibujada(&app, mouse::Cursor::Unavailable);
        let (q, m, y) = (
            lo_mas_claro(&quieta, mes),
            lo_mas_claro(&medio, mes),
            lo_mas_claro(&ya, mes),
        );
        assert!(q > m && m > y, "{q} {m} {y}");
    }

    #[test]
    fn changing_range_fades_in_the_numbers_the_bars_and_the_table() {
        let (mut app, at) = abierta(hoja(registro()));
        assert_eq!(app.registro_momento(&clave()).tinta(), 1.0);
        llega(&mut app, hoja_en(semana(), "Semana"));
        let t0 = app.now;
        // Recién cambiado: los totales y lo de abajo no se ven, y la tabla y las barras empiezan a entrar.
        let m = app.registro_momento(&clave());
        assert_eq!(m.tinta(), 0.0);
        assert_eq!(m.filas, Some(Duration::ZERO));
        assert_eq!(m.columnas, Some(Duration::ZERO));
        assert_eq!(asienta_fila(0, Duration::ZERO), (0.0, 0.0));
        assert_eq!(registro_dias::asienta(Duration::ZERO, m.columnas).1, 0.0);
        // A la mitad de `MEDIO`, lo que dice `ease`; al final, enteros.
        cuadro(&mut app, t0 + MEDIO / 2);
        let m = app.registro_momento(&clave());
        assert!((m.tinta() - look::ease(0.5)).abs() < 1e-3, "{}", m.tinta());
        let (_, fila) = asienta_fila(0, MEDIO / 2);
        assert!((fila - look::ease(0.5)).abs() < 1e-3, "{fila}");
        let (_, barra) = registro_dias::asienta(Duration::ZERO, Some(MEDIO / 2));
        assert!((barra - look::ease(0.5)).abs() < 1e-3, "{barra}");
        cuadro(&mut app, t0 + MEDIO);
        assert_eq!(app.registro_momento(&clave()).tinta(), 1.0);
        assert_eq!(asienta_fila(0, MEDIO).1, 1.0);
        // Y se dibuja así: el gasto, contra el título (que no cambia), más tenue al entrar que ya entrado.
        llega(&mut app, hoja_en(registro(), "Mes"));
        let t1 = app.now;
        cuadro(&mut app, t1 + ms(20));
        let entrando = dibujada(&app, mouse::Cursor::Unavailable);
        cuadro(&mut app, t1 + ASENTADA);
        let entrado = dibujada(&app, mouse::Cursor::Unavailable);
        let t = textos(&app);
        let (titulo, gasto) = (donde(&t, "los últimos 30 días"), donde(&t, "$246.70"));
        let relativo = |p: &[u8]| lo_mas_claro(p, gasto) as f32 / lo_mas_claro(p, titulo) as f32;
        assert!(
            relativo(&entrando) < 0.8 * relativo(&entrado),
            "{} contra {} en {at:?}",
            relativo(&entrando),
            relativo(&entrado)
        );
    }

    /// La hoja de `hoja` con `rango` oprimido en vez de «Mes».
    fn hoja_en(l: Ledger, rango: &str) -> Sheet {
        let mut s = hoja(l);
        for c in &mut s.chips {
            c.pressed = c.text == rango;
        }
        s
    }

    /// El registro de la semana: otros totales.
    fn semana() -> Ledger {
        Ledger {
            totals: vec![
                total("Gasto", "$58.20", "+9 %", "vs. semana previa"),
                total("Tokens", "14.6 M", "+12 %", ""),
                total("Con agente", "21 h 15 min", "−3 %", ""),
                total("Sesiones", "38", "+6 %", ""),
            ],
            ..registro()
        }
    }

    /// `s` llega a la capa `agente` de `uno`, en el instante de ahora.
    fn llega(app: &mut crate::app::App, s: Sheet) {
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Layer {
                id: "agente".into(),
                anchor: Anchor::Center,
                sheet: s,
            },
        ));
    }

    fn cuadro(app: &mut crate::app::App, t: Instant) {
        let _ = app.update(Message::Frame(t));
    }

    /// Un cuadro `d` después del último.
    fn despues(app: &mut crate::app::App, d: Duration) {
        let t = app.now + d;
        cuadro(app, t);
    }

    /// Una app con su ventana `ALTA` y las letras cargadas, sin capa todavía.
    fn sin_abrir() -> crate::app::App {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let mut app = with_tabs(&["uno", "dos"], 0);
        let _ = app.update(Message::Window(iced::window::Event::Resized(ALTA)));
        app
    }

    /// Dónde va la pastilla del chip `rango` de la hoja `s`.
    fn pastilla_en(app: &crate::app::App, s: &Sheet, rango: &str) -> (f32, f32) {
        let chips: Vec<Chip> = s
            .chips
            .iter()
            .map(|c| Chip {
                pressed: c.text == rango,
                ..c.clone()
            })
            .collect();
        pastilla_de(&chips, app.ui_advance).expect("un chip oprimido")
    }

    #[test]
    fn changing_range_rolls_the_totals_and_slides_the_pill() {
        let s = hoja(registro());
        let (mut app, _) = abierta(s.clone());
        let mes = pastilla_en(&app, &s, "Mes");
        let sem = pastilla_en(&app, &s, "Semana");
        assert!(sem.0 < mes.0);
        // Recién abierta, en su lugar y quieta, y los totales no ruedan: no hay de dónde.
        let a = &app.registros[&clave()];
        assert_eq!(a.pastilla_en(app.now), Some(mes));
        assert!(app.registro_momento(&clave()).totales.is_none());
        assert!(!app.registro_moving());
        llega(&mut app, hoja_en(semana(), "Semana"));
        let t0 = app.now;
        cuadro(&mut app, t0 + ms(100));
        let (x, w) = app.registros[&clave()].pastilla_en(app.now).unwrap();
        assert!(x > sem.0 && x < mes.0, "{x} entre {} y {}", sem.0, mes.0);
        assert!(w > mes.1 && w < sem.1, "{w} entre {} y {}", mes.1, sem.1);
        assert!(app.registro_moving());
        // Las cifras ruedan: de «$246.70» a «$58.20», alineadas a la derecha; alguna va a medio camino.
        let m = app.registro_momento(&clave());
        let (antes, pasado) = m.totales.clone().expect("ruedan");
        assert_eq!(antes[0], "$246.70");
        assert_eq!(pasado, ms(100));
        let cifras = odometro(&antes[0], "$58.20", pasado);
        assert!(
            cifras
                .iter()
                .any(|c| matches!(c, Cifra::Rueda { va, .. } if *va > 0.0 && *va < 1.0)),
            "{cifras:?}"
        );
        // Mientras ruedan, el total no se dibuja de una pieza.
        assert!(!hay(&textos(&app), "$58.20"));
        cuadro(&mut app, t0 + ms(400));
        assert_eq!(app.registros[&clave()].pastilla_en(app.now), Some(sem));
        assert!(!app.registro_moving());
        let (antes, pasado) = app.registro_momento(&clave()).totales.expect("rodaron");
        assert!(
            odometro(&antes[0], "$58.20", pasado)
                .iter()
                .all(|c| !matches!(c, Cifra::Rueda { va, .. } if *va < 1.0))
        );
        assert!(hay(&textos(&app), "$58.20"));
    }

    #[test]
    fn the_odometer_rolls_digits_only_aligned_right() {
        // «$246.70» → «$58.20»: se alinean por la derecha; `$` y `.` cambian de golpe, y una cifra sin otra enfrente
        // (o frente a algo que no es cifra) no rueda.
        let c = odometro("$246.70", "$58.20", Duration::ZERO);
        assert_eq!(
            c,
            vec![
                Cifra::Fija('$'),
                Cifra::Rueda {
                    de: 4,
                    a: 5,
                    va: 0.0
                },
                Cifra::Rueda {
                    de: 6,
                    a: 8,
                    va: 0.0
                },
                Cifra::Fija('.'),
                Cifra::Rueda {
                    de: 7,
                    a: 2,
                    va: 0.0
                },
                Cifra::Rueda {
                    de: 0,
                    a: 0,
                    va: 0.0
                },
            ]
        );
        let c = odometro("152", "38", Duration::ZERO);
        assert_eq!(
            c,
            vec![
                Cifra::Rueda {
                    de: 5,
                    a: 3,
                    va: 0.0
                },
                Cifra::Rueda {
                    de: 2,
                    a: 8,
                    va: 0.0
                },
            ]
        );
        // Más largo que el de antes: lo que sobra a la izquierda no tiene de dónde rodar.
        let c = odometro("9", "$12", Duration::ZERO);
        assert_eq!(
            c,
            vec![
                Cifra::Fija('$'),
                Cifra::Rueda {
                    de: 1,
                    a: 1,
                    va: 0.0
                },
                Cifra::Rueda {
                    de: 9,
                    a: 2,
                    va: 0.0
                },
            ]
        );
        // La i-ésima cifra, 18 ms después de la anterior; cada una en 220 ms.
        let c = odometro("$246.70", "$58.20", ms(18));
        let va: Vec<f32> = c
            .iter()
            .filter_map(|c| match c {
                Cifra::Rueda { va, .. } => Some(*va),
                Cifra::Fija(_) => None,
            })
            .collect();
        assert!(va[0] > 0.0 && va[1] == 0.0, "{va:?}");
        let c = odometro("$246.70", "$58.20", ms(220 + 3 * 18));
        assert!(
            c.iter()
                .all(|c| !matches!(c, Cifra::Rueda { va, .. } if *va < 1.0))
        );
    }

    #[test]
    fn columns_rise_on_open() {
        let mut app = sin_abrir();
        llega(&mut app, hoja(registro()));
        let t0 = app.now;
        let n = registro().columns.len();
        // Recién abierta, la primera columna mide menos que su alto y no se ve entera; las marcas, igual.
        let m = app.registro_momento(&clave());
        assert_eq!(m.columnas, Some(Duration::ZERO));
        let (alto, tinta) = registro_dias::asienta(registro_dias::retraso(0), m.columnas);
        assert!(alto < 1.0 && tinta < 1.0, "{alto} {tinta}");
        let (alto, _) = asienta_marcas(0, m.columnas);
        assert!(alto < 1.0);
        assert!(app.registro_moving());
        // A los 400 ms, todas en su alto, y nada se mueve.
        cuadro(&mut app, t0 + ms(400));
        let m = app.registro_momento(&clave());
        assert_eq!(
            registro_dias::asienta(registro_dias::retraso(n - 1), m.columnas),
            (1.0, 1.0)
        );
        assert_eq!(asienta_marcas(MAX_PROYECTOS - 1, m.columnas), (1.0, 1.0));
        assert!(!app.registro_moving());
        // Otro rango las vuelve a subir.
        llega(&mut app, hoja_en(semana(), "Semana"));
        let m = app.registro_momento(&clave());
        assert_eq!(m.columnas, Some(Duration::ZERO));
        // La misma hoja otra vez, no.
        let subian = app.registros[&clave()].columnas;
        llega(&mut app, hoja_en(semana(), "Semana"));
        assert_eq!(app.registros[&clave()].columnas, subian);
    }

    #[test]
    fn columns_rise_when_the_sessions_arrive_after_reading() {
        // «Leyendo…» llega con el registro sin datos: las columnas suben cuando llegan, no antes.
        let mut app = sin_abrir();
        let leyendo = Ledger {
            totals: Vec::new(),
            columns: Vec::new(),
            projects: Vec::new(),
            rest: None,
            sides: Vec::new(),
            ..registro()
        };
        llega(&mut app, hoja(leyendo));
        despues(&mut app, ASENTADA);
        assert!(!app.registro_moving());
        llega(&mut app, hoja(registro()));
        assert_eq!(
            app.registro_momento(&clave()).columnas,
            Some(Duration::ZERO)
        );
        assert!(app.registro_moving());
    }

    #[test]
    fn a_reopened_sheet_rises_again() {
        let (mut app, _) = abierta(hoja(registro()));
        let _ = app.update(Message::CloseLayer);
        despues(&mut app, ASENTADA);
        // Vuelve con otro rango: se abre, no cambia de rango; sube y no rueda.
        llega(&mut app, hoja_en(semana(), "Semana"));
        let m = app.registro_momento(&clave());
        assert_eq!(m.columnas, Some(Duration::ZERO));
        assert!(m.totales.is_none());
        let s = hoja(registro());
        let sem = pastilla_en(&app, &s, "Semana");
        assert_eq!(app.registros[&clave()].pastilla_en(app.now), Some(sem));
    }

    #[test]
    fn filtering_settles_the_rows() {
        let (mut app, at) = abierta(hoja(registro()));
        // Al abrir entraron, y ya se asentaron.
        let entraron = app.registro_momento(&clave()).filas;
        assert!(entraron.is_some_and(|p| p >= ASENTADA), "{entraron:?}");
        let elegido = Ledger {
            selected: Some(1),
            ..registro()
        };
        llega(&mut app, hoja(elegido.clone()));
        let t0 = app.now;
        assert_eq!(app.registro_momento(&clave()).filas, Some(Duration::ZERO));
        assert!(app.registro_moving());
        // Recién filtrada, la primera fila de la tabla no se ve y va `FILA_BAJA` más arriba (contra el encabezado de
        // la tabla, que no se mueve: la capa misma puede estar subiendo, porque el reloj de un mensaje es el de verdad);
        // ya asentada, se ve en su lugar.
        let sobre = |app: &crate::app::App| {
            let t = textos(app);
            (donde(&t, "Reloj con segundos"), donde(&t, "proyecto"))
        };
        let (fila, cabeza) = sobre(&app);
        let pixels = dibujada(&app, mouse::Cursor::Unavailable);
        assert!(!entintado(&pixels, ALTA.width, fila), "{fila:?}");
        cuadro(&mut app, t0 + ASENTADA);
        assert!(!app.registro_moving());
        let (quieta, cabeza_quieta) = sobre(&app);
        assert_eq!(quieta.y - cabeza_quieta.y, fila.y - cabeza.y + FILA_BAJA);
        let pixels = dibujada(&app, mouse::Cursor::Unavailable);
        assert!(entintado(&pixels, ALTA.width, quieta));
        assert!(quieta.y > at.y);
        // Otro rango, aun con el mismo elegido, es otra tabla: entra otra vez, y se asienta en el mismo lugar.
        llega(&mut app, hoja_en(Ledger { ..elegido }, "Semana"));
        assert_eq!(app.registro_momento(&clave()).filas, Some(Duration::ZERO));
        let t1 = app.now;
        cuadro(&mut app, t1 + ASENTADA);
        assert!(!app.registro_moving());
        let (fila, cabeza) = sobre(&app);
        assert_eq!(fila.y - cabeza.y, quieta.y - cabeza_quieta.y);
    }

    #[test]
    fn a_far_row_is_whole_when_frames_stop() {
        // Una ventana muy alta ve más de `FILAS_MAX` filas; los cuadros se piden hasta que se asienta la última de
        // ellas, y las de más abajo quedan enteras, no a medias ni invisibles.
        let mut s = hoja(registro());
        let fila = s.rows[1].clone();
        let pie = s.rows.pop().expect("el pie");
        s.rows.extend(std::iter::repeat_n(fila, 70));
        s.rows.push(pie);
        let (mut app, _) = abierta(s.clone());
        let elegida = Sheet {
            ledger: Some(Box::new(Ledger {
                selected: Some(1),
                ..registro()
            })),
            ..s
        };
        llega(&mut app, elegida);
        let t0 = app.now;
        cuadro(&mut app, t0 + FILA_PASO * (FILAS_MAX as u32 - 1) + FILAS);
        assert!(!app.registro_moving());
        let pasado = app.registro_momento(&clave()).filas.expect("se asentaron");
        assert_eq!(asienta_fila(FILAS_MAX - 1, pasado), (1.0, 1.0));
        assert_eq!(asienta_fila(60, pasado), (1.0, 1.0));
    }

    #[test]
    fn reduce_motion_moves_nothing() {
        let mut app = sin_abrir();
        app.reducir = true;
        let s = hoja(registro());
        llega(&mut app, s.clone());
        let mes = pastilla_en(&app, &s, "Mes");
        // Todo en su lugar desde el primer cuadro.
        let m = app.registro_momento(&clave());
        assert!(m.columnas.is_none() && m.totales.is_none() && m.filas.is_none());
        assert!(m.fundido.is_none() && m.tinta() == 1.0);
        assert!(m.reducir);
        assert_eq!(
            registro_dias::asienta(Duration::ZERO, m.columnas),
            (1.0, 1.0)
        );
        assert_eq!(app.registros[&clave()].pastilla_en(app.now), Some(mes));
        assert!(!app.registro_moving());
        // Otro rango y otro elegido: tampoco.
        llega(
            &mut app,
            hoja_en(
                Ledger {
                    selected: Some(1),
                    ..semana()
                },
                "Semana",
            ),
        );
        let sem = pastilla_en(&app, &s, "Semana");
        let m = app.registro_momento(&clave());
        assert!(m.columnas.is_none() && m.totales.is_none() && m.filas.is_none());
        assert!(m.fundido.is_none());
        assert_eq!(app.registros[&clave()].pastilla_en(app.now), Some(sem));
        assert!(!app.registro_moving());
        assert!(hay(&textos(&app), "$58.20"));
    }

    #[test]
    fn hovering_a_day_lights_the_part_that_is_not_faded() {
        let l = Ledger {
            selected: Some(1),
            ..registro()
        };
        let n = l.columns.len();
        let (app, at) = abierta(hoja(l));
        let (_, base) = dias_en(at);
        let i = 10;
        let x = at.x + 1.0 + columna_x(i, n, at.w - 2.0) + 1.0;
        let alto = MES[i] / MES[PICO] * (DIAS - registro_dias::ARRIBA - registro_dias::ABAJO);
        let medio_de = |k: usize| {
            let antes: f32 = PARTES[..k].iter().sum();
            alto * (antes + PARTES[k] / 2.0)
        };
        let quieta = dibujada(&app, mouse::Cursor::Unavailable);
        let encima = dibujada(&app, mouse::Cursor::Available(Point::new(x, base - 4.0)));
        // La elegida, en óxido; al pasar, en tinta entera. Las atenuadas se quedan atenuadas.
        assert!(oxido(en_columna(&quieta, at, i, n, medio_de(1))));
        let lit = en_columna(&encima, at, i, n, medio_de(1));
        assert!(bright(&lit) && !oxido(lit), "{lit:?}");
        assert!(!bright(&en_columna(&encima, at, i, n, medio_de(0))));
    }

    /// Una vista de `app` con su árbol de widgets, para mandarle eventos y ver cómo queda.
    struct Viva<'a> {
        element: Element<'a, Message>,
        tree: Tree,
        node: iced::advanced::layout::Node,
        renderer: iced::Renderer,
        mensajes: Vec<Message>,
    }

    impl<'a> Viva<'a> {
        fn de(app: &'a crate::app::App) -> Viva<'a> {
            let renderer = headless();
            let mut element = app.view();
            let mut tree = Tree::new(element.as_widget());
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &Limits::new(Size::ZERO, ALTA),
            );
            Viva {
                element,
                tree,
                node,
                renderer,
                mensajes: Vec::new(),
            }
        }

        fn manda(&mut self, ev: iced::Event, cursor: mouse::Cursor) {
            let mut shell = Shell::new(&mut self.mensajes);
            self.element.as_widget_mut().update(
                &mut self.tree,
                &ev,
                Placement::new(&self.node),
                cursor,
                &self.renderer,
                &mut clipboard::Null,
                &mut shell,
                &Rectangle::with_size(ALTA),
            );
        }

        fn cuadro(&mut self, t: Instant, cursor: mouse::Cursor) {
            self.manda(
                iced::Event::Window(iced::window::Event::RedrawRequested(t)),
                cursor,
            );
        }

        fn raton(&mut self, ev: mouse::Event, cursor: mouse::Cursor) {
            self.manda(iced::Event::Mouse(ev), cursor);
        }

        /// Cada vez en un renderer nuevo: el de pruebas junta lo dibujado antes.
        fn pixeles(&mut self, cursor: mouse::Cursor) -> Vec<u8> {
            self.renderer = headless();
            self.element.as_widget().draw(
                &self.tree,
                &mut self.renderer,
                &Theme::Dark,
                &Style::default(),
                Placement::new(&self.node),
                cursor,
                &Rectangle::with_size(ALTA),
            );
            let shot = iced::Size::new(ALTA.width as u32, ALTA.height as u32);
            Headless::screenshot(&mut self.renderer, shot, 1.0, Color::BLACK)
        }
    }

    /// Lo más claro de `r`: la suma de los canales del px más claro.
    fn lo_mas_claro(pixels: &[u8], r: Rectangle) -> u32 {
        let mut max = 0;
        for y in r.y as usize..(r.y + r.height).ceil() as usize {
            for x in r.x as usize..(r.x + r.width).ceil() as usize {
                let p = px(pixels, ALTA.width, x as f32, y as f32);
                max = max.max(p.iter().map(|&c| u32::from(c)).sum());
            }
        }
        max
    }

    /// La primera fila de px de `r` con algo más claro que `umbral`.
    fn primera_fila(pixels: &[u8], r: Rectangle, umbral: u32) -> Option<usize> {
        (r.y as usize..(r.y + r.height).ceil() as usize).find(|&y| {
            (r.x as usize..(r.x + r.width).ceil() as usize).any(|x| {
                let p = px(pixels, ALTA.width, x as f32, y as f32);
                p.iter().map(|&c| u32::from(c)).sum::<u32>() > umbral
            })
        })
    }

    #[test]
    fn a_button_lights_on_hover_and_sinks_when_pressed() {
        let (app, _) = abierta(hoja(registro()));
        let equis = donde(&textos(&app), "×");
        let centro = Point::new(equis.x + equis.width / 2.0, equis.y + equis.height / 2.0);
        // La caja del «×»: 24 × 24 alrededor de su letra.
        let caja = Rectangle::new(
            Point::new(centro.x - EQUIS / 2.0, centro.y - EQUIS / 2.0),
            Size::new(EQUIS, EQUIS),
        );
        let encima = mouse::Cursor::Available(centro);
        let mut v = Viva::de(&app);
        let t0 = Instant::now();
        v.cuadro(t0, mouse::Cursor::Unavailable);
        let quieta = v.pixeles(mouse::Cursor::Unavailable);
        // Al pasar, la letra se enciende poco a poco: a los 100 ms, entre las dos; a los 200, en tinta.
        v.raton(mouse::Event::CursorMoved { position: centro }, encima);
        v.cuadro(t0 + ms(10), encima);
        v.cuadro(t0 + ms(110), encima);
        let medio = v.pixeles(encima);
        v.cuadro(t0 + ms(400), encima);
        let lit = v.pixeles(encima);
        let (q, m, l) = (
            lo_mas_claro(&quieta, equis),
            lo_mas_claro(&medio, equis),
            lo_mas_claro(&lit, equis),
        );
        assert!(q < m && m < l, "{q} {m} {l}");
        // Y su borde sale en `linea_suave`: la orilla de la caja ya no es la hoja.
        let orilla = Rectangle::new(caja.position(), Size::new(EQUIS, 1.0));
        assert!(lo_mas_claro(&lit, orilla) > lo_mas_claro(&quieta, orilla));
        // Presionado, se hunde 1 px y su fondo se tiñe.
        let umbral = q.max(200);
        let arriba = primera_fila(&lit, caja, umbral).expect("la letra");
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.cuadro(t0 + ms(500), encima);
        v.cuadro(t0 + ms(800), encima);
        let hundida = v.pixeles(encima);
        assert_eq!(primera_fila(&hundida, caja, umbral), Some(arriba + 1));
        let esquina = Rectangle::new(Point::new(caja.x + 2.0, caja.y + 2.0), Size::new(2.0, 2.0));
        assert!(lo_mas_claro(&hundida, esquina) > lo_mas_claro(&lit, esquina));
        // Al soltar, cierra la capa, como el clic de siempre.
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(v.mensajes.as_slice(), [Message::CloseLayer]),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn with_reduce_motion_a_button_lights_at_once() {
        let mut app = sin_abrir();
        app.reducir = true;
        llega(&mut app, hoja(registro()));
        despues(&mut app, ASENTADA);
        let equis = donde(&textos(&app), "×");
        let centro = Point::new(equis.x + equis.width / 2.0, equis.y + equis.height / 2.0);
        let encima = mouse::Cursor::Available(centro);
        let mut v = Viva::de(&app);
        let t0 = Instant::now();
        v.cuadro(t0, mouse::Cursor::Unavailable);
        let quieta = v.pixeles(mouse::Cursor::Unavailable);
        v.raton(mouse::Event::CursorMoved { position: centro }, encima);
        v.cuadro(t0 + ms(10), encima);
        let ya = v.pixeles(encima);
        v.cuadro(t0 + ms(400), encima);
        let despues = v.pixeles(encima);
        assert!(lo_mas_claro(&ya, equis) > lo_mas_claro(&quieta, equis));
        assert_eq!(lo_mas_claro(&ya, equis), lo_mas_claro(&despues, equis));
    }

    #[test]
    fn a_day_value_fades_in_under_the_pointer() {
        let l = registro();
        let n = l.columns.len();
        let (app, at) = abierta(hoja(l));
        let (_, base) = dias_en(at);
        let i = 10;
        let x = at.x + 1.0 + columna_x(i, n, at.w - 2.0) + 1.0;
        let alto = MES[i] / MES[PICO] * (DIAS - registro_dias::ARRIBA - registro_dias::ABAJO);
        let arriba = Rectangle::new(
            Point::new(x - 60.0, base - alto - 8.0 - 11.0 - 4.0),
            Size::new(120.0, 11.0 + 8.0),
        );
        let p = Point::new(x, base - 4.0);
        let encima = mouse::Cursor::Available(p);
        let mut v = Viva::de(&app);
        let t0 = Instant::now();
        v.cuadro(t0, mouse::Cursor::Unavailable);
        v.raton(mouse::Event::CursorMoved { position: p }, encima);
        v.cuadro(t0 + ms(10), encima);
        let recien = v.pixeles(encima);
        v.cuadro(t0 + ms(60), encima);
        let medio = v.pixeles(encima);
        v.cuadro(t0 + ms(400), encima);
        let ya = v.pixeles(encima);
        let (r, m, y) = (
            lo_mas_claro(&recien, arriba),
            lo_mas_claro(&medio, arriba),
            lo_mas_claro(&ya, arriba),
        );
        assert!(r < m && m < y, "{r} {m} {y}");
    }

    #[test]
    fn clearing_the_filter_is_a_button_of_its_own() {
        let mut s = hoja(Ledger {
            selected: Some(1),
            ..registro()
        });
        s.rows.pop();
        s.rows.push(Row::Item {
            icon: String::new(),
            text: "3 sesiones de kandy".into(),
            note: "quitar filtro ×".into(),
            tone: Tone::Dim,
            button: Some("quitar-filtro".into()),
        });
        let (mut app, _) = abierta(s);
        let quitar = donde(&textos(&app), "quitar filtro ×");
        let texto = donde(&textos(&app), "3 sesiones de kandy");
        // Lleva su borde, como `.quitar`: justo afuera de su letra, a los lados, la raya.
        let pixels = dibujada(&app, mouse::Cursor::Unavailable);
        let lado = Rectangle::new(
            Point::new(quitar.x - QUITAR_X - 1.0, quitar.y),
            Size::new(1.0, quitar.height),
        );
        let adentro = Rectangle::new(
            Point::new(quitar.x - QUITAR_X / 2.0, quitar.y),
            Size::new(1.0, quitar.height),
        );
        assert!(
            lo_mas_claro(&pixels, lado) > lo_mas_claro(&pixels, adentro),
            "{quitar:?}"
        );
        // Un clic en él quita el filtro; en el resto del renglón, nada.
        let medio = |r: Rectangle| Point::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
        click_in(&mut app, medio(texto), ALTA);
        click_in(&mut app, medio(quitar), ALTA);
        assert_eq!(
            to_uno(&app),
            [ToPlugin::Clicked {
                layer: "agente".into(),
                button: "quitar-filtro".into(),
            }]
        );
    }
}
