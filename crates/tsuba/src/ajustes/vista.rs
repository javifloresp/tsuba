//! El dibujo de la ventana de ajustes (`mod.rs` tiene lo que la app recuerda de ella): la columna y el dossier, con las
//! medidas y los textos del boceto `github-v2.html`, apretados a los 620 px de la ventana.

use std::time::Instant;

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Column, Row, canvas as lienzo, column, container, mouse_area, pin, rich_text, row, space, span,
    stack, text, text_input, tooltip,
};
use iced::{
    Border, Center, Color, Element, Fill, Font, Padding, Pixels, Point, Radians, Rectangle,
    Renderer, Size, Theme, Vector, mouse,
};
use tsuba_plugin::{Button, Tone};

use crate::app::Message;
use crate::cajon::campo_estilo;
use crate::dossier::{LINEA_MIN, ROW_GAP, ROW_H, SEC_LABEL, fila, lamina, linea, raya, seccion};
use crate::grabados::{Grabado, de_nombre};
use crate::header::{cells, cortar, text_width};
use crate::hojas::{self, Pose};
use crate::icons::icon;
use crate::idioma::t;
use crate::look::{self, DISPLAY_FONT, GHOST_FONT, UI_FONT, UI_SIZE, fade, placa};
use crate::panel_vista::Fundido;
use crate::sheet_spec::tone;

use super::{Ajustes, Propio, SECCIONES, Secreto, TOKEN_ID, atajos, fuente, lados, nombre, temas};

// --- La columna (`.nav`, `.marca`, `.buscar`, `.grupo`, `.op`, `.bajo`), apretada a los 620 px de la ventana ---

const NAV: f32 = 300.0;
/// Arriba deja lugar a los semáforos de la Mac.
const NAV_PAD: Padding = Padding {
    top: 44.0,
    right: 22.0,
    bottom: 16.0,
    left: 22.0,
};
const NAV_GAP: f32 = 2.0;
const MARCA_PAD: [f32; 2] = [12.0, 18.0];
const MARCA_KANJI: f32 = 26.0;
const MARCA_GAP: f32 = 16.0;
const MARCA_NOMBRE: [f32; 2] = [13.0, 17.0];
const MARCA_SUB: [f32; 2] = [10.5, 14.0];
const BUSCAR_H: f32 = 34.0;
const BUSCAR_ARRIBA: f32 = 10.0;
const BUSCAR_ABAJO: f32 = 4.0;
const BUSCAR_LETRA: f32 = 12.5;
const GRUPO: [f32; 3] = [10.5, 12.0, 4.0];
const GRUPO_GAP: f32 = 10.0;
const OP_H: f32 = 30.0;
const OP_X: f32 = 12.0;
const OP_LETRA: f32 = 13.5;
const OP_KANJI: f32 = 12.0;
const OP_MARCA: &str = "//";
const OP_MARCA_GAP: f32 = 10.0;
const RADIO: f32 = 6.0;
const CAJA_RADIO: f32 = 8.0;
const BAJO_GAP: f32 = 10.0;
const AJUSTE_LETRA: f32 = 12.0;
const SEG_H: f32 = 24.0;
const SEG_X: f32 = 9.0;
const INTERRUPTOR: [f32; 2] = [44.0, 24.0];

// --- El dossier (`.cuerpo`, `.hoja`, `.izq`) ---

