//! El dibujo de la capa partida (`mod.rs` tiene lo que la app recuerda de ella): la barra, las dos mitades con sus
//! hojas, el esqueleto, el error, el menú de un botón y el arte quieto de la mitad derecha, con las medidas, los
//! tiempos y los textos del boceto `github-v2.html`.

use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Column, Row, canvas as lienzo, column, container, markdown, mouse_area, opaque, pin, row,
    scrollable, space, stack, text, tooltip,
};
use iced::{
    Border, Center, Color, Element, Fill, Font, Padding, Pixels, Point, Rectangle, Renderer,
    Shadow, Size, Theme, Vector, border, mouse,
};
use tsuba_plugin::{Block, Button, Chip, Half, Item, Load, MenuItem, Split, Tab, Tone};

use crate::app::Message;
use crate::font::{ancho, cortado};
use crate::grabados::{Grabado, de_nombre};
use crate::hojas::{self, Pose};
use crate::icons::icon;
use crate::idioma::t;
use crate::layers;
use crate::layout::Rect;
use crate::look::{
    self, DISPLAY_FONT, GHOST_FONT, LENTO, UI_FONT, UI_SIZE, cubic_bezier, ease, fade,
};
use crate::md;
use crate::sheet_spec::{cut, tone};
use crate::tocable::{self, ENCOGE_RENGLON, Estilo, Tocable, nada};

use super::{LUGARES, Partida, menu_de};

/// La barra (`.bar`): su alto con su línea de abajo, sus márgenes y lo que hay entre sus partes.
const BARRA: f32 = 58.0;
const BARRA_X: f32 = 22.0;
const BARRA_GAP: f32 = 12.0;
/// La cara (`.who .k`): su caja, su kanji y las esquinas de las cajas de la barra.
const CARA: f32 = 30.0;
const CARA_KANJI: f32 = 20.0;
const RADIO: f32 = 6.0;
/// El nombre del proyecto (`.who h3`).
const TITULO: f32 = 19.0;
/// Cuándo se leyó (`.vivo`): su letra, su punto, entre los dos y lo que deja a su derecha.
const VIVO: f32 = 11.0;
const PUNTO: f32 = 6.0;
const VIVO_GAP: f32 = 7.0;
const VIVO_DERECHA: f32 = 10.0;
/// El grupo de pestañas (`.seg span`): su alto, su margen, entre ícono, texto y número, su letra y su ícono.
const SEG_H: f32 = 30.0;
const SEG_X: f32 = 12.0;
const SEG_GAP: f32 = 8.0;
const SEG_LETRA: f32 = 12.0;
const ICONO: f32 = 14.0;

/// El margen de las dos mitades, a los lados (spec 5.1: 24 px).
const MARGEN: f32 = 24.0;
/// La lista (`.list .hoja`, `.filters`, `.chip`): lo que deja arriba, los filtros y sus chips.
const LISTA_ARRIBA: f32 = 18.0;
const FILTROS_ARRIBA: f32 = 4.0;
const FILTROS_ABAJO: f32 = 12.0;
const CHIP_H: f32 = 24.0;
const CHIP_X: f32 = 9.0;
const CHIP_GAP: f32 = 6.0;
const CHIP_LETRA: f32 = 11.0;
/// Un renglón de la lista (`.item`): sus márgenes, su título, su número, su meta y entre renglones.
const ITEM_Y: f32 = 10.0;
const ITEM_X: f32 = 12.0;
const ITEM_GAP: f32 = 12.0;
const ITEM_LINEAS: f32 = 4.0;
const ITEM_TITULO: [f32; 2] = [13.5, 17.0];
const ITEM_NUMERO: f32 = 12.0;
const ITEM_NUMERO_GAP: f32 = 8.0;
const ITEM_META: [f32; 2] = [11.0, 14.0];
const ITEMS_GAP: f32 = 2.0;
/// Lo que mide un renglón de la lista.
const ITEM_H: f32 = 2.0 * ITEM_Y + ITEM_TITULO[1] + ITEM_LINEAS + ITEM_META[1];
/// El «// » de la fila elegida (`.item.sel .ti span::before`).
const ELEGIDA: &str = "// ";

/// El encabezado del detalle (`.top`, `.meta`, `h4`).
const TOP_ARRIBA: f32 = 22.0;
const TOP_ABAJO: f32 = 12.0;
const META: f32 = 11.0;
const META_GAP: f32 = 12.0;
const H4: [f32; 2] = [30.0, 31.5];
const H4_ARRIBA: f32 = 12.0;
/// Las columnas del detalle (`.cols`).
const COLS_Y: f32 = 6.0;
const COLS_GAP: f32 = 22.0;
/// Un título de sección (`.sec`).
const SEC: [f32; 2] = [10.5, 11.0];
const SEC_ARRIBA: f32 = 12.0;
const SEC_ABAJO: f32 = 6.0;
const SEC_GAP: f32 = 10.0;
/// Un renglón a dos lados (`.row`): su margen, su texto, el de la letra de la terminal y el de la derecha.
const FILA_Y: f32 = 5.0;
const FILA: [f32; 2] = [13.0, 17.0];
const FILA_MONO: f32 = 12.0;
const FILA_DERECHA: f32 = 11.0;
/// Un dato (`.data`): su margen, su etiqueta, su valor y lo menos que mide su línea.
const DATO_Y: f32 = 6.0;
const DATO_LETRA: f32 = 11.0;
pub(super) const DATO_VALOR: [f32; 2] = [12.5, 13.0];
const DATO_LINEA: f32 = 16.0;
/// Un párrafo (`.say`).
const DICE: [f32; 2] = [14.0, 21.7];
/// Lo que deja un texto en Markdown arriba y abajo: entre dos, más que entre dos párrafos.
const MD_Y: [f32; 2] = [6.0, 12.0];
/// El pie del detalle (`.empezar`): su margen arriba y abajo. En una ventana baja deja al cuerpo `CUERPO_MIN`, pero
/// conserva `PIE_MIN`, con su línea, para su primer renglón: ahí dice que una acción falló.
const PIE_Y: f32 = 6.0;
const CUERPO_MIN: f32 = 120.0;
const PIE_MIN: f32 = 40.0;
/// Los botones (`.acts`, `.side .acts .btn`): los márgenes de su fila, entre ellos, su alto, su margen y su letra.
const ACTS_ARRIBA: f32 = 14.0;
const ACTS_ABAJO: f32 = 18.0;
const BOTON_GAP: f32 = 6.0;
const BOTON_H: f32 = 32.0;
const BOTON_X: f32 = 9.0;
const BOTON_LETRA: f32 = 12.0;
/// Lo que mide la fila de los botones con su línea de arriba.
const ACTS_H: f32 = 1.0 + ACTS_ARRIBA + BOTON_H + ACTS_ABAJO;

/// El esqueleto: rayas que laten de 1 a 0.35 en 1.1 s, ida y vuelta (`@keyframes latido`), y que con el error se quedan
/// en 0.35.
const LATIDO: Duration = Duration::from_millis(1100);
const QUIETO: f32 = 0.35;
/// Lo que mide cada raya de los renglones del esqueleto, en fracción de su título y de su meta, como en el boceto.
const RAYAS: [(f32, f32); 5] = [
    (0.62, 0.38),
    (0.48, 0.24),
    (0.56, 0.34),
    (0.44, 0.22),
    (0.52, 0.30),
];
/// El esqueleto del detalle: el chip de la meta, el título y las tres líneas del párrafo.
const RAYA_CHIP: f32 = 44.0;
const RAYA_TITULO: f32 = 0.55;
const RAYAS_DICE: [f32; 3] = [1.0, 0.92, 0.58];
const NUMERO_FALTA: &str = "#———";

/// El error (`.fallo-msg`): a 24 px del borde de abajo y de los lados, su línea de arriba y su letra.
const FALLO_ABAJO: f32 = 24.0;
const FALLO_ARRIBA: f32 = 14.0;
const FALLO_LETRA: f32 = 12.0;

/// El menú de un botón (`.menu` del boceto del 10-dic): su ancho, a cuánto de la fila de botones, sus renglones.
const MENU_W: f32 = 330.0;
const MENU_SOBRE: f32 = 2.0;
const MENU_Y: f32 = 6.0;
const MENU_FILA: [f32; 2] = [7.0, 18.0];
const MENU_MARCA: f32 = 14.0;
const MARCA: &str = "✓";
/// El fondo de la opción marcada: tinta al 5 %.
const MENU_MARCADA: f32 = 0.05;

/// El grabado de la mitad derecha (`.side .busto`): su alto, cuánto pasa del borde derecho, a cuánto del de abajo y su
/// opacidad. Se desvanece arriba hasta el 30 %, abajo desde el 72 % y a la izquierda hasta el 35 % (su `mask`).
const BUSTO: [f32; 3] = [270.0, 50.0, 70.0];
const BUSTO_ALPHA: f32 = 0.5;
const BUSTO_FUNDIDO: [f32; 3] = [0.30, 0.72, 0.35];
/// El kanji y el aro (`.art.kanji`, `.art.ring` del boceto del 10-dic; el de hoy no los pone): el kanji de 360 px al
/// 5 %, pasado 20 px del borde derecho y 70 del de abajo; el aro de 250 px a 34 del derecho y 76 del de abajo.
const KANJI: [f32; 3] = [360.0, 20.0, 70.0];
const KANJI_ALPHA: f32 = 0.05;
const ARO: [f32; 3] = [250.0, 34.0, 76.0];
/// Lo que la vista necesita saber de la app además de la capa.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    /// El plugin y la capa: adonde van los clics.
    pub name: &'a str,
    pub id: &'a str,
    /// La caja de la capa en la ventana y cuánto se ve (su fundido al abrir y al cerrar).
    pub at: Rect,
    pub alpha: f32,
    /// La abierta responde y se queda con los clics que caen en ella.
    pub abierta: bool,
    /// El avance de la letra de la interfaz a `UI_SIZE`, y la letra de la terminal con su avance por px de tamaño.
    pub advance: f32,
    pub term: Font,
    pub term_advance: f32,
    /// El kanji del proyecto del panel con foco: la cara y el arte cuando el plugin no los trae (R-20).
    pub kanji: Option<char>,
    /// El idioma de lo que escribe la app («hace N s», el error), `idioma.rs`; lo del plugin ya llega en el suyo.
    pub lang: &'a str,
    /// «Reducir movimiento» (G9): las hojas solo se funden y el esqueleto no late.
    pub reducir: bool,
}

impl Ctx<'_> {
    /// Lo que mide `s` en la letra de la interfaz a `size`.
    fn ancho(&self, s: &str, size: f32) -> f32 {
        s.chars().count() as f32 * self.avance(size)
    }

    fn avance(&self, size: f32) -> f32 {
        self.advance * size / UI_SIZE
    }

    /// `s` cortado con «…» para que quepa en `room` px a `size`, en la letra de la interfaz.
    fn cabe(&self, s: &str, size: f32, room: f32) -> String {
        corta(s, room, self.avance(size))
    }

    fn clic(&self, b: &str) -> Message {
        Message::PluginClick(self.name.to_owned(), self.id.to_owned(), b.to_owned())
    }
}

/// `s` cortado con «…» para que quepa en `room` px con letras de `avance`.
fn corta(s: &str, room: f32, avance: f32) -> String {
    let n = if avance > 0.0 && room.is_finite() {
        (room / avance).floor().max(0.0) as usize
    } else {
        usize::MAX
    };
    cut(s, n).into_owned()
}

/// El dueño y el nombre del proyecto en la barra (`.who h3`), para que quepan en `room`: enteros si caben; si no, el
/// nombre cortado con «…» y, si ni así, el dueño solo. Van en Fraunces (`DISPLAY_FONT`), que no tiene un avance por
/// celda: se miden como se dibujan (`font::ancho`, `font::cortado`).
fn titulo_barra(owner: &str, name: &str, room: f32) -> (String, String) {
    let dueno = format!("{owner} /");
    let nombre = format!(" {name}");
    let dueno_w = ancho(&dueno, DISPLAY_FONT, TITULO);
    let resto = room - dueno_w;
    if ancho(&nombre, DISPLAY_FONT, TITULO) <= resto {
        (dueno, nombre)
    } else if resto > ancho(" …", DISPLAY_FONT, TITULO) {
        let espacio = ancho(" ", DISPLAY_FONT, TITULO);
        let corto = cortado(name, DISPLAY_FONT, TITULO, resto - espacio);
        (dueno, format!(" {corto}"))
    } else {
        (cortado(&dueno, DISPLAY_FONT, TITULO, room), String::new())
    }
}

/// El número y el título del detalle (`.top h4`), el título cortado con «…» para que los dos quepan en `dentro`. Van
/// en Fraunces, medidos como se dibujan.
fn titulo_detalle(number: &str, title: &str, dentro: f32) -> (String, String) {
    let numero = format!("{number} ");
    let room = dentro - ancho(&numero, DISPLAY_FONT, H4[0]);
    (numero, cortado(title, DISPLAY_FONT, H4[0], room))
}

/// Cómo se dibuja una mitad en un instante: su alfa (el de la capa por el de su hoja), el de su tipografía grande, el
/// latido de su esqueleto y, si está cruzando del esqueleto al contenido, el cruce.
#[derive(Clone, Copy)]
struct Mirada<'a> {
    a: f32,
    grande: f32,
    latido: f32,
    cruce: Option<Cruce<'a>>,
}

