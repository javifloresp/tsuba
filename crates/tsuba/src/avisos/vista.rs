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
    Border, Bottom, Center, Color, Element, Fill, Font, Length, Padding, Point, Rectangle, Size,
    Task, mouse, window,
};
use tsuba_plugin::{AVISOS, Aviso, BotonAviso, ButtonId, Clase, ToPlugin};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::kandy::{self, Pide};
use super::ventana::{ANCHO, SEPARACION};
use super::{Cabe, Fila, sin_los_que_aprueban};
use crate::app::{App, Message};
use crate::dossier::{con_halo, con_halo_fuerte, con_halo_heredado, lamina_de, raya};
use crate::font::ancho as medido;
use crate::grabados::{Grabado, TODOS};
use crate::header::{cells, cortar, text_width};
use crate::idioma::t;
use crate::look::{self, DISPLAY_FONT, UI_FONT, UI_SIZE, fade};
use crate::panel_vista::cortado;
use crate::plan_vista::hace_en;
use crate::status::desde;
use crate::tinte::{Forma, Tenida};
use crate::tocable::{self, FLECHA_HUECO, Tocable};

// Las medidas del boceto (`.aviso`). Tres tamaños: 11.5 los datos, 12.5 las acciones y el detalle, 19 el título.

/// El borde y lo que va por dentro a los lados.
const BORDE: f32 = 1.0;
const PAD: f32 = 14.0;
/// El ancho de los textos: sin el borde ni los márgenes.
const ADENTRO: f32 = ANCHO - 2.0 * (BORDE + PAD);
/// La cabeza (`.cabeza`): lo de arriba y su renglón, el del control, que mide 24 px con 6 de margen negativo arriba y
/// abajo.
const CABEZA_TOP: f32 = 12.0;
const CABEZA_H: f32 = 12.0;
/// El control («–» o «×», `.ctl`, pieza 9): su caja, lo que se sale arriba y a la derecha, y su letra.
const CTL: f32 = 24.0;
const CTL_FUERA_Y: f32 = 6.0;
const CTL_FUERA_X: f32 = 6.0;
const CTL_LETRA: f32 = 12.5;
/// Los datos (`.rotulo`, `.donde`): su letra, de renglón igual, y lo de arriba de «donde».
const DATO: f32 = UI_SIZE;
const DONDE_TOP: f32 = 8.0;
/// El título (`h3`): lo de arriba, su letra y su renglón.
const TITULO_TOP: f32 = 6.0;
const TITULO: f32 = 19.0;
const TITULO_H: f32 = TITULO * 1.15;
/// El tope de renglones del título, salvo en un Terminó, que va en uno.
const TITULOS: usize = 2;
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
/// La flecha de «Ir ›», aparte de su texto: avanza encima (`tocable::ir`) y no se traduce.
const IR_FLECHA: &str = "›";
/// Lo de abajo del aviso.
const PIE: f32 = 14.0;
/// La línea de lo que le queda a un Terminó (`.tiempo`).
const TIEMPO_H: f32 = 2.0;
/// «+N» (`.mas`): lo de arriba y abajo, lo de los lados, y su alto con el borde.
const MAS_Y: f32 = 6.0;
const MAS_X: f32 = 10.0;
const MAS_H: f32 = DATO + 2.0 * (MAS_Y + BORDE);
/// El grabado (`.arte`): su alto, lo que lo separa del borde derecho, lo que se sale por arriba y su opacidad.
const ARTE_H: f32 = 190.0;
const ARTE_DERECHA: f32 = 28.0;
const ARTE_TOP: f32 = -8.0;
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

/// Cuántas celdas de `celda` px caben a lo ancho, al menos una.
fn columnas(celda: f32) -> usize {
    ((ADENTRO / celda).floor() as usize).max(1)
}

/// Todos los renglones del detalle de `aviso`, con `› ` delante y el cambio («+14 −3») al final de su primera línea,
/// con celdas de `celda` px. Cada línea del detalle empieza renglón.
fn renglones(aviso: &Aviso, celda: f32) -> Vec<String> {
    let cols = columnas(celda);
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
    let cols = columnas(celda * NOTA / DETALLE);
    con_tope(partir(nota, cols), NOTAS, cols)
}

/// Si el detalle de `aviso` cabe entero en `RENGLONES` renglones, con celdas de la letra de la terminal de `celda` px
/// a `DETALLE`. Depende solo del aviso y de la letra: el alto de su fila no cambia mientras sea el mismo.
pub(crate) fn cabe(aviso: &Aviso, celda: f32) -> bool {
    renglones(aviso, celda).len() <= RENGLONES
}

/// Si `botones` y «Ir ›» caben en un renglón de `ADENTRO`, como se dibujan: cada uno con su texto a `BOTON` y
/// `BOTON_X` a los lados, «Ir ›» con `IR_X` y `FLECHA_HUECO` entre «Ir» y «›», y `BOTON_GAP` entre cada uno y el hueco
/// que empuja «Ir ›» a la derecha. `advance` es lo que mide una celda de Space Mono a `UI_SIZE` (`App::ui_advance`).
/// «Ir» se mide con el más largo de sus dos idiomas: así no depende del idioma.
fn caben_los_botones<'a>(botones: impl Iterator<Item = &'a BotonAviso>, advance: f32) -> bool {
    let a = advance * BOTON / UI_SIZE;
    let ir = cells(t("es", "ir")).max(cells(t("en", "ir")));
    let ir = text_width(ir, a) + FLECHA_HUECO + text_width(cells(IR_FLECHA), a);
    let (mut ancho, mut n) = (ir + 2.0 * IR_X, 0);
    for b in botones {
        ancho += text_width(cells(&b.texto), a) + 2.0 * BOTON_X;
        n += 1;
    }
    // Entre los botones, el hueco e «Ir ›».
    n == 0 || ancho + (n + 1) as f32 * BOTON_GAP <= ADENTRO
}

/// Lo que cabe de `aviso` en su fila (`Pila::filas`): el detalle, con celdas de la letra de la terminal de `celda` px
/// a `DETALLE` (`cabe`), y los botones que quedan con «Ir ›», con celdas de Space Mono de `advance` px a `UI_SIZE`.
/// Si los botones no caben, las opciones de una pregunta van en lista y los demás avisos solo traen «Ir ›».
pub(crate) fn cabe_en_la_fila(aviso: &Aviso, celda: f32, advance: f32) -> Cabe {
    let detalle = cabe(aviso, celda);
    let caben = caben_los_botones(sin_los_que_aprueban(aviso, detalle), advance);
    let lista = !caben && aviso.clase == Clase::Pregunta;
    Cabe {
        detalle,
        botones: caben || lista,
        lista,
    }
}

/// Lo que mide la fila `fila`, con celdas de la letra de la terminal de `celda` px a `DETALLE`.
pub(crate) fn alto(fila: &Fila, celda: f32) -> f32 {
    match fila {
        Fila::Aviso {
            aviso,
            botones,
            lista,
            ..
        } => alto_del_aviso(aviso, celda, renglones_de_botones(*lista, botones.len())),
        Fila::Mas { .. } => MAS_H,
    }
}

/// Cuántos renglones de botones lleva un aviso: uno por botón en lista, y si no, uno.
fn renglones_de_botones(lista: bool, botones: usize) -> usize {
    if lista { botones.max(1) } else { 1 }
}

/// Lo ancho de cada opción en lista: hasta donde empieza «Ir ›» en `lang`, medido como se dibuja, con `BOTON_GAP`
/// entre los dos. Pasa sobre lo desvanecido del grabado, como el texto.
fn ancho_en_lista(lang: &str) -> f32 {
    let ir =
        medido(t(lang, "ir"), UI_FONT, BOTON) + FLECHA_HUECO + medido(IR_FLECHA, UI_FONT, BOTON);
    ADENTRO - (ir + 2.0 * IR_X) - BOTON_GAP
}

/// Lo que dice cada opción en lista del aviso de `d`, como la dibuja `cuerpo`: de `ancho_en_lista`, cortada con «…» si
/// no cabe.
fn textos_en_lista(d: &Datos<'_>) -> Vec<String> {
    let (a, ancho) = (d.advance * BOTON / UI_SIZE, ancho_en_lista(d.lang));
    d.botones
        .iter()
        .map(|b| cortar(&b.texto, a, ancho - 2.0 * BOTON_X))
        .collect()
}

