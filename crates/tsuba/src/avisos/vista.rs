//! El dibujo de la pila de avisos (boceto `avisos.html`) y lo que hacen sus botones. Cada aviso es el tablero del
//! taisho en chico: rótulo con kanji, «donde», título en Fraunces, el detalle en la letra de la terminal y los botones,
//! sobre uno de tres grabados que rotan. Todo lo que se dibuja mide lo que dice `alto`: con eso la ventana toma el alto
//! de la pila (`ventana::alto_de_la_pila`).

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use iced::widget::image::Handle;
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Column, Row, button, column, container, mouse_area, pin, row, space, stack, text,
};
use iced::{
    Background, Border, Center, Color, Element, Fill, Font, Padding, Point, Rectangle, Size, Task,
    window,
};
use tsuba_plugin::{AVISOS, Aviso, BotonAviso, ButtonId, Clase, ToPlugin};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::kandy::{self, Pide};
use super::ventana::{ANCHO, SEPARACION};
use super::{Cabe, Fila, sin_los_que_aprueban};
use crate::app::{App, Message};
use crate::dossier::{con_halo, con_halo_fuerte, lamina_de, raya};
use crate::grabados::{Grabado, TODOS};
use crate::header::{cells, cortar, text_width};
use crate::idioma::t;
use crate::look::{self, DISPLAY_FONT, UI_FONT, UI_SIZE, fade};
use crate::panel_vista::cortado;
use crate::plan_vista::hace_en;
use crate::status::desde;
use crate::tinte::{Forma, Tenida};

// Las medidas del boceto (`.aviso`). Tres tamaños: 11.5 los datos, 12.5 las acciones y el detalle, 19 el título.

/// El borde y lo que va por dentro a los lados.
const BORDE: f32 = 1.0;
const PAD: f32 = 14.0;
/// El ancho de lo de adentro, sin el borde ni los márgenes: el de los botones. Los textos acaban antes (`texto`).
const ADENTRO: f32 = ANCHO - 2.0 * (BORDE + PAD);
/// La cabeza (`.cabeza`): lo de arriba y su renglón, el del control, que mide 22 px con 5 de margen negativo arriba y
/// abajo.
const CABEZA_TOP: f32 = 12.0;
const CABEZA_H: f32 = 12.0;
/// El control («–» o «×», `.ctl`): su caja, lo que se sale arriba y a la derecha, y su letra.
const CTL: f32 = 22.0;
const CTL_FUERA_Y: f32 = 5.0;
const CTL_FUERA_X: f32 = 6.0;
const CTL_LETRA: f32 = 12.5;
/// Los datos (`.rotulo`, `.donde`): su letra, de renglón igual, y lo de arriba de «donde».
const DATO: f32 = UI_SIZE;
const DONDE_TOP: f32 = 8.0;
/// El título (`h3`): lo de arriba, su letra y su renglón.
const TITULO_TOP: f32 = 6.0;
const TITULO: f32 = 19.0;
const TITULO_H: f32 = TITULO * 1.15;
/// El detalle (`.cmd`): lo de arriba, su letra, su renglón y el tope de renglones.
const DETALLE_TOP: f32 = 10.0;
pub(crate) const DETALLE: f32 = 12.5;
const DETALLE_H: f32 = DETALLE * 1.45;
const RENGLONES: usize = 3;
/// Lo que va delante del detalle.
const FLECHA: &str = "› ";
/// La nota de un Terminó (`.resto`): lo de arriba, su letra, su renglón y el tope de renglones.
const NOTA_TOP: f32 = 6.0;
const NOTA: f32 = 11.5;
const NOTA_H: f32 = NOTA * 1.4;
const NOTAS: usize = 2;
/// Los botones (`.botones`): lo de arriba, su alto, lo de los lados, entre uno y otro, su letra y lo de los lados de
/// «Ir ›».
const BOTONES_TOP: f32 = 12.0;
const BOTON_H: f32 = 26.0;
const BOTON_X: f32 = 10.0;
const BOTON_GAP: f32 = 8.0;
const BOTON: f32 = 12.5;
const IR_X: f32 = 6.0;
/// Lo de abajo del aviso.
const PIE: f32 = 14.0;
/// La línea de lo que le queda a un Terminó (`.tiempo`).
const TIEMPO_H: f32 = 2.0;
/// «+N» (`.mas`): lo de arriba y abajo, lo de los lados, y su alto con el borde.
const MAS_Y: f32 = 6.0;
const MAS_X: f32 = 10.0;
const MAS_H: f32 = DATO + 2.0 * (MAS_Y + BORDE);
/// El grabado (`.arte`): lo que lo separa del borde derecho y su opacidad.
const ARTE_DERECHA: f32 = 28.0;
const ARTE_ALPHA: f32 = 0.42;
/// Los grabados que rotan, en su orden.
const ROTAN: [Grabado; 3] = [Grabado::Kabuto, Grabado::Estoico, Grabado::Hoplita];

/// Lo que se hace en un aviso. El id es el del aviso.
#[derive(Clone, Debug)]
pub enum Toque {
    /// Un botón del plugin: cuenta si `Pila::clic` lo deja.
    Boton(String, ButtonId),
    /// «Ir ›» o un clic en el cuerpo.
    Ir(String),
    /// «–».
    Esconder(String),
    /// «×».
    Cerrar(String),
    /// «+N».
    Desplegar,
}

/// `texto` partido en renglones de `cols` celdas, letra por letra, como en la terminal.
fn partir(texto: &str, cols: usize) -> Vec<String> {
    let mut renglones = vec![String::new()];
    let mut usadas = 0;
    for g in texto.graphemes(true) {
        let w = g.width();
        if usadas + w > cols && usadas > 0 {
            renglones.push(String::new());
            usadas = 0;
        }
        renglones.last_mut().expect("hay uno").push_str(g);
        usadas += w;
    }
    renglones
}

/// Cuántas celdas de `celda` px caben en el texto de un aviso de `clase`, al menos una.
fn columnas(celda: f32, clase: Clase) -> usize {
    ((texto(clase) / celda).floor() as usize).max(1)
}

/// Lo ancho del texto de un aviso de `clase`: acaba donde empezaría el más ancho de `ROTAN`, así no depende de cuál
/// le tocó. Los botones no: van a todo `ADENTRO`, abajo, donde el grabado se desvanece; con menos, las opciones no
/// cabrían.
fn texto(clase: Clase) -> f32 {
    let alto = arte_alto(clase);
    let mas_ancho = ROTAN
        .iter()
        .map(|g| ancho_del_grabado(*g, alto))
        .fold(0.0, f32::max);
    ANCHO - 2.0 * BORDE - ARTE_DERECHA - mas_ancho - PAD
}

/// Lo que mide de ancho `g` a `alto`.
fn ancho_del_grabado(g: Grabado, alto: f32) -> f32 {
    let (iw, ih) = g.tamano();
    alto * iw / ih
}

/// El alto del grabado de un aviso de `clase`: el de su placa sin el borde, el detalle ni la nota. Así entra entero en
/// cualquiera de esa clase, y lo ancho del texto no depende de cuántos renglones parte.
fn arte_alto(clase: Clase) -> f32 {
    fijo(clase) - 2.0 * BORDE
}

/// Dónde va el grabado `g` en la placa de un aviso de `clase`, sin el borde: arriba y a la derecha.
fn lugar_del_grabado(g: Grabado, clase: Clase) -> Rectangle {
    let alto = arte_alto(clase);
    let ancho = ancho_del_grabado(g, alto);
    Rectangle::new(
        Point::new(ANCHO - 2.0 * BORDE - ARTE_DERECHA - ancho, 0.0),
        Size::new(ancho, alto),
    )
}