/// Un cruce en curso: cuánto va (de 0 a 1), la mitad `Loading` que se veía al empezar y el latido que llevaba entonces.
#[derive(Clone, Copy)]
struct Cruce<'a> {
    e: f32,
    antes: &'a Half,
    latido: f32,
}

/// La capa partida `s` en `ahora`, con lo que recuerda la app (`p`) y lo que sabe (`c`).
pub fn vista<'a>(
    s: &'a Split,
    p: &'a Partida,
    ahora: Instant,
    c: &Ctx<'a>,
) -> Element<'a, Message> {
    let at = c.at;
    let (ancho, alto) = ((at.w - 2.0).max(0.0), (at.h - 2.0).max(0.0));
    let mitad = ancho / 2.0;
    let cuerpo = (alto - BARRA).max(0.0);
    let quieta = Pose {
        x: 0.0,
        alpha: 1.0,
        grande: 1.0,
        lineas: 1.0,
    };
    let cambio = p.cambio.as_ref().filter(|(k, _)| hojas::moviendo(k, ahora));
    let (vieja, nueva) = cambio.map_or((quieta, quieta), |(k, _)| hojas::en(k, ahora, c.reducir));
    // Con «reducir movimiento», el esqueleto se queda entero.
    let latido = |desde, ahora| if c.reducir { 1.0 } else { latido(desde, ahora) };
    let late = latido(p.latido, ahora);
    let cruce = |i: usize| {
        let (t, antes) = p.cruce[i].as_ref().filter(|(t, _)| ahora < *t + LENTO)?;
        Some(Cruce {
            e: ease(ahora.saturating_duration_since(*t).as_secs_f32() / LENTO.as_secs_f32()),
            antes,
            latido: latido(p.latido, *t),
        })
    };
    let mirada = |pose: Pose, i: usize, nueva: bool| Mirada {
        a: c.alpha * pose.alpha,
        grande: c.alpha * pose.grande,
        latido: late,
        cruce: if nueva { cruce(i) } else { None },
    };

    // Las hojas: la que sale (si hay cambio) y la que entra, cada una corrida su `x`.
    let mut lista = stack![].width(mitad - 1.0).height(cuerpo);
    // Detrás de algo que leer no hay arte: no lo dejaría leer. Entre un detalle con arte y otro sin él, se funde con
    // ellos.
    let con_arte = |h: &Half| if p.hay_que_leer(h) { 0.0 } else { 1.0 };
    let arte = match (cambio, cruce(1)) {
        (Some((_, antes)), _) if con_arte(&antes.detail) != con_arte(&s.detail) => {
            con_arte(&antes.detail) * vieja.alpha + con_arte(&s.detail) * nueva.alpha
        }
        (None, Some(x)) => con_arte(&s.detail) * x.e,
        _ => con_arte(&s.detail),
    };
    let arte: Element<'a, Message> = if arte > 0.0 {
        lienzo(Arte {
            kanji: s.art.kanji.or(c.kanji),
            aro: s.art.ring,
            grabado: s.art.image.as_deref().and_then(de_nombre),
            alpha: c.alpha * arte,
        })
        .width(Fill)
        .height(Fill)
        .into()
    } else {
        space().into()
    };
    // El detalle de ahora y el que sale, cada uno en su lugar (`Partida::turno`).
    let mut detalles: [Element<'a, Message>; LUGARES] = std::array::from_fn(|_| space().into());
    let mut hojas_de: Vec<(&Split, Pose, bool)> = Vec::new();
    if let Some((_, antes)) = cambio {
        hojas_de.push((antes, vieja, false));
    }
    hojas_de.push((s, nueva, true));
    for (hoja, pose, es_nueva) in hojas_de {
        // La que sale ya no responde: solo la que se queda.
        let c = &Ctx {
            abierta: c.abierta && es_nueva,
            ..*c
        };
        let m = mirada(pose, 0, es_nueva);
        lista = lista.push(
            pin(lista_hoja(&hoja.list, m, c, mitad - 1.0, cuerpo))
                .position(Point::new(pose.x, 0.0)),
        );
        let m = mirada(pose, 1, es_nueva);
        let turno = if es_nueva { p.turno } else { p.turno_sale };
        detalles[turno % LUGARES] = pin(detalle_hoja(&hoja.detail, p, m, c, mitad, cuerpo))
            .position(Point::new(pose.x, 0.0))
            .into();
    }
    let detalle = stack(std::iter::once(arte).chain(detalles))
        .width(mitad)
        .height(cuerpo);
    let partes = row![
        container(lista)
            .width(mitad - 1.0)
            .height(cuerpo)
            .clip(true),
        raya(1.0, cuerpo, fade(look::linea_suave(), c.alpha)),
        container(detalle).width(mitad).height(cuerpo).clip(true),
    ];
    let mut capa = stack![column![
        barra(s, p, ahora, c, ancho),
        raya(ancho, 1.0, fade(look::linea_suave(), c.alpha)),
        partes
    ]]
    .width(ancho)
    .height(alto);
    if let Some(b) = p.menu.as_deref().and_then(|b| menu_de(s, b))
        && c.abierta
    {
        let w = MENU_W.min(mitad - 2.0 * MARGEN).max(0.0);
        let h = menu_h(&b.menu);
        let fuera = mouse_area(space().width(Fill).height(Fill)).on_press(Message::PartidaMenu(
            c.name.to_owned(),
            c.id.to_owned(),
            None,
        ));
        capa = capa
            .push(fuera)
            .push(pin(menu(&b.menu, c, w)).position(Point::new(
                ancho - MARGEN - w,
                alto - ACTS_H - MENU_SOBRE - h,
            )));
    }
    let estilo = hoja_estilo(c.alpha);
    let hoja = container(capa)
        .padding(1)
        .width(at.w)
        .height(at.h)
        .clip(true)
        .style(move |_| estilo);
    let hoja: Element<'a, Message> = if c.abierta { opaque(hoja) } else { hoja.into() };
    pin(hoja).position(Point::new(at.x, at.y)).into()
}

/// El fondo de la capa: `look::capa`, con su borde de 1 px, opaco (`look::filo`), fundidos con `alpha`.
fn hoja_estilo(alpha: f32) -> container::Style {
    container::Style {
        background: Some(fade(look::capa(), alpha).into()),
        border: Border {
            color: fade(look::filo(), alpha),
            width: 1.0,
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

/// Cuánto se ve el esqueleto que late desde `desde`: de 1 a `QUIETO` en `LATIDO` y de vuelta, con `ease-in-out`.
fn latido(desde: Instant, ahora: Instant) -> f32 {
    let t = ahora.saturating_duration_since(desde).as_secs_f32() / LATIDO.as_secs_f32();
    let ida = t % 2.0;
    let x = if ida <= 1.0 { ida } else { 2.0 - ida };
    1.0 - (1.0 - QUIETO) * cubic_bezier(0.42, 0.0, 0.58, 1.0, x)
}

/// La frase de cuándo se leyó: con `since`, «· hace N s» con el reloj de la app (R-19), en `lang`.
fn conn_texto(
    text: &str,
    since: Option<u64>,
    leido: Option<(Instant, Duration)>,
    ahora: Instant,
    lang: &str,
) -> String {
    match (since, leido) {
        (Some(_), Some((llego, edad))) => {
            let n = edad + ahora.saturating_duration_since(llego);
            format!("{text} · {}", hace(n, lang))
        }
        _ => text.to_owned(),
    }
}

/// «hace 4 s», «hace 12 min», «hace 2 h» («4s ago»…), como los dice el plugin.
fn hace(d: Duration, lang: &str) -> String {
    let (clave, n) = match d.as_secs() {
        s if s < 60 => ("hace-s", s),
        s if s < 3600 => ("hace-min", s / 60),
        s => ("hace-h", s / 3600),
    };
    t(lang, clave).replace("{n}", &n.to_string())
}

// --- La barra ---

/// La barra (`.bar`): la cara y «dueño / nombre» a la izquierda; a la derecha, juntos, cuándo se leyó, las pestañas y
/// la ×.
fn barra<'a>(
    s: &'a Split,
    p: &Partida,
    ahora: Instant,
    c: &Ctx<'a>,
    ancho: f32,
) -> Element<'a, Message> {
    let a = c.alpha;
    let cara = s
        .face
        .or(c.kanji)
        .map(|k| k.to_string())
        .unwrap_or_default();
    let linea = fade(look::linea_fuerte(), a);
    let cara = container(
        text(cara)
            .font(GHOST_FONT)
            .size(CARA_KANJI)
            .line_height(LineHeight::Relative(1.0))
            .color(fade(look::tinta(), a)),
    )
    .center(CARA)
    .style(move |_| container::Style::default().border(caja(linea)));

    let vivo = conn_texto(&s.conn.text, s.conn.since, p.leido, ahora, c.lang);
    let vivo_w = PUNTO + VIVO_GAP + c.ancho(&vivo, VIVO);
    let pestanas_w = pestanas_ancho(&s.tabs, c);
    let room = ancho
        - 2.0 * BARRA_X
        - CARA
        - BARRA_GAP
        - 3.0 * BARRA_GAP
        - vivo_w
        - VIVO_DERECHA
        - pestanas_w
        - CARA;
    let (dueno, nombre) = titulo_barra(&s.owner, &s.name, room);
    let titulo = row![
        linea_de(dueno, DISPLAY_FONT, TITULO, TITULO, fade(look::tenue(), a)),
        linea_de(nombre, DISPLAY_FONT, TITULO, TITULO, fade(look::tinta(), a)),
    ];
    let quien = row![cara, titulo]
        .spacing(BARRA_GAP)
        .align_y(Center)
        .width(Fill);

    let punto_c = fade(tone(&s.conn.tone), a);
    let hueco = s.conn.hollow;
    let anillo = fade(look::apagado(), a);
    let punto = container(space())
        .width(PUNTO)
        .height(PUNTO)
        .style(move |_| container::Style {
            background: (!hueco).then(|| punto_c.into()),
            border: Border {
                color: if hueco { anillo } else { Color::TRANSPARENT },
                width: if hueco { 1.0 } else { 0.0 },
                radius: (PUNTO / 2.0).into(),
            },
            ..container::Style::default()
        });
    let vivo = row![
        punto,
        linea_de(vivo, UI_FONT, VIVO, VIVO, fade(look::apagado(), a))
    ]
    .spacing(VIVO_GAP)
    .align_y(Center)
    .padding(Padding {
        right: VIVO_DERECHA,
        ..Padding::ZERO
    });

    // La «×» (`.ctl`, pieza 9), en la caja de la barra. Su ícono es un `canvas`: no toma la letra del estado y va en la
    // de reposo, fundido con la hoja.
    let estilo = tocable::ctl();
    let x = Element::new(
        Tocable::new(
            container(icon("x", ICONO, fade(estilo.reposo.tinta, a))).center(CARA),
            estilo,
        )
        .radio(RADIO)
        .width(CARA)
        .height(CARA)
        .alfa(a)
        .on_press(Some(Message::CloseLayer))
        .inerte(!c.abierta)
        .reducir(c.reducir),
    );
    container(
        row![quien, vivo, pestanas(&s.tabs, p.foco, c), x]
            .spacing(BARRA_GAP)
            .align_y(Center),
    )
    .padding([0.0, BARRA_X])
    .width(ancho)
    .height(BARRA - 1.0)
    .align_y(Center)
    .clip(true)
    .into()
}

/// Una caja de la barra: borde de 1 px con las esquinas de `RADIO`.
fn caja(color: Color) -> Border {
    Border {
        color,
        width: 1.0,
        radius: RADIO.into(),
    }
}

/// Lo que mide una pestaña por dentro de su grupo.
fn pestana_ancho(t: &Tab, c: &Ctx<'_>) -> f32 {
    2.0 * SEG_X
        + ICONO
        + 2.0 * SEG_GAP
        + c.ancho(&t.text, SEG_LETRA)
        + c.ancho(&t.count.to_string(), SEG_LETRA)
}

/// Lo que mide el grupo de pestañas: cada una, una línea entre cada dos y su borde.
fn pestanas_ancho(tabs: &[Tab], c: &Ctx<'_>) -> f32 {
    if tabs.is_empty() {
        return 0.0;
    }
    tabs.iter().map(|t| pestana_ancho(t, c)).sum::<f32>() + (tabs.len() - 1) as f32 + 2.0
}

/// El grupo de pestañas (`.seg`): segmentos con borde de 1 px y la activa rellena de hueso con letra negra, sin clic ni
/// mano. Las otras se encienden como una `opcion` (letra `apagado`, `suave` encima), con las esquinas de `RADIO - 1` en
/// las cuatro, y un clic la pide al plugin; su texto va sin color y toma la letra del estado (el ícono, un `canvas`, va
/// en la de reposo). La del foco del teclado (`Partida::foco`) lleva el anillo común por fuera, que cambia de golpe:
/// `Tocable::anillo`, y en la activa, que no es `Tocable`, `tocable::Anillo`. Mientras la capa se va, no responden.
fn pestanas<'a>(tabs: &'a [Tab], foco: Option<usize>, c: &Ctx<'a>) -> Element<'a, Message> {
    if tabs.is_empty() {
        return space().into();
    }
    let a = c.alpha;
    let n = tabs.len();
    let mut fila = Row::new().height(SEG_H - 2.0);
    for (i, t) in tabs.iter().enumerate() {
        if i > 0 {
            fila = fila.push(raya(1.0, SEG_H - 2.0, fade(look::borde(), a)));
        }
        let tinta = fade(
            if t.active {
                look::negro()
            } else {
                look::apagado()
            },
            a,
        );
        let letra = |s: String| {
            let l = letra_de(s, UI_FONT, SEG_LETRA, SEG_LETRA);
            if t.active { l.color(tinta) } else { l }
        };
        let dentro = row![
            icon(&t.icon, ICONO, tinta),
            letra(t.text.clone()),
            letra(t.count.to_string()),
        ]
        .spacing(SEG_GAP)
        .align_y(Center);
        let r = RADIO - 1.0;
        let con_foco = foco == Some(i);
        let seg = container(dentro)
            .padding([0.0, SEG_X])
            .width(pestana_ancho(t, c))
            .height(Fill)
            .align_y(Center);
        fila = fila.push(if t.active {
            let radio = match (i == 0, i + 1 == n) {
                (true, true) => border::radius(r),
                (true, false) => border::left(r),
                (false, true) => border::right(r),
                (false, false) => border::radius(0),
            };
            let relleno = fade(look::tinta(), a);
            let seg = seg.style(move |_| container::Style {
                background: Some(relleno.into()),
                border: Border {
                    radius: radio,
                    ..Border::default()
                },
                ..container::Style::default()
            });
            Element::new(tocable::Anillo::new(seg, con_foco).radio(r).alfa(a))
        } else {
            Element::new(
                Tocable::new(seg, tocable::opcion(nada(), look::apagado(), look::suave()))
                    .radio(r)
                    .width(pestana_ancho(t, c))
                    .height(Fill)
                    .alfa(a)
                    .on_press(Some(c.clic(&t.button)))
                    .inerte(!c.abierta)
                    .reducir(c.reducir)
                    .anillo(con_foco),
            )
        });
    }
    let borde = fade(look::borde(), a);
    container(fila)
        .padding(1)
        .height(SEG_H)
        .style(move |_| container::Style::default().border(caja(borde)))
        .into()
}

// --- La lista ---

/// Una hoja de la lista, de `w` × `alto`: los filtros y los renglones, o su esqueleto, y con el error, «Reintentar» al
/// pie.
fn lista_hoja<'a>(
    h: &'a Half,
    m: Mirada<'a>,
    c: &Ctx<'a>,
    w: f32,
    alto: f32,
) -> Element<'a, Message> {
    let dentro = (w - 2.0 * MARGEN).max(0.0);
    let renglones: Element<'a, Message> = match &h.state {
        Load::Ready => match m.cruce {
            Some(x) => stack![
                esqueleto_lista(m.a * (1.0 - x.e), x.latido, dentro),
                items(&h.items, m.a * x.e, c, dentro),
            ]
            .into(),
            None => items(&h.items, m.a, c, dentro),
        },
        Load::Loading => esqueleto_lista(m.a, m.latido, dentro),
        Load::Failed { .. } => esqueleto_lista(m.a, QUIETO, dentro),
    };
    let contenido = column![filtros(&h.filters, m.a, c), renglones].padding(Padding {
        top: LISTA_ARRIBA,
        bottom: LISTA_ARRIBA,
        left: MARGEN,
        right: MARGEN,
    });
    let lista = scrollable(contenido)
        .direction(Direction::Vertical(Scrollbar::hidden()))
        .width(w)
        .height(alto);
    let mut hoja = stack![lista].width(w).height(alto);
    if let Load::Failed { retry } = &h.state {
        let alto_fallo = 1.0 + FALLO_ARRIBA + BOTON_H;
        hoja = hoja.push(
            pin(fallo(retry, m.a, c, dentro))
                .position(Point::new(MARGEN, alto - FALLO_ABAJO - alto_fallo)),
        );
    }
    hoja.into()
}