/// Lo de adentro de una hoja: el margen del texto.
const HOJA: Padding = Padding {
    top: 30.0,
    right: 48.0,
    bottom: 24.0,
    left: 64.0,
};
/// Lo más que mide la columna del texto y sus renglones (`.izq`, `.filas`).
const IZQ: f32 = 360.0;
pub(super) const ROTULO: f32 = 11.0;
/// `[tamaño, alto del renglón, espacio arriba]`.
pub(super) const TITULO: [f32; 3] = [64.0, 61.0, 16.0];
const QUIEN: [f32; 3] = [13.0, 13.0, 14.0];
const SUB: [f32; 3] = [16.0, 22.0, 8.0];
const VIVO: [f32; 3] = [11.0, 11.0, 18.0];
const PUNTO: f32 = 6.0;
const PUNTO_GAP: f32 = 10.0;
/// Un dato grande: su etiqueta, su valor y su nota, `[tamaño, alto]`, el aire entre ellos y el de arriba.
const DATO_ETIQUETA: [f32; 2] = [10.5, 11.0];
const DATO_VALOR: f32 = 30.0;
const DATO_NOTA: [f32; 2] = [11.0, 11.0];
const DATO_GAP: f32 = 5.0;
const DATO_ARRIBA: f32 = 10.0;
/// Entre dos cifras lado a lado (`.datos`).
const DATOS_GAP: f32 = 34.0;
/// La línea de un dato sale 26 px a la derecha de su valor y llega a estos puntos del dossier, en fracción de su ancho
/// y su alto (los `data-punto` del boceto).
const LINEA_DESDE: f32 = 26.0;
/// El segundo baja menos que en el boceto: la ventana mide 620 px y su línea cruzaría los botones.
const PUNTOS: [(f32, f32); 2] = [(0.82, 0.40), (0.79, 0.56)];
/// El nodo en que termina esa línea, y su color: la tinta al 45 %.
const NODO: f32 = 3.0;
fn linea_color() -> Color {
    Color {
        a: 0.45,
        ..look::tinta()
    }
}
const ACTS_ARRIBA: f32 = 14.0;
pub(super) const BOTON_H: f32 = 32.0;
const BOTON_X: f32 = 13.0;
const BOTON_LETRA: f32 = 12.0;
const BOTON_GAP: f32 = 8.0;
const ICONO: f32 = 14.0;
const APAGADO: f32 = 0.4;
/// La nota junto a los botones (`.hint`), de una línea.
const HINT: f32 = 11.0;
const CAMPO_ARRIBA: f32 = 10.0;
/// La caja de código (`.cambio`): el aire de arriba, el de adentro con su borde, y su letra, `[tamaño, alto]`. El
/// renglón va 1 px más junto que en el boceto, para que quepa un cambio de 12 líneas con sus renglones debajo.
const CODIGO_ARRIBA: f32 = 14.0;
const CODIGO_PAD: [f32; 2] = [11.0, 13.0];
const CODIGO_LETRA: [f32; 2] = [11.0, 16.0];
const FILAS_ARRIBA: f32 = 16.0;
/// La nota de un renglón (`.nota-am`): `[tamaño, alto, espacio abajo]`.
const NOTA: [f32; 3] = [11.0, 13.0, 4.0];
/// La onda: el aire arriba, su ancho y su alto.
const ONDA: [f32; 3] = [12.0, 300.0, 12.0];
/// El código de barras: el aire arriba, su ancho y su alto, y el texto de abajo.
const BARRAS: [f32; 3] = [12.0, 230.0, 28.0];
const BARRAS_TEXTO: [f32; 2] = [10.5, 6.0];
/// El pulso de abajo a la derecha (`.sondeo`): a cuánto de los bordes, su texto y el trazo.
const SONDEO: [f32; 2] = [24.0, 22.0];
const SONDEO_LETRA: f32 = 11.0;
const SONDEO_TRAZO: Size = Size::new(190.0, 34.0);
/// El ancho del trazo plano, con el mismo borde derecho: más largo pasaría por debajo de la columna del texto.
const SONDEO_PLANO: f32 = 140.0;
/// La palabra fantasma (`.palabra`) y el kanji (`.bk`), `[x, y, tamaño]`.
pub(super) const PALABRA: [f32; 3] = [150.0, -14.0, 160.0];
pub(super) const BK: [f32; 3] = [40.0, 250.0, 400.0];
pub(super) fn bk_color() -> Color {
    Color {
        a: 0.045,
        ..look::tinta()
    }
}
/// La meta vertical (`.vmeta`): a cuánto del borde y su letra.
const META_X: f32 = 22.0;
const META: f32 = 10.5;
/// El grabado (`.cuerpo .arte`): su alto en fracción del dossier, lo que pasa del borde derecho y del de abajo, y su
/// opacidad.
const ARTE: [f32; 3] = [0.82, 150.0, 40.0];
const ARTE_ALPHA: f32 = 0.62;
/// «Docs · Estado» (`.esquina`), inertes.
const ESQUINA: [f32; 2] = [22.0, 20.0];
const ESQUINA_H: f32 = 28.0;
const ESQUINA_LETRA: f32 = 11.0;

const MARCA: &str = "TSUBA";
const DOCS: &str = "DOCS";
pub(super) const VERSION: &str = concat!(
    "TSUBA · ",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR")
);

/// La ventana de ajustes en `ahora`, en `lang`; `avance` es el de la letra de la interfaz a `UI_SIZE`. Con `reducir`
/// las hojas solo se funden. Su fondo es la placa opaca, como el `.ajustes` del boceto: el desvanecido del grabado y el
/// halo de los textos se pintan con ese color, y sobre una placa translúcida dejarían ver sus bordes. `propio` es lo
/// que la app pone de suyo en sus secciones.
pub fn vista<'a>(
    a: &'a Ajustes,
    ahora: Instant,
    avance: f32,
    lang: &'static str,
    reducir: bool,
    propio: Propio,
) -> Element<'a, Message> {
    container(row![
        columna(a.elegida, avance, lang),
        cuerpo(a, ahora, avance, lang, reducir, propio)
    ])
    .width(Fill)
    .height(Fill)
    .style(|_| container::Style {
        background: Some(look::alzado().into()),
        border: Border {
            color: look::borde(),
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    })
    .into()
}

/// Un texto en la letra de la interfaz, sin halo: en la columna no hay grabado.
pub(super) fn letra<'a>(
    t: impl Into<String>,
    size: f32,
    alto: f32,
    color: Color,
) -> Element<'a, Message> {
    text(t.into())
        .font(UI_FONT)
        .size(size)
        .line_height(LineHeight::Absolute(alto.into()))
        .wrapping(Wrapping::None)
        .color(color)
        .into()
}

/// Un borde de 1 px en `color` con esquinas de `r`.
pub(super) fn borde(color: Color, r: f32) -> Border {
    Border {
        color,
        width: 1.0,
        radius: r.into(),
    }
}