/// Los renglones del título de `aviso`, en Fraunces a `TITULO` y de `ADENTRO`, con cada salto de línea como un espacio:
/// el de un Terminó, en uno; los demás, en `TITULOS` a lo más, partido entre palabras. Una palabra que no cabe sola
/// (una URL, una ruta) llena lo que queda del renglón y sigue en el siguiente. Lo que no cabe se corta con «…» al final
/// del último. Siempre hay uno, aunque sea vacío.
fn renglones_del_titulo(aviso: &Aviso) -> Vec<String> {
    if aviso.clase == Clase::Termino {
        return vec![cortado(
            &aviso.titulo.replace(['\n', '\r'], " "),
            TITULO,
            ADENTRO,
        )];
    }
    let titulo = aviso
        .titulo
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let cabe = |t: &str| medido(t, DISPLAY_FONT, TITULO) <= ADENTRO;
    if cabe(&titulo) {
        return vec![titulo];
    }
    let mut renglones = vec![String::new()];
    for palabra in titulo.split(' ') {
        let mut resto = palabra;
        while !resto.is_empty() {
            let ultimo = renglones.len() == TITULOS;
            let r = renglones.last_mut().expect("hay uno");
            let con = |p: &str| {
                if r.is_empty() {
                    p.to_owned()
                } else {
                    format!("{r} {p}")
                }
            };
            let junto = con(resto);
            if ultimo || cabe(&junto) {
                *r = junto;
                break;
            }
            if !r.is_empty() && cabe(resto) {
                renglones.push(resto.to_owned());
                break;
            }
            // No cabe ni sola: sus primeras letras llenan lo que queda, por bisección (el ancho crece con cada
            // cluster), y al menos una en un renglón vacío.
            let fines: Vec<usize> = resto
                .grapheme_indices(true)
                .map(|(at, g)| at + g.len())
                .collect();
            let hasta = |n: usize| n.checked_sub(1).map_or(0, |i| fines[i]);
            let (mut bajo, mut alto) = (0, fines.len());
            while bajo < alto {
                let n = (bajo + alto).div_ceil(2);
                if cabe(&con(&resto[..hasta(n)])) {
                    bajo = n;
                } else {
                    alto = n - 1;
                }
            }
            let corte = hasta(if r.is_empty() { bajo.max(1) } else { bajo });
            if corte > 0 {
                *r = con(&resto[..corte]);
            }
            renglones.push(String::new());
            resto = &resto[corte..];
        }
    }
    // Este corte no deja espacio antes de «…» cuando cae tras una palabra.
    renglones
        .iter()
        .map(|r| crate::font::cortado(r, DISPLAY_FONT, TITULO, ADENTRO))
        .collect()
}

/// Lo que miden `n` renglones de botones, uno sobre otro.
fn alto_de_botones(n: usize) -> f32 {
    n as f32 * BOTON_H + n.saturating_sub(1) as f32 * BOTON_GAP
}

/// Lo de arriba de todo aviso, con el borde: la cabeza, «donde» y el título de un renglón; uno de más crece
/// `TITULO_H` (`sin_frase`).
const ARRIBA: f32 = 2.0 * BORDE + CABEZA_TOP + CABEZA_H + DONDE_TOP + DATO + TITULO_TOP + TITULO_H;
/// Lo menos que mide un Terminó: lo que una pregunta sin detalle, para que su grabado se vea como en ella. Su texto
/// va centrado en lo que mide (`relleno_del_termino`).
const TERMINO_MIN: f32 = ARRIBA + BOTONES_TOP + BOTON_H + PIE;

/// Lo que mide `aviso` con `botones` renglones de botones (`renglones_de_botones`): «Ir ›» siempre va, así que hay
/// al menos uno.
fn alto_del_aviso(aviso: &Aviso, celda: f32, botones: usize) -> f32 {
    let h = alto_justo(aviso, celda, botones);
    if aviso.clase == Clase::Termino {
        h.max(TERMINO_MIN)
    } else {
        h
    }
}

/// Lo que se le pone arriba y abajo al texto de un Terminó que crece hasta `TERMINO_MIN`: lo que lo deja centrado, con
/// lo mismo del rótulo al borde de arriba que de su último renglón al de abajo. Entre los dos suman lo que crece. Lo
/// de arriba lo baja también el control, que va en el renglón del rótulo.
fn relleno_del_termino(aviso: &Aviso, celda: f32) -> (f32, f32) {
    // Solo un Terminó crece: así los demás no miden su título de más.
    if aviso.clase != Clase::Termino {
        return (0.0, 0.0);
    }
    let sobra = alto_del_aviso(aviso, celda, 1) - alto_justo(aviso, celda, 1);
    let arriba = ((PIE + sobra - CABEZA_TOP) / 2.0).clamp(0.0, sobra.max(0.0));
    (arriba, sobra.max(0.0) - arriba)
}

/// Lo que mide lo que lleva `aviso`, sin el mínimo de un Terminó.
fn alto_justo(aviso: &Aviso, celda: f32, botones: usize) -> f32 {
    let h = sin_frase(aviso, celda, botones);
    if lleva_frase(aviso, celda) {
        h + NOTA_TOP + NOTA_H
    } else {
        h
    }
}

/// Si `aviso` lleva frase (`frase`): un Terminó sin nota que crece, en el que cabe sin crecer más.
fn lleva_frase(aviso: &Aviso, celda: f32) -> bool {
    aviso.clase == Clase::Termino
        && notas(aviso, celda).is_empty()
        && sin_frase(aviso, celda, 1) + NOTA_TOP + NOTA_H <= TERMINO_MIN
}

/// Lo que mide lo que lleva `aviso`, sin el mínimo de un Terminó ni su frase.
fn sin_frase(aviso: &Aviso, celda: f32, botones: usize) -> f32 {
    let mut h = ARRIBA + (renglones_del_titulo(aviso).len() - 1) as f32 * TITULO_H;
    let detalle = renglones(aviso, celda).len().min(RENGLONES);
    if detalle > 0 {
        h += DETALLE_TOP + detalle as f32 * DETALLE_H;
    }
    if aviso.clase == Clase::Termino {
        let nota = notas(aviso, celda).len();
        if nota > 0 {
            h += NOTA_TOP + nota as f32 * NOTA_H;
        }
        return h + PIE;
    }
    h + BOTONES_TOP + alto_de_botones(botones) + PIE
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
/// hora, como el busto del explorador. Con él, la vuelta de su frase (`frases`): la siguiente de las de ese grabado.
#[derive(Debug, Default)]
pub(crate) struct Turnos {
    /// El lugar en `ROTAN` del último que se dio.
    ultimo: Option<usize>,
    /// Cuántos de cada uno de `ROTAN` se han dado, desde la hora del primero.
    veces: [usize; ROTAN.len()],
    de: HashMap<String, (Grabado, usize)>,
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
            if self.ultimo.is_none() {
                self.veces = [segundos as usize; ROTAN.len()];
            }
            let n = self.ultimo.map_or(segundos as usize, |n| n + 1) % ROTAN.len();
            self.ultimo = Some(n);
            self.de.insert(id.to_owned(), (ROTAN[n], self.veces[n]));
            self.veces[n] += 1;
        }
    }

    pub(crate) fn de(&self, id: &str) -> Grabado {
        self.de.get(id).map_or(ROTAN[0], |(g, _)| *g)
    }

    /// La vuelta de la frase de `id`: cuál de las de su grabado.
    pub(crate) fn vuelta(&self, id: &str) -> usize {
        self.de.get(id).map_or(0, |(_, v)| *v)
    }
}

/// La `mask` de `.arte` del aviso en `(fx, fy)`, en fracciones del grabado: entero hasta el 55 % de su alto y nada al
/// 92 %; a la izquierda, de nada a entero al 40 % de su ancho. Arriba no se desvanece, a diferencia del de las hojas
/// (`dossier::mascara`).
fn mascara(fx: f32, fy: f32) -> f32 {
    let vertical = ((0.92 - fy) / (0.92 - 0.55)).clamp(0.0, 1.0);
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

/// Dónde va el grabado `g` en la placa de un aviso, sin el borde: el mismo lugar en todos.
fn lugar_del_grabado(g: Grabado) -> Rectangle {
    let (iw, ih) = g.tamano();
    let aw = ARTE_H * iw / ih;
    Rectangle::new(
        Point::new(ANCHO - 2.0 * BORDE - ARTE_DERECHA - aw, ARTE_TOP),
        Size::new(aw, ARTE_H),
    )
}

/// Las frases de `g`, en el catálogo: las de los que rotan; los demás no llevan.
fn frases(g: Grabado) -> &'static [&'static str] {
    match g {
        Grabado::Estoico => &["frase-estoico-1", "frase-estoico-2", "frase-estoico-3"],
        Grabado::Kabuto => &["frase-kabuto-1", "frase-kabuto-2", "frase-kabuto-3"],
        Grabado::Hoplita => &["frase-hoplita-1", "frase-hoplita-2", "frase-hoplita-3"],
        _ => &[],
    }
}

/// La letra de la frase: la de los títulos en cursiva, la del lema de un proyecto.
const FRASE_FONT: Font = look::LEMA_FONT;