/// Los filtros (`.filters`): chips con borde `look::linea_suave` y letra `apagado`, que se encienden como una `opcion`
/// (letra `suave`); el oprimido, relleno de hueso con letra negra, que no se enciende y al que se cruza en `MEDIO`. Su
/// letra va sin color: toma la del estado. Mientras la capa se va, no responden.
fn filtros<'a>(chips: &'a [Chip], a: f32, c: &Ctx<'a>) -> Element<'a, Message> {
    let tinta = look::tinta();
    let fila = Row::with_children(chips.iter().map(|ch| {
        let letra = container(letra_de(ch.text.clone(), UI_FONT, CHIP_LETRA, CHIP_LETRA))
            .padding([0.0, CHIP_X])
            .height(CHIP_H)
            .align_y(Center);
        Element::new(
            Tocable::new(
                letra,
                tocable::opcion(look::linea_suave(), look::apagado(), look::suave()),
            )
            .elegida(tocable::quieto(tinta, tinta, look::negro()), ch.pressed)
            .radio(RADIO)
            .width(chip_ancho(&ch.text, c))
            .height(CHIP_H)
            .alfa(a)
            .on_press(Some(c.clic(&ch.button)))
            .inerte(!c.abierta)
            .reducir(c.reducir),
        )
    }))
    .spacing(CHIP_GAP);
    container(fila)
        .padding(Padding {
            top: FILTROS_ARRIBA,
            bottom: FILTROS_ABAJO,
            ..Padding::ZERO
        })
        .into()
}

/// Lo que mide un chip con `t`.
fn chip_ancho(t: &str, c: &Ctx<'_>) -> f32 {
    2.0 * CHIP_X + 2.0 + c.ancho(t, CHIP_LETRA)
}

/// Un chip que no se toca (`.chip`): borde `look::linea_suave` y letra apagada; con `tono`, una marca de la lista en su
/// color (`Tone::Rust` también en el borde), o en negro sobre la fila elegida.
fn chip<'a>(t: &str, tono: Option<(&Tone, bool)>, a: f32, c: &Ctx<'_>) -> Element<'a, Message> {
    let (letra, borde) = match tono {
        Some((_, true)) => (
            look::negro(),
            Color {
                a: 0.3,
                ..look::negro()
            },
        ),
        Some((Tone::Rust, false)) => (
            look::peligro(),
            Color {
                a: 0.5,
                ..look::peligro()
            },
        ),
        Some((Tone::Dim, false)) => (look::apagado(), look::linea_suave()),
        Some((t, false)) => (tone(t), look::linea_suave()),
        None => (look::apagado(), look::linea_suave()),
    };
    let borde = fade(borde, a);
    container(linea_de(
        t.to_owned(),
        UI_FONT,
        CHIP_LETRA,
        CHIP_LETRA,
        fade(letra, a),
    ))
    .padding([0.0, CHIP_X])
    .height(CHIP_H)
    .width(chip_ancho(t, c))
    .align_y(Center)
    .style(move |_| container::Style::default().border(caja(borde)))
    .into()
}

/// Los renglones de la lista.
fn items<'a>(items: &'a [Item], a: f32, c: &Ctx<'a>, dentro: f32) -> Element<'a, Message> {
    Column::with_children(items.iter().map(|it| item(it, a, c, dentro)))
        .spacing(ITEMS_GAP)
        .into()
}

/// Un renglón (`.item`): el número y el título, la meta debajo y la marca a la derecha. Se enciende como una `opcion` y
/// encoge como un renglón. El elegido es la pastilla de hueso (`tocable::pastilla`), con «// » antes del número, a la
/// que se cruza en `MEDIO`. El título va sin color y toma la letra del estado; lo demás trae el suyo y cambia de golpe.
/// Mientras la capa se va, no responde.
fn item<'a>(it: &'a Item, a: f32, c: &Ctx<'a>, dentro: f32) -> Element<'a, Message> {
    let sel = it.selected;
    let (numero_c, meta_c) = if sel {
        (
            look::negro(),
            Color {
                a: 0.65,
                ..look::negro()
            },
        )
    } else {
        (look::tenue(), look::tenue())
    };
    let marca = it
        .badge
        .as_ref()
        .map(|(t, tono)| (chip_ancho(t, c), chip(t, Some((tono, sel)), a, c)));
    let room = (dentro - 2.0 * ITEM_X - marca.as_ref().map_or(0.0, |(w, _)| w + ITEM_GAP)).max(0.0);
    let antes = if sel { ELEGIDA } else { "" };
    let numero_w = c.ancho(antes, ITEM_NUMERO) + c.ancho(&it.number, ITEM_NUMERO) + ITEM_NUMERO_GAP;
    let titulo = c.cabe(&it.title, ITEM_TITULO[0], room - numero_w);
    let mut primera = Row::new().align_y(Center);
    if sel {
        primera = primera.push(linea_de(
            ELEGIDA.to_owned(),
            UI_FONT,
            ITEM_NUMERO,
            ITEM_TITULO[1],
            fade(
                Color {
                    a: 0.45,
                    ..look::negro()
                },
                a,
            ),
        ));
    }
    primera = primera
        .push(linea_de(
            it.number.clone(),
            UI_FONT,
            ITEM_NUMERO,
            ITEM_TITULO[1],
            fade(numero_c, a),
        ))
        .push(space().width(ITEM_NUMERO_GAP))
        .push(letra_de(titulo, UI_FONT, ITEM_TITULO[0], ITEM_TITULO[1]));
    let meta = c.cabe(&it.meta, ITEM_META[0], room);
    let izq = column![
        primera,
        space().height(ITEM_LINEAS),
        linea_de(meta, UI_FONT, ITEM_META[0], ITEM_META[1], fade(meta_c, a)),
    ]
    .width(Fill);
    let mut fila = row![izq].spacing(ITEM_GAP).align_y(Center);
    if let Some((_, marca)) = marca {
        fila = fila.push(marca);
    }
    let el = container(fila)
        .padding([ITEM_Y, ITEM_X])
        .width(Fill)
        .height(ITEM_H);
    let tinta = look::tinta();
    Element::new(
        Tocable::new(
            el,
            tocable::opcion(nada(), tinta, tinta).encoge(ENCOGE_RENGLON),
        )
        .elegida(tocable::pastilla().encoge(ENCOGE_RENGLON), sel)
        .radio(RADIO)
        .width(Fill)
        .height(ITEM_H)
        .alfa(a)
        .on_press(Some(c.clic(&it.button)))
        .inerte(!c.abierta)
        .reducir(c.reducir),
    )
}

/// Los renglones del esqueleto: «#———» y rayas en lugar del título y de la meta, a `a` y con su `latido`.
fn esqueleto_lista<'a>(a: f32, latido: f32, dentro: f32) -> Element<'a, Message> {
    let room = (dentro - 2.0 * ITEM_X).max(0.0);
    let ph = fade(look::tenue(), a * latido);
    let linea = fade(look::linea_fuerte(), a * latido);
    Column::with_children(RAYAS.iter().map(|&(titulo, meta)| {
        let primera = row![
            linea_de(
                NUMERO_FALTA.to_owned(),
                UI_FONT,
                ITEM_NUMERO,
                ITEM_TITULO[1],
                ph
            ),
            space().width(ITEM_NUMERO_GAP),
            raya_en(titulo * room, ITEM_TITULO[1], linea),
        ]
        .align_y(Center);
        container(column![
            primera,
            space().height(ITEM_LINEAS),
            raya_en(meta * room, ITEM_META[1], linea),
        ])
        .padding([ITEM_Y, ITEM_X])
        .height(ITEM_H)
        .into()
    }))
    .spacing(ITEMS_GAP)
    .into()
}

/// «GitHub no contestó.» con «Reintentar» (`.fallo-msg`), con su línea de arriba, en `dentro` px.
fn fallo<'a>(retry: &'a str, a: f32, c: &Ctx<'a>, dentro: f32) -> Element<'a, Message> {
    let boton = boton_de(
        t(c.lang, "reintentar"),
        None,
        tocable::secundario(),
        Some(c.clic(retry)),
        !c.abierta,
        a,
        c,
    );
    column![
        raya(dentro, 1.0, fade(look::linea_suave(), a)),
        space().height(FALLO_ARRIBA),
        row![
            linea_de(
                t(c.lang, "no-contesto").to_owned(),
                UI_FONT,
                FALLO_LETRA,
                FALLO_LETRA,
                fade(look::suave(), a)
            ),
            space().width(Fill),
            boton,
        ]
        .align_y(Center)
        .height(BOTON_H),
    ]
    .width(dentro)
    .into()
}

// --- El detalle ---