/// La columna de la izquierda.
fn columna<'a>(elegida: usize, avance: f32, lang: &'static str) -> Element<'a, Message> {
    let marca = container(
        row![
            text("鍔")
                .font(GHOST_FONT)
                .size(MARCA_KANJI)
                .line_height(1.0)
                .color(look::tinta()),
            column![
                letra(MARCA, MARCA_NOMBRE[0], MARCA_NOMBRE[1], look::tinta()),
                letra(
                    t(lang, "ajustes").to_uppercase(),
                    MARCA_SUB[0],
                    MARCA_SUB[1],
                    look::tenue()
                ),
            ],
        ]
        .spacing(MARCA_GAP)
        .align_y(Center),
    )
    .padding(MARCA_PAD)
    .width(Fill)
    .style(|_| container::Style::default().border(borde(look::borde(), CAJA_RADIO)));
    let buscar = container(
        container(letra(
            t(lang, "buscar-ajustes"),
            BUSCAR_LETRA,
            BUSCAR_LETRA,
            look::tenue(),
        ))
        .padding([0.0, 14.0])
        .width(Fill)
        .height(BUSCAR_H)
        .align_y(Center)
        .style(|_| container::Style::default().border(borde(look::borde(), CAJA_RADIO))),
    )
    .padding(Padding {
        top: BUSCAR_ARRIBA,
        bottom: BUSCAR_ABAJO,
        ..Padding::ZERO
    });
    let mut col = Column::new().spacing(NAV_GAP).push(marca).push(buscar);
    let mut grupo = "";
    let mut n = 0;
    for (i, &(id, g, kanji)) in SECCIONES.iter().enumerate() {
        if g != grupo {
            grupo = g;
            n += 1;
            col = col.push(grupo_view(n, t(lang, g)));
        }
        col = col.push(op(nombre(id, lang), kanji, i == elegida, i));
    }
    col = col.push(space().height(Fill)).push(bajo(avance, lang));
    // La línea suave de su borde derecho (`.nav { border-right }`).
    row![
        container(col)
            .padding(NAV_PAD)
            .width(NAV - 1.0)
            .height(Fill),
        raya(1.0, Fill, look::linea_suave()),
    ]
    .into()
}

/// «01 CUENTAS ───».
fn grupo_view<'a>(n: usize, g: &str) -> Element<'a, Message> {
    let [size, arriba, abajo] = GRUPO;
    container(
        row![
            letra(format!("{n:02}"), size, size, look::apagado()),
            letra(g.to_uppercase(), size, size, look::tenue()),
            raya(Fill, 1.0, look::linea_suave()),
        ]
        .spacing(GRUPO_GAP)
        .align_y(Center),
    )
    .padding(Padding {
        top: arriba,
        bottom: abajo,
        left: 4.0,
        right: 4.0,
    })
    .into()
}

/// Una sección en la columna, con su `nombre`: la elegida, la pastilla hueso con «//».
fn op<'a>(nombre: &'static str, kanji: char, on: bool, i: usize) -> Element<'a, Message> {
    let (tinta, marca, k) = if on {
        (
            look::negro(),
            Color {
                a: 0.45,
                ..look::negro()
            },
            Color {
                a: 0.55,
                ..look::negro()
            },
        )
    } else {
        (look::suave(), Color::TRANSPARENT, look::tenue())
    };
    let mut fila = row![].align_y(Center);
    if on {
        fila = fila.push(letra(OP_MARCA, OP_LETRA, OP_LETRA, marca));
        fila = fila.push(space().width(OP_MARCA_GAP));
    }
    let fila = fila
        .push(letra(nombre, OP_LETRA, OP_LETRA, tinta))
        .push(space().width(Fill))
        .push(
            text(kanji.to_string())
                .font(GHOST_FONT)
                .size(OP_KANJI)
                .line_height(1.0)
                .color(k),
        );
    let fondo = on.then_some(look::tinta());
    let caja = container(fila)
        .padding([0.0, OP_X])
        .width(Fill)
        .height(OP_H)
        .align_y(Center)
        .style(move |_| container::Style {
            background: fondo.map(Into::into),
            border: borde(Color::TRANSPARENT, RADIO),
            ..container::Style::default()
        });
    mouse_area(caja)
        .on_press(Message::AjustesElegir(i))
        .interaction(mouse::Interaction::Pointer)
        .into()
}

/// «Arte: Calma · Rico» y «Avanzado», inertes.
fn bajo<'a>(avance: f32, lang: &'static str) -> Element<'a, Message> {
    let seg = |t: &str, on: bool| {
        let ancho = t.chars().count() as f32 * avance * AJUSTE_LETRA / UI_SIZE + 2.0 * SEG_X;
        let fondo = on.then_some(look::tinta());
        container(letra(
            t,
            AJUSTE_LETRA,
            AJUSTE_LETRA,
            if on { look::negro() } else { look::apagado() },
        ))
        .width(ancho)
        .height(SEG_H)
        .align_x(Center)
        .align_y(Center)
        .style(move |_| container::Style {
            background: fondo.map(Into::into),
            border: borde(Color::TRANSPARENT, RADIO),
            ..container::Style::default()
        })
    };
    let arte = row![
        letra(t(lang, "arte"), AJUSTE_LETRA, AJUSTE_LETRA, look::apagado()),
        space().width(Fill),
        container(row![
            seg(t(lang, "calma"), true),
            seg(t(lang, "rico"), false)
        ])
        .padding(1)
        .style(|_| container::Style::default().border(borde(look::borde(), RADIO))),
    ]
    .align_y(Center);
    let [w, h] = INTERRUPTOR;
    let interruptor = container(container(space()).width(22.0).height(16.0).style(|_| {
        container::Style::default()
            .background(look::tinta())
            .border(borde(look::tinta(), 4.0))
    }))
    .width(w)
    .height(h)
    .padding(3)
    .align_x(iced::alignment::Horizontal::Right)
    .style(|_| container::Style::default().border(borde(look::borde(), 7.0)));
    let avanzado = row![
        letra(
            t(lang, "avanzado"),
            AJUSTE_LETRA,
            AJUSTE_LETRA,
            look::apagado()
        ),
        space().width(Fill),
        interruptor,
    ]
    .align_y(Center);
    column![arte, avanzado].spacing(BAJO_GAP).into()
}