/// Todos los renglones del detalle de `aviso`, con `› ` delante y el cambio («+14 −3») al final de su primera línea,
/// con celdas de `celda` px. Cada línea del detalle empieza renglón.
fn renglones(aviso: &Aviso, celda: f32) -> Vec<String> {
    let cols = columnas(celda, aviso.clase);
    let mut salen = Vec::new();
    for (i, linea) in aviso.detalle.iter().enumerate() {
        let linea = match (i, aviso.cambio) {
            (0, Some((mas, menos))) => format!("{FLECHA}{linea}  +{mas} −{menos}"),
            (0, None) => format!("{FLECHA}{linea}"),
            _ => linea.clone(),
        };
        salen.extend(partir(&linea, cols));
    }
    salen
}

/// A lo más `tope` de `renglones` de `cols` celdas: si sobran, el último acaba en «…».
fn con_tope(mut renglones: Vec<String>, tope: usize, cols: usize) -> Vec<String> {
    if renglones.len() > tope {
        renglones.truncate(tope);
        let ultimo = renglones.last_mut().expect("tope > 0");
        while cells(ultimo) + 1 > cols && ultimo.pop().is_some() {}
        ultimo.push('…');
    }
    renglones
}

/// Los renglones de la nota de un Terminó, a lo más `NOTAS`, con celdas de `celda` px a `DETALLE`.
fn notas(aviso: &Aviso, celda: f32) -> Vec<String> {
    let Some(nota) = aviso.nota.as_deref().filter(|n| !n.trim().is_empty()) else {
        return Vec::new();
    };
    let cols = columnas(celda * NOTA / DETALLE, aviso.clase);
    con_tope(partir(nota, cols), NOTAS, cols)
}

/// Si el detalle de `aviso` cabe entero en `RENGLONES` renglones, con celdas de la letra de la terminal de `celda` px
/// a `DETALLE`. Depende solo del aviso y de la letra: el alto de su fila no cambia mientras sea el mismo.
pub(crate) fn cabe(aviso: &Aviso, celda: f32) -> bool {
    renglones(aviso, celda).len() <= RENGLONES
}

/// Si `botones` y «Ir ›» caben en un renglón de `ADENTRO`, como se dibujan: cada uno con su texto a `BOTON` y
/// `BOTON_X` a los lados, «Ir ›» con `IR_X`, y `BOTON_GAP` entre cada uno y el hueco que empuja «Ir ›» a la derecha.
/// `advance` es lo que mide una celda de Space Mono a `UI_SIZE` (`App::ui_advance`). «Ir ›» se mide con el más largo
/// de sus dos idiomas: así no depende del idioma.
fn caben_los_botones<'a>(botones: impl Iterator<Item = &'a BotonAviso>, advance: f32) -> bool {
    let a = advance * BOTON / UI_SIZE;
    let ir = cells(t("es", "ir")).max(cells(t("en", "ir")));
    let (mut ancho, mut n) = (text_width(ir, a) + 2.0 * IR_X, 0);
    for b in botones {
        ancho += text_width(cells(&b.texto), a) + 2.0 * BOTON_X;
        n += 1;
    }
    // Entre los botones, el hueco e «Ir ›».
    n == 0 || ancho + (n + 1) as f32 * BOTON_GAP <= ADENTRO
}

/// Lo que cabe de `aviso` en su fila (`Pila::filas`): el detalle, con celdas de la letra de la terminal de `celda` px
/// a `DETALLE` (`cabe`), y los botones que quedan con «Ir ›», con celdas de Space Mono de `advance` px a `UI_SIZE`.
/// Si los botones no caben, el aviso solo trae «Ir ›».
pub(crate) fn cabe_en_la_fila(aviso: &Aviso, celda: f32, advance: f32) -> Cabe {
    let detalle = cabe(aviso, celda);
    Cabe {
        detalle,
        botones: caben_los_botones(sin_los_que_aprueban(aviso, detalle), advance),
    }
}

/// Lo que mide la fila `fila`, con celdas de la letra de la terminal de `celda` px a `DETALLE`.
pub(crate) fn alto(fila: &Fila, celda: f32) -> f32 {
    match fila {
        Fila::Aviso { aviso, .. } => alto_del_aviso(aviso, celda),
        Fila::Mas { .. } => MAS_H,
    }
}

/// Lo que mide `aviso`: sus botones no cambian su alto, porque «Ir ›» siempre va.
fn alto_del_aviso(aviso: &Aviso, celda: f32) -> f32 {
    let mut h = fijo(aviso.clase);
    let detalle = renglones(aviso, celda).len().min(RENGLONES);
    if detalle > 0 {
        h += DETALLE_TOP + detalle as f32 * DETALLE_H;
    }
    if aviso.clase == Clase::Termino {
        let nota = notas(aviso, celda).len();
        if nota > 0 {
            h += NOTA_TOP + nota as f32 * NOTA_H;
        }
    }
    h
}

/// Lo que mide un aviso de `clase` sin detalle ni nota: la cabeza, «donde», el título, los botones si no es un
/// Terminó, y lo de abajo.
fn fijo(clase: Clase) -> f32 {
    let h = 2.0 * BORDE + CABEZA_TOP + CABEZA_H + DONDE_TOP + DATO + TITULO_TOP + TITULO_H + PIE;
    if clase == Clase::Termino {
        h
    } else {
        h + BOTONES_TOP + BOTON_H
    }
}

/// «kiosko-api · Corte de caja · hace 3 min»: el proyecto; el plan o, si no hay y el agente no es Claude, «Codex»; y
/// cuándo, «ahora» bajo un minuto.
pub(crate) fn donde(
    proyecto: &str,
    plan: Option<&str>,
    agente: &str,
    desde_: u64,
    ahora: SystemTime,
    lang: &str,
) -> String {
    let quien = plan.or((agente == "codex").then_some("Codex"));
    let cuando = hace_en("hace", "ahora", &desde(desde_, ahora, lang), lang);
    [Some(proyecto), quien, Some(cuando.as_str())]
        .into_iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// El grabado de cada aviso de la pila: el siguiente de `ROTAN` cada vez que aparece uno nuevo; el primero, por la
/// hora, como el busto del explorador.
#[derive(Debug, Default)]
pub(crate) struct Turnos {
    /// El lugar en `ROTAN` del último que se dio.
    ultimo: Option<usize>,
    de: HashMap<String, Grabado>,
}

impl Turnos {
    /// Da uno a cada aviso nuevo de `filas`, en orden, y olvida los que ya no están.
    pub(crate) fn repartir(&mut self, filas: &[Fila], hora: SystemTime) {
        let ids: Vec<&str> = filas
            .iter()
            .filter_map(|f| match f {
                Fila::Aviso { aviso, .. } => Some(aviso.id.as_str()),
                Fila::Mas { .. } => None,
            })
            .collect();
        self.de.retain(|id, _| ids.contains(&id.as_str()));
        for id in ids {
            if self.de.contains_key(id) {
                continue;
            }
            let segundos = hora
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let n = self.ultimo.map_or(segundos as usize, |n| n + 1) % ROTAN.len();
            self.ultimo = Some(n);
            self.de.insert(id.to_owned(), ROTAN[n]);
        }
    }

    pub(crate) fn de(&self, id: &str) -> Grabado {
        self.de.get(id).copied().unwrap_or(ROTAN[0])
    }
}

/// La `mask` de `.arte` del aviso en `(fx, fy)`, en fracciones del grabado: entero hasta el 70 % de su alto y nada en
/// el borde de abajo, que es el de la placa; a la izquierda, de nada a entero al 40 % de su ancho. Arriba no se
/// desvanece, a diferencia del de las hojas (`dossier::mascara`).
fn mascara(fx: f32, fy: f32) -> f32 {
    let vertical = ((1.0 - fy) / (1.0 - 0.70)).clamp(0.0, 1.0);
    (vertical * (fx / 0.40).min(1.0)).clamp(0.0, 1.0)
}

/// El grabado `g` en `tinta` con la máscara del aviso: se enmascara una vez y se tiñe una vez por tinta, como
/// `dossier::enmascarado`.
fn grabado(g: Grabado, tinta: Color) -> Handle {
    static FORMAS: [OnceLock<Forma>; TODOS.len()] = [const { OnceLock::new() }; TODOS.len()];
    thread_local! {
        static TENIDOS: [Tenida; TODOS.len()] = Default::default();
    }
    let forma = || FORMAS[g as usize].get_or_init(|| g.forma().con_mascara(mascara));
    TENIDOS.with(|t| t[g as usize].en(tinta, || forma().en(tinta)))
}

/// El kanji, la palabra del catálogo y el color del rótulo de cada clase.
fn rotulo(clase: Clase) -> (char, &'static str, Color) {
    match clase {
        Clase::Permiso => ('許', "permiso-rotulo", look::oxido()),
        Clase::Pregunta => ('問', "pregunta-rotulo", look::ambar()),
        Clase::Termino => ('了', "termino-rotulo", look::verde()),
    }
}

/// «+N terminó», «+N preguntas»…
fn mas_texto(n: usize, clase: Clase, lang: &str) -> String {
    let clave = match (clase, n == 1) {
        (Clase::Permiso, true) => "mas-permiso",
        (Clase::Permiso, false) => "mas-permisos",
        (Clase::Pregunta, true) => "mas-pregunta",
        (Clase::Pregunta, false) => "mas-preguntas",
        (Clase::Termino, true) => "mas-termino",
        (Clase::Termino, false) => "mas-terminos",
    };
    t(lang, clave).replace("{n}", &n.to_string())
}

/// Un texto de un renglón con su halo en el fondo del aviso: lo de encima del grabado se lee.
fn dato<'a>(texto: String, font: Font, size: f32, alto: f32, color: Color) -> Element<'a, Message> {
    con_halo(texto, font, size, alto, color, look::alzado())
}

/// Un botón sin caja.
fn sin_caja<'a>(dentro: impl Into<Element<'a, Message>>) -> button::Button<'a, Message> {
    button(dentro)
        .padding(0)
        .style(|_, _| button::Style::default())
}