/// Una hoja del detalle, de `w` × `alto`: el encabezado, los bloques (que se desplazan si no caben), el pie y los
/// botones, o su esqueleto.
fn detalle_hoja<'a>(
    h: &'a Half,
    p: &'a Partida,
    m: Mirada<'a>,
    c: &Ctx<'a>,
    w: f32,
    alto: f32,
) -> Element<'a, Message> {
    let dentro = (w - 2.0 * MARGEN).max(0.0);
    let con = |veces: f32, latido: f32| Mirada {
        a: m.a * veces,
        grande: m.grande * veces,
        latido,
        cruce: None,
    };
    let hoja: Element<'a, Message> = match &h.state {
        Load::Ready => match m.cruce {
            Some(x) => stack![
                esqueleto_detalle(x.antes, p, con(1.0 - x.e, x.latido), c, dentro, alto),
                contenido(h, p, con(x.e, 1.0), c, dentro, alto),
            ]
            .into(),
            None => contenido(h, p, m, c, dentro, alto),
        },
        Load::Loading => esqueleto_detalle(h, p, m, c, dentro, alto),
        Load::Failed { .. } => esqueleto_detalle(h, p, con(1.0, QUIETO), c, dentro, alto),
    };
    container(hoja).width(w).height(alto).into()
}

/// El detalle con lo que trae: su encabezado, sus bloques, su pie y sus botones.
fn contenido<'a>(
    h: &'a Half,
    p: &'a Partida,
    m: Mirada<'a>,
    c: &Ctx<'a>,
    dentro: f32,
    alto: f32,
) -> Element<'a, Message> {
    let Mirada { a, grande, .. } = m;
    let top: Element<'a, Message> = match &h.top {
        Some(top) => {
            let mut meta = Row::new().spacing(META_GAP).align_y(Center);
            for m in &top.meta {
                meta = meta.push(linea_de(
                    m.clone(),
                    UI_FONT,
                    META,
                    META,
                    fade(look::tenue(), a),
                ));
            }
            for ch in &top.chips {
                meta = meta.push(chip(ch, None, a, c));
            }
            let (numero, titulo) = titulo_detalle(&top.number, &top.title, dentro);
            let h4 = row![
                linea_de(
                    numero,
                    DISPLAY_FONT,
                    H4[0],
                    H4[1],
                    fade(look::tenue(), grande)
                ),
                linea_de(
                    titulo,
                    DISPLAY_FONT,
                    H4[0],
                    H4[1],
                    fade(look::tinta(), grande)
                ),
            ];
            encabezado(meta.into(), h4.into(), dentro)
        }
        None => space().height(TOP_ARRIBA + TOP_ABAJO).into(),
    };
    let [top_h, pie_h] = reparto(h, alto);
    column![
        container(top).max_height(top_h).clip(true),
        bloques(h, p, a, None, c, dentro),
        pie(h, p, a, None, c, [dentro, pie_h]),
        botones(&h.buttons, a, c, dentro, true),
    ]
    .into()
}

/// Lo más que miden el encabezado y el pie del detalle `h` en una hoja de `alto`: los botones van enteros, luego el
/// primer renglón del pie, luego el encabezado, luego `CUERPO_MIN` del cuerpo y al final el resto del pie.
fn reparto(h: &Half, alto: f32) -> [f32; 2] {
    let con_chips = h.state != Load::Ready || h.top.as_ref().is_some_and(|t| !t.chips.is_empty());
    let meta = if con_chips { CHIP_H } else { META };
    let top = TOP_ARRIBA + meta + H4_ARRIBA + H4[1] + TOP_ABAJO;
    let queda = (alto - ACTS_H).max(0.0);
    let pie = if h.foot.is_empty() { 0.0 } else { PIE_MIN };
    let top = top.min(queda - pie).max(0.0);
    [top, (queda - top - CUERPO_MIN).max(pie).min(queda)]
}

/// El encabezado del detalle (`.top`) con su `meta` y su título, en `dentro` px.
fn encabezado<'a>(
    meta: Element<'a, Message>,
    h4: Element<'a, Message>,
    dentro: f32,
) -> Element<'a, Message> {
    container(column![meta, space().height(H4_ARRIBA), h4])
        .padding(Padding {
            top: TOP_ARRIBA,
            bottom: TOP_ABAJO,
            left: MARGEN,
            right: MARGEN,
        })
        .width(dentro + 2.0 * MARGEN)
        .clip(true)
        .into()
}

/// El esqueleto del detalle: la estructura con lo que no depende de GitHub (los bloques que trae y sus botones,
/// apagados) y rayas que laten en lugar del título y del párrafo.
fn esqueleto_detalle<'a>(
    h: &'a Half,
    p: &'a Partida,
    m: Mirada<'a>,
    c: &Ctx<'a>,
    dentro: f32,
    alto: f32,
) -> Element<'a, Message> {
    let Mirada {
        a, grande, latido, ..
    } = m;
    let linea = fade(look::linea_fuerte(), a * latido);
    let mut meta = Row::new().spacing(META_GAP).align_y(Center);
    if let Some(top) = &h.top {
        for m in &top.meta {
            meta = meta.push(linea_de(
                m.clone(),
                UI_FONT,
                META,
                META,
                fade(look::tenue(), a),
            ));
        }
    }
    let raya_chip = container(raya_en(RAYA_CHIP, 1.0, linea))
        .padding([0.0, CHIP_X])
        .height(CHIP_H)
        .align_y(Center)
        .style({
            let borde = fade(look::linea_suave(), a);
            move |_| container::Style::default().border(caja(borde))
        });
    meta = meta.push(raya_chip);
    let numero = format!("{NUMERO_FALTA} ");
    let h4 = row![
        linea_de(
            numero.clone(),
            DISPLAY_FONT,
            H4[0],
            H4[1],
            fade(look::tenue(), grande * latido)
        ),
        raya_en(
            RAYA_TITULO * (dentro - ancho(&numero, DISPLAY_FONT, H4[0])).max(0.0),
            H4[1],
            fade(look::linea_fuerte(), grande * latido),
        ),
    ]
    .align_y(Center);
    let dice = Column::with_children(
        RAYAS_DICE
            .iter()
            .map(|f| raya_en(f * dentro, DICE[1], linea)),
    );
    let [top_h, pie_h] = reparto(h, alto);
    let top = encabezado(meta.into(), h4.into(), dentro);
    column![
        container(top).max_height(top_h).clip(true),
        bloques(h, p, a, Some((latido, dice.into())), c, dentro),
        pie(h, p, a, Some(latido), c, [dentro, pie_h]),
        botones(&h.buttons, a * tocable::APAGADO, c, dentro, false),
    ]
    .into()
}

/// Los bloques del detalle en `dentro` px, que se desplazan si no caben. Si empiezan con un título y son al menos dos
/// secciones sin Markdown, van en dos columnas (`.cols`): la primera mitad de las secciones a la izquierda. Desde la
/// primera con Markdown, van debajo, a todo lo ancho; la que no dice nada no va, ni su título. En el esqueleto
/// (`latido`), primero sus rayas y los valores de los datos laten.
fn bloques<'a>(
    h: &'a Half,
    p: &'a Partida,
    a: f32,
    esqueleto: Option<(f32, Element<'a, Message>)>,
    c: &Ctx<'a>,
    dentro: f32,
) -> Element<'a, Message> {
    let latido = esqueleto.as_ref().map(|(l, _)| *l);
    let es_titulo = |b: &Block| matches!(b, Block::Section { .. });
    let callado = |b: &Block| matches!(b, Block::Md { .. }) && p.leido(h, b).is_empty();
    let mut secciones: Vec<&[Block]> = h.blocks.chunk_by(|_, b| !es_titulo(b)).collect();
    secciones.retain(|s| !s.iter().any(callado) || s.iter().any(|b| !es_titulo(b) && !callado(b)));
    let con_md = |s: &&[Block]| s.iter().any(|b| matches!(b, Block::Md { .. }));
    let arriba = secciones.iter().position(con_md).unwrap_or(secciones.len());
    let (arriba, abajo) = secciones.split_at(arriba);
    let dos = arriba.len() >= 2 && arriba[0].first().is_some_and(es_titulo);
    let columna = |de: &[&'a [Block]], w: f32| {
        Column::with_children(
            de.iter()
                .flat_map(|s| s.iter())
                .map(|b| bloque(b, p.leido(h, b), a, latido, c, w)),
        )
        .width(w)
    };
    let mut todo = Column::new().push(esqueleto.map(|(_, rayas)| rayas));
    if dos {
        let w = ((dentro - COLS_GAP) / 2.0).max(0.0);
        let (izq, der) = arriba.split_at(arriba.len().div_ceil(2));
        todo = todo.push(row![columna(izq, w), columna(der, w)].spacing(COLS_GAP));
    } else {
        todo = todo.push(columna(arriba, dentro));
    }
    let todo = todo.push(columna(abajo, dentro)).padding(Padding {
        top: COLS_Y,
        bottom: COLS_Y,
        left: MARGEN,
        right: MARGEN,
    });
    corre(todo, a)
        .width(dentro + 2.0 * MARGEN)
        .height(Fill)
        .into()
}

/// Lo que se desplaza del detalle, con la barra de la vista previa si no cabe.
fn corre<'a>(
    adentro: impl Into<Element<'a, Message>>,
    a: f32,
) -> iced::widget::Scrollable<'a, Message> {
    scrollable(adentro)
        .direction(Direction::Vertical(
            Scrollbar::new().width(3).scroller_width(3),
        ))
        .style(move |_, _| layers::barra(a))
}

/// El pie del detalle (`.empezar`), fijo sobre los botones, de `dentro` px por dentro y de a lo más `alto`. Si no cabe, se
/// desplaza: recortado, lo de abajo no se alcanzaría.
fn pie<'a>(
    h: &'a Half,
    p: &'a Partida,
    a: f32,
    latido: Option<f32>,
    c: &Ctx<'a>,
    [dentro, alto]: [f32; 2],
) -> Element<'a, Message> {
    if h.foot.is_empty() {
        return space().into();
    }
    let todo = Column::with_children(
        h.foot
            .iter()
            .map(|b| bloque(b, p.leido(h, b), a, latido, c, dentro)),
    )
    .padding([PIE_Y, MARGEN]);
    column![
        raya(Fill, 1.0, fade(look::linea_suave(), a)),
        container(corre(todo, a).width(Fill)).max_height((alto - 1.0).max(0.0)),
    ]
    .width(dentro + 2.0 * MARGEN)
    .into()
}

/// Un bloque del detalle en `w` px; `leido`, los del suyo si es Markdown.
fn bloque<'a>(
    b: &'a Block,
    leido: &'a [markdown::Item],
    a: f32,
    latido: Option<f32>,
    c: &Ctx<'a>,
    w: f32,
) -> Element<'a, Message> {
    match b {
        Block::Section { title } => {
            let titulo = c.cabe(&title.to_uppercase(), SEC[0], w - SEC_GAP - DATO_LINEA);
            let ancho = c.ancho(&titulo, SEC[0]);
            container(
                row![
                    linea_de(titulo, UI_FONT, SEC[0], SEC[1], fade(look::apagado(), a))
                        .width(ancho),
                    raya(Fill, 1.0, fade(look::linea_suave(), a)),
                ]
                .spacing(SEC_GAP)
                .align_y(Center),
            )
            .padding(Padding {
                top: SEC_ARRIBA,
                bottom: SEC_ABAJO,
                ..Padding::ZERO
            })
            .width(w)
            .into()
        }
        Block::Row {
            left,
            right,
            tone: t,
            mono,
        } => {
            let derecha_w = c.ancho(right, FILA_DERECHA);
            let room = (w - derecha_w - SEC_GAP).max(0.0);
            let izq = if *mono {
                let texto = corta(left, room, c.term_advance * FILA_MONO);
                linea_de(texto, c.term, FILA_MONO, FILA[1], fade(look::suave(), a))
            } else {
                linea_de(
                    c.cabe(left, FILA[0], room),
                    UI_FONT,
                    FILA[0],
                    FILA[1],
                    fade(look::suave(), a),
                )
            };
            let derecha = c.cabe(right, FILA_DERECHA, w);
            container(
                row![
                    izq,
                    space().width(Fill),
                    linea_de(derecha, UI_FONT, FILA_DERECHA, FILA[1], fade(tone(t), a)),
                ]
                .align_y(Center),
            )
            .padding([FILA_Y, 0.0])
            .width(w)
            .into()
        }
        Block::Say { text: dice } => text(dice.clone())
            .font(UI_FONT)
            .size(DICE[0])
            .line_height(LineHeight::Absolute(DICE[1].into()))
            .wrapping(Wrapping::WordOrGlyph)
            .color(fade(look::suave(), a))
            .width(w)
            .into(),
        Block::Data { label, value } => {
            let etiqueta = c.cabe(&label.to_uppercase(), DATO_LETRA, w / 2.0);
            let etiqueta_w = c.ancho(&etiqueta, DATO_LETRA);
            let room = (w - etiqueta_w - 2.0 * SEC_GAP - DATO_LINEA).max(0.0);
            let valor = corta(value, room, c.term_advance * DATO_VALOR[0]);
            let valor_c = fade(look::tinta(), a * latido.unwrap_or(1.0));
            container(
                row![
                    linea_de(
                        etiqueta,
                        UI_FONT,
                        DATO_LETRA,
                        DATO_VALOR[1],
                        fade(look::apagado(), a)
                    )
                    .width(etiqueta_w),
                    raya(Fill, 1.0, fade(look::linea_suave(), a)),
                    linea_de(valor, c.term, DATO_VALOR[0], DATO_VALOR[1], valor_c),
                ]
                .spacing(SEC_GAP)
                .align_y(Center),
            )
            .padding([DATO_Y, 0.0])
            .width(w)
            .into()
        }
        Block::Md { .. } if leido.is_empty() => space().into(),
        Block::Md { .. } => container(md::ver(leido, w, c.term, a, c.reducir, c.abierta))
            .padding(Padding::default().top(MD_Y[0]).bottom(MD_Y[1]))
            .width(w)
            .into(),
    }
}