/// El dossier: el grabado y la placa quietos, las hojas que se mueven y «Docs · Estado».
fn cuerpo<'a>(
    a: &'a Ajustes,
    ahora: Instant,
    avance: f32,
    lang: &'static str,
    reducir: bool,
    propio: Propio,
) -> Element<'a, Message> {
    let w = (a.tamano.width - NAV).max(0.0);
    let h = a.tamano.height.max(0.0);
    let quieta = Pose {
        x: 0.0,
        alpha: 1.0,
        grande: 1.0,
        lineas: 1.0,
    };
    let cambio = a.cambio.filter(|(c, _)| hojas::moviendo(c, ahora));
    let (vieja, nueva) = cambio.map_or((quieta, quieta), |(c, _)| hojas::en(&c, ahora, reducir));
    let id = SECCIONES[a.elegida].0;
    let g = a
        .dossiers
        .get(id)
        .and_then(|h| h.dossier.image.as_deref())
        .and_then(de_nombre)
        .unwrap_or(Grabado::Crisipo);
    let (g, arte, arte_alpha) = match id {
        temas::ID => (Grabado::Oni, temas::ARTE, temas::ARTE_ALPHA),
        fuente::ID => (Grabado::Ronin, temas::ARTE, temas::ARTE_ALPHA),
        atajos::ID => (Grabado::Samurai, atajos::ARTE, atajos::ARTE_ALPHA),
        lados::ID => (Grabado::Hoplita, lados::ARTE, lados::ARTE_ALPHA),
        _ => (g, ARTE, ARTE_ALPHA),
    };
    let (iw, ih) = g.tamano();
    let alto = h * arte[0];
    let ancho = alto * iw / ih;
    // En px enteros: a medias, el desvanecido no cubre la primera columna ni el primer renglón de la imagen.
    let lugar = Rectangle::new(
        Point::new((w + arte[1] - ancho).round(), (h + arte[2] - alto).round()),
        Size::new(ancho, alto),
    );
    let caja = Size::new(w, h);
    let hoja = |i: usize, pose: Pose, responde: bool| match SECCIONES[i].0 {
        temas::ID => temas::hoja(&a.temas, propio, pose, responde, caja, avance, lang),
        fuente::ID => fuente::hoja(&a.fuente, propio, pose, responde, caja, avance, lang),
        atajos::ID => atajos::hoja(&a.filtro, propio, pose, responde, caja, avance, lang),
        lados::ID => lados::hoja(&a.lados, propio, pose, responde, caja, avance, lang),
        _ => hoja(a, i, pose, responde, caja, avance, lang),
    };
    let mut capas = stack![
        lamina(g, lugar, arte_alpha),
        lienzo(Fundido::hoja(lugar, 1.0)).width(Fill).height(Fill),
    ]
    .width(w)
    .height(h);
    // Cada sección en su lugar del `stack`, se vea o no: iced recuerda por lugar cuánto se corrió una lista, y si la
    // que entra cambiara de lugar al irse la otra, volvería a su principio. Mientras dura el cambio, la que sale puede
    // quedar encima de la que entra; ya no responde.
    let sale = cambio.map(|(_, antes)| antes);
    for i in 0..SECCIONES.len() {
        capas = capas.push(if i == a.elegida {
            hoja(i, nueva, true)
        } else if sale == Some(i) {
            hoja(i, vieja, false)
        } else {
            space().into()
        });
    }
    capas = capas.push(pin(esquina(avance, lang)).position(Point::new(
        w - ESQUINA[0] - esquina_ancho(avance, lang),
        ESQUINA[1],
    )));
    container(capas).width(w).height(h).clip(true).into()
}

/// «Docs · Estado», en `lang` y en mayúsculas.
fn esquina_textos(lang: &str) -> [String; 2] {
    [DOCS.to_owned(), t(lang, "estado").to_uppercase()]
}

/// Lo que mide «Docs · Estado».
fn esquina_ancho(avance: f32, lang: &str) -> f32 {
    esquina_textos(lang)
        .iter()
        .map(|t| ancho_de(t, ESQUINA_LETRA, avance) + 2.0 * 12.0 + 2.0)
        .sum::<f32>()
        + 8.0
}

/// «Docs · Estado», inertes, encima de las hojas.
fn esquina<'a>(avance: f32, lang: &str) -> Element<'a, Message> {
    let caja = |t: String| {
        let w = ancho_de(&t, ESQUINA_LETRA, avance) + 2.0 * 12.0 + 2.0;
        container(letra(t, ESQUINA_LETRA, ESQUINA_LETRA, look::suave()))
            .padding([0.0, 12.0])
            .width(w)
            .height(ESQUINA_H)
            .align_y(Center)
            .style(|_| {
                container::Style::default()
                    .background(Color {
                        a: 0.7,
                        ..placa(1.0)
                    })
                    .border(borde(look::borde(), 7.0))
            })
    };
    let [docs, estado] = esquina_textos(lang);
    row![caja(docs), caja(estado)].spacing(8).into()
}