/// Un botón del plugin: «Sí» (`relleno`) con relleno, los demás con un contorno tenue y, como en el boceto, con el halo
/// que los despega del grabado.
fn boton_del_plugin<'a>(id: &str, b: &BotonAviso) -> Element<'a, Message> {
    let (borde, fondo) = if b.relleno {
        (look::tinta(), Some(fade(look::tinta(), 0.14)))
    } else {
        (look::linea_suave(), None)
    };
    let letrero = if b.relleno {
        text(b.texto.clone())
            .font(UI_FONT)
            .size(BOTON)
            .line_height(LineHeight::Absolute(BOTON.into()))
            .wrapping(Wrapping::None)
            .color(look::tinta())
            .into()
    } else {
        dato(b.texto.clone(), UI_FONT, BOTON, BOTON, look::suave())
    };
    button(container(letrero).center_y(Fill))
        .padding(Padding::from([0.0, BOTON_X]))
        .height(BOTON_H)
        .on_press(Message::EnAviso(Toque::Boton(id.to_owned(), b.id.clone())))
        .style(move |_, _| button::Style {
            background: fondo.map(Background::Color),
            border: Border {
                color: borde,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..button::Style::default()
        })
        .into()
}

/// «Ir ›»: sin borde, a la derecha.
fn ir<'a>(id: &str, lang: &str) -> Element<'a, Message> {
    let letrero = text(t(lang, "ir"))
        .font(UI_FONT)
        .size(BOTON)
        .wrapping(Wrapping::None)
        .color(look::apagado());
    button(container(letrero).center_y(Fill))
        .padding(Padding::from([0.0, IR_X]))
        .height(BOTON_H)
        .on_press(Message::EnAviso(Toque::Ir(id.to_owned())))
        .style(|_, _| button::Style {
            background: Some(Background::Color(look::alzado())),
            ..button::Style::default()
        })
        .into()
}

/// Lo que se dibuja de un aviso, ya resuelto por la app.
struct Datos<'a> {
    aviso: &'a Aviso,
    botones: &'a [BotonAviso],
    queda: Option<f32>,
    donde: String,
    grabado: Grabado,
    /// La letra de la terminal y lo que mide su celda a `DETALLE`.
    letra: Font,
    celda: f32,
    /// Lo que mide una celda de Space Mono a `UI_SIZE` (`App::ui_advance`).
    advance: f32,
    lang: &'a str,
}

/// Un aviso entero: la placa con su grabado, sus textos, su control y, en un Terminó, la línea de lo que le queda. Un
/// clic fuera de sus botones es «Ir ›».
fn aviso_vista<'a>(d: &Datos<'_>) -> Element<'a, Message> {
    let aviso = d.aviso;
    let h = alto_del_aviso(aviso, d.celda);
    let dentro = Size::new(ANCHO - 2.0 * BORDE, h - 2.0 * BORDE);
    let c = cuerpo(d);

    // «–» esconde lo que espera; «×» cierra lo que solo informa.
    let (signo, toque) = if aviso.clase == Clase::Termino {
        ("×", Toque::Cerrar(aviso.id.clone()))
    } else {
        ("–", Toque::Esconder(aviso.id.clone()))
    };
    let ctl = sin_caja(
        container(
            text(signo)
                .font(UI_FONT)
                .size(CTL_LETRA)
                .line_height(LineHeight::Absolute(CTL_LETRA.into()))
                .color(look::suave()),
        )
        .center(CTL),
    )
    .width(CTL)
    .height(CTL)
    .on_press(Message::EnAviso(toque));

    let lugar = lugar_del_grabado(d.grabado, aviso.clase);
    let mut capas = stack![
        space().width(dentro.width).height(dentro.height),
        lamina_de(grabado(d.grabado, look::tinta()), lugar, ARTE_ALPHA),
        c.width(dentro.width),
        pin(ctl).position(Point::new(
            dentro.width - PAD + CTL_FUERA_X - CTL,
            CABEZA_TOP - CTL_FUERA_Y,
        )),
    ];
    if let Some(queda) = d.queda {
        let w = dentro.width * queda.clamp(0.0, 1.0);
        capas = capas.push(
            pin(raya(w, TIEMPO_H, fade(look::verde(), 0.7)))
                .position(Point::new(0.0, dentro.height - TIEMPO_H)),
        );
    }
    let placa = container(capas.width(dentro.width).height(dentro.height).clip(true))
        .padding(BORDE)
        .width(ANCHO)
        .height(h)
        .clip(true)
        .style(|_| placa_estilo());
    mouse_area(placa)
        .on_press(Message::EnAviso(Toque::Ir(aviso.id.clone())))
        .into()
}