/// Cómo caben los botones en `dentro` px: con sus íconos si caben; si no, sin ellos; y si aun así no, cada uno con su
/// parte del ancho, con el texto cortado. Da si llevan ícono y el texto de cada uno.
fn acomodo(botones: &[Button], c: &Ctx<'_>, dentro: f32) -> (bool, Vec<String>) {
    let n = botones.len() as f32;
    let huecos = BOTON_GAP * (n - 1.0).max(0.0);
    let marco = 2.0 + 2.0 * BOTON_X;
    let textos: f32 = botones.iter().map(|b| c.ancho(&b.text, BOTON_LETRA)).sum();
    let con_icono = textos + n * (marco + ICONO + BOTON_GAP) + huecos;
    if con_icono <= dentro {
        return (true, botones.iter().map(|b| b.text.clone()).collect());
    }
    if textos + n * marco + huecos <= dentro {
        return (false, botones.iter().map(|b| b.text.clone()).collect());
    }
    let parte = ((dentro - huecos) / n.max(1.0) - marco).max(0.0);
    let textos = botones
        .iter()
        .map(|b| c.cabe(&b.text, BOTON_LETRA, parte))
        .collect();
    (false, textos)
}

/// La fila de los botones (`.acts`) a la derecha, con su línea de arriba. Uno apagado se ve al 40 % y dice por qué al
/// pasar el mouse; uno con menú lo abre; los demás van al plugin. Los del esqueleto no `responde`n.
fn botones<'a>(
    botones: &'a [Button],
    a: f32,
    c: &Ctx<'a>,
    dentro: f32,
    responde: bool,
) -> Element<'a, Message> {
    let (con_icono, textos) = acomodo(botones, c, dentro);
    let inerte = !responde || !c.abierta;
    let mut fila = Row::new().spacing(BOTON_GAP).align_y(Center);
    fila = fila.push(space().width(Fill));
    for (b, t) in botones.iter().zip(textos) {
        // Sin ícono (`""`), solo el texto, como en los ajustes.
        let icono = con_icono
            .then_some(b.icon.as_str())
            .filter(|i| !i.is_empty());
        let estilo = if b.primary {
            tocable::principal()
        } else {
            tocable::secundario()
        };
        let clic = match &b.off {
            Some(_) => None,
            None if !b.menu.is_empty() => Some(Message::PartidaMenu(
                c.name.to_owned(),
                c.id.to_owned(),
                Some(b.button.clone()),
            )),
            None => Some(c.clic(&b.button)),
        };
        let el = boton_de(&t, icono, estilo, clic, inerte, a, c);
        let el: Element<'a, Message> = match &b.off {
            Some(por_que) if !inerte => tooltip(el, globo(por_que, a), tooltip::Position::Top)
                .gap(6)
                .into(),
            _ => el,
        };
        fila = fila.push(el);
    }
    column![
        raya(
            dentro + 2.0 * MARGEN,
            1.0,
            fade(look::linea_suave(), a.max(0.0))
        ),
        container(fila).padding(Padding {
            top: ACTS_ARRIBA,
            bottom: ACTS_ABAJO,
            left: MARGEN,
            right: MARGEN,
        }),
    ]
    .width(dentro + 2.0 * MARGEN)
    .height(ACTS_H)
    .into()
}

/// Un botón: el principal (`.btn.lleno`) o el secundario (`.btn`), con ícono opcional y texto, que manda `clic`. Sin
/// `clic`, apagado: al 40 %. `inerte` (el esqueleto, la capa que no está arriba), no responde. El texto va sin color:
/// toma la letra del estado. El ícono, que es un `canvas`, no la recibe: va en la letra de reposo, fundido con `a` y al
/// 40 % si está apagado.
fn boton_de<'a>(
    t: &str,
    icono: Option<&str>,
    estilo: Estilo,
    clic: Option<Message>,
    inerte: bool,
    a: f32,
    c: &Ctx<'_>,
) -> Element<'a, Message> {
    let apagado = if clic.is_some() {
        1.0
    } else {
        tocable::APAGADO
    };
    let mut dentro = Row::new().spacing(BOTON_GAP).align_y(Center);
    let mut w = 2.0 + 2.0 * BOTON_X + c.ancho(t, BOTON_LETRA);
    if let Some(i) = icono {
        dentro = dentro.push(icon(i, ICONO, fade(estilo.reposo.tinta, a * apagado)));
        w += ICONO + BOTON_GAP;
    }
    dentro = dentro.push(
        text(t.to_owned())
            .font(UI_FONT)
            .size(BOTON_LETRA)
            .line_height(LineHeight::Absolute(BOTON_LETRA.into()))
            .wrapping(Wrapping::None),
    );
    Element::new(
        Tocable::new(
            container(dentro).padding([0.0, BOTON_X]).center_y(Fill),
            estilo,
        )
        .radio(RADIO)
        .width(w)
        .height(BOTON_H)
        .alfa(a)
        .on_press(clic)
        .inerte(inerte)
        .reducir(c.reducir),
    )
}

/// El globo con el porqué de un botón apagado.
fn globo<'a>(t: &str, a: f32) -> Element<'a, Message> {
    let (fondo, borde) = (fade(look::alzado(), a), fade(look::linea_fuerte(), a));
    container(linea_de(
        t.to_owned(),
        UI_FONT,
        CHIP_LETRA,
        CHIP_LETRA,
        fade(look::tinta(), a),
    ))
    .padding([6.0, CHIP_X])
    .style(move |_| container::Style {
        background: Some(fondo.into()),
        border: caja(borde),
        ..container::Style::default()
    })
    .into()
}

// --- El menú ---

/// Lo que mide el menú con `items`: sus renglones, su margen y la línea antes del primero peligroso.
fn menu_h(items: &[MenuItem]) -> f32 {
    let filas = items.len() as f32 * (2.0 * MENU_FILA[0] + FILA[1]);
    let linea = if items.iter().any(|i| i.danger) {
        1.0
    } else {
        0.0
    };
    2.0 * MENU_Y + 2.0 + filas + linea
}

/// El menú de un botón, de `w` px, sobre la fila de los botones: un renglón por opción, con su marca si la lleva, en
/// `look::peligro` la peligrosa, tras una línea. Un clic en una opción va al plugin y el menú se queda abierto: la capa
/// que llega lo pone al día (el error de una fusión fallida se lee ahí). Cada opción se enciende como una `opcion`
/// (letra `suave`, tinta encima; la peligrosa, siempre en `peligro`) y encoge como un renglón; la marcada, con fondo de
/// tinta al 5 % y letra en tinta, no se enciende y se cruza en `MEDIO`. Su letra va sin color: toma la del estado.
fn menu<'a>(items: &'a [MenuItem], c: &Ctx<'a>, w: f32) -> Element<'a, Message> {
    let a = c.alpha;
    let con_marca = items.iter().any(|i| i.checked.is_some());
    let mut lista = Column::new();
    let mut linea = false;
    for i in items {
        if i.danger && !linea {
            lista = lista.push(raya(Fill, 1.0, fade(look::linea_suave(), a)));
            linea = true;
        }
        let elegida = i.checked == Some(true);
        let (reposo, encendida) = if i.danger {
            (look::peligro(), look::peligro())
        } else {
            (look::suave(), look::tinta())
        };
        let mut fila = Row::new().align_y(Center).spacing(SEC_GAP);
        let mut room = w - 2.0 - 2.0 * MENU_FILA[1];
        if con_marca {
            let marca = if elegida { MARCA } else { "" };
            fila =
                fila.push(letra_de(marca.to_owned(), UI_FONT, FILA[0], FILA[1]).width(MENU_MARCA));
            room -= MENU_MARCA + SEC_GAP;
        }
        fila = fila.push(letra_de(
            c.cabe(&i.text, FILA[0], room),
            UI_FONT,
            FILA[0],
            FILA[1],
        ));
        let fila = container(fila)
            .padding([MENU_FILA[0], MENU_FILA[1]])
            .width(Fill);
        let marcada = tocable::quieto(fade(look::tinta(), MENU_MARCADA), nada(), encendida);
        lista = lista.push(Element::new(
            Tocable::new(
                fila,
                tocable::opcion(nada(), reposo, encendida).encoge(ENCOGE_RENGLON),
            )
            .elegida(marcada.encoge(ENCOGE_RENGLON), elegida)
            .width(Fill)
            .alfa(a)
            .on_press(Some(c.clic(&i.button)))
            .inerte(!c.abierta)
            .reducir(c.reducir),
        ));
    }
    let (fondo, borde, sombra) = (
        fade(look::alzado(), a),
        fade(look::linea_fuerte(), a),
        fade(Color::BLACK, 0.95 * a),
    );
    opaque(
        container(lista)
            .padding([MENU_Y, 0.0])
            .width(w)
            .style(move |_| container::Style {
                background: Some(fondo.into()),
                border: Border {
                    color: borde,
                    width: 1.0,
                    radius: 0.0.into(),
                },
                shadow: Shadow {
                    color: sombra,
                    offset: Vector::new(0.0, 24.0),
                    blur_radius: 30.0,
                },
                ..container::Style::default()
            }),
    )
}

// --- Piezas ---

/// Un texto de un renglón en `font` a `size`, con renglón de `alto`, sin partirse.
fn linea_de<'a>(
    s: String,
    font: Font,
    size: f32,
    alto: f32,
    color: Color,
) -> iced::widget::Text<'a> {
    letra_de(s, font, size, alto).color(color)
}

/// El mismo, sin color: toma la letra del `Tocable` que lo lleva.
fn letra_de<'a>(s: String, font: Font, size: f32, alto: f32) -> iced::widget::Text<'a> {
    text(s)
        .font(font)
        .size(size)
        .line_height(LineHeight::Absolute(alto.into()))
        .wrapping(Wrapping::None)
}

/// Un rectángulo liso de `color`.
fn raya<'a>(
    w: impl Into<iced::Length>,
    h: impl Into<iced::Length>,
    color: Color,
) -> Element<'a, Message> {
    container(space())
        .width(w)
        .height(h)
        .style(move |_| container::Style::default().background(color))
        .into()
}

/// Una raya de 1 px y `w` de largo, a media altura de un renglón de `alto` (`.raya`).
fn raya_en<'a>(w: f32, alto: f32, color: Color) -> Element<'a, Message> {
    container(raya(w.max(0.0), 1.0, color))
        .height(alto)
        .align_y(Center)
        .into()
}

/// El arte de la mitad derecha, que no se mueve con las hojas: el grabado desvanecido arriba, abajo y a la izquierda
/// y cortado por el borde derecho, el aro y el kanji del proyecto.
struct Arte {
    kanji: Option<char>,
    aro: bool,
    grabado: Option<Grabado>,
    alpha: f32,
}

/// Dónde va el grabado `g` en una mitad de `w` × `h`: con su alto y su proporción, pasado del borde derecho.
fn busto(g: Grabado, w: f32, h: f32) -> Rectangle {
    let [alto, fuera, abajo] = BUSTO;
    let (iw, ih) = g.tamano();
    let ancho = alto * iw / ih;
    Rectangle::new(
        Point::new(w + fuera - ancho, h - abajo - alto),
        Size::new(ancho, alto),
    )
}