/// Lo que mide `t` en la letra de la interfaz a `size`.
fn ancho_de(t: &str, size: f32, avance: f32) -> f32 {
    t.chars().count() as f32 * avance * size / UI_SIZE
}

/// La hoja de la sección `i` en `pose`, de `caja`: la palabra fantasma, el kanji, las líneas, la meta vertical, el
/// texto y el pulso. Sin `SettingsSection`, solo su título y «Llega más adelante».
fn hoja<'a>(
    a: &'a Ajustes,
    i: usize,
    pose: Pose,
    responde: bool,
    caja: Size,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let (id, grupo, _) = SECCIONES[i];
    let al = pose.alpha;
    let Some(h) = a.dossiers.get(id) else {
        let texto = column![
            space().height(ROTULO + TITULO[2]),
            linea(
                nombre(id, lang),
                DISPLAY_FONT,
                TITULO[0],
                TITULO[1],
                look::tinta(),
                pose.grande
            ),
            space().height(SUB[2]),
            linea(
                t(lang, "llega-mas-adelante"),
                DISPLAY_FONT,
                SUB[0],
                SUB[1],
                look::suave(),
                al
            ),
        ]
        .padding(HOJA);
        return pin(container(texto).width(caja.width).height(caja.height))
            .position(Point::new(pose.x, 0.0))
            .into();
    };
    let d = &h.dossier;
    let mut izq = Column::new()
        .width(IZQ)
        .push(linea(
            d.label.clone(),
            UI_FONT,
            ROTULO,
            ROTULO,
            look::apagado(),
            al,
        ))
        .push(space().height(TITULO[2]))
        .push(linea(
            h.title.clone(),
            DISPLAY_FONT,
            TITULO[0],
            TITULO[1],
            look::tinta(),
            pose.grande,
        ))
        .push(space().height(QUIEN[2]))
        .push(linea(
            d.status.clone(),
            UI_FONT,
            QUIEN[0],
            QUIEN[1],
            look::apagado(),
            al,
        ))
        .push(space().height(SUB[2]))
        .push(linea(
            d.sub.clone(),
            DISPLAY_FONT,
            SUB[0],
            SUB[1],
            look::suave(),
            al,
        ));
    // La altura del texto hasta aquí: de ella salen las líneas de los datos.
    let mut y = HOJA.top + ROTULO + TITULO[2] + TITULO[1] + QUIEN[2] + QUIEN[1] + SUB[2] + SUB[1];
    if let Some((vivo, tono)) = &d.live {
        let c = fade(tone(tono), al);
        // Lo apagado lleva el punto hueco.
        let punto = if *tono == Tone::Dim {
            container::Style::default().border(borde(c, PUNTO / 2.0))
        } else {
            container::Style::default()
                .background(c)
                .border(borde(Color::TRANSPARENT, PUNTO / 2.0))
        };
        let tinta = if *tono == Tone::Green {
            look::tinta()
        } else {
            look::apagado()
        };
        izq = izq.push(space().height(VIVO[2])).push(
            row![
                container(space())
                    .width(PUNTO)
                    .height(PUNTO)
                    .style(move |_| punto),
                linea(vivo.to_uppercase(), UI_FONT, VIVO[0], VIVO[1], tinta, al),
            ]
            .spacing(PUNTO_GAP)
            .align_y(Center),
        );
        y += VIVO[2] + VIVO[1];
    }
    let cifra = |(etiqueta, valor, nota): &(String, String, String)| {
        column![
            linea(
                etiqueta.to_uppercase(),
                UI_FONT,
                DATO_ETIQUETA[0],
                DATO_ETIQUETA[1],
                look::tenue(),
                al
            ),
            space().height(DATO_GAP),
            linea(
                valor.clone(),
                UI_FONT,
                DATO_VALOR,
                DATO_VALOR,
                look::tinta(),
                al
            ),
            space().height(DATO_GAP),
            linea(
                nota.clone(),
                UI_FONT,
                DATO_NOTA[0],
                DATO_NOTA[1],
                look::tenue(),
                al
            ),
        ]
    };
    // Lo que puede medir más que la columna va entre lo de arriba y lo de abajo, sin su ancho.
    let mut texto = Column::new();
    if d.abreast && !d.data.is_empty() {
        let cifras = Row::with_children(d.data.iter().map(|c| cifra(c).into())).spacing(DATOS_GAP);
        texto = column![izq, space().height(DATO_ARRIBA), cifras];
        izq = Column::new().width(IZQ);
    }
    let mut lineas = Vec::new();
    for (n, dato) in d.data.iter().enumerate().filter(|_| !d.abreast) {
        izq = izq.push(space().height(DATO_ARRIBA)).push(cifra(dato));
        y += DATO_ARRIBA + DATO_ETIQUETA[1] + DATO_GAP;
        if let Some(&(px, py)) = PUNTOS.get(n) {
            let desde = Point::new(
                HOJA.left + ancho_de(&dato.1, DATO_VALOR, avance) + LINEA_DESDE,
                y + DATO_VALOR / 2.0,
            );
            lineas.push((desde, Point::new(caja.width * px, caja.height * py)));
        }
        y += DATO_VALOR + DATO_GAP + DATO_NOTA[1];
    }
    if !d.buttons.is_empty() || !d.hint.is_empty() {
        let mut fila_b = row![].spacing(BOTON_GAP).align_y(Center);
        for b in &d.buttons {
            fila_b = fila_b.push(boton(b, al, avance, responde));
        }
        if !d.hint.is_empty() {
            let hint = cortar(&d.hint, avance * HINT / UI_SIZE, IZQ);
            fila_b = fila_b.push(linea(hint, UI_FONT, HINT, HINT, look::apagado(), al));
        }
        // Lo que no cabe en la columna pasa al renglón de abajo.
        let fila_b = fila_b.wrap().vertical_spacing(BOTON_GAP);
        izq = izq.push(space().height(ACTS_ARRIBA));
        if d.hint.is_empty() {
            izq = izq.push(fila_b);
        } else {
            // Con su nota tienen hasta el borde de la hoja, como las cifras lado a lado.
            texto = texto.push(izq).push(fila_b);
            izq = Column::new().width(IZQ);
        }
    }
    if let Some(escrito) = a.token.as_ref().map(|t| t.0.as_str()).filter(|_| responde) {
        let campo = text_input(t(lang, "pega-el-token"), escrito)
            .id(TOKEN_ID)
            .secure(true)
            .on_input(|t| Message::AjustesToken(Secreto(t)))
            .on_paste(|t| Message::AjustesTokenPegado(Secreto(t)))
            .on_submit(Message::AjustesTokenListo)
            .font(UI_FONT)
            .size(BOTON_LETRA)
            .padding(0)
            .style(move |_, _| campo_estilo(al));
        izq = izq.push(space().height(CAMPO_ARRIBA)).push(
            container(campo)
                .padding([0.0, BOTON_X])
                .width(IZQ)
                .height(BOTON_H)
                .align_y(Center)
                .style(move |_| {
                    container::Style::default().border(borde(fade(look::borde(), al), RADIO))
                }),
        );
    }
    if !d.code.is_empty() {
        izq = izq
            .push(space().height(CODIGO_ARRIBA))
            .push(codigo(&d.code, al));
    }
    // La onda va antes del primer título; sin títulos, después de los renglones.
    let mut onda = d.wave.map(|resto| {
        let [arriba, w, h] = ONDA;
        column![
            space().height(arriba),
            lienzo(Trazo::Onda(resto.clamp(0.0, 1.0), al))
                .width(w)
                .height(h),
        ]
    });
    if !d.rows.is_empty() {
        izq = izq.push(space().height(FILAS_ARRIBA));
        for (i, (etiqueta, valor)) in d.rows.iter().enumerate() {
            let nota = d.notes.iter().find(|(lugar, ..)| *lugar == i);
            let color = nota.map_or(look::tinta(), |(.., t)| tone(t));
            // Un renglón sin valor es un título.
            if valor.is_empty() {
                let titulo = cortar(etiqueta, avance * SEC_LABEL / UI_SIZE, IZQ);
                izq = izq.push(onda.take()).push(seccion(titulo, al));
            } else {
                izq = izq.push(renglon(etiqueta, valor, color, avance, al));
            }
            if let Some((_, nota, _)) = nota.filter(|(_, n, _)| !n.is_empty()) {
                let nota = cortar(nota, avance * NOTA[0] / UI_SIZE, IZQ);
                izq = izq
                    .push(linea(nota, UI_FONT, NOTA[0], NOTA[1], color, al))
                    .push(space().height(NOTA[2]));
            }
        }
    }
    izq = izq.push(onda);
    if let Some(codigo) = &d.barcode {
        let [arriba, w, h] = BARRAS;
        izq = izq
            .push(space().height(arriba))
            .push(lienzo(Trazo::Barras(codigo.clone(), al)).width(w).height(h))
            .push(space().height(BARRAS_TEXTO[1]))
            .push(linea(
                codigo.clone(),
                UI_FONT,
                BARRAS_TEXTO[0],
                BARRAS_TEXTO[0],
                look::tenue(),
                al,
            ));
    }

    let [px, py, size] = PALABRA;
    let palabra = text(h.ghost.clone())
        .font(DISPLAY_FONT)
        .size(size)
        .line_height(1.0)
        .wrapping(Wrapping::None)
        .color(fade(look::palabra(), pose.grande));
    let meta = format!("{VERSION} · {} · {id}", t(lang, grupo)).to_uppercase();
    let mut capas = stack![
        pin(palabra).position(Point::new(px, py)),
        pin(text(h.kanji.to_string())
            .font(GHOST_FONT)
            .size(BK[2])
            .line_height(1.0)
            .wrapping(Wrapping::None)
            .color(fade(bk_color(), pose.grande)))
        .position(Point::new(BK[0], BK[1])),
        lienzo(Trazo::Lineas(lineas, meta, pose.lineas, al))
            .width(Fill)
            .height(Fill),
        container(texto.push(izq)).padding(HOJA),
    ]
    .width(caja.width)
    .height(caja.height);
    if let Some(pulso) = &d.pulse {
        let [derecha, abajo] = SONDEO;
        let w = SONDEO_TRAZO
            .width
            .max(ancho_de(pulso, SONDEO_LETRA, avance));
        let h_total = SONDEO_LETRA + 8.0 + SONDEO_TRAZO.height;
        let sondeo = column![
            linea(
                pulso.clone(),
                UI_FONT,
                SONDEO_LETRA,
                SONDEO_LETRA,
                look::suave(),
                al
            ),
            space().height(8.0),
            lienzo(Trazo::Pulso(d.still, al))
                .width(SONDEO_TRAZO.width)
                .height(SONDEO_TRAZO.height),
        ]
        .align_x(iced::alignment::Horizontal::Right)
        .width(w);
        capas = capas.push(pin(sondeo).position(Point::new(
            caja.width - derecha - w,
            caja.height - abajo - h_total,
        )));
    }
    pin(capas).position(Point::new(pose.x, 0.0)).into()
}