/// La frase que lleva el aviso de `d`, si lleva (`lleva_frase`): la de su vuelta entre las de su grabado.
fn frase(d: &Datos<'_>) -> Option<&'static str> {
    let claves = frases(d.grabado);
    (lleva_frase(d.aviso, d.celda) && !claves.is_empty())
        .then(|| t(d.lang, claves[d.vuelta % claves.len()]))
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

/// Un botón del plugin con `texto`, de `ancho` (pieza 12): «Sí» (`relleno`) lleno al 14 % (`tocable::si`); los demás,
/// secundarios con su halo, que como en el boceto los despega del grabado. La letra de los dos sigue al estado.
fn boton_del_plugin<'a>(
    id: &str,
    b: &BotonAviso,
    texto: String,
    ancho: Length,
    reducir: bool,
) -> Element<'a, Message> {
    let (estilo, letrero) = if b.relleno {
        let letra = text(texto)
            .font(UI_FONT)
            .size(BOTON)
            .line_height(LineHeight::Absolute(BOTON.into()))
            .wrapping(Wrapping::None);
        (tocable::si(), letra.into())
    } else {
        let letra = con_halo_heredado(texto, UI_FONT, BOTON, BOTON, look::alzado(), 1);
        (tocable::secundario(), letra)
    };
    Element::new(
        Tocable::new(
            container(letrero)
                .padding(Padding::from([0.0, BOTON_X]))
                .center_y(Fill),
            estilo,
        )
        .width(ancho)
        .height(BOTON_H)
        .on_press(Some(Message::EnAviso(Toque::Boton(
            id.to_owned(),
            b.id.clone(),
        ))))
        .reducir(reducir),
    )
}

/// «Ir ›», a la derecha y sin caja (`tocable::ir`): su «›» va aparte, y encima avanza.
fn ir<'a>(id: &str, lang: &str, reducir: bool) -> Element<'a, Message> {
    let letra = |s: &str| {
        text(s.to_owned())
            .font(UI_FONT)
            .size(BOTON)
            .wrapping(Wrapping::None)
    };
    Element::new(
        Tocable::new(
            container(letra(t(lang, "ir"))).padding(Padding::ZERO.left(IR_X)),
            tocable::ir(),
        )
        .flecha(container(letra(IR_FLECHA)).padding(Padding::ZERO.right(IR_X)))
        .height(BOTON_H)
        .on_press(Some(Message::EnAviso(Toque::Ir(id.to_owned()))))
        .reducir(reducir),
    )
}

/// Lo que se dibuja de un aviso, ya resuelto por la app.
struct Datos<'a> {
    aviso: &'a Aviso,
    botones: &'a [BotonAviso],
    queda: Option<f32>,
    /// Si los botones van uno por renglón (`Cabe::lista`).
    lista: bool,
    donde: String,
    grabado: Grabado,
    /// Cuál de las frases de su grabado le toca (`Turnos::vuelta`).
    vuelta: usize,
    /// La letra de la terminal y lo que mide su celda a `DETALLE`.
    letra: Font,
    celda: f32,
    /// Lo que mide una celda de Space Mono a `UI_SIZE` (`App::ui_advance`).
    advance: f32,
    lang: &'a str,
    /// Ya se soltó a la terminal (`Pila::soltado`): solo lo recuerda.
    soltado: bool,
    /// «Reducir movimiento»: los botones llegan a su estado en el primer cuadro.
    reducir: bool,
}