impl canvas::Program<Message> for Arte {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let (w, h) = (bounds.width, bounds.height);
        let mut frame = Frame::new(renderer, bounds.size());
        if let Some(g) = self.grabado {
            let b = busto(g, w, h);
            frame.draw_image(
                b,
                canvas::Image::new(g.handle_en(look::tinta())).opacity(BUSTO_ALPHA * self.alpha),
            );
            // La `mask` del boceto, pintada con el fondo de la capa encima del grabado.
            let fondo = fade(look::capa(), self.alpha);
            let nada = Color { a: 0.0, ..fondo };
            let [arriba, abajo, izquierda] = BUSTO_FUNDIDO;
            let vertical = canvas::gradient::Linear::new(
                Point::new(b.x, b.y),
                Point::new(b.x, b.y + b.height),
            )
            .add_stop(0.0, fondo)
            .add_stop(arriba, nada)
            .add_stop(abajo, nada)
            .add_stop(1.0, fondo);
            frame.fill_rectangle(b.position(), b.size(), vertical);
            let horizontal =
                canvas::gradient::Linear::new(Point::new(b.x, b.y), Point::new(b.x + b.width, b.y))
                    .add_stop(0.0, fondo)
                    .add_stop(izquierda, nada);
            frame.fill_rectangle(b.position(), b.size(), horizontal);
        }
        if self.aro {
            let [d, derecha, abajo] = ARO;
            let centro = Point::new(w - derecha - d / 2.0, h - abajo - d / 2.0);
            frame.stroke(
                &Path::circle(centro, d / 2.0 - 0.5),
                Stroke::default()
                    .with_width(1.0)
                    .with_color(fade(look::linea_suave(), self.alpha)),
            );
        }
        if let Some(k) = self.kanji {
            let [lado, derecha, abajo] = KANJI;
            frame.fill_text(canvas::Text {
                content: k.to_string(),
                position: Point::new(w + derecha - lado, h + abajo - lado),
                color: fade(look::tinta(), KANJI_ALPHA * self.alpha),
                size: Pixels(lado),
                line_height: LineHeight::Relative(1.0),
                font: GHOST_FONT,
                ..canvas::Text::default()
            });
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use tsuba_plugin::{Art, Top};

    use super::*;
    use crate::font::ui_advance;
    use crate::header::tests::{is, render};
    use crate::look::FILO;

    use crate::capa_partida::tests::{boton, ms, split};

    fn filtros_pr() -> Vec<Chip> {
        ["Esperan tu revisión", "Tuyos", "Todos"]
            .iter()
            .enumerate()
            .map(|(i, t)| Chip {
                text: (*t).into(),
                pressed: i == 0,
                button: format!("f:{i}"),
            })
            .collect()
    }

    fn item(n: u32, title: &str) -> Item {
        Item {
            number: format!("#{n}"),
            title: title.into(),
            meta: "Luis · hace 2 h · +340 −58".into(),
            badge: Some(("CI pasa".into(), Tone::Dim)),
            selected: false,
            button: format!("pr:{n}"),
        }
    }

    /// La caja de la capa en las pruebas: cada mitad de `mitad` px, a partir del origen.
    fn caja(mitad: f32) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            w: 2.0 * mitad + 2.0,
            h: 640.0,
        }
    }

    /// Lo que mide `t` en Fraunces a `size`, como se dibuja.
    fn en_fraunces(t: &str, size: f32) -> f32 {
        crate::font::ancho(t, DISPLAY_FONT, size)
    }

    #[test]
    fn the_bar_title_is_measured_in_fraunces() {
        crate::palette::tests::fraunces();
        // Cabe entero en Fraunces, aunque en Space Mono no: no se corta.
        let (owner, name) = ("anafernandez", "tsuba-plan-7-github");
        let entero =
            en_fraunces(&format!("{owner} /"), TITULO) + en_fraunces(&format!(" {name}"), TITULO);
        let mono = (owner.len() + 2 + 1 + name.len()) as f32 * ui_advance() * TITULO / UI_SIZE;
        assert!(
            mono > entero + 2.0,
            "la prueba pide que Space Mono mida más: {mono} {entero}"
        );
        assert_eq!(
            titulo_barra(owner, name, entero + 1.0),
            (format!("{owner} /"), format!(" {name}"))
        );
        // Letras anchas que en Space Mono cabrían: se cortan, y lo que queda cabe.
        let (owner, name) = ("MWM", "WMWMWMWMWMWM");
        let room = (owner.len() + 2 + 1 + name.len()) as f32 * ui_advance() * TITULO / UI_SIZE;
        let (d, n) = titulo_barra(owner, name, room);
        assert!(n.ends_with('…'), "{n:?}");
        assert!(
            en_fraunces(&d, TITULO) + en_fraunces(&n, TITULO) <= room,
            "{d:?} {n:?}"
        );
    }

    #[test]
    fn the_detail_title_is_measured_in_fraunces() {
        crate::palette::tests::fraunces();
        let (number, title) = ("#321", "El pie sin red cuando se cae la conexión");
        let entero = en_fraunces(&format!("{number} "), H4[0]) + en_fraunces(title, H4[0]);
        assert_eq!(
            titulo_detalle(number, title, entero + 1.0),
            (format!("{number} "), title.to_owned())
        );
        let title = "MWMWMWMWMWMWMWMW";
        let room = (number.len() + 1 + title.len()) as f32 * ui_advance() * H4[0] / UI_SIZE;
        let (numero, titulo) = titulo_detalle(number, title, room);
        assert!(titulo.ends_with('…'), "{titulo:?}");
        assert!(
            en_fraunces(&numero, H4[0]) + en_fraunces(&titulo, H4[0]) <= room,
            "{titulo:?}"
        );
    }

    fn ctx<'a>(at: Rect) -> Ctx<'a> {
        Ctx {
            name: "github",
            id: "github",
            at,
            alpha: 1.0,
            abierta: true,
            advance: ui_advance(),
            term: Font::MONOSPACE,
            term_advance: 0.6,
            kanji: None,
            lang: "es",
            reducir: false,
        }
    }

    fn pinta(s: &Split, p: &Partida, ahora: Instant, at: Rect) -> Vec<u8> {
        // Space Mono en las fuentes de iced, como en la app: sin ella, la letra de la interfaz depende de si otra prueba
        // ya la cargó.
        crate::palette::tests::space_mono();
        render(vista(s, p, ahora, &ctx(at)), Size::new(at.w, at.h))
    }

    /// El px `(x, y)` de una imagen de `w` px de ancho.
    fn px(pixels: &[u8], w: f32, x: f32, y: f32) -> [u8; 3] {
        let at = (y as usize * w as usize + x as usize) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }

    /// Si `(x, y)` tiene algo más claro que la placa: ella no pasa de 22 en ningún canal; una línea suave, de 40.
    fn tinta(pixels: &[u8], w: f32, x: f32, y: f32) -> bool {
        px(pixels, w, x, y).iter().any(|&c| c > 50)
    }

    /// Cuántos px de `[x, x + w) × [y, y + h)` tienen tinta.
    fn entintados(pixels: &[u8], ancho: f32, (x, y, w, h): (f32, f32, f32, f32)) -> usize {
        let mut n = 0;
        for fila in y as usize..(y + h) as usize {
            for col in x as usize..(x + w) as usize {
                if tinta(pixels, ancho, col as f32, fila as f32) {
                    n += 1;
                }
            }
        }
        n
    }

    #[test]
    fn the_layer_border_is_opaque() {
        // Como en las otras hojas: con `BORDE`, translúcido, iced (wgpu) deja ver la terminal por el borde; las pruebas
        // dibujan con tiny-skia, que sí lo compone.
        assert_eq!(hoja_estilo(1.0).border.color, FILO);
        assert_eq!(hoja_estilo(0.5).border.color, fade(FILO, 0.5));
    }

    #[test]
    fn the_close_is_a_box_that_answers() {
        use crate::tocable::tests::{Viva, mano};
        crate::palette::tests::space_mono();
        let (s, t0) = (split(false), Instant::now());
        let p = Partida::nueva(t0);
        let at = caja(440.0);
        let mut v = Viva::de(vista(&s, &p, t0, &ctx(at)), Size::new(at.w, at.h));
        v.cuadro(t0, mouse::Cursor::Unavailable);
        // La caja de la «×», al final de la barra y centrada en su alto: su orilla derecha y un px adentro, lejos del
        // signo.
        let derecha = 1.0 + (at.w - 2.0) - BARRA_X;
        let centro = Point::new(derecha - CARA / 2.0, 1.0 + (BARRA - 1.0) / 2.0);
        let (orilla, adentro) = (
            Point::new(derecha - 1.0, centro.y),
            Point::new(derecha - 3.0, centro.y),
        );
        let fondo = look::sobre(look::capa(), look::capa().a, Color::BLACK);
        let en = |pixels: &[u8], q: Point| px(pixels, at.w, q.x, q.y);
        let reposo = v.pixeles(mouse::Cursor::Unavailable);
        let borde = look::sobre(look::borde(), look::borde().a, fondo);
        assert!(is(en(&reposo, orilla), borde), "{:?}", en(&reposo, orilla));
        assert!(
            is(en(&reposo, adentro), fondo),
            "{:?}",
            en(&reposo, adentro)
        );
        // Encima y asentado: el fondo al 6 % y el borde al 70 %, con mano.
        let cursor = mouse::Cursor::Available(centro);
        v.raton(mouse::Event::CursorMoved { position: centro }, cursor);
        v.cuadro(t0, cursor);
        v.cuadro(t0 + look::MEDIO, cursor);
        let encima = v.pixeles(cursor);
        let tinta = look::tinta();
        let seis = look::sobre(tinta, crate::tocable::FONDO_ENCIMA, fondo);
        assert!(is(en(&encima, adentro), seis), "{:?}", en(&encima, adentro));
        // tiny-skia pinta el borde sobre el relleno (wgpu no los apila, `solid.wgsl`).
        let setenta = look::sobre(tinta, crate::tocable::BORDE_ENCIMA, seis);
        assert!(
            is(en(&encima, orilla), setenta),
            "{:?}",
            en(&encima, orilla)
        );
        assert_eq!(mano(&v, cursor), mouse::Interaction::Pointer);
        // Soltarla encima cierra la capa.
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), cursor);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), cursor);
        assert!(
            matches!(&v.mensajes[..], [Message::CloseLayer]),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn the_halves_are_equal() {
        let t0 = Instant::now();
        for mitad in [440.0, 300.0] {
            let at = caja(mitad);
            let pixels = pinta(&split(false), &Partida::nueva(t0), t0, at);
            // La línea de la lista va en su último px, a 1 + (mitad − 1) del borde: de ahí al borde derecho, la mitad
            // del detalle, de `mitad` px.
            let y = BARRA + 200.0;
            let linea = px(&pixels, at.w, mitad, y);
            assert!(linea.iter().any(|&c| c > 30), "{mitad}: {linea:?}");
            assert_eq!(at.w - 1.0 - (mitad + 1.0), mitad);
            for x in [mitad - 2.0, mitad - 1.0, mitad + 1.0, mitad + 2.0] {
                let p = px(&pixels, at.w, x, y);
                assert!(p.iter().all(|&c| c < 25), "{mitad}, {x}: {p:?}");
            }
            // Los encabezados de las dos, a la misma altura: el primer filtro y la meta del detalle a 22 px.
            assert_eq!(LISTA_ARRIBA + FILTROS_ARRIBA, TOP_ARRIBA);
        }
    }

    /// Una capa con un grabado y su aro en la mitad derecha, y con nada encima de ellos. Sin kanji: lo que dibuja una
    /// letra depende de las fuentes que otras pruebas cargan a la vez.
    fn con_casco(issues: bool) -> Split {
        Split {
            art: Art {
                kanji: None,
                ring: true,
                image: Some("casco".into()),
            },
            ..split(issues)
        }
    }

    #[test]
    fn the_art_stays_still_across_a_tab_change() {
        let at = caja(440.0);
        let t0 = Instant::now();
        let mut p = Partida::nueva(t0);
        let (pr, issues) = (con_casco(false), con_casco(true));
        p.llega(Some(&pr), &issues, t0, SystemTime::now());
        assert!(p.cambio.is_some());
        // El grabado: 270 px de alto, pasado 50 px del borde derecho y a 70 del de abajo, en la mitad derecha.
        let b = busto(Grabado::Casco, 440.0, at.h - 2.0 - BARRA);
        let (x0, y0) = (1.0 + 440.0 + b.x, 1.0 + BARRA + b.y);
        let region = (x0.max(441.0), y0, 1.0 + 880.0 - x0.max(441.0), b.height);
        let recorte = |pixels: &[u8]| {
            let mut v = Vec::new();
            for fila in region.1 as usize..(region.1 + region.3) as usize {
                for col in region.0 as usize..(region.0 + region.2) as usize {
                    v.push(px(pixels, at.w, col as f32, fila as f32));
                }
            }
            v
        };
        let antes = pinta(&issues, &p, t0, at);
        assert!(entintados(&antes, at.w, region) > 200, "sin grabado");
        for t in [100, 210] {
            let ahora = pinta(&issues, &p, t0 + ms(t), at);
            assert!(
                recorte(&antes) == recorte(&ahora),
                "el grabado se movió a los {t} ms"
            );
        }
        // Mientras tanto, la hoja sí se mueve: la línea de los botones entra corrida.
        assert!(p.moviendo(&issues, t0 + ms(100), false));
        assert!(!p.moviendo(&issues, t0 + ms(300), false));
    }

    #[test]
    fn an_unknown_engraving_draws_nothing() {
        assert_eq!(de_nombre("casco"), Some(Grabado::Casco));
        assert_eq!(de_nombre("crisipo"), Some(Grabado::Crisipo));
        assert_eq!(de_nombre("Casco"), None);
        assert_eq!(de_nombre("busto"), None);
    }

    #[test]
    fn the_right_half_never_overflows() {
        let at = caja(440.0);
        let mut s = split(true);
        let datos = [
            ("Rama", "issue/304-reembolsos-parciales"),
            ("Desde", "main"),
            ("Worktree", "~/Sites/kiosko-api-304"),
            ("Esta terminal", "árbol limpio: se puede"),
        ];
        s.detail.top = Some(Top {
            meta: vec!["Issue".into(), "asignado a ti".into()],
            chips: vec!["pagos".into(), "prioridad alta".into()],
            number: "#304".into(),
            title: "Reembolsos parciales en la sucursal y en la app de los vendedores".into(),
        });
        s.detail.blocks = std::iter::once(Block::Say {
            text: "Hoy solo se puede reembolsar un pedido completo.".into(),
        })
        .chain(std::iter::once(Block::Section {
            title: "Al empezar".into(),
        }))
        .chain(datos.iter().map(|(l, v)| Block::Data {
            label: (*l).into(),
            value: (*v).into(),
        }))
        .collect();
        s.detail.buttons = vec![
            boton("GitHub", "arrow-square-out", false),
            boton("Empezar aquí", "terminal-window", false),
            boton("Empezar en worktree", "git-branch", true),
        ];
        let t0 = Instant::now();
        let pixels = pinta(&s, &Partida::nueva(t0), t0, at);
        // El margen derecho de la mitad derecha, de la barra a la línea de los botones y de ahí al fondo: nada.
        let derecha = 1.0 + 880.0 - MARGEN;
        let fondo = at.h - 1.0;
        let linea_botones = fondo - ACTS_H;
        // Sin la esquina redonda del borde de la capa, de 8 px.
        for (y0, y1) in [
            (BARRA + 1.0, linea_botones - 1.0),
            (linea_botones + 1.0, fondo - 8.0),
        ] {
            let tinta = entintados(&pixels, at.w, (derecha, y0, MARGEN - 1.0, y1 - y0));
            assert_eq!(tinta, 0, "algo pasó del margen entre {y0} y {y1}");
        }
        // Los tres botones se ven: el principal, relleno de hueso, termina en el margen.
        let medio_botones = linea_botones + 1.0 + ACTS_ARRIBA + BOTON_H / 2.0;
        let principal = px(&pixels, at.w, derecha - 3.0, medio_botones);
        assert!(principal.iter().all(|&c| c > 150), "{principal:?}");
        let botones = entintados(&pixels, at.w, (441.0 + MARGEN, medio_botones, 392.0, 1.0));
        assert!(botones > 100, "{botones}");
        // Y la rama se dibuja entera, a la izquierda del margen.
        let c = ctx(at);
        let (con_icono, textos) = acomodo(&s.detail.buttons, &c, 392.0);
        assert!(
            textos
                .iter()
                .zip(&s.detail.buttons)
                .all(|(t, b)| *t == b.text)
        );
        let ancho: f32 = textos.iter().map(|t| c.ancho(t, BOTON_LETRA)).sum::<f32>()
            + 3.0 * (2.0 + 2.0 * BOTON_X)
            + if con_icono {
                3.0 * (ICONO + BOTON_GAP)
            } else {
                0.0
            }
            + 2.0 * BOTON_GAP;
        assert!(ancho <= 392.0, "{ancho}");
        // En una mitad más chica, los textos se cortan y siguen sin pasar del margen.
        let (_, cortos) = acomodo(&s.detail.buttons, &c, 200.0);
        assert!(cortos.iter().any(|t| t.ends_with('…')), "{cortos:?}");
    }

    /// El rect del título del primer renglón de la lista, en la capa de `caja(440)`, con los filtros de PR: tras el
    /// número y su hueco, con holgura (la raya «—» puede salir de una letra de respaldo más ancha).
    fn primer_titulo(c: &Ctx<'_>) -> (f32, f32, f32, f32) {
        let x = 1.0 + MARGEN + ITEM_X + c.ancho("#———", ITEM_NUMERO) + ITEM_NUMERO_GAP + 14.0;
        let y = 1.0 + BARRA + LISTA_ARRIBA + FILTROS_ARRIBA + CHIP_H + FILTROS_ABAJO + ITEM_Y;
        (x, y, 120.0, ITEM_TITULO[1])
    }

    #[test]
    fn loading_draws_the_skeleton_not_the_content() {
        let at = caja(440.0);
        let c = ctx(at);
        let t0 = Instant::now();
        let p = Partida::nueva(t0);
        let mut s = split(false);
        s.list.filters = filtros_pr();
        s.list.items = vec![
            item(318, "Recibos por vendedor"),
            item(316, "Cortes de caja"),
        ];
        let (x, y, w, h) = primer_titulo(&c);
        let filas = |pixels: &[u8]| {
            (y as usize..(y + h) as usize)
                .filter(|&f| entintados(pixels, at.w, (x, f as f32, w, 1.0)) > 0)
                .count()
        };
        // Con lo que trae: el título se escribe en varias filas de px.
        let listo = pinta(&s, &p, t0, at);
        assert!(filas(&listo) > 5, "{}", filas(&listo));
        // Cargando: donde iría el título, solo la raya, de 1 px, a media altura.
        s.list.state = Load::Loading;
        let cargando = pinta(&s, &p, t0, at);
        assert_eq!(filas(&cargando), 1);
        let raya = entintados(&cargando, at.w, (x, y + (h / 2.0).floor(), w, 1.0));
        assert!(raya > 50, "{raya}");
        // Y late: a la mitad de su ida está más tenue.
        let despues = pinta(&s, &p, t0 + ms(550), at);
        let claro = |pixels: &[u8]| px(pixels, at.w, x + 10.0, y + (h / 2.0).floor())[0];
        assert!(
            claro(&despues) < claro(&cargando),
            "{} {}",
            claro(&despues),
            claro(&cargando)
        );
        assert!(
            p.moviendo(&s, t0 + ms(5000), false),
            "mientras carga se piden cuadros"
        );
    }

    #[test]
    fn failed_load_stops_the_skeleton() {
        let at = caja(440.0);
        let c = ctx(at);
        let t0 = Instant::now();
        let p = Partida::nueva(t0);
        let mut s = split(false);
        s.list.filters = filtros_pr();
        let falla = Load::Failed {
            retry: "reintentar".into(),
        };
        s.list.state = falla.clone();
        s.detail.state = falla;
        // Las rayas de los renglones (rectángulos, sin letra: lo que dibuja una letra depende de las fuentes que otras
        // pruebas cargan a la vez) son las mismas a los 0 y a los 550 ms.
        let (x, y, w, h) = primer_titulo(&c);
        let rayas = |pixels: &[u8]| {
            (0..RAYAS.len())
                .flat_map(|i| {
                    let fila = y + i as f32 * (ITEM_H + ITEMS_GAP) + (h / 2.0).floor();
                    (x as usize..(x + w) as usize).map(move |col| (col, fila))
                })
                .map(|(col, fila)| px(pixels, at.w, col as f32, fila))
                .collect::<Vec<_>>()
        };
        let antes = pinta(&s, &p, t0, at);
        let despues = pinta(&s, &p, t0 + ms(550), at);
        assert!(rayas(&antes) == rayas(&despues), "el esqueleto se movió");
        assert!(!p.moviendo(&s, t0 + ms(550), false));
        // «Reintentar» al pie de la lista, a la derecha, a 24 px del fondo.
        let w = c.ancho(t("es", "reintentar"), BOTON_LETRA) + 2.0 + 2.0 * BOTON_X;
        let boton = (
            1.0 + 440.0 - 1.0 - MARGEN - w,
            at.h - 1.0 - FALLO_ABAJO - BOTON_H,
            w,
            BOTON_H,
        );
        assert!(entintados(&antes, at.w, boton) > 100, "sin «Reintentar»");
        // Las rayas, quietas y atenuadas: más tenues que las de la carga en su punto más claro.
        let raya = (x, y + (h / 2.0).floor(), w, 1.0);
        let claro = |pixels: &[u8]| {
            (x as usize..(x + w) as usize)
                .map(|col| px(pixels, at.w, col as f32, raya.1)[0])
                .max()
                .unwrap_or(0)
        };
        s.list.state = Load::Loading;
        let cargando = pinta(&s, &p, t0, at);
        assert!(
            claro(&antes) < claro(&cargando),
            "{} {}",
            claro(&antes),
            claro(&cargando)
        );
    }

    /// «Al empezar» con estos cuatro valores, como lo manda el plugin.
    fn al_empezar(valores: [&str; 4]) -> Vec<Block> {
        std::iter::once(Block::Section {
            title: "Al empezar".into(),
        })
        .chain(
            ["Rama", "Desde", "Worktree", "Esta terminal"]
                .iter()
                .zip(valores)
                .map(|(l, v)| Block::Data {
                    label: (*l).into(),
                    value: v.into(),
                }),
        )
        .collect()
    }

    #[test]
    fn the_crossover_starts_from_the_skeleton_that_was_showing() {
        let at = caja(440.0);
        let t0 = Instant::now();
        let mut p = Partida::nueva(t0);
        let mut cargando = split(true);
        cargando.detail.state = Load::Loading;
        cargando.detail.blocks = al_empezar(["———"; 4]);
        cargando.detail.buttons = vec![boton("GitHub", "arrow-square-out", false)];
        let mut listo = split(true);
        listo.detail.top = Some(Top {
            meta: vec!["Issue".into()],
            chips: vec!["pagos".into()],
            number: "#304".into(),
            title: "Reembolsos parciales".into(),
        });
        listo.detail.blocks = std::iter::once(Block::Say {
            text: "Hoy solo se puede reembolsar un pedido completo.".into(),
        })
        .chain(al_empezar([
            "issue/304-reembolsos-parciales",
            "main",
            "~/Sites/kiosko-api-304",
            "árbol limpio: se puede",
        ]))
        .collect();
        listo.detail.buttons = cargando.detail.buttons.clone();
        // El último cuadro de la carga, a media ida del latido.
        let t = t0 + ms(300);
        let antes = pinta(&cargando, &p, t, at);
        p.llega(Some(&cargando), &listo, t, SystemTime::now());
        let ahora = pinta(&listo, &p, t, at);
        // Los valores de «Al empezar», a la derecha de la mitad del detalle: ni los reales ni un destello.
        let region = (1.0 + 440.0 + MARGEN + 196.0, BARRA + 150.0, 196.0, 160.0);
        let recorte = |pixels: &[u8]| {
            let (x, y, w, h) = region;
            (y as usize..(y + h) as usize)
                .flat_map(|f| (x as usize..(x + w) as usize).map(move |col| (col, f)))
                .map(|(col, f)| px(pixels, at.w, col as f32, f as f32))
                .collect::<Vec<_>>()
        };
        assert!(entintados(&antes, at.w, region) > 20, "sin «Al empezar»");
        assert!(
            recorte(&antes) == recorte(&ahora),
            "el cruce no parte del esqueleto que se veía"
        );
    }

    #[test]
    fn the_age_counts_with_the_app_clock() {
        let t0 = Instant::now();
        let reloj = SystemTime::now();
        let mut p = Partida::nueva(t0);
        let mut s = split(false);
        let hace_3 = reloj.duration_since(UNIX_EPOCH).unwrap().as_secs() - 3;
        s.conn.since = Some(hace_3);
        p.llega(None, &s, t0, reloj);
        let texto = |ahora| conn_texto(&s.conn.text, s.conn.since, p.leido, ahora, "es");
        assert!(texto(t0).starts_with("en vivo · hace 3 s") || texto(t0) == "en vivo · hace 4 s");
        let despues = texto(t0 + Duration::from_secs(10));
        assert!(
            despues == "en vivo · hace 13 s" || despues == "en vivo · hace 14 s",
            "{despues}"
        );
        // Sin `since`, la frase tal cual.
        s.conn.since = None;
        p.llega(None, &s, t0, reloj);
        assert_eq!(conn_texto(&s.conn.text, None, p.leido, t0, "es"), "en vivo");
    }

    #[test]
    fn the_age_follows_the_language() {
        let t0 = Instant::now();
        let p = Partida {
            leido: Some((t0, Duration::from_secs(4))),
            ..Partida::nueva(t0)
        };
        // La frase de la conexión la manda el plugin ya en su idioma; la app le suma cuándo.
        assert_eq!(
            conn_texto("live", Some(1), p.leido, t0, "en"),
            "live · 4s ago"
        );
        assert_eq!(
            conn_texto("en vivo", Some(1), p.leido, t0, "es"),
            "en vivo · hace 4 s"
        );
        for (s, es, en) in [
            (59, "hace 59 s", "59s ago"),
            (125, "hace 2 min", "2 min ago"),
            (7300, "hace 2 h", "2h ago"),
        ] {
            let d = Duration::from_secs(s);
            assert_eq!((hace(d, "es"), hace(d, "en")), (es.into(), en.into()));
        }
    }

    #[test]
    fn the_failure_follows_the_language() {
        let at = caja(440.0);
        let t0 = Instant::now();
        let p = Partida::nueva(t0);
        let mut s = split(false);
        let falla = Load::Failed {
            retry: "reintentar".into(),
        };
        s.list.state = falla.clone();
        s.detail.state = falla;
        crate::palette::tests::space_mono();
        let en = |lang| {
            render(
                vista(&s, &p, t0, &Ctx { lang, ..ctx(at) }),
                Size::new(at.w, at.h),
            )
        };
        // «GitHub no contestó. · Reintentar» y «GitHub didn't respond. · Retry».
        assert!(en("es") != en("en"), "el mismo texto en los dos");
    }

    #[test]
    fn reduced_motion_stills_the_skeleton() {
        let at = caja(440.0);
        let quieta = Ctx {
            reducir: true,
            ..ctx(at)
        };
        let t0 = Instant::now();
        let p = Partida::nueva(t0);
        let mut s = split(false);
        s.list.filters = filtros_pr();
        s.list.state = Load::Loading;
        crate::palette::tests::space_mono();
        let pinta_en = |c: &Ctx<'_>, t| render(vista(&s, &p, t, c), Size::new(at.w, at.h));
        let (x, y, _, h) = primer_titulo(&quieta);
        let raya = |pixels: &[u8]| px(pixels, at.w, x + 10.0, y + (h / 2.0).floor());
        // Sin «reducir movimiento» late; con él, la raya está quieta, entera, y no se piden cuadros por ella.
        let c = ctx(at);
        assert_ne!(raya(&pinta_en(&c, t0)), raya(&pinta_en(&c, t0 + ms(550))));
        assert_eq!(
            raya(&pinta_en(&quieta, t0)),
            raya(&pinta_en(&quieta, t0 + ms(550)))
        );
        assert_eq!(
            raya(&pinta_en(&quieta, t0 + ms(550))),
            raya(&pinta_en(&c, t0))
        );
        assert!(p.moviendo(&s, t0 + ms(550), false));
        assert!(!p.moviendo(&s, t0 + ms(550), true));
    }

    #[test]
    fn the_split_tabs_wear_the_common_ring() {
        use crate::tocable::FOCO_HUECO;
        use crate::tocable::tests::{Viva, mano};

        crate::palette::tests::space_mono();
        let c = ctx(caja(440.0));
        // PR, activa (rellena de tinta), e Issues tras ella; el grupo, con lugar alrededor para el anillo de fuera.
        let tabs = split(false).tabs;
        let m = 6.0;
        let size = Size::new(pestanas_ancho(&tabs, &c) + 2.0 * m, SEG_H + 2.0 * m);
        let pinta = |foco: Option<usize>| {
            let grupo = container(pestanas(&tabs, foco, &c)).padding(m);
            Viva::de(grupo.into(), size).pixeles(mouse::Cursor::Unavailable)
        };
        let en = |p: &[u8], x: f32, y: f32| px(p, size.width, x, y);
        let (tinta, negro) = (look::tinta(), Color::BLACK);
        // Cada pestaña empieza tras el borde del grupo: su orilla de arriba, en `m + 1`. El anillo, 1 px a
        // `FOCO_HUECO` por fuera de ella; el de antes iba por dentro, a 2 px.
        let arriba = m + 1.0;
        let (anillo, hueco, dentro) =
            (arriba - FOCO_HUECO - 1.0, arriba - FOCO_HUECO, arriba + 2.0);
        let w0 = pestana_ancho(&tabs[0], &c);
        let pr = m + 1.0 + w0 / 2.0;
        let issues = m + 1.0 + w0 + 1.0 + pestana_ancho(&tabs[1], &c) / 2.0;

        // Con el foco en Issues: tinta por fuera, el hueco en negro, y por dentro nada (ni el anillo de antes).
        let p = pinta(Some(1));
        assert!(
            is(en(&p, issues, anillo), tinta),
            "{:?}",
            en(&p, issues, anillo)
        );
        assert!(
            is(en(&p, issues, hueco), negro),
            "{:?}",
            en(&p, issues, hueco)
        );
        assert!(
            is(en(&p, issues, dentro), negro),
            "{:?}",
            en(&p, issues, dentro)
        );
        // PR, sin el foco, sin anillo.
        assert!(is(en(&p, pr, anillo), negro), "{:?}", en(&p, pr, anillo));

        // Con el foco en la activa: también por fuera y en tinta, también a su izquierda; por dentro, solo su relleno
        // (antes, un anillo negro).
        let p = pinta(Some(0));
        assert!(is(en(&p, pr, anillo), tinta), "{:?}", en(&p, pr, anillo));
        assert!(is(en(&p, pr, hueco), negro), "{:?}", en(&p, pr, hueco));
        assert!(is(en(&p, pr, dentro), tinta), "{:?}", en(&p, pr, dentro));
        let medio = m + SEG_H / 2.0;
        assert!(
            is(en(&p, anillo, medio), tinta),
            "{:?}",
            en(&p, anillo, medio)
        );
        assert!(
            is(en(&p, issues, anillo), negro),
            "{:?}",
            en(&p, issues, anillo)
        );

        // Sin foco, ningún anillo.
        let p = pinta(None);
        assert!(is(en(&p, pr, anillo), negro) && is(en(&p, issues, anillo), negro));

        // El anillo no cambia la mano: la lleva la que responde al clic, con el anillo o sin él; la activa, que no tiene
        // clic, no, aunque lo lleve; y mientras la capa se va, ninguna.
        let mano_en = |c: &Ctx<'_>, foco: Option<usize>, x: f32| {
            let grupo = container(pestanas(&tabs, foco, c)).padding(m);
            mano(
                &Viva::de(grupo.into(), size),
                mouse::Cursor::Available(Point::new(x, medio)),
            )
        };
        for foco in [None, Some(0), Some(1)] {
            assert_eq!(mano_en(&c, foco, issues), mouse::Interaction::Pointer);
            assert_ne!(mano_en(&c, foco, pr), mouse::Interaction::Pointer);
        }
        let yendose = Ctx {
            abierta: false,
            ..ctx(caja(440.0))
        };
        assert_ne!(
            mano_en(&yendose, Some(1), issues),
            mouse::Interaction::Pointer
        );
    }

    #[test]
    fn the_split_layer_choices_answer_with_time() {
        use crate::look::sobre;
        use crate::tocable::FONDO_ENCIMA;
        use crate::tocable::tests::{Viva, mano};

        crate::palette::tests::space_mono();
        let c = ctx(caja(440.0));
        let t0 = Instant::now();
        let (negro, tinta) = (Color::BLACK, look::tinta());
        let seis = sobre(tinta, FONDO_ENCIMA, negro);
        let luz = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        let mano_en = |v: &Viva<'_>, p: Point| mano(v, mouse::Cursor::Available(p));
        // El px más oscuro de `[x, x + w) × [y, y + h)`: la letra negra sobre lo lleno.
        let oscuro = |pixels: &[u8], ancho: f32, (x, y, w, h): (f32, f32, f32, f32)| {
            let mut o = [255; 3];
            for fila in y as usize..(y + h) as usize {
                for col in x as usize..(x + w) as usize {
                    let p = px(pixels, ancho, col as f32, fila as f32);
                    if luz(p) < luz(o) {
                        o = p;
                    }
                }
            }
            o
        };
        let negra = |p: [u8; 3]| {
            let n = look::negro().into_rgba8();
            p.iter().zip(n).all(|(&a, b)| a.abs_diff(b) <= 6)
        };

        // Los filtros: «Esperan tu revisión», el oprimido, y «Tuyos» tras él. Un px de cada uno, en su margen.
        let chips = filtros_pr();
        let size = Size::new(600.0, FILTROS_ARRIBA + CHIP_H + FILTROS_ABAJO);
        let en = |p: &[u8], q: Point| px(p, size.width, q.x, q.y);
        let medio_y = FILTROS_ARRIBA + CHIP_H / 2.0;
        let tuyos = Point::new(chip_ancho(&chips[0].text, &c) + CHIP_GAP + 4.0, medio_y);
        let mut v = Viva::de(filtros(&chips, 1.0, &c), size);
        let [reposo, medio, lit] = v.llega(tuyos, t0);
        assert_eq!(mano_en(&v, tuyos), mouse::Interaction::Pointer);
        assert!(is(en(&reposo, tuyos), negro));
        assert!(is(en(&lit, tuyos), seis), "{:?}", en(&lit, tuyos));
        assert!(luz(en(&reposo, tuyos)) < luz(en(&medio, tuyos)));
        assert!(luz(en(&medio, tuyos)) < luz(en(&lit, tuyos)));
        // El oprimido conserva su fondo de tinta y su letra negra, y encima no cambia.
        let esperan = Point::new(4.0, medio_y);
        let mut v = Viva::de(filtros(&chips, 1.0, &c), size);
        let [reposo, _, lit] = v.llega(esperan, t0);
        assert_eq!(mano_en(&v, esperan), mouse::Interaction::Pointer);
        let letra = (
            CHIP_X + 1.0,
            FILTROS_ARRIBA + 4.0,
            c.ancho(&chips[0].text, CHIP_LETRA),
            CHIP_H - 8.0,
        );
        for p in [&reposo, &lit] {
            assert!(is(en(p, esperan), tinta), "{:?}", en(p, esperan));
            let o = oscuro(p, size.width, letra);
            assert!(negra(o), "{o:?}");
        }

        // Los renglones: uno sin elegir y, debajo, el elegido.
        let mut elegido = item(2, "El pie sin red");
        elegido.selected = true;
        let lista = [item(1, "La hoja se funde"), elegido];
        let dentro = 400.0;
        let size = Size::new(dentro, 2.0 * ITEM_H + ITEMS_GAP);
        let en = |p: &[u8], q: Point| px(p, size.width, q.x, q.y);
        let uno = Point::new(4.0, ITEM_H / 2.0);
        let mut v = Viva::de(items(&lista, 1.0, &c, dentro), size);
        let [reposo, medio, lit] = v.llega(uno, t0);
        assert_eq!(mano_en(&v, uno), mouse::Interaction::Pointer);
        assert!(is(en(&reposo, uno), negro));
        assert!(is(en(&lit, uno), seis), "{:?}", en(&lit, uno));
        assert!(luz(en(&reposo, uno)) < luz(en(&medio, uno)));
        // El elegido es la pastilla: fondo de tinta y letra negra; encima, el fondo pasa a claro.
        let dos = Point::new(4.0, ITEM_H + ITEMS_GAP + ITEM_H / 2.0);
        let mut v = Viva::de(items(&lista, 1.0, &c, dentro), size);
        let [reposo, _, lit] = v.llega(dos, t0);
        assert!(is(en(&reposo, dos), tinta), "{:?}", en(&reposo, dos));
        let titulo = (
            ITEM_X + c.ancho(ELEGIDA, ITEM_NUMERO) + c.ancho("#2", ITEM_NUMERO) + ITEM_NUMERO_GAP,
            ITEM_H + ITEMS_GAP + ITEM_Y,
            c.ancho("El pie sin red", ITEM_TITULO[0]),
            ITEM_TITULO[1],
        );
        let o = oscuro(&reposo, size.width, titulo);
        assert!(negra(o), "{o:?}");
        assert!(is(en(&lit, dos), look::claro()), "{:?}", en(&lit, dos));

        // El menú: la opción marcada, otra sin marcar y la peligrosa, tras su línea.
        let opcion = |text: &str, checked: Option<bool>, danger: bool| MenuItem {
            text: text.into(),
            button: text.to_lowercase(),
            checked,
            danger,
        };
        let opciones = [
            opcion("Squash y fusionar", Some(true), false),
            opcion("Rebase y fusionar", Some(false), false),
            opcion("Fusionar ahora en main", None, true),
        ];
        let w = 330.0;
        let size = Size::new(w, menu_h(&opciones));
        let en = |p: &[u8], q: Point| px(p, size.width, q.x, q.y);
        let fila_h = 2.0 * MENU_FILA[0] + FILA[1];
        let (marcada, otra) = (
            Point::new(4.0, MENU_Y + fila_h / 2.0),
            Point::new(4.0, MENU_Y + fila_h + fila_h / 2.0),
        );
        let mut v = Viva::de(menu(&opciones, &c, w), size);
        let [reposo, medio, lit] = v.llega(otra, t0);
        assert_eq!(mano_en(&v, otra), mouse::Interaction::Pointer);
        let [r, g, b] = en(&reposo, otra);
        let placa = Color::from_rgb8(r, g, b);
        assert!(
            is(en(&lit, otra), sobre(tinta, FONDO_ENCIMA, placa)),
            "{:?}",
            en(&lit, otra)
        );
        assert!(luz(en(&reposo, otra)) < luz(en(&medio, otra)));
        // La marcada conserva su fondo de tinta al 5 %, y encima no cambia.
        let mut v = Viva::de(menu(&opciones, &c, w), size);
        let [reposo, _, lit] = v.llega(marcada, t0);
        assert_eq!(mano_en(&v, marcada), mouse::Interaction::Pointer);
        for p in [&reposo, &lit] {
            assert!(
                is(en(p, marcada), sobre(tinta, 0.05, placa)),
                "{:?}",
                en(p, marcada)
            );
        }

        // Las pestañas, con el foco del teclado en la activa: PR, activa, e Issues tras ella.
        let tabs = split(false).tabs;
        let size = Size::new(pestanas_ancho(&tabs, &c), SEG_H);
        let en = |p: &[u8], q: Point| px(p, size.width, q.x, q.y);
        let issues = Point::new(1.0 + pestana_ancho(&tabs[0], &c) + 1.0 + 3.0, SEG_H / 2.0);
        let mut v = Viva::de(pestanas(&tabs, Some(0), &c), size);
        let [reposo, _, lit] = v.llega(issues, t0);
        assert_eq!(mano_en(&v, issues), mouse::Interaction::Pointer);
        assert!(is(en(&reposo, issues), negro));
        assert!(is(en(&lit, issues), seis), "{:?}", en(&lit, issues));
        // La activa sigue sin clic y sin mano, y su anillo de foco no cambia encima.
        let pr = Point::new(pestana_ancho(&tabs[0], &c) / 2.0, SEG_H / 2.0);
        let mut v = Viva::de(pestanas(&tabs, Some(0), &c), size);
        let [reposo, _, lit] = v.llega(pr, t0);
        assert_ne!(mano_en(&v, pr), mouse::Interaction::Pointer);
        assert!(reposo == lit, "la activa se encendió");
        let sobre_pr = mouse::Cursor::Available(pr);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), sobre_pr);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), sobre_pr);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    }
}