/// Un renglón del dossier, con su valor en `color`.
fn renglon<'a>(
    etiqueta: &str,
    valor: &str,
    color: Color,
    avance: f32,
    al: f32,
) -> Element<'a, Message> {
    // El valor cede solo si choca con su etiqueta, y nunca a menos de media columna.
    let mide = text_width(cells(etiqueta), avance * 11.0 / UI_SIZE);
    let libre = (IZQ - 2.0 * ROW_GAP - LINEA_MIN - mide).max(IZQ / 2.0);
    let valor = cortar(valor, avance * 12.5 / UI_SIZE, libre);
    // La etiqueta, solo si ni así caben los dos.
    let mide = text_width(cells(&valor), avance * 12.5 / UI_SIZE);
    let etiqueta = cortar(
        etiqueta,
        avance * 11.0 / UI_SIZE,
        IZQ - 2.0 * ROW_GAP - mide,
    );
    let valor = linea(valor, UI_FONT, 12.5, 13.0, color, al);
    // Sin etiqueta, el valor va solo a la derecha: no hay nada que unir con una línea.
    if etiqueta.is_empty() {
        return container(valor)
            .width(IZQ)
            .height(ROW_H)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(Center)
            .into();
    }
    fila(
        linea(etiqueta, UI_FONT, 11.0, 13.0, look::apagado(), al),
        valor,
        IZQ,
        al,
    )
}