/// Los textos y los botones de un aviso, de arriba abajo: miden `alto_del_aviso` sin el borde.
fn cuerpo<'a>(d: &Datos<'_>) -> Column<'a, Message> {
    let aviso = d.aviso;
    let (kanji, clave, color) = rotulo(aviso.clase);
    let mut c: Column<'a, Message> = column![
        container(dato(
            format!("{kanji} · {}", t(d.lang, clave)),
            UI_FONT,
            DATO,
            CABEZA_H,
            color,
        ))
        .padding(Padding::from([0.0, PAD]).top(CABEZA_TOP))
        .height(CABEZA_TOP + CABEZA_H),
        container(dato(
            cortar(&d.donde, d.advance, texto(aviso.clase)),
            UI_FONT,
            DATO,
            DATO,
            look::apagado(),
        ))
        .padding(Padding::from([0.0, PAD]).top(DONDE_TOP))
        .height(DONDE_TOP + DATO),
        container(con_halo_fuerte(
            cortado(&aviso.titulo, TITULO, texto(aviso.clase)),
            DISPLAY_FONT,
            TITULO,
            TITULO_H,
            look::tinta(),
            look::alzado(),
        ))
        .padding(Padding::from([0.0, PAD]).top(TITULO_TOP))
        .height(TITULO_TOP + TITULO_H),
    ];

    let cols = columnas(d.celda, aviso.clase);
    let detalle = con_tope(renglones(aviso, d.celda), RENGLONES, cols);
    if !detalle.is_empty() {
        let mut renglones = Column::new().padding(Padding::from([0.0, PAD]).top(DETALLE_TOP));
        for (i, r) in detalle.into_iter().enumerate() {
            let renglon: Element<'a, Message> = match r.strip_prefix(FLECHA).filter(|_| i == 0) {
                Some(resto) => row![
                    dato(
                        FLECHA.to_owned(),
                        d.letra,
                        DETALLE,
                        DETALLE_H,
                        look::apagado()
                    ),
                    dato(resto.to_owned(), d.letra, DETALLE, DETALLE_H, look::suave()),
                ]
                .into(),
                None => dato(r, d.letra, DETALLE, DETALLE_H, look::suave()),
            };
            renglones = renglones.push(container(renglon).height(DETALLE_H));
        }
        c = c.push(renglones);
    }

    if aviso.clase == Clase::Termino {
        let nota = notas(aviso, d.celda);
        if !nota.is_empty() {
            let mut renglones = Column::new().padding(Padding::from([0.0, PAD]).top(NOTA_TOP));
            for r in nota {
                renglones = renglones
                    .push(container(dato(r, d.letra, NOTA, NOTA_H, look::suave())).height(NOTA_H));
            }
            c = c.push(renglones);
        }
    } else {
        let mut botones: Row<'a, Message> = Row::new().spacing(BOTON_GAP).height(BOTON_H);
        for b in d.botones {
            botones = botones.push(boton_del_plugin(&aviso.id, b));
        }
        let botones = botones
            .push(space::horizontal())
            .push(ir(&aviso.id, d.lang));
        c = c.push(
            container(botones)
                .padding(Padding::from([0.0, PAD]).top(BOTONES_TOP))
                .height(BOTONES_TOP + BOTON_H),
        );
    }
    c.push(space().height(PIE))
}