/// Un aviso entero: la placa con su grabado, sus textos, su control y, en un Terminó, la línea de lo que le queda. Un
/// clic fuera de sus botones es «Ir ›», con la mano.
fn aviso_vista<'a>(d: &Datos<'_>) -> Element<'a, Message> {
    let aviso = d.aviso;
    let h = alto_del_aviso(
        aviso,
        d.celda,
        renglones_de_botones(d.lista, d.botones.len()),
    );
    let dentro = Size::new(ANCHO - 2.0 * BORDE, h - 2.0 * BORDE);
    let c = cuerpo(d);

    // «–» esconde lo que espera; «×» cierra lo que solo informa, también lo que ya se soltó a la terminal.
    let (signo, toque) = if aviso.clase == Clase::Termino || d.soltado {
        ("×", Toque::Cerrar(aviso.id.clone()))
    } else {
        ("–", Toque::Esconder(aviso.id.clone()))
    };
    let ctl = Tocable::new(
        container(
            text(signo)
                .font(UI_FONT)
                .size(CTL_LETRA)
                .line_height(LineHeight::Absolute(CTL_LETRA.into())),
        )
        .center(CTL),
        tocable::ctl(),
    )
    .width(CTL)
    .height(CTL)
    .on_press(Some(Message::EnAviso(toque)))
    .reducir(d.reducir);

    let lugar = lugar_del_grabado(d.grabado);
    let mut capas = stack![
        space().width(dentro.width).height(dentro.height),
        lamina_de(grabado(d.grabado, look::tinta()), lugar, ARTE_ALPHA),
        c.width(dentro.width),
        // Baja con el rótulo lo que se centra el texto de un Terminó que crece.
        pin(Element::new(ctl)).position(Point::new(
            dentro.width - PAD + CTL_FUERA_X - CTL,
            relleno_del_termino(aviso, d.celda).0 + CABEZA_TOP - CTL_FUERA_Y,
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
        .interaction(mouse::Interaction::Pointer)
        .into()
}

/// Los textos y los botones de un aviso, de arriba abajo: miden `alto_del_aviso` sin el borde. Los de un Terminó que
/// crece van centrados.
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
            cortar(&d.donde, d.advance, ADENTRO),
            UI_FONT,
            DATO,
            DATO,
            look::apagado(),
        ))
        .padding(Padding::from([0.0, PAD]).top(DONDE_TOP))
        .height(DONDE_TOP + DATO),
    ];
    let titulo = renglones_del_titulo(aviso);
    let alto_del_titulo = titulo.len() as f32 * TITULO_H;
    let mut del_titulo = Column::new();
    for r in titulo {
        del_titulo = del_titulo.push(con_halo_fuerte(
            r,
            DISPLAY_FONT,
            TITULO,
            TITULO_H,
            look::tinta(),
            look::alzado(),
        ));
    }
    c = c.push(
        container(del_titulo)
            .padding(Padding::from([0.0, PAD]).top(TITULO_TOP))
            .height(TITULO_TOP + alto_del_titulo),
    );

    let cols = columnas(d.celda);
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
        // Tenue, en cursiva: acompaña al grabado. Las largas pasan sobre su franja marcada: el halo fuerte.
        if lleva_frase(aviso, d.celda) {
            let texto = frase(d).unwrap_or_default().to_owned();
            c = c.push(
                container(con_halo_fuerte(
                    texto,
                    FRASE_FONT,
                    NOTA,
                    NOTA_H,
                    look::apagado(),
                    look::alzado(),
                ))
                .padding(Padding::from([0.0, PAD]).top(NOTA_TOP))
                .height(NOTA_TOP + NOTA_H),
            );
        }
    } else if d.lista {
        // Uno por renglón, hasta donde empieza «Ir ›», cortados con «…»; «Ir ›» abajo a la derecha, como siempre.
        let ancho = ancho_en_lista(d.lang);
        let mut opciones: Column<'a, Message> = Column::new().spacing(BOTON_GAP);
        for (b, texto) in d.botones.iter().zip(textos_en_lista(d)) {
            opciones = opciones.push(boton_del_plugin(
                &aviso.id,
                b,
                texto,
                ancho.into(),
                d.reducir,
            ));
        }
        let alto = alto_de_botones(d.botones.len());
        c = c.push(
            container(
                row![
                    opciones,
                    space::horizontal(),
                    ir(&aviso.id, d.lang, d.reducir)
                ]
                .align_y(Bottom)
                .height(alto),
            )
            .padding(Padding::from([0.0, PAD]).top(BOTONES_TOP))
            .height(BOTONES_TOP + alto),
        );
    } else {
        let mut botones: Row<'a, Message> = Row::new().spacing(BOTON_GAP).height(BOTON_H);
        for b in d.botones {
            botones = botones.push(boton_del_plugin(
                &aviso.id,
                b,
                b.texto.clone(),
                Length::Shrink,
                d.reducir,
            ));
        }
        let botones = botones
            .push(space::horizontal())
            .push(ir(&aviso.id, d.lang, d.reducir));
        c = c.push(
            container(botones)
                .padding(Padding::from([0.0, PAD]).top(BOTONES_TOP))
                .height(BOTONES_TOP + BOTON_H),
        );
    }
    let (arriba, abajo) = relleno_del_termino(aviso, d.celda);
    c.push(space().height(PIE))
        .padding(Padding::ZERO.top(arriba).bottom(abajo))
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

    /// El proyecto de la pestaña del panel de `aviso`, si sigue abierto.
    pub(super) fn proyecto_de(&self, aviso: &Aviso) -> String {
        self.our_pane(&aviso.pane)
            .and_then(|id| self.tabs.iter().find(|t| t.root.leaves().contains(&id)))
            .map(|tab| self.proyectos.nombre(&tab.proyecto))
            .unwrap_or_default()
    }

    /// «donde» de `aviso`: el proyecto de la pestaña de su panel y el plan de su tarjeta, si el panel sigue abierto.
    fn donde_de(&self, aviso: &Aviso) -> String {
        let panel = self.our_pane(&aviso.pane);
        let proyecto = self.proyecto_de(aviso);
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
                    lista,
                } => aviso_vista(&Datos {
                    aviso,
                    botones,
                    queda: *queda,
                    lista: *lista,
                    donde: self.donde_de(aviso),
                    grabado: self.avisos_grabados.de(&aviso.id),
                    vuelta: self.avisos_grabados.vuelta(&aviso.id),
                    letra,
                    celda,
                    advance: self.ui_advance,
                    lang: self.lang,
                    soltado: self.avisos.soltado(&aviso.id),
                    reducir: self.reducir,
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
    pub(crate) fn llevar_al_panel(
        &mut self,
        pane: &str,
        soltar: Option<ButtonId>,
    ) -> Task<Message> {
        if let Some(button) = soltar {
            self.al_plugin_de_avisos(button);
        }
        self.ir_al_agente(pane);
        #[cfg(target_os = "macos")]
        super::nativa::traer_al_frente();
        let foco = self.window_id.map_or_else(Task::none, window::gain_focus);
        // En Wayland `gain_focus` es solo una petición, y Hyprland no la atendió: se lo pide por su socket.
        #[cfg(target_os = "linux")]
        let foco = foco.chain(Task::perform(super::hyprland::traer_al_frente(), |()| ()).discard());
        foco
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    use tsuba_plugin::Clase;

    use super::*;
    use crate::header::tests::is;
    use crate::tab_life::tests::with_tabs;
    use crate::tocable::tests::{Viva, mano as tocable_mano};
    use crate::tocable::{FLECHA_HUECO, FLECHA_PX};
    use iced::mouse;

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
            vence: None,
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
        // 330 px a 7.5 por celda son 44 celdas por renglón, 132 en tres: con `› `, caben 130 letras.
        assert!(cabe(&permiso(&"x".repeat(40)), 7.5));
        assert!(cabe(&permiso(&"x".repeat(130)), 7.5));
        assert!(!cabe(&permiso(&"x".repeat(131)), 7.5));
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
        let mut ruta = permiso(&"x".repeat(128));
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
            lista: false,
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
    fn long_options_go_in_a_list() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let pane = app.pane_ref(100);
        // La de Javier: tres opciones que no caben con «Ir ›» en un renglón.
        let largas = con_opciones(
            &pane,
            1797001100,
            &[
                "Centrar el Terminó (Recomendado)",
                "Los tres del mismo alto",
                "Grabados alineados",
            ],
        );
        let cortas = con_opciones(&pane, 1797001200, &["Aparte", "Dentro", "No"]);
        let (celda, advance) = (app.celda_de_avisos(), app.ui_advance);
        let t0 = Instant::now();
        let mut pila = crate::avisos::Pila::default();
        pila.poner(vec![largas.clone(), cortas.clone()], t0);
        let filas = pila.filas(
            &crate::avisos::Mirando::default(),
            |a| cabe_en_la_fila(a, celda, advance),
            t0,
        );
        let textos = |f: &Fila| match f {
            Fila::Aviso { botones, .. } => botones.iter().map(|b| b.texto.clone()).collect(),
            Fila::Mas { .. } => Vec::new(),
        };
        // Todas van, y cuentan.
        assert_eq!(
            textos(&filas[0]),
            largas
                .botones
                .iter()
                .map(|b| b.texto.clone())
                .collect::<Vec<_>>()
        );
        let luego = t0 + crate::avisos::GUARDA;
        assert!(
            pila.clic(&largas.id, "pregunta:1:1797001100", luego)
                .is_some()
        );
        // Una por renglón: la pregunta crece dos renglones de botones; la de las cortas mide lo de siempre.
        let (lista, renglon) = (alto(&filas[0], celda), alto(&filas[1], celda));
        assert!(
            (lista - renglon - 2.0 * (BOTON_H + BOTON_GAP)).abs() < 1e-3,
            "{lista} y {renglon}"
        );
        let Fila::Aviso {
            aviso,
            botones,
            lista: true,
            ..
        } = &filas[0]
        else {
            panic!("{:?}", filas[0]);
        };
        let a = advance * BOTON / UI_SIZE;
        for g in ROTAN {
            let d = Datos {
                aviso,
                botones,
                queda: None,
                lista: true,
                donde: "kiosko-api · ahora".into(),
                grabado: g,
                vuelta: 0,
                letra: UI_FONT,
                celda,
                advance,
                lang: "es",
                soltado: false,
                reducir: false,
            };
            // Lo que se dibuja mide lo que pide la fila: la pila no se encima. Va dentro del borde, como en la placa.
            let mut e: Element<'_, Message> = cuerpo(&d).into();
            let renderer = crate::header::tests::headless();
            let mut tree = Tree::new(e.as_widget());
            let limites = Limits::new(Size::ZERO, Size::new(ANCHO - 2.0 * BORDE, 10_000.0));
            let nodo = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
            assert_eq!(nodo.size().height, lista - 2.0 * BORDE, "{g:?}");
            // Cada opción pasa sobre lo desvanecido del grabado y llega hasta donde empieza «Ir ›», con `BOTON_GAP`
            // entre los dos: la caja de los botones, su renglón, su columna e «Ir ›», abajo a la derecha.
            let caja = &nodo.children()[nodo.children().len() - 2];
            let renglon = &caja.children()[0];
            let columna = &renglon.children()[0];
            let ir = renglon.children()[2].bounds();
            let x = caja.bounds().x + renglon.bounds().x;
            assert_eq!(columna.children().len(), 3, "{g:?}");
            for boton in columna.children() {
                let derecha = x + columna.bounds().x + boton.bounds().x + boton.bounds().width;
                assert!(derecha > lugar_del_grabado(g).x, "{g:?}: {derecha}");
                assert!(
                    (derecha + BOTON_GAP - (x + ir.x)).abs() < 1e-3,
                    "{g:?}: {derecha} e «Ir ›» en {}",
                    x + ir.x
                );
            }
            assert!(
                (x + ir.x + ir.width - (PAD + ADENTRO)).abs() < 1e-3,
                "{g:?}"
            );
            let ultima = columna.children()[2].bounds();
            assert_eq!(
                ir.y + ir.height,
                columna.bounds().y + ultima.y + ultima.height
            );
            // Las tres caben enteras, también la de 32 letras.
            let textos = textos_en_lista(&d);
            assert_eq!(
                textos,
                [
                    "Centrar el Terminó (Recomendado)",
                    "Los tres del mismo alto",
                    "Grabados alineados"
                ],
                "{g:?}"
            );
            for (t, boton) in textos.iter().zip(columna.children()) {
                let cabe = boton.bounds().width - 2.0 * BOTON_X;
                assert!(text_width(cells(t), a) <= cabe, "{g:?}: {t}");
            }
        }
        // La que no cabe en ese ancho se corta con «…», con lo más que cabe.
        let larga = con_opciones(
            &pane,
            1797001300,
            &["Aparte", "Dentro del corte, con las propinas del turno"],
        );
        let d = Datos {
            aviso: &larga,
            botones: &larga.botones,
            queda: None,
            lista: true,
            donde: "kiosko-api · ahora".into(),
            grabado: Grabado::Kabuto,
            vuelta: 0,
            letra: UI_FONT,
            celda,
            advance,
            lang: "es",
            soltado: false,
            reducir: false,
        };
        let mut e: Element<'_, Message> = cuerpo(&d).into();
        let renderer = crate::header::tests::headless();
        let mut tree = Tree::new(e.as_widget());
        let limites = Limits::new(Size::ZERO, Size::new(ANCHO - 2.0 * BORDE, 10_000.0));
        let nodo = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
        let caja = &nodo.children()[nodo.children().len() - 2];
        let cabe = caja.children()[0].children()[0].children()[1]
            .bounds()
            .width
            - 2.0 * BOTON_X;
        let textos = textos_en_lista(&d);
        let cortada = textos[1].strip_suffix('…').expect("cortada");
        assert!(text_width(cells(&textos[1]), a) <= cabe, "{textos:?}");
        assert!(text_width(cells(&textos[1]) + 1, a) > cabe, "{textos:?}");
        assert!(larga.botones[1].texto.starts_with(cortada), "{textos:?}");
    }

    #[test]
    fn a_long_title_takes_two_lines() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [permiso, pregunta, termino] = del_boceto(&app.pane_ref(100));
        let celda = 7.5;
        let con_titulo = |aviso: &Aviso, titulo: &str| Aviso {
            titulo: titulo.into(),
            ..aviso.clone()
        };
        let ancho = |t: &str| crate::font::ancho(t, DISPLAY_FONT, TITULO);
        // Uno corto va en un renglón, como siempre.
        assert_eq!(renglones_del_titulo(&pregunta), [pregunta.titulo.as_str()]);
        // Uno que no cabe en uno va en dos, partido entre palabras, sin «…» si cabe en ellos.
        let medio = "Prueba 3 (contesta en la terminal tras 60 s, sin tocar el aviso)";
        assert!(ancho(medio) > ADENTRO);
        let dos = renglones_del_titulo(&con_titulo(&pregunta, medio));
        assert_eq!(dos.len(), 2, "{dos:?}");
        assert_eq!(dos.join(" "), medio);
        // Uno más largo se corta con «…» al final del segundo. Cada renglón cabe a lo ancho.
        let largo = format!("{medio} y luego otra vez, hasta que no quepa en dos renglones");
        for aviso in [&pregunta, &permiso] {
            let dos = renglones_del_titulo(&con_titulo(aviso, &largo));
            assert_eq!(dos.len(), 2, "{dos:?}");
            assert!(!dos[0].ends_with('…') && dos[1].ends_with('…'), "{dos:?}");
            assert!(!dos[1].trim_end_matches('…').ends_with(' '), "{dos:?}");
            // Tampoco cuando el corte cae tras una palabra.
            let otro = "Correr las pruebas de kiosko-api con la base de datos de pruebas y luego subir el reporte";
            let cortado_tras_palabra = renglones_del_titulo(&con_titulo(aviso, otro));
            assert_eq!(
                cortado_tras_palabra[1],
                "base de datos de pruebas y luego subir…"
            );
            assert!(largo.starts_with(&format!("{} {}", dos[0], dos[1].trim_end_matches('…'))));
            for r in &dos {
                assert!(ancho(r) <= ADENTRO, "{r}: {}", ancho(r));
            }
            // El aviso crece un renglón de título.
            let (alto_largo, alto_corto) = (
                alto_del_aviso(&con_titulo(aviso, &largo), celda, 1),
                alto_del_aviso(aviso, celda, 1),
            );
            assert!(
                (alto_largo - alto_corto - TITULO_H).abs() < 1e-3,
                "{}: {alto_largo} y {alto_corto}",
                aviso.id
            );
        }
        // El de un Terminó no cambia: uno, cortado con «…», y mide lo mismo.
        let largo_t = con_titulo(&termino, &largo);
        assert_eq!(
            renglones_del_titulo(&largo_t),
            [cortado(&largo, TITULO, ADENTRO)]
        );
        assert_eq!(
            alto_del_aviso(&largo_t, celda, 1),
            alto_del_aviso(&termino, celda, 1)
        );
    }

    #[test]
    fn a_word_longer_than_a_line_breaks_inside_the_title() {
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [permiso, pregunta, _] = del_boceto(&app.pane_ref(100));
        let ancho = |t: &str| crate::font::ancho(t, DISPLAY_FONT, TITULO);
        let url = "https://github.com/javifloresp/tsuba/pull/123 revisa esto antes de fusionar";
        let ruta = "cd /Users/alguien/Sites/un-proyecto-con-nombre-largo/crates && cargo test";
        for aviso in [&pregunta, &permiso] {
            for titulo in [url, ruta] {
                let dos = renglones_del_titulo(&Aviso {
                    titulo: titulo.into(),
                    ..aviso.clone()
                });
                // La palabra que no cabe sola llena lo que queda del primero y sigue en el segundo: «…» solo al final.
                assert_eq!(dos.len(), 2, "{dos:?}");
                assert!(!dos[0].contains('…'), "{dos:?}");
                assert!(
                    titulo.starts_with(&format!("{}{}", dos[0], dos[1].trim_end_matches('…'))),
                    "{dos:?}"
                );
                let siguiente = titulo[dos[0].len()..]
                    .graphemes(true)
                    .next()
                    .expect("sigue");
                assert!(
                    ancho(&format!("{}{siguiente}", dos[0])) > ADENTRO,
                    "{dos:?}"
                );
                for r in &dos {
                    assert!(ancho(r) <= ADENTRO, "{r}: {}", ancho(r));
                }
            }
        }
    }

    #[test]
    fn a_title_with_a_line_break_or_only_spaces_measures_what_is_drawn() {
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [permiso, pregunta, termino] = del_boceto(&app.pane_ref(100));
        let celda = 7.5;
        let con_titulo = |aviso: &Aviso, titulo: &str| Aviso {
            titulo: titulo.into(),
            ..aviso.clone()
        };
        for aviso in [&pregunta, &permiso, &termino] {
            // Un salto de línea es un espacio: el que cabe va en un renglón y mide uno.
            let con_salto = con_titulo(aviso, "Corte de caja\nlisto");
            assert_eq!(renglones_del_titulo(&con_salto), ["Corte de caja listo"]);
            let uno = alto_del_aviso(&con_titulo(aviso, "Corte de caja listo"), celda, 1);
            assert_eq!(alto_del_aviso(&con_salto, celda, 1), uno, "{}", aviso.id);
            // Uno de solo espacios ocupa su renglón, vacío.
            let vacio = con_titulo(aviso, " \n ");
            assert_eq!(renglones_del_titulo(&vacio).len(), 1, "{}", aviso.id);
            assert_eq!(alto_del_aviso(&vacio, celda, 1), uno, "{}", aviso.id);
        }
    }

    #[test]
    fn the_buttons_of_a_permission_that_do_not_fit_leave_only_go() {
        crate::palette::tests::space_mono();
        let app = with_tabs(&["a"], 0);
        let pane = app.pane_ref(100);
        let [permiso, ..] = del_boceto(&pane);
        let n = 1797001100;
        let largos = Aviso {
            id: format!("{pane}:permiso:{n}"),
            botones: vec![
                boton("Sí, esta vez", &format!("permiso:si:{n}"), true, true),
                boton(
                    "Siempre en este proyecto",
                    &format!("permiso:siempre:{n}"),
                    true,
                    false,
                ),
                boton(
                    "No, y dile por qué",
                    &format!("permiso:no:{n}"),
                    false,
                    false,
                ),
            ],
            ..permiso
        };
        let largas = con_opciones(
            &pane,
            1797001150,
            &["Corte por turno", "Corte por cajas", "Corte de semana"],
        );
        let cortas = con_opciones(&pane, 1797001200, &["Aparte", "Dentro", "No"]);
        let (celda, advance) = (7.5, app.ui_advance);
        let t0 = Instant::now();
        let mut pila = crate::avisos::Pila::default();
        pila.poner(vec![largos.clone(), largas.clone(), cortas.clone()], t0);
        let filas = pila.filas(
            &crate::avisos::Mirando::default(),
            |a| cabe_en_la_fila(a, celda, advance),
            t0,
        );
        let botones: Vec<(Vec<&str>, bool)> = filas
            .iter()
            .map(|f| match f {
                Fila::Aviso { botones, lista, .. } => {
                    (botones.iter().map(|b| b.texto.as_str()).collect(), *lista)
                }
                Fila::Mas { .. } => (Vec::new(), false),
            })
            .collect();
        // Los del permiso no caben con «Ir ›»: solo va «Ir ›». Las opciones largas van en lista; las cortas, en su
        // renglón.
        assert_eq!(
            botones,
            [
                (vec![], false),
                (
                    vec!["Corte por turno", "Corte por cajas", "Corte de semana"],
                    true
                ),
                (vec!["Aparte", "Dentro", "No"], false),
            ]
        );
        let luego = t0 + crate::avisos::GUARDA;
        assert_eq!(
            pila.clic(&largos.id, &format!("permiso:no:{n}"), luego),
            None
        );
        assert!(
            pila.clic(&largas.id, "pregunta:0:1797001150", luego)
                .is_some()
        );
        // «Ir ›» todavía suelta la pregunta a la terminal.
        assert!(
            pila.clic(&largas.id, "pregunta:soltar:1797001150", luego)
                .is_some()
        );
        // La cuenta es la del dibujo: los botones y «Ir ›» en un renglón, con el hueco que empuja «Ir ›» a la derecha.
        for aviso in [&largos, &largas, &cortas] {
            let mut renglon: Row<'_, Message> = Row::new().spacing(BOTON_GAP);
            for b in &aviso.botones {
                renglon = renglon.push(boton_del_plugin(
                    &aviso.id,
                    b,
                    b.texto.clone(),
                    Length::Shrink,
                    false,
                ));
            }
            let ancho = medido_en(renglon.push(ir(&aviso.id, "es", false)).into(), 10_000.0).width;
            assert_eq!(
                caben_los_botones(aviso.botones.iter(), advance),
                ancho + BOTON_GAP <= ADENTRO,
                "{} mide {ancho}",
                aviso.id
            );
        }
    }

    /// Lo de `d`, vivo en su placa de `ANCHO` × su alto, con el puntero fuera y un primer cuadro en `t0`.
    fn vivo<'a>(d: &Datos<'_>, t0: Instant) -> (Viva<'a>, f32) {
        let h = alto_del_aviso(
            d.aviso,
            d.celda,
            renglones_de_botones(d.lista, d.botones.len()),
        );
        let mut v = Viva::de(aviso_vista(d), Size::new(ANCHO, h));
        v.cuadro(t0, mouse::Cursor::Unavailable);
        (v, h)
    }

    /// El puntero llega a `p` en `t0` y se queda hasta que todo se asienta: lo dibujado.
    fn encima_en(v: &mut Viva<'_>, p: Point, t0: Instant) -> Vec<u8> {
        let cursor = mouse::Cursor::Available(p);
        v.raton(mouse::Event::CursorMoved { position: p }, cursor);
        v.cuadro(t0, cursor);
        v.cuadro(t0 + look::MEDIO, cursor);
        v.pixeles(cursor)
    }

    /// Los datos de `aviso` con sus botones en un renglón, como en la pila.
    fn datos_de<'a>(aviso: &'a Aviso, lang: &'a str, celda: f32, advance: f32) -> Datos<'a> {
        Datos {
            aviso,
            botones: &aviso.botones,
            queda: None,
            lista: false,
            donde: "kiosko-api · ahora".into(),
            grabado: Grabado::Kabuto,
            vuelta: 0,
            letra: UI_FONT,
            celda,
            advance,
            lang,
            soltado: false,
            reducir: false,
        }
    }

    #[test]
    fn yes_fills_more_under_the_pointer() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [permiso, ..] = del_boceto(&app.pane_ref(100));
        let d = datos_de(&permiso, "es", 7.5, app.ui_advance);
        let t0 = Instant::now();
        let (mut v, h) = vivo(&d, t0);
        // Un px del fondo de «Sí», a la izquierda de su letra: el renglón de los botones va sobre el pie.
        let fondo = Point::new(BORDE + PAD + 3.0, h - BORDE - PIE - BOTON_H / 2.0);
        let px = |pixels: &[u8]| crate::header::tests::px(pixels, ANCHO, fondo.x, fondo.y);
        let reposo = px(&v.pixeles(mouse::Cursor::Unavailable));
        let (tinta, alzado) = (look::tinta(), look::alzado());
        assert!(is(reposo, look::sobre(tinta, 0.14, alzado)), "{reposo:?}");
        let encima = px(&encima_en(&mut v, fondo, t0));
        assert!(is(encima, look::sobre(tinta, 0.28, alzado)), "{encima:?}");
        assert_eq!(
            tocable_mano(&v, mouse::Cursor::Available(fondo)),
            mouse::Interaction::Pointer
        );
        // Soltarlo encima es su botón; el resto de la placa sigue siendo «Ir», también con mano.
        let cursor = mouse::Cursor::Available(fondo);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), cursor);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), cursor);
        assert!(
            matches!(&v.mensajes[..], [Message::EnAviso(Toque::Boton(id, b))]
                if *id == permiso.id && b == "permiso:si:1797001380"),
            "{:?}",
            v.mensajes
        );
        let placa = mouse::Cursor::Available(Point::new(BORDE + PAD, BORDE + 40.0));
        assert_eq!(tocable_mano(&v, placa), mouse::Interaction::Pointer);
        v.mensajes.clear();
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), placa);
        assert!(
            matches!(&v.mensajes[..], [Message::EnAviso(Toque::Ir(id))] if *id == permiso.id),
            "{:?}",
            v.mensajes
        );
    }

    /// El peso de tinta de cada columna `x` en `xs`, en el renglón de los botones: lo que se aparta de `alzado`.
    fn pesos(pixels: &[u8], xs: std::ops::Range<u32>, ys: std::ops::Range<u32>) -> Vec<(f32, f32)> {
        let [r, g, b, _] = look::alzado().into_rgba8();
        xs.map(|x| {
            let peso: u32 = ys
                .clone()
                .map(|y| {
                    let p = crate::header::tests::px(pixels, ANCHO, x as f32, y as f32);
                    p.iter()
                        .zip([r, g, b])
                        .map(|(&a, b)| u32::from(a.abs_diff(b)))
                        .sum::<u32>()
                })
                .sum();
            (x as f32, peso as f32)
        })
        .collect()
    }

    /// La primera columna de `pesos` con tinta: la que pasa el 10 % de la más cargada, así no depende del color.
    fn primera(pesos: &[(f32, f32)]) -> f32 {
        let max = pesos.iter().map(|(_, p)| *p).fold(0.0, f32::max);
        assert!(max > 0.0, "sin tinta");
        pesos.iter().find(|(_, p)| *p >= 0.1 * max).expect("hay").0
    }

    #[test]
    fn go_moves_its_arrow_two_px() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [permiso, ..] = del_boceto(&app.pane_ref(100));
        for lang in ["es", "en"] {
            let d = datos_de(&permiso, lang, 7.5, app.ui_advance);
            let t0 = Instant::now();
            let (mut v, h) = vivo(&d, t0);
            // «Ir ›», a la derecha: su texto, el hueco y la flecha.
            let texto = crate::font::ancho(t(lang, "ir"), UI_FONT, BOTON);
            let ancho =
                2.0 * IR_X + texto + FLECHA_HUECO + crate::font::ancho(IR_FLECHA, UI_FONT, BOTON);
            let derecha = BORDE + PAD + ADENTRO;
            let corte = (derecha - ancho + IR_X + texto + FLECHA_HUECO / 2.0) as u32;
            let arriba = h - BORDE - PIE - BOTON_H;
            let ys = arriba as u32..(arriba + BOTON_H) as u32;
            let (ir_x, flecha_x) = ((derecha - ancho) as u32..corte, corte..derecha as u32);
            let lee = |pixels: &[u8]| {
                (
                    primera(&pesos(pixels, ir_x.clone(), ys.clone())),
                    primera(&pesos(pixels, flecha_x.clone(), ys.clone())),
                )
            };
            let reposo = lee(&v.pixeles(mouse::Cursor::Unavailable));
            let sobre_ir = Point::new(derecha - ancho / 2.0, arriba + BOTON_H / 2.0);
            let encima = lee(&encima_en(&mut v, sobre_ir, t0));
            assert_eq!(encima.0, reposo.0, "{lang}: «Ir» no se mueve");
            assert_eq!(encima.1, reposo.1 + FLECHA_PX, "{lang}: «›» avanza");
            assert_eq!(
                tocable_mano(&v, mouse::Cursor::Available(sobre_ir)),
                mouse::Interaction::Pointer
            );
        }
    }

    #[test]
    fn hide_and_close_have_a_box() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [permiso, _, termino] = del_boceto(&app.pane_ref(100));
        let borde = look::sobre(look::borde(), look::borde().a, look::alzado());
        for aviso in [&permiso, &termino] {
            let celda = 7.5;
            let d = datos_de(aviso, "es", celda, app.ui_advance);
            let t0 = Instant::now();
            let (mut v, _) = vivo(&d, t0);
            // La caja de 24 px, centrada en el renglón del rótulo y `CTL_FUERA_X` más allá del margen.
            let x = ANCHO - BORDE - PAD + CTL_FUERA_X - CTL;
            let y = BORDE + relleno_del_termino(aviso, celda).0 + CABEZA_TOP - CTL_FUERA_Y;
            assert_eq!(CTL, 24.0);
            assert_eq!(
                y + CTL / 2.0,
                BORDE + relleno_del_termino(aviso, celda).0 + CABEZA_TOP + CABEZA_H / 2.0
            );
            // Su orilla derecha, que no pasa por el grabado.
            let orilla = Point::new(x + CTL - 1.0, y + CTL / 2.0);
            let px = |pixels: &[u8], p: Point| crate::header::tests::px(pixels, ANCHO, p.x, p.y);
            let reposo = v.pixeles(mouse::Cursor::Unavailable);
            assert!(
                is(px(&reposo, orilla), borde),
                "{}: {:?}",
                aviso.id,
                px(&reposo, orilla)
            );
            let adentro = Point::new(orilla.x - 2.0, orilla.y);
            assert!(is(px(&reposo, adentro), look::alzado()), "{}", aviso.id);
            // Encima: el fondo al 6 %, con mano.
            let encima = encima_en(&mut v, adentro, t0);
            let seis = look::sobre(look::tinta(), crate::tocable::FONDO_ENCIMA, look::alzado());
            assert!(
                is(px(&encima, adentro), seis),
                "{}: {:?}",
                aviso.id,
                px(&encima, adentro)
            );
            assert_eq!(
                tocable_mano(&v, mouse::Cursor::Available(adentro)),
                mouse::Interaction::Pointer
            );
        }
    }

    #[test]
    fn the_aviso_buttons_still_fit() {
        crate::palette::tests::space_mono();
        let app = with_tabs(&["a"], 0);
        let pane = app.pane_ref(100);
        let [permiso, pregunta, _] = del_boceto(&pane);
        let n = 1797001100;
        let largos = Aviso {
            id: format!("{pane}:permiso:{n}"),
            botones: vec![
                boton("Sí, esta vez", "permiso:si", true, true),
                boton("Siempre en este proyecto", "permiso:siempre", true, false),
                boton("No, y dile por qué", "permiso:no", false, false),
            ],
            ..permiso.clone()
        };
        let largas = con_opciones(
            &pane,
            1797001150,
            &["Corte por turno", "Corte por cajas", "Corte de semana"],
        );
        let javier = con_opciones(
            &pane,
            1797001160,
            &[
                "Centrar el Terminó (Recomendado)",
                "Los tres del mismo alto",
                "Grabados alineados",
            ],
        );
        let dos = con_opciones(&pane, 1797001170, &["Aparte", "Dentro del corte"]);
        let (celda, advance) = (7.5, app.ui_advance);
        let da = |botones, lista| Cabe {
            detalle: true,
            botones,
            lista,
        };
        // Lo que da main antes de medir «Ir» y «›» aparte.
        for (aviso, antes) in [
            (&permiso, da(true, false)),
            (&pregunta, da(true, false)),
            (&largos, da(false, false)),
            (&largas, da(true, true)),
            (&javier, da(true, true)),
            (&dos, da(true, false)),
        ] {
            assert_eq!(
                cabe_en_la_fila(aviso, celda, advance),
                antes,
                "{}",
                aviso.id
            );
        }
        // «Ir ›» mide lo que cuenta la lista, y la fila lo cuenta de más por menos de un px por texto: «Ir», el hueco,
        // «›» y lo de los lados.
        let a = advance * BOTON / UI_SIZE;
        for lang in ["es", "en"] {
            let dibujado = medido_en(ir("x", lang, false), 10_000.0).width;
            let contado = text_width(cells(t(lang, "ir")), a)
                + FLECHA_HUECO
                + text_width(cells(IR_FLECHA), a)
                + 2.0 * IR_X;
            assert!(
                dibujado <= contado && contado < dibujado + 2.0,
                "{lang}: {dibujado} {contado}"
            );
            let lista = ADENTRO - ancho_en_lista(lang) - BOTON_GAP;
            assert!(
                (lista - dibujado).abs() < 1e-3,
                "{lang}: {lista} {dibujado}"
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
            lista: false,
        };
        // Y una cuyas opciones van en lista, una por renglón.
        let en_lista = Fila::Aviso {
            aviso: Box::new(Aviso {
                id: format!("{}:en-lista", pregunta.id),
                ..pregunta.clone()
            }),
            botones: pregunta.botones.clone(),
            queda: None,
            lista: true,
        };
        // Y, con título de dos renglones, un permiso, una pregunta en lista y un Terminó, que sigue en uno.
        let largo =
            "Prueba 3 (contesta en la terminal tras 60 s) y luego otra vez, hasta que no quepa";
        let titulo_largo = |aviso: &Aviso| Aviso {
            id: format!("{}:titulo-largo", aviso.id),
            titulo: largo.into(),
            ..aviso.clone()
        };
        let largos = [
            titulo_largo(&permiso),
            titulo_largo(&pregunta),
            titulo_largo(&termino),
        ]
        .map(|aviso| Fila::Aviso {
            botones: aviso.botones.clone(),
            queda: (aviso.clase == Clase::Termino).then_some(0.6),
            lista: aviso.clase == Clase::Pregunta,
            aviso: Box::new(aviso),
        });
        let filas: Vec<Fila> = [permiso, pregunta, termino]
            .into_iter()
            .map(|aviso| Fila::Aviso {
                botones: aviso.botones.clone(),
                queda: (aviso.clase == Clase::Termino).then_some(0.6),
                aviso: Box::new(aviso),
                lista: false,
            })
            .chain([solo_ir, en_lista])
            .chain(largos)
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
                lista,
            } = fila
            else {
                continue;
            };
            let d = Datos {
                aviso,
                botones,
                queda: *queda,
                lista: *lista,
                donde: "kiosko-api · ahora".into(),
                grabado: Grabado::Kabuto,
                vuelta: 0,
                letra: UI_FONT,
                celda,
                advance: app.ui_advance,
                lang: "es",
                soltado: false,
                reducir: false,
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
        // Cada fila mide exacto; la suma, en el orden de la columna, difiere en el último bit.
        assert!((medido(pila).height - pide).abs() < 1e-3, "{pide}");
    }

    #[test]
    fn a_grown_finished_centers_its_text() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [_, _, termino] = del_boceto(&app.pane_ref(100));
        let sin_nota = Aviso {
            nota: None,
            ..termino.clone()
        };
        let celda = 7.5;
        for aviso in [&sin_nota, &termino] {
            let d = Datos {
                aviso,
                botones: &[],
                queda: Some(0.6),
                lista: false,
                donde: "kiosko-api · ahora".into(),
                grabado: Grabado::Kabuto,
                vuelta: 0,
                letra: UI_FONT,
                celda,
                advance: app.ui_advance,
                lang: "es",
                soltado: false,
                reducir: false,
            };
            let mut e: Element<'_, Message> = cuerpo(&d).into();
            let renderer = crate::header::tests::headless();
            let mut tree = Tree::new(e.as_widget());
            let limites = Limits::new(Size::ZERO, Size::new(ANCHO, 10_000.0));
            let nodo = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
            let hijos: Vec<Rectangle> = nodo.children().iter().map(|n| n.bounds()).collect();
            // El rótulo empieza `CABEZA_TOP` dentro de la cabeza; el texto acaba con el penúltimo, antes de `PIE`.
            let arriba = hijos[0].y + CABEZA_TOP;
            let ultimo = hijos[hijos.len() - 2];
            let abajo = nodo.size().height - (ultimo.y + ultimo.height);
            assert!(
                (arriba - abajo).abs() <= 1.0,
                "{}: {arriba} arriba y {abajo} abajo",
                aviso.id
            );
        }
    }

    #[test]
    fn a_grown_finished_without_a_note_carries_a_phrase_of_its_engraving() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [_, _, con_nota] = del_boceto(&app.pane_ref(100));
        let sin_nota = Aviso {
            nota: None,
            ..con_nota.clone()
        };
        let celda = 7.5;
        let datos = |aviso, grabado, vuelta, lang| Datos {
            aviso,
            botones: &[],
            queda: Some(0.6),
            lista: false,
            donde: "kiosko-api · ahora".into(),
            grabado,
            vuelta,
            letra: UI_FONT,
            celda,
            advance: app.ui_advance,
            lang,
            soltado: false,
            reducir: false,
        };
        for g in ROTAN {
            let claves = frases(g);
            assert!(claves.len() >= 2, "{g:?}");
            for lang in ["es", "en"] {
                // La que le toca es de su grabado, y la siguiente vuelta trae otra.
                for vuelta in 0..=claves.len() {
                    let d = datos(&sin_nota, g, vuelta, lang);
                    assert_eq!(
                        frase(&d),
                        Some(t(lang, claves[vuelta % claves.len()])),
                        "{g:?}"
                    );
                }
                // Con nota no lleva.
                assert_eq!(frase(&datos(&con_nota, g, 0, lang)), None, "{g:?}");
                // Cada una cabe en un renglón, en la letra en que se dibuja.
                for k in claves {
                    let texto = t(lang, k);
                    assert!(texto.len() > 1 && texto != *k, "{k}");
                    let ancho = crate::font::ancho(texto, FRASE_FONT, NOTA);
                    assert!(ancho <= ADENTRO, "{texto}: {ancho}");
                }
            }
            // Y se dibuja, entre el título y lo de abajo, sin cambiar lo que mide el aviso.
            let d = datos(&sin_nota, g, 0, "es");
            let mut e: Element<'_, Message> = cuerpo(&d).into();
            let renderer = crate::header::tests::headless();
            let mut tree = Tree::new(e.as_widget());
            let limites = Limits::new(Size::ZERO, Size::new(ANCHO, 10_000.0));
            let nodo = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
            assert_eq!(nodo.children().len(), 5, "{g:?}");
            assert_eq!(nodo.size().height, TERMINO_MIN - 2.0 * BORDE, "{g:?}");
        }
        // Las vueltas siguen a los grabados: el cuarto aviso vuelve al grabado del primero con la frase siguiente.
        let fila = |n: u64| Fila::Aviso {
            aviso: Box::new(Aviso {
                id: format!("t:{n}"),
                ..sin_nota.clone()
            }),
            botones: Vec::new(),
            queda: None,
            lista: false,
        };
        let mut turnos = Turnos::default();
        turnos.repartir(&[fila(1), fila(2), fila(3), fila(4)], UNIX_EPOCH);
        assert_eq!(turnos.de("t:4"), turnos.de("t:1"));
        assert_eq!(turnos.vuelta("t:4"), turnos.vuelta("t:1") + 1);
    }

    #[test]
    fn the_close_of_a_grown_finished_goes_down_with_its_label() {
        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let app = with_tabs(&["a"], 0);
        let [_, pregunta, termino] = del_boceto(&app.pane_ref(100));
        let sin_nota = Aviso {
            nota: None,
            ..termino.clone()
        };
        let celda = 7.5;
        for aviso in [&sin_nota, &termino, &pregunta] {
            let d = Datos {
                aviso,
                botones: &aviso.botones,
                queda: (aviso.clase == Clase::Termino).then_some(0.6),
                lista: false,
                donde: "kiosko-api · ahora".into(),
                grabado: Grabado::Kabuto,
                vuelta: 0,
                letra: UI_FONT,
                celda,
                advance: app.ui_advance,
                lang: "es",
                soltado: false,
                reducir: false,
            };
            let mut e = aviso_vista(&d);
            let renderer = crate::header::tests::headless();
            let mut tree = Tree::new(e.as_widget());
            let limites = Limits::new(Size::ZERO, Size::new(ANCHO, 10_000.0));
            let nodo = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
            // La placa y, dentro de su borde, las capas: el cuerpo es la tercera y el control la cuarta.
            let capas = &nodo.children()[0];
            let cuerpo = &capas.children()[2];
            let control = &capas.children()[3];
            let boton = control.children()[0].bounds();
            // El botón, que es donde se hace clic, va centrado en el renglón del rótulo.
            let y = control.bounds().y + boton.y;
            let del_control = y + boton.height / 2.0;
            let rotulo =
                cuerpo.bounds().y + cuerpo.children()[0].bounds().y + CABEZA_TOP + CABEZA_H / 2.0;
            assert!(
                (del_control - rotulo).abs() <= 0.5,
                "{}: la × en {del_control}, el rótulo en {rotulo}",
                aviso.id
            );
            assert_eq!(boton.height, CTL, "{}", aviso.id);
        }
    }

    #[test]
    fn a_finished_is_as_tall_as_a_question_and_shows_the_same_engraving() {
        let app = with_tabs(&["a"], 0);
        let [permiso, pregunta, termino] = del_boceto(&app.pane_ref(100));
        let celda = 7.5;
        let cerca = |a: f32, b: f32| (a - b).abs() < 1e-3;
        // La pregunta y el permiso miden lo que medían, con el grabado donde estaba y el texto de 44 celdas.
        let de_pregunta = alto_del_aviso(&pregunta, celda, 1);
        assert!(cerca(de_pregunta, 125.35), "{de_pregunta}");
        let de_permiso = alto_del_aviso(&permiso, celda, 1);
        assert!(cerca(de_permiso, 153.475), "{de_permiso}");
        assert_eq!(columnas(celda), 44);
        let estoico = lugar_del_grabado(Grabado::Estoico);
        assert_eq!((estoico.y, estoico.height), (-8.0, 190.0));
        assert!(cerca(estoico.x + estoico.width, ANCHO - 2.0 * BORDE - 28.0));
        // Un Terminó, con nota de un renglón o sin ella, mide lo que la pregunta, y de su grabado se ve lo mismo.
        let visto = |g: Grabado, alto: f32| {
            let placa = Rectangle::new(
                Point::ORIGIN,
                Size::new(ANCHO - 2.0 * BORDE, alto - 2.0 * BORDE),
            );
            lugar_del_grabado(g).intersection(&placa)
        };
        let sin_nota = Aviso {
            nota: None,
            ..termino.clone()
        };
        for aviso in [&sin_nota, &termino] {
            let h = alto_del_aviso(aviso, celda, 1);
            assert!(h >= de_pregunta, "{}: {h}", aviso.id);
            for g in ROTAN {
                assert_eq!(visto(g, h), visto(g, de_pregunta), "{} con {g:?}", aviso.id);
            }
        }
        // Uno con nota de dos renglones ya mide más que la pregunta por su texto: no crece, y su grabado va a la misma
        // escala y en el mismo lugar, aunque de él se vea un poco más abajo.
        let dos_notas = Aviso {
            nota: Some("y".repeat(300)),
            ..termino
        };
        assert_eq!(notas(&dos_notas, celda).len(), 2);
        let h = alto_del_aviso(&dos_notas, celda, 1);
        assert!(h > de_pregunta, "{h}");
        assert_eq!(h, alto_justo(&dos_notas, celda, 1));
        for g in ROTAN {
            let lugar = lugar_del_grabado(g);
            assert_eq!((lugar.y, lugar.height), (ARTE_TOP, ARTE_H), "{g:?}");
            assert!(
                cerca(lugar.x + lugar.width, ANCHO - 2.0 * BORDE - ARTE_DERECHA),
                "{g:?}"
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
        let cortados = con_tope(largo, RENGLONES, 44);
        assert_eq!(cortados.len(), 3);
        assert_eq!(cortados[2], format!("{}…", "x".repeat(43)));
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
    /// `TSUBA_AVISOS_CASO=termino` va también el Terminó; con `TSUBA_AVISOS_CASO=busto`, un Terminó sin nota, la
    /// pregunta y un permiso de detalle largo, cada uno con uno de los tres grabados; con `TSUBA_AVISOS_CASO=lista`, dos
    /// preguntas cuyas opciones van en lista; con `TSUBA_AVISOS_CASO=frases`, tres Terminós sin nota con su frase; con
    /// `TSUBA_AVISOS_CASO=ancha`, títulos de dos renglones y opciones en lista hasta «Ir ›».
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
        let (celda, advance) = (app.celda_de_avisos(), app.ui_advance);
        let fila = |aviso: Aviso, queda| Fila::Aviso {
            botones: aviso.botones.clone(),
            lista: cabe_en_la_fila(&aviso, celda, advance).lista,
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
        } else if caso.as_deref() == Ok("frases") {
            // Tres Terminós sin nota: cada uno con su grabado y su frase.
            let sin_nota = |n: u64, titulo: &str| Aviso {
                id: format!("{}:{n}", termino.id),
                titulo: titulo.into(),
                nota: None,
                ..termino.clone()
            };
            app.avisos_filas = vec![
                fila(sin_nota(1, "Busto y nacen en"), Some(0.62)),
                fila(sin_nota(2, "Corte de caja"), Some(0.4)),
                fila(sin_nota(3, "Lados por proyecto"), Some(0.2)),
            ];
        } else if caso.as_deref() == Ok("lista") {
            // La pregunta de Javier, como la manda el plugin: sin «(Recomendado)» y con la recomendada rellena; y otra
            // con una opción que no cabe ni sola en su renglón.
            let javier = Aviso {
                titulo: "¿Cómo dejo los tres avisos?".into(),
                botones: vec![
                    boton("Centrar el Terminó", "pregunta:0:1797001200", false, true),
                    boton(
                        "Los tres del mismo alto",
                        "pregunta:1:1797001200",
                        false,
                        false,
                    ),
                    boton("Grabados alineados", "pregunta:2:1797001200", false, false),
                ],
                ..pregunta.clone()
            };
            let larga = Aviso {
                id: format!("{}:larga", pregunta.id),
                titulo: "¿Qué hago con el corte?".into(),
                botones: vec![
                    boton("Aparte", "pregunta:0:1", false, false),
                    boton(
                        "Dentro del corte, con las propinas del turno",
                        "pregunta:1:1",
                        false,
                        false,
                    ),
                ],
                ..pregunta
            };
            app.avisos_filas = vec![fila(javier, None), fila(larga, None)];
        } else if caso.as_deref() == Ok("ancha") {
            // Las de la prueba de Javier: títulos de dos renglones, uno cortado con «…», y opciones en lista hasta
            // «Ir ›»; abajo, un Terminó de título largo, que sigue en uno.
            let javier = Aviso {
                titulo: "Prueba 3 (contesta en la terminal tras 60 s, sin tocar el aviso)".into(),
                botones: vec![
                    boton(
                        "Centrar el Terminó (Recomendado)",
                        "pregunta:0:1797001200",
                        false,
                        true,
                    ),
                    boton(
                        "Los tres del mismo alto",
                        "pregunta:1:1797001200",
                        false,
                        false,
                    ),
                    boton(
                        "Dentro del corte, con las propinas del turno",
                        "pregunta:2:1797001200",
                        false,
                        false,
                    ),
                ],
                ..pregunta.clone()
            };
            let permiso = Aviso {
                titulo: "Correr las pruebas de kiosko-api con la base de datos de pruebas y luego subir el reporte".into(),
                ..permiso
            };
            let termino = Aviso {
                titulo: "Prueba 3 (contesta en la terminal tras 60 s, sin tocar el aviso)".into(),
                nota: None,
                ..termino
            };
            app.avisos_filas = vec![
                fila(javier, None),
                fila(permiso, None),
                fila(termino, Some(0.62)),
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