/// La caja de código de un dossier (`.cambio`), sobre su propio fondo y sin halo. La línea que empieza con «- » va
/// tachada y sin él; la que no cabe sigue abajo, partida por letra.
fn codigo<'a>(lineas: &'a [(String, Tone)], al: f32) -> Element<'a, Message> {
    let lineas = lineas.iter().map(|(l, t)| {
        let color = match t {
            Tone::Ink => look::suave(),
            t => tone(t),
        };
        let (quitada, l) = l
            .strip_prefix("- ")
            .map_or((false, l.as_str()), |l| (true, l));
        // La sangría no se tacha.
        let (sangria, l) = l.split_at(l.len() - l.trim_start().len());
        rich_text![
            span::<(), Font>(sangria),
            span(l).color(fade(color, al)).strikethrough(quitada),
        ]
        .font(UI_FONT)
        .size(CODIGO_LETRA[0])
        .line_height(LineHeight::Absolute(CODIGO_LETRA[1].into()))
        .wrapping(Wrapping::Glyph)
        .into()
    });
    let fondo = fade(look::negro(), 0.4 * al);
    container(Column::with_children(lineas))
        .padding(CODIGO_PAD)
        .width(IZQ)
        .style(move |_| {
            container::Style::default()
                .background(fondo)
                .border(borde(fade(look::borde(), al), RADIO))
        })
        .into()
}

/// Un botón del dossier (`.btn`): borde de 1 px, ícono opcional y texto; el principal, relleno de hueso con letra
/// negra. Apagado, tenue y con su porqué al pasar el mouse. Un texto que no cabe en la columna se corta con «…».
fn boton<'a>(b: &'a Button, al: f32, avance: f32, responde: bool) -> Element<'a, Message> {
    boton_que(
        b,
        al,
        avance,
        responde,
        Message::AjustesClic(b.button.clone()),
    )
}

/// `boton` que manda `clic`: el de una sección de la app (`lados.rs`), que no va a ningún plugin.
pub(super) fn boton_que<'a>(
    b: &Button,
    al: f32,
    avance: f32,
    responde: bool,
    clic: Message,
) -> Element<'a, Message> {
    let alfa = if b.off.is_some() { al * APAGADO } else { al };
    let tinta = fade(
        if b.primary {
            look::negro()
        } else {
            look::tinta()
        },
        alfa,
    );
    let mut dentro = row![].spacing(BOTON_GAP).align_y(Center);
    let mut w = 2.0 + 2.0 * BOTON_X;
    if !b.icon.is_empty() {
        dentro = dentro.push(icon(&b.icon, ICONO, tinta));
        w += ICONO + BOTON_GAP;
    }
    let texto = cortar(&b.text, avance * BOTON_LETRA / UI_SIZE, IZQ - w);
    w += ancho_de(&texto, BOTON_LETRA, avance);
    dentro = dentro.push(letra(texto, BOTON_LETRA, BOTON_LETRA, tinta));
    let fondo = b.primary.then(|| fade(look::tinta(), alfa));
    let linea_b = fade(
        if b.primary {
            look::tinta()
        } else {
            look::borde()
        },
        alfa,
    );
    let caja = container(dentro)
        .padding([0.0, BOTON_X])
        .width(w)
        .height(BOTON_H)
        .align_y(Center)
        .style(move |_| container::Style {
            background: fondo.map(Into::into),
            border: borde(linea_b, RADIO),
            ..container::Style::default()
        });
    match &b.off {
        _ if !responde => caja.into(),
        Some(por_que) => tooltip(
            caja,
            container(letra(por_que.clone(), 11.0, 11.0, look::tinta()))
                .padding([6.0, 9.0])
                .style(|_| {
                    container::Style::default()
                        .background(placa(1.0))
                        .border(borde(look::borde(), RADIO))
                }),
            tooltip::Position::Top,
        )
        .gap(6)
        .into(),
        None => mouse_area(caja)
            .on_press(clic)
            .interaction(mouse::Interaction::Pointer)
            .into(),
    }
}