/// El fondo y el borde de un aviso y de «+N»: los del tablero, sin su sombra, que la orilla de la ventana cortaría.
fn placa_estilo() -> container::Style {
    container::Style {
        background: Some(look::alzado().into()),
        border: Border {
            color: look::filo(),
            width: BORDE,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

/// «+N terminó», a la derecha: despliega la pila.
fn mas<'a>(n: usize, clase: Clase, lang: &str) -> Element<'a, Message> {
    let letrero = text(mas_texto(n, clase, lang))
        .font(UI_FONT)
        .size(DATO)
        .line_height(LineHeight::Absolute(DATO.into()))
        .wrapping(Wrapping::None)
        .color(look::suave());
    let boton = button(letrero)
        .padding(Padding::from([MAS_Y, MAS_X]))
        .height(MAS_H)
        .on_press(Message::EnAviso(Toque::Desplegar))
        .style(|_, _| {
            let placa = placa_estilo();
            button::Style {
                background: placa.background,
                border: placa.border,
                ..button::Style::default()
            }
        });
    row![space::horizontal(), boton]
        .width(ANCHO)
        .height(MAS_H)
        .align_y(Center)
        .into()
}

impl App {
    /// Lo que mide una celda de la letra de la terminal a `DETALLE`: con ella se parte el detalle y se mide la pila.
    pub(crate) fn celda_de_avisos(&self) -> f32 {
        crate::font::advance(&self.family, DETALLE)
    }

    /// «donde» de `aviso`: el proyecto de la pestaña de su panel y el plan de su tarjeta, si el panel sigue abierto.
    fn donde_de(&self, aviso: &Aviso) -> String {
        let panel = self.our_pane(&aviso.pane);
        let proyecto = panel
            .and_then(|id| self.tabs.iter().find(|t| t.root.leaves().contains(&id)))
            .map(|tab| self.proyectos.nombre(&tab.proyecto))
            .unwrap_or_default();
        let plan = panel
            .and_then(|id| self.planes.get(&id))
            .map(|(_, card)| card.name.as_str());
        donde(
            &proyecto,
            plan,
            &aviso.agente,
            aviso.desde,
            self.hora,
            self.lang,
        )
    }

    /// Lo que se dibuja en la ventana de la pila: las filas de la última vuelta, separadas por `SEPARACION`.
    pub(crate) fn vista_de_avisos(&self) -> Element<'_, Message> {
        let (letra, celda) = (
            crate::preview::grid_font(&self.family),
            self.celda_de_avisos(),
        );
        let mut pila = Column::new().spacing(SEPARACION).width(ANCHO);
        for fila in &self.avisos_filas {
            pila = pila.push(match fila {
                Fila::Aviso {
                    aviso,
                    botones,
                    queda,
                } => aviso_vista(&Datos {
                    aviso,
                    botones,
                    queda: *queda,
                    donde: self.donde_de(aviso),
                    grabado: self.avisos_grabados.de(&aviso.id),
                    letra,
                    celda,
                    advance: self.ui_advance,
                    lang: self.lang,
                }),
                Fila::Mas { n, clase } => mas(*n, *clase, self.lang),
            });
        }
        pila.into()
    }

    /// Manda `button` al plugin de los avisos.
    pub(crate) fn al_plugin_de_avisos(&self, button: ButtonId) {
        if let Some(plugin) = &self.avisos_de {
            let layer = AVISOS.to_owned();
            self.plugins
                .send_to(plugin, &ToPlugin::Clicked { layer, button });
        }
    }

    /// Lo que se hizo en un aviso (`Message::EnAviso`). Todo clic espera el candado (`Pila::quieto`): uno en el aviso
    /// que acaba de llegar o de moverse bajo el puntero no hace nada.
    pub(crate) fn en_aviso(&mut self, toque: Toque) -> Task<Message> {
        let now = self.now;
        match toque {
            Toque::Boton(id, button) => {
                if let Some(button) = self.avisos.clic(&id, &button, now) {
                    self.al_plugin_de_avisos(button);
                }
            }
            Toque::Ir(id) if self.avisos.quieto(&id, now) => return self.ir_al_aviso(&id),
            Toque::Esconder(id) if self.avisos.quieto(&id, now) => self.avisos.esconder(&id),
            Toque::Cerrar(id) if self.avisos.quieto(&id, now) => self.avisos.cerrar(&id),
            Toque::Desplegar if self.avisos.mas_quieto(now) => self.avisos.desplegar(),
            Toque::Ir(_) | Toque::Esconder(_) | Toque::Cerrar(_) | Toque::Desplegar => {}
        }
        Task::none()
    }

    /// Lo que pide Kandy. No es un clic bajo el puntero: no espera el candado.
    pub(crate) fn en_kandy(&mut self, pide: Pide) -> Task<Message> {
        match pide {
            Pide::Estado => {
                let estado = kandy::estado(self.avisos.esperan());
                kandy::anunciar(estado);
                self.kandy_dicho = Some(estado);
                Task::none()
            }
            Pide::Ir => {
                let Some(aviso) = self.avisos.primero_que_espera() else {
                    return Task::none();
                };
                let (pane, soltar) = (aviso.pane.clone(), aviso.soltar.clone());
                self.llevar_al_panel(&pane, soltar)
            }
        }
    }

    /// Le dice a Kandy cuántos esperan y el tono, si cambió desde la última vez.
    pub(crate) fn anunciar_a_kandy(&mut self) {
        let estado = kandy::estado(self.avisos.esperan());
        if self.kandy_dicho != Some(estado) {
            kandy::anunciar(estado);
            self.kandy_dicho = Some(estado);
        }
    }

    /// «Ir ›» o un clic en el cuerpo, ya pasado el candado.
    fn ir_al_aviso(&mut self, id: &str) -> Task<Message> {
        let Some(aviso) = self.avisos_filas.iter().find_map(|f| match f {
            Fila::Aviso { aviso, .. } if aviso.id == id => Some(aviso.clone()),
            _ => None,
        }) else {
            return Task::none();
        };
        let soltar = aviso
            .soltar
            .as_ref()
            .and_then(|soltar| self.avisos.clic(id, soltar, self.now));
        self.llevar_al_panel(&aviso.pane, soltar)
    }

    /// Suelta la pregunta a la terminal con `soltar`, si lo hay, va al panel y trae Tsuba al frente, con la ventana
    /// principal enfocada.
    fn llevar_al_panel(&mut self, pane: &str, soltar: Option<ButtonId>) -> Task<Message> {
        if let Some(button) = soltar {
            self.al_plugin_de_avisos(button);
        }
        self.ir_al_agente(pane);
        #[cfg(target_os = "macos")]
        super::nativa::traer_al_frente();
        self.window_id.map_or_else(Task::none, window::gain_focus)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    use tsuba_plugin::Clase;

    use super::*;
    use crate::tab_life::tests::with_tabs;

    fn permiso(detalle: &str) -> Aviso {
        Aviso {
            id: "4127-3:permiso:1797001380".into(),
            pane: "4127-3".into(),
            clase: Clase::Permiso,
            titulo: "Correr las pruebas".into(),
            detalle: vec![detalle.into()],
            cambio: None,
            nota: None,
            agente: "claude".into(),
            desde: 1797001380,
            botones: Vec::new(),
            soltar: None,
        }
    }

    #[test]
    fn donde_says_project_plan_and_when() {
        let ahora = UNIX_EPOCH + Duration::from_secs(1797001380);
        let hace_3 = 1797001380 - 3 * 60 - 5;
        assert_eq!(
            donde(
                "kiosko-api",
                Some("Corte de caja"),
                "claude",
                hace_3,
                ahora,
                "es"
            ),
            "kiosko-api · Corte de caja · hace 3 min"
        );
        assert_eq!(
            donde(
                "kiosko-api",
                Some("Corte de caja"),
                "claude",
                hace_3,
                ahora,
                "en"
            ),
            "kiosko-api · Corte de caja · 3 min ago"
        );
        // Sin plan: Codex se nombra, Claude no.
        assert_eq!(
            donde("kiosko-api", None, "codex", 1797001380 - 20, ahora, "es"),
            "kiosko-api · Codex · ahora"
        );
        assert_eq!(
            donde("kiosko-api", None, "claude", 1797001380 - 20, ahora, "es"),
            "kiosko-api · ahora"
        );
        assert_eq!(
            donde("kiosko-api", None, "claude", 1797001380, ahora, "en"),
            "kiosko-api · now"
        );
    }

    #[test]
    fn a_long_command_does_not_fit() {
        // Lo que deja el grabado, 232 px, a 7.5 por celda son 30 celdas por renglón, 90 en tres: con `› `, caben 88
        // letras.
        assert_eq!(columnas(7.5, Clase::Permiso), 30);
        assert!(cabe(&permiso(&"x".repeat(40)), 7.5));
        assert!(cabe(&permiso(&"x".repeat(88)), 7.5));
        assert!(!cabe(&permiso(&"x".repeat(89)), 7.5));
        assert!(!cabe(&permiso(&"x".repeat(140)), 7.5));
        // Cada línea del detalle empieza renglón: cuatro cortas no caben.
        let mut cuatro = permiso("cd kiosko-api");
        cuatro
            .detalle
            .extend(["git add .".into(), "git commit".into(), "git push".into()]);
        assert!(!cabe(&cuatro, 7.5));
        cuatro.detalle.pop();
        assert!(cabe(&cuatro, 7.5));
        // El cambio va al final del primer renglón, y cuenta.
        let mut ruta = permiso(&"x".repeat(86));
        assert!(cabe(&ruta, 7.5));
        ruta.cambio = Some((14, 3));
        assert!(!cabe(&ruta, 7.5));
    }

    #[test]
    fn the_engravings_take_turns() {
        let aviso = |n: u64| Fila::Aviso {
            aviso: Box::new(Aviso {
                id: format!("4127-{n}:permiso:{n}"),
                ..permiso("ls")
            }),
            botones: Vec::new(),
            queda: None,
        };
        // A esta hora, el primero es el kabuto.
        let hora = UNIX_EPOCH + Duration::from_secs(3 * 600_000_000);
        let mut turnos = Turnos::default();
        turnos.repartir(&[aviso(1), aviso(2), aviso(3)], hora);
        let de = |t: &Turnos, n: u64| t.de(&format!("4127-{n}:permiso:{n}"));
        assert_eq!(
            [de(&turnos, 1), de(&turnos, 2), de(&turnos, 3)],
            [Grabado::Kabuto, Grabado::Estoico, Grabado::Hoplita]
        );
        // El que ya tiene el suyo lo conserva; el siguiente nuevo vuelve a empezar, aunque la hora sea otra.
        turnos.repartir(&[aviso(2), aviso(4)], hora + Duration::from_secs(1));
        assert_eq!(de(&turnos, 2), Grabado::Estoico);
        assert_eq!(de(&turnos, 4), Grabado::Kabuto);
        // A otra hora, el primero es otro, y los demás le siguen en el mismo orden.
        let mut otros = Turnos::default();
        otros.repartir(&[aviso(1), aviso(2)], hora + Duration::from_secs(1));
        assert_eq!(
            [de(&otros, 1), de(&otros, 2)],
            [Grabado::Estoico, Grabado::Hoplita]
        );
    }

    fn boton(texto: &str, id: &str, aprueba: bool, relleno: bool) -> BotonAviso {
        BotonAviso {
            texto: texto.into(),
            id: id.into(),
            aprueba,
            relleno,
        }
    }

    /// Los avisos del boceto, en el panel `pane`: un permiso, una pregunta y un Terminó.
    fn del_boceto(pane: &str) -> [Aviso; 3] {
        let vacio = Aviso {
            pane: pane.into(),
            ..permiso("")
        };
        let permiso = Aviso {
            id: format!("{pane}:permiso:1797001380"),
            titulo: "Correr las pruebas de kiosko-api".into(),
            cambio: None,
            botones: vec![
                boton("Sí", "permiso:si:1797001380", true, true),
                boton("Siempre", "permiso:siempre:1797001380", true, false),
                boton("No", "permiso:no:1797001380", false, false),
            ],
            detalle: vec!["cargo test -p kiosko-api --no-fail-fast".into()],
            ..vacio.clone()
        };
        let pregunta = Aviso {
            id: format!("{pane}:pregunta:1797001200"),
            clase: Clase::Pregunta,
            titulo: "¿El corte lleva las propinas?".into(),
            detalle: Vec::new(),
            desde: 1797001200,
            botones: vec![
                boton("Aparte", "pregunta:0:1797001200", false, false),
                boton("Dentro", "pregunta:1:1797001200", false, false),
                boton("No", "pregunta:2:1797001200", false, false),
            ],
            soltar: Some("pregunta:soltar:1797001200".into()),
            ..vacio.clone()
        };
        let termino = Aviso {
            id: format!("{pane}:termino:1797001370"),
            clase: Clase::Termino,
            titulo: "Corte de caja".into(),
            detalle: Vec::new(),
            nota: Some("Revisión limpia · 312 pruebas bien".into()),
            desde: 1797001370,
            ..vacio
        };
        [permiso, pregunta, termino]
    }

    /// Lo que mide `e` a lo más `ANCHO` de ancho.
    fn medido(e: Element<'_, Message>) -> Size {
        medido_en(e, ANCHO)
    }

    /// Lo que mide `e` a lo más `ancho` de ancho.
    fn medido_en(mut e: Element<'_, Message>, ancho: f32) -> Size {
        let renderer = crate::header::tests::headless();
        let mut tree = Tree::new(e.as_widget());
        let limites = Limits::new(Size::ZERO, Size::new(ancho, 10_000.0));
        e.as_widget_mut()
            .layout(&mut tree, &renderer, &limites)
            .size()
    }

    /// Una pregunta de `pane` con las opciones `opciones`, la `n`-ésima de la pila.
    fn con_opciones(pane: &str, n: u64, opciones: &[&str]) -> Aviso {
        let [_, pregunta, _] = del_boceto(pane);
        Aviso {
            id: format!("{pane}:pregunta:{n}"),
            desde: n,
            botones: opciones
                .iter()
                .enumerate()
                .map(|(i, o)| boton(o, &format!("pregunta:{i}:{n}"), false, false))
                .collect(),
            soltar: Some(format!("pregunta:soltar:{n}")),
            ..pregunta
        }
    }

    #[test]
    fn the_options_that_do_not_fit_leave_only_go() {
        crate::palette::tests::space_mono();
        let app = with_tabs(&["a"], 0);
        let pane = app.pane_ref(100);
        let largas = con_opciones(
            &pane,
            1797001100,
            &["Corte por turno", "Corte por cajas", "Corte de semana"],
        );
        let cortas = con_opciones(&pane, 1797001200, &["Aparte", "Dentro", "No"]);
        let (celda, advance) = (7.5, app.ui_advance);
        let t0 = Instant::now();
        let mut pila = crate::avisos::Pila::default();
        pila.poner(vec![largas.clone(), cortas.clone()], t0);
        let filas = pila.filas(
            &crate::avisos::Mirando::default(),
            |a| cabe_en_la_fila(a, celda, advance),
            t0,
        );
        let botones: Vec<Vec<&str>> = filas
            .iter()
            .map(|f| match f {
                Fila::Aviso { botones, .. } => botones.iter().map(|b| b.texto.as_str()).collect(),
                Fila::Mas { .. } => Vec::new(),
            })
            .collect();
        // Las largas no caben con «Ir ›»: solo va «Ir ›». Las cortas, todas.
        assert_eq!(botones, [vec![], vec!["Aparte", "Dentro", "No"]]);
        let luego = t0 + crate::avisos::GUARDA;
        assert_eq!(pila.clic(&largas.id, "pregunta:0:1797001100", luego), None);
        assert!(
            pila.clic(&cortas.id, "pregunta:0:1797001200", luego)
                .is_some()
        );
        // «Ir ›» todavía suelta la pregunta a la terminal.
        assert!(
            pila.clic(&largas.id, "pregunta:soltar:1797001100", luego)
                .is_some()
        );
        // La cuenta es la del dibujo: los botones y «Ir ›» en un renglón, con el hueco que empuja «Ir ›» a la derecha.
        for aviso in [&largas, &cortas] {
            let mut renglon: Row<'_, Message> = Row::new().spacing(BOTON_GAP);
            for b in &aviso.botones {
                renglon = renglon.push(boton_del_plugin(&aviso.id, b));
            }
            let ancho = medido_en(renglon.push(ir(&aviso.id, "es")).into(), 10_000.0).width;
            assert_eq!(
                caben_los_botones(aviso.botones.iter(), advance),
                ancho + BOTON_GAP <= ADENTRO,
                "{} mide {ancho}",
                aviso.id
            );
        }
    }

    #[test]
    fn what_is_drawn_measures_what_the_window_asks_for() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let mut app = with_tabs(&["a"], 0);
        let [mut permiso, pregunta, mut termino] = del_boceto(&app.pane_ref(100));
        // Un detalle de más de tres renglones se corta en tres; la nota, en dos.
        permiso.detalle.push("x".repeat(300));
        permiso.cambio = Some((14, 3));
        termino.nota = Some("y".repeat(300));
        let celda = 7.5;
        // Una pregunta cuyas opciones no caben: solo con «Ir ›», mide lo mismo.
        let solo_ir = Fila::Aviso {
            aviso: Box::new(Aviso {
                id: format!("{}:solo-ir", pregunta.id),
                ..pregunta.clone()
            }),
            botones: Vec::new(),
            queda: None,
        };
        let filas: Vec<Fila> = [permiso, pregunta, termino]
            .into_iter()
            .map(|aviso| Fila::Aviso {
                botones: aviso.botones.clone(),
                queda: (aviso.clase == Clase::Termino).then_some(0.6),
                aviso: Box::new(aviso),
            })
            .chain([solo_ir])
            .chain([Fila::Mas {
                n: 2,
                clase: Clase::Pregunta,
            }])
            .collect();
        for fila in &filas {
            let Fila::Aviso {
                aviso,
                botones,
                queda,
            } = fila
            else {
                continue;
            };
            let d = Datos {
                aviso,
                botones,
                queda: *queda,
                donde: "kiosko-api · ahora".into(),
                grabado: Grabado::Kabuto,
                letra: UI_FONT,
                celda,
                advance: app.ui_advance,
                lang: "es",
            };
            // Lo de adentro mide lo que la placa, y la placa lo que dice `alto`.
            let h = alto(fila, celda);
            assert_eq!(
                medido(cuerpo(&d).into()).height,
                h - 2.0 * BORDE,
                "{}",
                aviso.id
            );
            assert_eq!(medido(aviso_vista(&d)).height, h, "{}", aviso.id);
        }
        assert_eq!(medido(mas(2, Clase::Pregunta, "es")).height, MAS_H);
        // La pila entera, con lo que la separa, es lo que pide la ventana.
        app.avisos_filas = filas;
        let pila = app.vista_de_avisos();
        let pide = super::super::ventana::alto_de_la_pila(&app.avisos_filas, app.celda_de_avisos());
        assert_eq!(medido(pila).height, pide);
    }

    #[test]
    fn the_engraving_is_whole_and_the_text_stops_before_it() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [permiso, pregunta, termino] = del_boceto(&app.pane_ref(100));
        let largo = "Correr las pruebas de kiosko-api y luego las de la caja".to_owned();
        let corto = Aviso {
            titulo: largo.clone(),
            nota: None,
            ..termino.clone()
        };
        let con_nota = Aviso {
            titulo: largo.clone(),
            nota: Some("y".repeat(300)),
            ..termino
        };
        let pregunta = Aviso {
            titulo: largo.clone(),
            ..pregunta
        };
        let permiso = Aviso {
            titulo: largo,
            detalle: vec!["x".repeat(300)],
            ..permiso
        };
        let (celda, advance) = (7.5, app.ui_advance);
        let donde = "kiosko-api · Corte de caja de la semana entera · hace 3 min";
        for aviso in [&corto, &con_nota, &pregunta, &permiso] {
            let h = alto_del_aviso(aviso, celda);
            let dentro = Size::new(ANCHO - 2.0 * BORDE, h - 2.0 * BORDE);
            let ancho = texto(aviso.clase);
            for g in ROTAN {
                let lugar = lugar_del_grabado(g, aviso.clase);
                let quien = format!("{} con {g:?}: {lugar:?} en {dentro:?}", aviso.id);
                // Entero: ni arriba ni abajo se sale de la placa, y va a la derecha.
                assert!(lugar.y >= 0.0, "{quien}");
                assert!(lugar.y + lugar.height <= dentro.height, "{quien}");
                assert_eq!(
                    lugar.x + lugar.width,
                    dentro.width - ARTE_DERECHA,
                    "{quien}"
                );
                // El texto acaba antes de que empiece.
                assert!(PAD + ancho <= lugar.x, "{quien}: el texto mide {ancho}");
            }
            // Lo que se escribe cabe en ese ancho: el título y «donde» cortados, el detalle y la nota partidos.
            let titulo = cortado(&aviso.titulo, TITULO, ancho);
            assert!(titulo.ends_with('…'), "{titulo}");
            assert!(
                crate::font::ancho(&titulo, DISPLAY_FONT, TITULO) <= ancho,
                "{titulo}"
            );
            assert!(text_width(cells(&cortar(donde, advance, ancho)), advance) <= ancho);
            let cols = columnas(celda, aviso.clase);
            for r in con_tope(renglones(aviso, celda), RENGLONES, cols) {
                assert!(text_width(cells(&r), celda) <= ancho, "{r}");
            }
            for r in notas(aviso, celda) {
                assert!(
                    text_width(cells(&r), celda * NOTA / DETALLE) <= ancho,
                    "{r}"
                );
            }
        }
        // Donde no hay más que lo fijo, el grabado toma todo el alto de la placa: el más grande que cabe entero.
        for aviso in [&corto, &pregunta] {
            let dentro = alto_del_aviso(aviso, celda) - 2.0 * BORDE;
            assert_eq!(
                lugar_del_grabado(Grabado::Estoico, aviso.clase).height,
                dentro,
                "{}",
                aviso.id
            );
        }
    }

    #[test]
    fn the_rows_read_like_the_mockup() {
        let app = with_tabs(&["a"], 0);
        let [permiso, pregunta, termino] = del_boceto(&app.pane_ref(100));
        assert_eq!(rotulo(permiso.clase).0, '許');
        assert_eq!(rotulo(pregunta.clase).0, '問');
        assert_eq!(rotulo(termino.clase).0, '了');
        assert_eq!(t("es", rotulo(termino.clase).1), "TERMINÓ");
        assert_eq!(mas_texto(1, Clase::Termino, "es"), "+1 terminó");
        assert_eq!(mas_texto(2, Clase::Termino, "es"), "+2 terminaron");
        assert_eq!(mas_texto(3, Clase::Pregunta, "en"), "+3 questions");
        assert_eq!(mas_texto(1, Clase::Permiso, "en"), "+1 permission");
        // El cambio va al final del primer renglón, tras `› `.
        let ruta = Aviso {
            detalle: vec!["src/corte/caja.rs".into()],
            cambio: Some((14, 3)),
            ..permiso
        };
        assert_eq!(renglones(&ruta, 7.5), ["› src/corte/caja.rs  +14 −3"]);
        // Lo que no cabe se corta en el tercero con «…».
        let largo = renglones(
            &Aviso {
                detalle: vec!["x".repeat(200)],
                ..ruta
            },
            7.5,
        );
        let cortados = con_tope(largo, RENGLONES, 30);
        assert_eq!(cortados.len(), 3);
        assert_eq!(cortados[2], format!("{}…", "x".repeat(29)));
    }

    #[test]
    fn donde_takes_the_project_of_the_tab_and_the_plan_of_the_pane() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.pane_ref(100);
        let [permiso, ..] = del_boceto(&pane);
        let proyecto = app.proyectos.nombre(&app.tabs[0].proyecto);
        let ahora = format!("{proyecto} · {}", t(app.lang, "ahora"));
        app.hora = UNIX_EPOCH + Duration::from_secs(permiso.desde);
        assert_eq!(app.donde_de(&permiso), ahora);
        // Un panel que ya no está no dice de qué proyecto era.
        let fuera = Aviso {
            pane: app.pane_ref(999),
            ..permiso.clone()
        };
        assert_eq!(app.donde_de(&fuera), t(app.lang, "ahora"));
    }

    /// Lo que pasa por la ventana de la pila: solo se abre en la Mac (`App::avisos_activos`).
    #[cfg(target_os = "macos")]
    mod en_la_ventana {
        use std::time::Duration;

        use iced_runtime::Action as Hace;
        use iced_runtime::window::Action as Accion;
        use tsuba_plugin::{Clase, FromPlugin};

        use super::*;
        use crate::ajustes::tests::{acciones, mandado};
        use crate::avisos::GUARDA;

        /// Los `Clicked` de los avisos que recibió cada plugin.
        fn clics(app: &App) -> Vec<String> {
            mandado(app)
                .into_iter()
                .filter_map(|(_, m)| match m {
                    ToPlugin::Clicked { layer, button } if layer == AVISOS => Some(button),
                    _ => None,
                })
                .collect()
        }

        /// Pone `avisos` como los manda el plugin; devuelve el instante de antes y el de después, entre los que
        /// apareció cada uno.
        fn poner(app: &mut App, avisos: Vec<Aviso>) -> (Instant, Instant) {
            let antes = Instant::now();
            let _ = app.update(Message::Plugin(
                "agentes".into(),
                FromPlugin::Avisos { avisos },
            ));
            (antes, Instant::now())
        }

        /// `toque` en el instante `at`, y la pila como queda después.
        fn tocar(app: &mut App, toque: Toque, at: Instant) -> Vec<Hace<Message>> {
            app.now = at;
            let hechas = acciones(app.en_aviso(toque));
            let _ = app.mover_avisos();
            hechas
        }

        /// Si `hechas` le da el foco a la ventana principal.
        fn enfoca(app: &App, hechas: &[Hace<Message>]) -> bool {
            let principal = app.window_id.expect("la principal");
            hechas
                .iter()
                .any(|a| matches!(a, Hace::Window(Accion::GainFocus(i)) if *i == principal))
        }

        const MS: Duration = Duration::from_millis(1);

        #[test]
        fn a_button_counts_only_after_the_guard() {
            let mut app = with_tabs(&["a"], 0);
            let _ = app.update(Message::Window(window::Event::Unfocused));
            let [permiso, ..] = del_boceto(&app.pane_ref(100));
            let id = permiso.id.clone();
            let (antes, despues) = poner(&mut app, vec![permiso]);
            let si = Toque::Boton(id.clone(), "permiso:si:1797001380".into());
            // Recién llegado: el clic no cuenta.
            tocar(&mut app, si.clone(), antes + GUARDA - MS);
            assert!(clics(&app).is_empty());
            tocar(&mut app, si, despues + GUARDA);
            assert_eq!(clics(&app), ["permiso:si:1797001380"]);
            // Uno que no es suyo, nunca.
            tocar(
                &mut app,
                Toque::Boton(id, "permiso:si:1".into()),
                despues + GUARDA,
            );
            assert_eq!(clics(&app).len(), 1);
        }

        #[test]
        fn go_lets_the_question_go_and_takes_you_to_its_pane() {
            let mut app = with_tabs(&["a", "b"], 0);
            let _ = app.update(Message::Window(window::Event::Unfocused));
            let [_, pregunta, _] = del_boceto(&app.pane_ref(101));
            let id = pregunta.id.clone();
            let (antes, despues) = poner(&mut app, vec![pregunta]);
            // Dentro del candado, «Ir ›» o el cuerpo no sueltan, no van al panel ni roban el foco.
            let hechas = tocar(&mut app, Toque::Ir(id.clone()), antes + GUARDA - MS);
            assert!(clics(&app).is_empty());
            assert_eq!(app.active, 0);
            assert!(!enfoca(&app, &hechas), "{hechas:?}");
            // A los 400 ms, las tres cosas.
            let hechas = tocar(&mut app, Toque::Ir(id), despues + GUARDA);
            assert_eq!(clics(&app), ["pregunta:soltar:1797001200"]);
            assert_eq!(app.active, 1);
            assert_eq!(app.tabs[1].focus, 101);
            assert!(enfoca(&app, &hechas), "{hechas:?}");
        }

        #[test]
        fn hide_close_and_unfold() {
            let mut app = with_tabs(&["a"], 0);
            let _ = app.update(Message::Window(window::Event::Unfocused));
            let pane = app.pane_ref(100);
            let [permiso, pregunta, termino] = del_boceto(&pane);
            let otro = Aviso {
                id: format!("{pane}:permiso:1797001390"),
                desde: 1797001390,
                ..permiso.clone()
            };
            let ids = [&permiso.id, &otro.id, &pregunta.id, &termino.id].map(|i| i.clone());
            let (antes, despues) = poner(&mut app, vec![permiso, otro, pregunta, termino]);
            let vistas = |app: &App| -> Vec<String> {
                app.avisos_filas
                    .iter()
                    .map(|f| match f {
                        Fila::Aviso { aviso, .. } => aviso.id.clone(),
                        Fila::Mas { n, .. } => format!("+{n}"),
                    })
                    .collect()
            };
            let doblada = [&ids[0], &ids[1], &ids[2], "+1"].map(String::from);
            assert_eq!(vistas(&app), doblada);
            // Dentro del candado, «+N», «–» y «×» no hacen nada.
            let pronto = antes + GUARDA - MS;
            tocar(&mut app, Toque::Desplegar, pronto);
            tocar(&mut app, Toque::Esconder(ids[0].clone()), pronto);
            tocar(&mut app, Toque::Cerrar(ids[2].clone()), pronto);
            assert_eq!(vistas(&app), doblada);
            // Ya quietos, sí.
            let t1 = despues + GUARDA;
            tocar(&mut app, Toque::Desplegar, t1);
            assert_eq!(vistas(&app), ids);
            // El que acaba de salir de «+N» vuelve a esperar el candado.
            tocar(&mut app, Toque::Cerrar(ids[3].clone()), t1);
            assert_eq!(vistas(&app), ids);
            let t2 = t1 + GUARDA;
            // El último primero: esconder el de arriba sube a los demás, y subir también los vuelve a guardar.
            tocar(&mut app, Toque::Cerrar(ids[3].clone()), t2);
            tocar(&mut app, Toque::Esconder(ids[0].clone()), t2);
            assert_eq!(vistas(&app), [&ids[1], &ids[2]].map(String::clone));
            // Escondido sigue esperando; cerrado, no.
            assert_eq!(app.avisos.esperan(), (3, Some(Clase::Permiso)));
        }

        #[test]
        fn kandy_goes_to_the_first_that_waits_without_the_guard() {
            use crate::avisos::kandy::Pide;

            let mut app = with_tabs(&["a", "b", "c"], 0);
            let _ = app.update(Message::Window(window::Event::Unfocused));
            let [_, pregunta, termino] = del_boceto(&app.pane_ref(101));
            let [permiso, ..] = del_boceto(&app.pane_ref(102));
            let permiso_id = permiso.id.clone();
            poner(&mut app, vec![termino.clone(), pregunta, permiso]);
            // Escondido sigue esperando, y el permiso va antes que la pregunta. Recién llegado: no espera el candado.
            app.avisos.esconder(&permiso_id);
            let hechas = acciones(app.update(Message::Kandy(Pide::Ir)));
            assert_eq!(app.active, 2);
            assert_eq!(app.tabs[2].focus, 102);
            assert!(enfoca(&app, &hechas), "{hechas:?}");
            // Cerrado, ya no espera: sigue la pregunta, que se suelta a la terminal.
            app.avisos.cerrar(&permiso_id);
            let hechas = acciones(app.update(Message::Kandy(Pide::Ir)));
            assert_eq!(clics(&app), ["pregunta:soltar:1797001200"]);
            assert_eq!(app.active, 1);
            assert_eq!(app.tabs[1].focus, 101);
            assert!(enfoca(&app, &hechas), "{hechas:?}");
            // Con solo un Terminó, nadie espera: no se va a ningún lado.
            poner(&mut app, vec![termino]);
            app.go_to(100);
            let hechas = acciones(app.update(Message::Kandy(Pide::Ir)));
            assert_eq!(app.active, 0);
            assert!(!enfoca(&app, &hechas), "{hechas:?}");
        }

        #[test]
        fn kandy_hears_only_changes_and_when_asked() {
            use crate::avisos::kandy::{Pide, anunciados};

            let mut app = with_tabs(&["a"], 0);
            let _ = app.update(Message::Window(window::Event::Unfocused));
            assert_eq!(anunciados(), [(0, "nada")]);
            let [permiso, pregunta, _] = del_boceto(&app.pane_ref(100));
            poner(&mut app, vec![pregunta.clone()]);
            poner(&mut app, vec![pregunta.clone(), permiso]);
            // Sin cambios, nada.
            let _ = app.update(Message::Expire);
            poner(&mut app, vec![pregunta]);
            // Si pregunta, aunque no haya cambiado.
            let _ = app.update(Message::Kandy(Pide::Estado));
            assert_eq!(
                anunciados(),
                [
                    (0, "nada"),
                    (1, "pregunta"),
                    (2, "permiso"),
                    (1, "pregunta"),
                    (1, "pregunta")
                ]
            );
        }
    }

    /// La pila del boceto (un permiso, una pregunta y «+1 terminó»), a 2x, en el tema de `TSUBA_TEMA` (sumi si no se
    /// dice): `TSUBA_AVISOS_PNG=pila-sumi.png cargo test -p tsuba paints_the_stack -- --ignored`. Con
    /// `TSUBA_AVISOS_CASO=termino` va también el Terminó; con `TSUBA_AVISOS_CASO=busto`, un Terminó corto, la pregunta
    /// y un permiso de detalle largo, cada uno con uno de los tres grabados.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_stack() {
        const ZOOM: u32 = 2;
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let out = std::env::var("TSUBA_AVISOS_PNG").expect("falta TSUBA_AVISOS_PNG");
        let nombre = std::env::var("TSUBA_TEMA").unwrap_or_else(|_| "sumi".into());
        let mut app = with_tabs(&["a", "b"], 0);
        let (_, tema) = crate::tema::tests::los_14()
            .into_iter()
            .find(|(n, _)| *n == nombre)
            .expect("no hay tal tema");
        app.cambiar_tema(tema);
        // El permiso, en un proyecto sin plan; la pregunta, en otro con el suyo.
        let repo = |nombre: &str| {
            crate::proyecto::ProyectoId::Repo(format!("/Users/ana/Sites/{nombre}").into())
        };
        app.tabs[0].proyecto = repo("estudio-ana");
        app.tabs[1].proyecto = repo("kiosko-api");
        let plan = tsuba_plugin::PlanCard {
            name: "Corte de caja".into(),
            ..crate::plan_vista::tests::plan_7()
        };
        app.planes.insert(101, ("agentes".into(), plan));
        let [permiso, pregunta, termino] = del_boceto(&app.pane_ref(100));
        let pregunta = Aviso {
            pane: app.pane_ref(101),
            ..pregunta
        };
        app.hora = UNIX_EPOCH + Duration::from_secs(permiso.desde + 20);
        let fila = |aviso: Aviso, queda| Fila::Aviso {
            botones: aviso.botones.clone(),
            aviso: Box::new(aviso),
            queda,
        };
        let caso = std::env::var("TSUBA_AVISOS_CASO");
        app.avisos_filas = vec![fila(permiso.clone(), None), fila(pregunta.clone(), None)];
        if caso.as_deref() == Ok("busto") {
            // Los de la Mac de Javier: un Terminó sin nota, el más bajo, con el kabuto; la pregunta con el estoico; y
            // un permiso con su detalle largo, con el hoplita.
            app.tabs[1].proyecto = repo("tsuba");
            app.planes.get_mut(&101).expect("su plan").1.name = "Busto y nacen en".into();
            let termino = Aviso {
                pane: app.pane_ref(101),
                titulo: "Busto y nacen en".into(),
                nota: None,
                ..termino
            };
            let permiso = Aviso {
                detalle: vec![
                    "cargo test --workspace --no-fail-fast -- --test-threads=1 avisos::vista"
                        .into(),
                ],
                ..permiso
            };
            app.avisos_filas = vec![
                fila(termino, Some(0.62)),
                fila(pregunta, None),
                fila(permiso, None),
            ];
        } else if caso.as_deref() == Ok("termino") {
            app.avisos_filas.push(fila(termino, Some(0.62)));
        } else {
            app.avisos_filas.push(Fila::Mas {
                n: 1,
                clase: Clase::Termino,
            });
        }
        app.avisos_grabados.repartir(&app.avisos_filas, UNIX_EPOCH);
        let alto = super::super::ventana::alto_de_la_pila(&app.avisos_filas, app.celda_de_avisos());
        let size = Size::new(ANCHO, alto.ceil());
        let vista = app.vista_de_avisos();
        let mut tree = Tree::new(vista.as_widget());
        let pixels =
            crate::header::tests::render_a(ZOOM, &iced::Theme::Dark, &mut tree, vista, size);
        let (w, h) = (size.width as u32 * ZOOM, size.height as u32 * ZOOM);
        let color = ::image::ExtendedColorType::Rgba8;
        ::image::save_buffer(out, &pixels, w, h, color).unwrap();
    }
}