/// Lo que se traza en un lienzo de una hoja, con su alfa: la onda (lo que queda, de 0 a 1), el código de barras (de su
/// texto), el pulso del sondeo (si es plano), y las líneas de los datos al grabado con la meta vertical (con el alfa de
/// las líneas aparte, `Pose::lineas`).
pub(super) enum Trazo {
    Onda(f32, f32),
    Barras(String, f32),
    Pulso(bool, f32),
    Lineas(Vec<(Point, Point)>, String, f32, f32),
}

/// El ancho del dibujo del boceto de la onda y del código de barras (`viewBox="0 0 430 …"`), que se estira a su caja.
const VIEWBOX: f32 = 430.0;

impl canvas::Program<Message> for Trazo {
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
        let sx = bounds.width / VIEWBOX;
        match self {
            // De 10 en 10, una ola `M x 9 Q x+2.5 2 x+5 6 T x+10 6`: lo que ya pasó, tenue; lo que queda, sólido.
            Trazo::Onda(resto, al) => {
                let corte = VIEWBOX * (1.0 - resto);
                let ola = |llenas: bool| {
                    Path::new(|p| {
                        let mut x = 0.0;
                        while x < VIEWBOX {
                            if (x >= corte) == llenas {
                                let at = |px: f32, py: f32| Point::new(px * sx, py);
                                p.move_to(at(x, 9.0));
                                p.quadratic_curve_to(at(x + 2.5, 2.0), at(x + 5.0, 6.0));
                                p.quadratic_curve_to(at(x + 7.5, 10.0), at(x + 10.0, 6.0));
                            }
                            x += 10.0;
                        }
                    })
                };
                for (llenas, color) in [
                    (
                        false,
                        Color {
                            a: 0.3,
                            ..look::tinta()
                        },
                    ),
                    (true, look::tinta()),
                ] {
                    frame.stroke(
                        &ola(llenas),
                        Stroke::default()
                            .with_width(1.4)
                            .with_color(fade(color, *al)),
                    );
                }
            }
            // Cada letra en 7 bits: un 1 es una barra de 3, un 0 una de 1.4, con 1.6 entre ellas.
            Trazo::Barras(texto, al) => {
                let mut x = 0.0;
                for c in texto.chars() {
                    for bit in (0..7).rev().map(|n| (u32::from(c) >> n) & 1) {
                        let w = if bit == 1 { 3.0 } else { 1.4 };
                        if x + w > VIEWBOX {
                            break;
                        }
                        frame.fill_rectangle(
                            Point::new(x * sx, 0.0),
                            Size::new(w * sx, bounds.height),
                            fade(look::tinta(), *al),
                        );
                        x += w + 1.6;
                    }
                }
            }
            // `M0 30 H24 L30 6 L36 30 H72 L78 10 L84 30 H120 L126 4 L132 30 H168 L174 12 L180 30 H190`.
            Trazo::Pulso(plano, al) => {
                let (desde, picos): (f32, &[(f32, f32)]) = if *plano {
                    (SONDEO_TRAZO.width - SONDEO_PLANO, &[])
                } else {
                    (
                        0.0,
                        &[(24.0, 6.0), (72.0, 10.0), (120.0, 4.0), (168.0, 12.0)],
                    )
                };
                let pulso = Path::new(|p| {
                    p.move_to(Point::new(desde, 30.0));
                    for &(x, alto) in picos {
                        p.line_to(Point::new(x, 30.0));
                        p.line_to(Point::new(x + 6.0, alto));
                        p.line_to(Point::new(x + 12.0, 30.0));
                    }
                    p.line_to(Point::new(SONDEO_TRAZO.width, 30.0));
                });
                frame.stroke(
                    &pulso,
                    Stroke::default()
                        .with_width(1.2)
                        .with_color(fade(look::tinta(), *al)),
                );
            }
            Trazo::Lineas(lineas, meta, al_lineas, al) => {
                for (desde, hasta) in lineas {
                    frame.stroke(
                        &Path::line(*desde, *hasta),
                        Stroke::default()
                            .with_width(1.0)
                            .with_color(fade(linea_color(), *al_lineas)),
                    );
                    frame.fill(&Path::circle(*hasta, NODO), fade(look::tinta(), *al_lineas));
                }
                // La meta se lee de abajo arriba, centrada en el alto.
                frame.with_save(|f| {
                    f.translate(Vector::new(META_X + META / 2.0, bounds.height / 2.0));
                    f.rotate(Radians(-std::f32::consts::FRAC_PI_2));
                    f.fill_text(canvas::Text {
                        content: meta.clone(),
                        color: fade(look::tenue(), *al),
                        size: Pixels(META),
                        font: UI_FONT,
                        align_x: iced::widget::text::Alignment::Center,
                        align_y: iced::alignment::Vertical::Center,
                        ..canvas::Text::default()
                    });
                });
            }
        }
        vec![frame.into_geometry()]
    }
}
