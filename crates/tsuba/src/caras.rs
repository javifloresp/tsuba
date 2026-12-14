//! Las caras de los proyectos: 19 × 19 px tramados con Bayer 8 × 8, en la tinta del tema sobre transparente.
//!
//! Sin elección, la cara es la imagen del repo (`imagen_del_repo`); si no hay o no se puede leer, el kanji del nombre
//! (`kanji_del_nombre`), y si el nombre no se traduce, uno genérico de Bushidō (`kanji_generico`). La que elige la
//! persona (`Cara::Kanji`, `Cara::Imagen`) gana; una imagen elegida que no se puede leer cae al orden de siempre.
//!
//! Toda fuente se vuelve una imagen gris, de 0 a 1 sobre negro: un kanji o un SVG, su silueta en blanco; un raster con
//! transparencias de verdad, su alfa (también su silueta, sea clara u oscura), y uno opaco, su luminancia. Se encaja en
//! el cuadro conservando la proporción y se trama: un pixel lleva tinta si su gris supera el umbral de Bayer. `tramar`
//! lee el disco y rasteriza: nunca en el hilo de la interfaz, sino en el de `Tramador`, de una cara a la vez. De ahí
//! sale solo la forma; el color se lo pone la interfaz al dibujarla (`Tramada::en_tinta`, `Tramada::en_negro`).
//!
//! Una cara que sale de un kanji lo guarda (`Tramada::kanji`) y se dibuja como letra nítida (`dibujar`, M4): tramado en
//! 19 × 19 puntos salía como mancha. La trama queda de respaldo, para cuando ninguna fuente tiene su glifo.

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use cosmic_text::{Buffer, Shaping, SwashContent, fontdb};
use iced::advanced::graphics::text::{font_system, to_attributes};
use iced::futures::channel::oneshot;
use iced::widget::canvas::Path as Path2;
use iced::widget::canvas::path::lyon_path::PathEvent;
use iced::widget::canvas::path::lyon_path::iterator::PathIterator;
use iced::widget::canvas::path::lyon_path::math::{Point as Punto, Transform, Vector};
use iced::widget::image::{FilterMethod, Handle};
use iced::widget::text::LineHeight;
use iced::widget::{container, image, text};
use iced::{Color, Element, Font, font};

use crate::app::Message;
use crate::finder::plain;
use crate::font::{FONTS, Fonts};
use crate::icons::trazo;
use crate::look::{self, GHOST_FONT, fade};
use crate::proyecto::{ProyectoId, nombre_por_omision};
use crate::proyectos::{Cara, Proyecto};
use crate::tinte::{Tenida, tenir};

/// El lado de una cara, en px de su lienzo.
pub const FACE_PX: u32 = 19;

/// La matriz de Bayer de 8 × 8 del boceto: cada paso dobla la anterior, la multiplica por 4 y le suma el cuadrante
/// (0 arriba a la izquierda, 2 arriba a la derecha, 3 abajo a la izquierda, 1 abajo a la derecha).
pub const BAYER: [[u8; 8]; 8] = bayer();

const fn bayer() -> [[u8; 8]; 8] {
    const QUADRANT: [[u8; 2]; 2] = [[0, 2], [3, 1]];
    let mut m = [[0u8; 8]; 8];
    let mut s = 1;
    while s < 8 {
        let prev = m;
        let mut y = 0;
        while y < 2 * s {
            let mut x = 0;
            while x < 2 * s {
                m[y][x] = prev[y % s][x % s] * 4 + QUADRANT[(y >= s) as usize][(x >= s) as usize];
                x += 1;
            }
            y += 1;
        }
        s *= 2;
    }
    m
}

/// Una cara: `alfa`, su forma, es el alfa de cada pixel de `FACE_PX` × `FACE_PX`, 0 o 255. No lleva color: se trama en
/// otros hilos, donde el tema activo no existe, y la tiñe el de la interfaz al dibujarla (`en_tinta`, `en_negro`). Otra
/// forma es otra `Tramada`: una vez teñida, `alfa` no se vuelve a mirar. `kanji`, el de la cara si sale de uno; `alfa`
/// se llena igual, de respaldo (`dibujar`).
#[derive(Clone, Debug)]
pub struct Tramada {
    pub alfa: Vec<u8>,
    pub fuente: Fuente,
    pub kanji: Option<char>,
    tenidas: Arc<Tenidas>,
}

/// Las imágenes ya teñidas de una cara (`en_tinta`, `en_negro`). Los clones de la cara las comparten: el riel la
/// clona en cada cuadro, y con una imagen nueva cada vez se volvería a subir.
#[derive(Debug, Default)]
struct Tenidas {
    tinta: Tenida,
    negro: Tenida,
}

impl Tramada {
    pub(crate) fn new(alfa: Vec<u8>, fuente: Fuente, kanji: Option<char>) -> Tramada {
        Tramada {
            alfa,
            fuente,
            kanji,
            tenidas: Arc::default(),
        }
    }

    /// La imagen de la cara en la tinta del tema. Solo en el hilo de la interfaz: en otro, el tema es siempre hueso.
    pub fn en_tinta(&self) -> Handle {
        self.tenida(&self.tenidas.tinta, look::tinta())
    }

    /// La imagen de la cara en `look::negro`, para la pastilla hueso del cajón. Como `en_tinta`, solo en el hilo de la
    /// interfaz.
    pub fn en_negro(&self) -> Handle {
        self.tenida(&self.tenidas.negro, look::negro())
    }

    fn tenida(&self, guardada: &Tenida, color: Color) -> Handle {
        guardada.en(color, || tenir(FACE_PX, FACE_PX, &self.alfa, color, false))
    }
}

/// Dos caras son la misma si lo son su forma, su fuente y su kanji, sin importar de qué color estén teñidas.
impl PartialEq for Tramada {
    fn eq(&self, other: &Tramada) -> bool {
        (&self.alfa, self.fuente, self.kanji) == (&other.alfa, other.fuente, other.kanji)
    }
}

/// De dónde salió una cara.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fuente {
    Repo,
    KanjiDelNombre,
    KanjiGenerico,
    Elegida,
}

/// La lista corta de nombres que se traducen a un kanji: se comparan en minúsculas y sin `-_.`. 道 no está: es de
/// «Sueltas».
const NOMBRES: &[(&[&str], char)] = &[
    (&["kiosko", "kiosk", "tienda", "shop", "store"], '店'),
    (&["mictlan"], '冥'),
    (&["tsuba"], '鍔'),
    (&["agua", "water"], '水'),
    (&["fuego", "fire"], '火'),
    (&["tierra", "earth"], '土'),
    (&["viento", "wind"], '風'),
    (&["sol", "sun"], '日'),
    (&["luna", "moon"], '月'),
    (&["estrella", "star"], '星'),
    (&["cielo", "sky"], '空'),
    (&["mar", "sea", "ocean", "oceano"], '海'),
    (&["rio", "river"], '川'),
    (&["montana", "mountain"], '山'),
    (&["bosque", "forest"], '森'),
    (&["arbol", "tree"], '木'),
    (&["flor", "flower"], '花'),
    (&["piedra", "roca", "stone", "rock"], '石'),
    (&["oro", "gold"], '金'),
    (&["luz", "light"], '光'),
    (&["musica", "music"], '楽'),
    (&["libro", "book"], '本'),
    (&["casa", "home", "house"], '家'),
    (&["corazon", "heart"], '心'),
    (&["tiempo", "time", "reloj", "clock"], '時'),
    (&["nube", "cloud"], '雲'),
    (&["rayo", "thunder", "lightning"], '雷'),
    (&["lluvia", "rain"], '雨'),
    (&["nieve", "snow"], '雪'),
    (&["dragon"], '竜'),
    (&["gato", "cat"], '猫'),
    (&["espada", "sword"], '剣'),
    (&["mapa", "map"], '図'),
];

/// Los kanji genéricos de Bushidō, en el orden en que los elige `kanji_generico`.
const BUSHIDO: [char; 7] = ['義', '勇', '仁', '礼', '誠', '忠', '忍'];

/// La cara de «Sueltas».
pub(crate) const SUELTAS: char = '道';

/// Lo que llena el kanji de su cuadro, en su lado más largo.
const KANJI_FILL: f32 = 0.85;

/// El tamaño del kanji nítido, por lado de su cuadro: 24 px en la celda de 40 del riel (`.kanji` del boceto marco v2).
const KANJI_LADO: f32 = 0.6;

/// La opacidad de una cara tramada encendida y la de las demás; y la de la negra sobre la pastilla hueso del cajón
/// (`.op.on .kj` del boceto del cajón).
const ON_ALPHA: f32 = 0.85;
const OFF_ALPHA: f32 = 0.55;
const PASTILLA_ALPHA: f32 = 0.8;

/// Cada pixel de la cara se muestrea así de fino al rasterizar un SVG o un kanji: 8 × 8 muestras por pixel.
const FINE: usize = 8;

/// Lo más que se lee de una imagen, en bytes, y lo más que puede medir de lado antes de decodificarla.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SIDE: u32 = 1024;

/// Una imagen cuya cara queda con menos tinta media que esto, o con más, no dice nada: casi vacía o casi llena.
const MEDIA_MIN: f32 = 0.04;
const MEDIA_MAX: f32 = 0.90;

/// Un raster con al menos esta parte de sus pixeles transparentes (alfa < 128) se lee por su alfa: su silueta.
const TRANSPARENTES: f32 = 0.05;

/// Lo más que se aplana de un SVG, en aristas entre todos sus `<path>`, y lo más lejos del cuadro que puede caer un
/// punto de control, en lados del cuadro: un número enorme en un `d` o un `viewBox` diminuto no se come la memoria.
const MAX_ARISTAS: usize = 50_000;
const LEJOS: f32 = 4.0;
/// El lado más chico de un `viewBox` que se acepta.
const MIN_VIEW: f32 = 1e-3;

/// Lo que no se puede dibujar como sus `<path>`: otras figuras, texto, imágenes, reusos, y lo que guarda trazos que no
/// se pintan tal cual (recortes, máscaras, patrones, símbolos, marcadores y un `<svg>` dentro de otro).
const NO_SE_LEEN: [&str; 15] = [
    "circle", "rect", "polygon", "ellipse", "line", "polyline", "text", "image", "use", "clipPath",
    "mask", "pattern", "symbol", "marker", "svg",
];

/// Dónde se busca la imagen del repo, en orden.
const IMAGENES: [&str; 8] = [
    ".github/icon.svg",
    ".github/icon.png",
    "icon.png",
    "assets/icon.png",
    "public/favicon.png",
    "favicon.png",
    "public/favicon.svg",
    "favicon.svg",
];

/// Una imagen gris: luminancia de 0 a 1, fila por fila, y cuánto del lado de la cara llena su lado más largo.
struct Gris {
    w: usize,
    h: usize,
    v: Vec<f32>,
    lleno: f32,
}

/// El kanji de la lista corta para `nombre`: con «dueño/repo», solo cuenta el repo. Primero el nombre entero en
/// minúsculas, sin tildes (`finder::plain`, como el cajón) y sin `-_.` («Kios_Ko» → kiosko, «Río» → rio), luego cada
/// una de sus palabras («tsuba-app» → tsuba).
pub fn kanji_del_nombre(nombre: &str) -> Option<char> {
    let repo: String = nombre
        .rsplit('/')
        .next()
        .unwrap_or(nombre)
        .chars()
        .flat_map(plain)
        .collect();
    let separador = |c: char| matches!(c, '-' | '_' | '.');
    let entero: String = repo.chars().filter(|c| !separador(*c)).collect();
    let buscar = |palabra: &str| {
        NOMBRES
            .iter()
            .find(|(nombres, _)| nombres.contains(&palabra))
            .map(|(_, k)| *k)
    };
    buscar(&entero).or_else(|| {
        repo.split(separador)
            .filter(|p| !p.is_empty())
            .find_map(buscar)
    })
}

/// Uno de los siete kanji de Bushidō, siempre el mismo para el mismo nombre: `hash_del_nombre`, módulo 7.
pub fn kanji_generico(nombre: &str) -> char {
    BUSHIDO[(hash_del_nombre(nombre) % BUSHIDO.len() as u64) as usize]
}

/// FNV-1a de 64 bits de `nombre` en minúsculas: con él se eligen el kanji genérico y el grabado (`grabados::por_nombre`)
/// de un proyecto.
pub fn hash_del_nombre(nombre: &str) -> u64 {
    nombre
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// La primera de `IMAGENES` que existe en `root`. Lee el disco.
pub fn imagen_del_repo(root: &Path) -> Option<PathBuf> {
    IMAGENES
        .iter()
        .map(|rel| root.join(rel))
        .find(|path| path.is_file())
}

/// La cara de `p`: la elegida si se puede, si no la del repo, la del kanji de su nombre o la genérica. Lee el disco y
/// rasteriza: nunca en el hilo de la interfaz.
pub fn tramar(p: &Proyecto) -> Tramada {
    let elegida = match &p.cara {
        Some(Cara::Kanji(k)) => Some((encajar(&kanji(*k)), Some(*k))),
        Some(Cara::Imagen(path)) => silueta(path).map(|v| (v, None)),
        Some(Cara::Repo) | None => None,
    };
    if let Some((v, k)) = elegida {
        return tramada(&v, Fuente::Elegida, k);
    }
    let root = match &p.id {
        ProyectoId::Repo(root) => root,
        ProyectoId::Sueltas => return tramar_sueltas(),
    };
    if let Some(v) = imagen_del_repo(root).and_then(|path| silueta(&path)) {
        return tramada(&v, Fuente::Repo, None);
    }
    let nombre = p
        .nombre
        .clone()
        .unwrap_or_else(|| nombre_por_omision(&p.id, p.origin.as_deref()));
    match kanji_del_nombre(&nombre) {
        Some(k) => tramar_kanji(k, Fuente::KanjiDelNombre),
        None => tramar_kanji(kanji_generico(&nombre), Fuente::KanjiGenerico),
    }
}

/// La imagen del repo en `root` (`imagen_del_repo`) y su cara, si se puede leer. Lee el disco: nunca en el hilo de la
/// interfaz.
pub fn tramar_del_repo(root: &Path) -> Option<(PathBuf, Tramada)> {
    let path = imagen_del_repo(root)?;
    let v = silueta(&path)?;
    Some((path, tramada(&v, Fuente::Repo, None)))
}

/// La cara de una imagen tuya, como elegida; `None` si no se puede leer. Lee el disco: nunca en el hilo de la interfaz.
pub fn tramar_imagen(path: &Path) -> Option<Tramada> {
    silueta(path).map(|v| tramada(&v, Fuente::Elegida, None))
}

/// El hilo que trama las caras, una a la vez y en el orden en que se piden: los kanji se rasterizan con el candado de
/// `FONTS`, el mismo que usa la rejilla, y un hilo por cara se lo disputaría con ella. Cada encargo vuelve por su
/// propio canal; el hilo termina cuando se suelta el `Tramador`.
pub struct Tramador(mpsc::Sender<Encargo>);

enum Encargo {
    Proyectos(Vec<Proyecto>, oneshot::Sender<Vec<(ProyectoId, Tramada)>>),
    Genericas(oneshot::Sender<Vec<(char, Tramada)>>),
}

impl Tramador {
    /// Arranca el hilo. Si no arranca, cada encargo vuelve cancelado.
    pub fn nuevo() -> Tramador {
        let (tx, rx) = mpsc::channel();
        let arranco = std::thread::Builder::new()
            .name("tsuba-caras".into())
            .spawn(move || {
                for encargo in rx {
                    match encargo {
                        Encargo::Proyectos(proyectos, listo) => {
                            let caras = proyectos.into_iter().map(|p| (p.id.clone(), tramar(&p)));
                            let _ = listo.send(caras.collect());
                        }
                        Encargo::Genericas(listo) => {
                            let _ = listo.send(tramar_genericas());
                        }
                    }
                }
            });
        if let Err(err) = arranco {
            eprintln!("tsuba: no arrancó el hilo de las caras: {err}");
        }
        Tramador(tx)
    }

    /// Las caras de `proyectos` (`tramar`), en su orden, cuando el hilo llegue a ellas.
    pub fn tramar(
        &self,
        proyectos: Vec<Proyecto>,
    ) -> oneshot::Receiver<Vec<(ProyectoId, Tramada)>> {
        let (listo, caras) = oneshot::channel();
        let _ = self.0.send(Encargo::Proyectos(proyectos, listo));
        caras
    }

    /// Las caras genéricas (`tramar_genericas`), cuando el hilo llegue a ellas.
    pub fn genericas(&self) -> oneshot::Receiver<Vec<(char, Tramada)>> {
        let (listo, caras) = oneshot::channel();
        let _ = self.0.send(Encargo::Genericas(listo));
        caras
    }
}

/// Las caras que se ven mientras llega la de un proyecto: los siete kanji de Bushidō, en su orden, y 道 de «Sueltas».
pub(crate) fn tramar_genericas() -> Vec<(char, Tramada)> {
    BUSHIDO
        .iter()
        .map(|&k| (k, tramar_kanji(k, Fuente::KanjiGenerico)))
        .chain([(SUELTAS, tramar_sueltas())])
        .collect()
}

/// La cara de «Sueltas»: 道, su kanji genérico.
pub fn tramar_sueltas() -> Tramada {
    tramar_kanji(SUELTAS, Fuente::KanjiGenerico)
}

/// La cara del kanji `k`, que lo guarda.
fn tramar_kanji(k: char, fuente: Fuente) -> Tramada {
    tramada(&encajar(&kanji(k)), fuente, Some(k))
}

/// La cara `t` en un cuadro de `side` × `side`, encendida si `activa` y al `alpha` de su capa. Una cara de kanji va
/// como letra nítida (M4), en `GHOST_FONT` a `side` × `KANJI_LADO` y en `look::kanji` (`look::kanji_on` la encendida),
/// opacos. Sin kanji, o si ninguna fuente tiene su glifo (`tiene_glifo`), la trama de siempre, sin suavizar, al
/// múltiplo de `FACE_PX` más grande que cabe dentro de un borde de 1 px (38 en la celda de 40), y al menos a `FACE_PX`:
/// así cada punto mide lo mismo.
pub fn dibujar<'a>(t: &Tramada, side: f32, activa: bool, alpha: f32) -> Element<'a, Message> {
    let glifo = t.kanji.is_some_and(tiene_glifo);
    dibujar_con(t, side, activa, alpha, glifo)
}

/// `dibujar`, con lo que diría `tiene_glifo` ya dicho en `glifo`.
fn dibujar_con<'a>(
    t: &Tramada,
    side: f32,
    activa: bool,
    alpha: f32,
    glifo: bool,
) -> Element<'a, Message> {
    let (kanji, opacidad) = if activa {
        (look::kanji_on(), ON_ALPHA)
    } else {
        (look::kanji(), OFF_ALPHA)
    };
    cara(t, side, glifo, (kanji, Tramada::en_tinta, opacidad), alpha)
}

/// La cara `t` sobre la pastilla hueso del renglón elegido del cajón, en un cuadro de `side` × `side` y al `alpha` de
/// su capa: como `dibujar`, pero el kanji en `look::kanji_en_pastilla`, opaco, y la trama en `look::negro`
/// (`Tramada::en_negro`), porque en tinta no se vería sobre el hueso.
pub fn dibujar_en_pastilla<'a>(t: &Tramada, side: f32, alpha: f32) -> Element<'a, Message> {
    let glifo = t.kanji.is_some_and(tiene_glifo);
    cara(
        t,
        side,
        glifo,
        (look::kanji_en_pastilla(), Tramada::en_negro, PASTILLA_ALPHA),
        alpha,
    )
}

/// La cara `t` en su cuadro: el kanji en `kanji` si `glifo`; si no, la trama que da `imagen`, a `opacidad`.
fn cara<'a>(
    t: &Tramada,
    side: f32,
    glifo: bool,
    (kanji, imagen, opacidad): (Color, fn(&Tramada) -> Handle, f32),
    alpha: f32,
) -> Element<'a, Message> {
    let cara: Element<'a, Message> = match t.kanji {
        Some(k) if glifo => text(k.to_string())
            .font(GHOST_FONT)
            .size(side * KANJI_LADO)
            .line_height(LineHeight::Relative(1.0))
            .color(fade(kanji, alpha))
            .into(),
        _ => {
            let lado = ((side - 2.0) / FACE_PX as f32).floor().max(1.0) * FACE_PX as f32;
            image(imagen(t))
                .width(lado)
                .height(lado)
                .filter_method(FilterMethod::Nearest)
                .opacity(opacidad * alpha)
                .into()
        }
    };
    container(cara).center(side).into()
}

/// Si alguna fuente tiene el glifo de `k` en la familia de `GHOST_FONT` o en las de respaldo de cosmic-text. Se le
/// pregunta al `FontSystem` de iced, el que dibuja el texto de la interfaz, una vez por kanji.
pub fn tiene_glifo(k: char) -> bool {
    static VISTOS: Mutex<Vec<(char, bool)>> = Mutex::new(Vec::new());
    let mut vistos = VISTOS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&(_, tiene)) = vistos.iter().find(|(c, _)| *c == k) {
        return tiene;
    }
    let tiene = {
        let mut fonts = font_system()
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let system = fonts.raw();
        let mut buffer = Buffer::new(system, cosmic_text::Metrics::new(16.0, 16.0));
        buffer.set_text(
            system,
            k.encode_utf8(&mut [0; 4]),
            &to_attributes(GHOST_FONT),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(system, false);
        // Sin ninguna fuente que lo tenga, cosmic-text pone el glifo 0 (`.notdef`), el cuadro vacío.
        buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter())
            .next()
            .is_some_and(|g| g.glyph_id != 0)
    };
    vistos.push((k, tiene));
    tiene
}

/// Una imagen del disco ya encajada en la cara, si se puede leer y deja una silueta: con una tinta media fuera de
/// `MEDIA_MIN..=MEDIA_MAX` (casi vacía o casi llena) no se puede leer.
fn silueta(path: &Path) -> Option<Vec<f32>> {
    let v = encajar(&leer_imagen(path)?);
    let media = v.iter().sum::<f32>() / v.len() as f32;
    (MEDIA_MIN..=MEDIA_MAX).contains(&media).then_some(v)
}

/// Una cara ya encajada (`encajar`), tramada: tinta donde su luminancia supera el umbral de Bayer.
fn tramada(v: &[f32], fuente: Fuente, kanji: Option<char>) -> Tramada {
    let side = FACE_PX as usize;
    let alfa = v
        .iter()
        .enumerate()
        .map(|(i, lum)| {
            let (x, y) = (i % side, i / side);
            let threshold = (f32::from(BAYER[y & 7][x & 7]) + 0.5) / 64.0;
            if *lum > threshold { 255 } else { 0 }
        })
        .collect();
    Tramada::new(alfa, fuente, kanji)
}

/// `gris` en la cara, sobre negro: su lado más largo mide `gris.lleno` del de la cara, con la proporción de siempre y
/// centrada. Cada pixel de la cara es el promedio, por área, de lo que le cae de `gris`.
fn encajar(gris: &Gris) -> Vec<f32> {
    let side = FACE_PX as usize;
    let mut out = vec![0.0; side * side];
    if gris.w == 0 || gris.h == 0 {
        return out;
    }
    // Px de la cara por px de `gris`, y dónde empieza `gris` en la cara.
    let k = FACE_PX as f32 * gris.lleno / gris.w.max(gris.h) as f32;
    let ox = (FACE_PX as f32 - gris.w as f32 * k) / 2.0;
    let oy = (FACE_PX as f32 - gris.h as f32 * k) / 2.0;
    // Lo que cubre el pixel `t` de la cara en un eje de `gris` que empieza en `o` y mide `n`: de dónde a dónde.
    let span = |t: usize, o: f32, n: usize| {
        let from = ((t as f32 - o) / k).max(0.0);
        let to = ((t as f32 + 1.0 - o) / k).min(n as f32);
        (from < to).then_some((from, to))
    };
    for ty in 0..side {
        let Some((y0, y1)) = span(ty, oy, gris.h) else {
            continue;
        };
        for tx in 0..side {
            let Some((x0, x1)) = span(tx, ox, gris.w) else {
                continue;
            };
            let mut sum = 0.0;
            for sy in y0.floor() as usize..(y1.ceil() as usize).min(gris.h) {
                let wy = y1.min(sy as f32 + 1.0) - y0.max(sy as f32);
                for sx in x0.floor() as usize..(x1.ceil() as usize).min(gris.w) {
                    let wx = x1.min(sx as f32 + 1.0) - x0.max(sx as f32);
                    sum += gris.v[sy * gris.w + sx] * wx * wy;
                }
            }
            // Un pixel de la cara mide 1 / k² px de `gris`; lo que queda fuera de `gris` es negro.
            out[ty * side + tx] = (sum * k * k).clamp(0.0, 1.0);
        }
    }
    out
}

/// El kanji `k` en la familia de `GHOST_FONT`, blanco sobre negro: la caja de su tinta, que llena `KANJI_FILL` de la
/// cara. Va en el peso del boceto (600, la W6 de la Hiragino Mincho) si la familia lo tiene: en la ligera de
/// `GHOST_FONT` los trazos de 19 px quedan en medio pixel y el tramado los deshace. Si no lo tiene, en el de
/// `GHOST_FONT` (cosmic-text solo toma la familia con un peso que exista). Sin ninguna fuente que lo tenga, una imagen
/// vacía.
fn kanji(k: char) -> Gris {
    let vacio = Gris {
        w: 0,
        h: 0,
        v: Vec::new(),
        lleno: KANJI_FILL,
    };
    let px = (FACE_PX as usize * FINE) as f32;
    let mut texto = [0; 4];
    // Un pánico en otro hilo no deja inservibles las fuentes. El candado no es reentrante: nada aquí lo vuelve a pedir.
    let mut guard = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    let Fonts { system, swash } = &mut *guard;
    let semibold = match GHOST_FONT.family {
        iced::font::Family::Name(family) => system.db().faces().any(|face| {
            face.weight == fontdb::Weight::SEMIBOLD
                && face.families.iter().any(|(f, _)| f == family)
        }),
        _ => false,
    };
    let attrs = to_attributes(if semibold {
        Font {
            weight: font::Weight::Semibold,
            ..GHOST_FONT
        }
    } else {
        GHOST_FONT
    });
    let mut buffer = Buffer::new(system, cosmic_text::Metrics::new(px, px));
    buffer.set_text(
        system,
        k.encode_utf8(&mut texto),
        &attrs,
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(system, false);
    let glyph = buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter())
        .next()
        .map(|g| g.physical((0.0, 0.0), 1.0));
    let image = glyph.and_then(|g| swash.get_image(system, g.cache_key).clone());
    drop(guard);

    let Some(image) = image else {
        return vacio;
    };
    let (w, h) = (
        image.placement.width as usize,
        image.placement.height as usize,
    );
    let v: Vec<f32> = match image.content {
        SwashContent::Mask => image.data.iter().map(|a| f32::from(*a) / 255.0).collect(),
        SwashContent::SubpixelMask => image
            .data
            .chunks_exact(4)
            .map(|p| f32::from(p[0].max(p[1]).max(p[2])) / 255.0)
            .collect(),
        SwashContent::Color => image
            .data
            .chunks_exact(4)
            .map(|p| luminancia(p[0], p[1], p[2], p[3]))
            .collect(),
    };
    if v.len() != w * h {
        return vacio;
    }
    Gris {
        w,
        h,
        v,
        lleno: KANJI_FILL,
    }
}

/// Una imagen del disco: un SVG por su extensión y lo demás con el decodificador de imágenes. `None` si no está, no es
/// un archivo de verdad, es muy grande o no se puede leer. Un FIFO, una terminal o un dispositivo no se abren: abrir
/// un FIFO espera a quien escriba, y el hilo de las caras se quedaría ahí. Se leen a lo más `MAX_BYTES` + 1 bytes.
fn leer_imagen(path: &Path) -> Option<Gris> {
    if !std::fs::metadata(path).ok()?.file_type().is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let svg = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if svg {
        leer_svg(std::str::from_utf8(&bytes).ok()?)
    } else {
        leer_raster(&bytes)
    }
}

/// Un PNG (o lo que el decodificador sepa leer), de hasta `MAX_SIDE` de lado. Con transparencias de verdad (al menos
/// `TRANSPARENTES` de sus pixeles), su alfa: la silueta, sea clara u oscura. Si no, sobre negro, su luminancia por su
/// alfa.
fn leer_raster(bytes: &[u8]) -> Option<Gris> {
    let reader = || {
        ::image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .ok()
    };
    let (w, h) = reader()?.into_dimensions().ok()?;
    if w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let rgba = reader()?.decode().ok()?.into_rgba8();
    let transparentes = rgba.pixels().filter(|p| p[3] < 128).count();
    let por_alfa = transparentes as f32 >= TRANSPARENTES * (w * h) as f32;
    Some(Gris {
        w: w as usize,
        h: h as usize,
        v: rgba
            .pixels()
            .map(|p| {
                if por_alfa {
                    f32::from(p[3]) / 255.0
                } else {
                    luminancia(p[0], p[1], p[2], p[3])
                }
            })
            .collect(),
        lleno: 1.0,
    })
}

/// La luminancia de un pixel sRGB sobre negro, de 0 a 1 (los pesos de Rec. 709, los del crate `image`).
fn luminancia(r: u8, g: u8, b: u8, a: u8) -> f32 {
    let y = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    y / 255.0 * f32::from(a) / 255.0
}

/// Un SVG hecho solo de `<path>` rellenos: cada `d` de blanco sobre negro con su regla (nonzero, o `evenodd` si la
/// dice el trazo o un `<g>` o `<svg>` que lo contiene), en un cuadro de `FINE` muestras por pixel de la cara con su
/// `viewBox` encajado y centrado. `None` si trae algo de `NO_SE_LEEN`, un `transform`, un `<path>` sin relleno, un `d`
/// que no se lee o que sale muy lejos del cuadro, más de `MAX_ARISTAS`, ningún `<path>`, o un `viewBox` (o `width` y
/// `height`) que falta o mide menos de `MIN_VIEW`.
///
/// Un `<path>` queda sin relleno (Ruling R13) con `fill="none"` o `fill: none` en su `style`, cualquiera de los dos;
/// si no pone ninguno, hereda el del `<g>` o `<svg>` más cercano que sí lo pone. Así un ícono de contorno no se lee, y
/// uno de Figma (`fill="none"` en el `<svg>` y el color en cada `<path>`) sí.
fn leer_svg(texto: &str) -> Option<Gris> {
    let mut view: Option<[f32; 4]> = None;
    let mut trazos = Vec::new();
    // Lo que heredan los trazos de cada `<g>` y `<svg>` abiertos: su regla (`true` con `evenodd`) y si van sin relleno.
    let mut abiertos: Vec<(bool, bool)> = Vec::new();
    let mut rest = texto;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        if let Some(r) = rest.strip_prefix("!--") {
            rest = &r[r.find("-->")? + 3..];
            continue;
        }
        if rest.starts_with(['!', '?', '/']) {
            let fin = rest.find('>')?;
            let nombre = local(rest[..fin].trim_start_matches('/').trim());
            if rest.starts_with('/') && matches!(nombre, "g" | "svg") {
                abiertos.pop();
            }
            rest = &rest[fin + 1..];
            continue;
        }
        let (etiqueta, r) = etiqueta(rest)?;
        rest = r;
        let Etiqueta {
            nombre,
            attrs,
            sola,
        } = etiqueta;
        let nombre = local(nombre);
        let attr = |name: &str| attrs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
        if attr("transform").is_some() {
            return None;
        }
        let (par_heredado, sin_relleno_heredado) = abiertos.last().copied().unwrap_or_default();
        let par = match propiedad(&attrs, "fill-rule") {
            Some(regla) => regla == "evenodd",
            None => par_heredado,
        };
        let (fill, fill_estilo) = (attr("fill"), estilo(&attrs, "fill"));
        let sin_relleno = if fill.is_none() && fill_estilo.is_none() {
            sin_relleno_heredado
        } else {
            fill.is_some_and(|f| f.trim() == "none") || fill_estilo == Some("none")
        };
        // Un trazo sin relleno: un dibujo de contorno, no una silueta.
        if nombre == "path" && sin_relleno {
            return None;
        }
        if nombre == "svg" && view.is_none() {
            view = match attr("viewBox") {
                Some(v) => Some(caja(v)?),
                None => Some([0.0, 0.0, largo(attr("width")?)?, largo(attr("height")?)?]),
            };
        } else if NO_SE_LEEN.contains(&nombre) {
            return None;
        } else if nombre == "path"
            && let Some(d) = attr("d")
        {
            trazos.push((trazo(d)?, par));
        }
        if !sola && matches!(nombre, "g" | "svg") {
            abiertos.push((par, sin_relleno));
        }
    }
    let [x, y, w, h] = view?;
    // `caja` y `largo` ya dejan fuera lo que no es finito; un NaN, si llegara, tampoco pasa.
    let chica = |n: f32| n.is_nan() || n < MIN_VIEW;
    if trazos.is_empty() || chica(w) || chica(h) {
        return None;
    }
    let side = FACE_PX as usize * FINE;
    let k = side as f32 / w.max(h);
    let to = Transform::translation(-x, -y)
        .then_scale(k, k)
        .then_translate(Vector::new(
            (side as f32 - w * k) / 2.0,
            (side as f32 - h * k) / 2.0,
        ));
    let lejos = LEJOS * side as f32;
    let cerca = |p: Punto| p.x.abs() <= lejos && p.y.abs() <= lejos;
    let mut v = vec![0.0; side * side];
    let mut aristas = 0;
    for (path, par) in &trazos {
        let path = path.transform(&to);
        let dentro = path.raw().iter().all(|event| match event {
            PathEvent::Begin { at } => cerca(at),
            PathEvent::Line { to, .. } => cerca(to),
            PathEvent::Quadratic { ctrl, to, .. } => cerca(ctrl) && cerca(to),
            PathEvent::Cubic {
                ctrl1, ctrl2, to, ..
            } => cerca(ctrl1) && cerca(ctrl2) && cerca(to),
            PathEvent::End { .. } => true,
        });
        if !dentro {
            return None;
        }
        rellenar(&path, *par, side, &mut v, &mut aristas)?;
    }
    Some(Gris {
        w: side,
        h: side,
        v,
        lleno: 1.0,
    })
}

/// El nombre sin su prefijo de espacio de nombres: `svg:path` es `path`.
fn local(nombre: &str) -> &str {
    nombre.rsplit(':').next().unwrap_or(nombre)
}

/// Una propiedad dentro del `style` de una etiqueta (`fill: none; …`).
fn estilo<'a>(attrs: &Atributos<'a>, name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(n, _)| *n == "style")
        .and_then(|(_, style)| {
            style.split(';').find_map(|decl| {
                let (n, v) = decl.split_once(':')?;
                (n.trim() == name).then(|| v.trim())
            })
        })
}

/// Una propiedad de una etiqueta: en su `style`, que gana, o como atributo.
fn propiedad<'a>(attrs: &Atributos<'a>, name: &str) -> Option<&'a str> {
    estilo(attrs, name).or_else(|| {
        attrs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.trim())
    })
}

/// Los atributos de una etiqueta: nombre y valor, sin las comillas.
type Atributos<'a> = Vec<(&'a str, &'a str)>;

/// Una etiqueta de apertura: su nombre, sus atributos y si se cierra sola (`/>`).
struct Etiqueta<'a> {
    nombre: &'a str,
    attrs: Atributos<'a>,
    sola: bool,
}

/// Una etiqueta de apertura sin el `<`, y lo que sigue a su `>`. Los valores van entre comillas dobles o simples; un
/// atributo sin valor queda vacío. `None` si no se cierra.
fn etiqueta(s: &str) -> Option<(Etiqueta<'_>, &str)> {
    let fin_de_nombre = |c: char| c.is_whitespace() || matches!(c, '/' | '>' | '=');
    let n = s.find(fin_de_nombre)?;
    let (nombre, mut rest) = s.split_at(n);
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start();
        for (fin, sola) in [(">", false), ("/>", true)] {
            if let Some(r) = rest.strip_prefix(fin) {
                return Some((
                    Etiqueta {
                        nombre,
                        attrs,
                        sola,
                    },
                    r,
                ));
            }
        }
        let n = rest.find(fin_de_nombre)?;
        if n == 0 {
            return None;
        }
        let (attr, r) = rest.split_at(n);
        rest = r.trim_start();
        let Some(r) = rest.strip_prefix('=') else {
            attrs.push((attr, ""));
            continue;
        };
        let r = r.trim_start();
        let quote = r.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let r = &r[1..];
        let end = r.find(quote)?;
        attrs.push((attr, &r[..end]));
        rest = &r[end + 1..];
    }
}

/// Un `viewBox`: cuatro números separados por espacios o comas.
fn caja(v: &str) -> Option<[f32; 4]> {
    let mut nums = v
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|n| !n.is_empty())
        .map(|n| n.parse::<f32>().ok().filter(|n| n.is_finite()));
    let caja = [nums.next()??, nums.next()??, nums.next()??, nums.next()??];
    nums.next().is_none().then_some(caja)
}

/// Un `width` o `height` en px, con o sin la unidad.
fn largo(v: &str) -> Option<f32> {
    let v = v.trim();
    v.strip_suffix("px")
        .unwrap_or(v)
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite())
}

/// Rellena `path` (ya en px del cuadro de `side` × `side`) con la regla nonzero, o par-impar con `par`: 1 en cada
/// muestra cuyo centro queda dentro. Cada subtrazo se cierra solo, como al rellenar en un navegador. `aristas` cuenta
/// las de todos los trazos: pasado `MAX_ARISTAS` deja de aplanar (el aplanado es perezoso) y da `None`.
fn rellenar(
    path: &Path2,
    par: bool,
    side: usize,
    v: &mut [f32],
    aristas: &mut usize,
) -> Option<()> {
    let mut edges: Vec<(Punto, Punto)> = Vec::new();
    for event in path.raw().iter().flattened(0.1) {
        let edge = match event {
            PathEvent::Line { from, to } => (from, to),
            PathEvent::End { last, first, .. } if last != first => (last, first),
            _ => continue,
        };
        *aristas += 1;
        if *aristas > MAX_ARISTAS {
            return None;
        }
        edges.push(edge);
    }
    let mut cruces: Vec<(f32, i32)> = Vec::new();
    for row in 0..side {
        let yc = row as f32 + 0.5;
        cruces.clear();
        for (a, b) in &edges {
            let (lo, hi) = if a.y < b.y { (a, b) } else { (b, a) };
            if lo.y <= yc && yc < hi.y {
                let x = lo.x + (yc - lo.y) * (hi.x - lo.x) / (hi.y - lo.y);
                cruces.push((x, if b.y > a.y { 1 } else { -1 }));
            }
        }
        cruces.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in cruces.windows(2) {
            winding += pair[0].1;
            let dentro = if par { winding % 2 != 0 } else { winding != 0 };
            if !dentro {
                continue;
            }
            // Las muestras con el centro entre los dos cruces.
            let from = (pair[0].0 - 0.5).ceil().max(0.0) as usize;
            let to = ((pair[1].0 - 0.5).ceil().max(0.0) as usize).min(side);
            for x in from..to {
                v[row * side + x] = 1.0;
            }
        }
    }
    Some(())
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::look::INK;
    use crate::look::tests::poner;
    use crate::tema::Tema;
    use crate::tema::tests::tema;
    use crate::tinte::tests::{rgba, solo_queda_la_ultima, tintas};

    /// Una carpeta temporal con un repo dentro, `<tmp>/tsuba-caras-<pid>-<n>/<nombre>`, que se borra al soltarla.
    struct Repo {
        base: PathBuf,
        root: PathBuf,
    }

    impl Repo {
        fn new(nombre: &str) -> Repo {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let base = std::env::temp_dir().join(format!("tsuba-caras-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            let root = base.join(nombre);
            fs::create_dir_all(&root).expect("carpeta temporal");
            Repo { base, root }
        }

        fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
            let path = self.root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).expect("carpetas");
            fs::write(&path, bytes).expect("archivo");
            path
        }

        fn proyecto(&self, cara: Option<Cara>) -> Proyecto {
            Proyecto {
                id: ProyectoId::Repo(self.root.clone()),
                nombre: None,
                origin: None,
                lema: None,
                cara,
                usado: 0,
                mesa: None,
                grabado: None,
                lado: None,
            }
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    /// Un PNG de `side` px: un disco claro sobre transparente.
    pub(crate) fn disk_png(side: u32) -> Vec<u8> {
        disk_of(side, [240, 240, 240])
    }

    /// Un PNG de `side` px: un disco opaco de `rgb` sobre transparente.
    fn disk_of(side: u32, [r, g, b]: [u8; 3]) -> Vec<u8> {
        let c = side as f32 / 2.0;
        png(side, side, |x, y| {
            let d = (x as f32 + 0.5 - c).hypot(y as f32 + 0.5 - c);
            if d < c * 0.8 {
                [r, g, b, 255]
            } else {
                [0, 0, 0, 0]
            }
        })
    }

    /// Un PNG de `w` × `h` con el color de cada pixel.
    fn png(w: u32, h: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
        let img = ::image::RgbaImage::from_fn(w, h, |x, y| ::image::Rgba(color(x, y)));
        let mut out = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut out),
            ::image::ImageFormat::Png,
        )
        .expect("PNG");
        out
    }

    /// Cuántos pixeles de tinta tiene una cara; entra en pánico si alguno no es tinta opaca ni transparente.
    fn ink(t: &Tramada) -> usize {
        assert_eq!(t.alfa.len(), (FACE_PX * FACE_PX) as usize);
        assert!(t.alfa.iter().all(|a| matches!(a, 0 | 255)));
        let ink = INK.into_rgba8();
        rgba(&t.en_tinta())
            .2
            .chunks_exact(4)
            .filter(|px| match px {
                p if *p == ink => true,
                [0, 0, 0, 0] => false,
                other => panic!("pixel {other:?} no es tinta ni transparente"),
            })
            .count()
    }

    /// Las pruebas que rasterizan kanji exigen la mincho de `GHOST_FONT`: sin ella fallarían con una cara vacía o de
    /// otra fuente, así que fallan antes y dicen por qué.
    pub(crate) fn ghost_font_installed() {
        let iced::font::Family::Name(family) = GHOST_FONT.family else {
            panic!("GHOST_FONT no nombra una familia");
        };
        let fonts = crate::font::FONTS.lock().unwrap();
        let installed = fonts
            .system
            .db()
            .faces()
            .any(|face| face.families.iter().any(|(f, _)| f == family));
        assert!(
            installed,
            "falta la fuente «{family}» (GHOST_FONT): estas pruebas rasterizan kanji con ella"
        );
    }

    #[test]
    fn bayer_matches_the_mock() {
        // La matriz que arma el boceto (`fichas-transiciones.html`, `const bayer`), impresa aparte.
        let mock: [[u8; 8]; 8] = [
            [0, 32, 8, 40, 2, 34, 10, 42],
            [48, 16, 56, 24, 50, 18, 58, 26],
            [12, 44, 4, 36, 14, 46, 6, 38],
            [60, 28, 52, 20, 62, 30, 54, 22],
            [3, 35, 11, 43, 1, 33, 9, 41],
            [51, 19, 59, 27, 49, 17, 57, 25],
            [15, 47, 7, 39, 13, 45, 5, 37],
            [63, 31, 55, 23, 61, 29, 53, 21],
        ];
        assert_eq!(BAYER, mock);
        let mut seen = [false; 64];
        for v in BAYER.iter().flatten() {
            assert!(!seen[*v as usize], "{v} aparece dos veces");
            seen[*v as usize] = true;
        }
        assert!(seen.iter().all(|s| *s));
    }

    #[test]
    fn names_with_accents_have_their_kanji() {
        // Sin tildes ni eñes, como busca el cajón: la lista las escribe sin ellas.
        assert_eq!(kanji_del_nombre("río"), Some('川'));
        assert_eq!(kanji_del_nombre("Música"), Some('楽'));
        assert_eq!(kanji_del_nombre("javi/montaña-api"), Some('山'));
        assert_eq!(kanji_del_nombre("corazón"), Some('心'));
    }

    #[test]
    fn known_names_have_their_kanji() {
        assert_eq!(kanji_del_nombre("kiosko"), Some('店'));
        assert_eq!(kanji_del_nombre("mictlan"), Some('冥'));
        assert_eq!(kanji_del_nombre("tsuba"), Some('鍔'));
        assert_eq!(kanji_del_nombre("Tsuba-App"), Some('鍔'));
        // Sin `-_.` y en minúsculas, la parte del repo de «dueño/repo», y cada palabra del nombre.
        assert_eq!(kanji_del_nombre("KIOS_KO"), Some('店'));
        assert_eq!(kanji_del_nombre("estudio-ana/kiosko-api"), Some('店'));
        assert_eq!(kanji_del_nombre("javi/agua"), Some('水'));
        assert_eq!(kanji_del_nombre("Water.rs"), Some('水'));
        // El dueño no cuenta: solo el repo.
        assert_eq!(kanji_del_nombre("tsuba/dotfiles"), None);
        assert_eq!(kanji_del_nombre("dotfiles"), None);
        assert_eq!(kanji_del_nombre(""), None);
        assert_eq!(kanji_del_nombre("---"), None);
    }

    #[test]
    fn the_generic_kanji_is_stable() {
        const BUSHIDO: [char; 7] = ['義', '勇', '仁', '礼', '誠', '忠', '忍'];
        let dotfiles = kanji_generico("dotfiles");
        assert!(BUSHIDO.contains(&dotfiles), "{dotfiles}");
        assert_eq!(kanji_generico("dotfiles"), dotfiles);
        // En minúsculas: el mismo nombre con otras mayúsculas da el mismo.
        assert_eq!(kanji_generico("DotFiles"), dotfiles);
        // FNV-1a de 64 bits de «dotfiles», calculado aparte (Python): 0x2731b6c3e17e843f % 7 = 2.
        assert_eq!(dotfiles, '仁');
        // 道 queda para «Sueltas», y los siete salen con nombres distintos.
        let mut seen = [false; 7];
        for n in 0..200 {
            let k = kanji_generico(&format!("proyecto-{n}"));
            assert_ne!(k, '道');
            seen[BUSHIDO.iter().position(|b| *b == k).expect("de Bushidō")] = true;
        }
        assert!(seen.iter().all(|s| *s), "{seen:?}");
    }

    #[test]
    fn a_png_icon_is_used_first() {
        let repo = Repo::new("tsuba");
        repo.write(".github/icon.png", &disk_png(64));
        // Uno más abajo en el orden no cuenta: ya hay uno antes.
        repo.write(
            "favicon.svg",
            b"<svg viewBox=\"0 0 1 1\"><circle r=\"1\"/></svg>",
        );
        assert_eq!(
            imagen_del_repo(&repo.root),
            Some(repo.root.join(".github/icon.png"))
        );
        let face = tramar(&repo.proyecto(None));
        assert_eq!(face.fuente, Fuente::Repo);
        let ink = ink(&face);
        assert!(ink > 100 && ink < 19 * 19, "{ink}");
        // `Cara::Repo` es el orden de siempre.
        assert_eq!(tramar(&repo.proyecto(Some(Cara::Repo))), face);
        // El orden: cada una se toma si las de antes no están.
        let order = [
            ".github/icon.svg",
            ".github/icon.png",
            "icon.png",
            "assets/icon.png",
            "public/favicon.png",
            "favicon.png",
            "public/favicon.svg",
            "favicon.svg",
        ];
        let repo = Repo::new("orden");
        for rel in order.iter().rev() {
            repo.write(rel, b"");
            assert_eq!(imagen_del_repo(&repo.root), Some(repo.root.join(rel)));
        }
        assert_eq!(imagen_del_repo(&Repo::new("vacio").root), None);
    }

    #[test]
    fn a_simple_svg_is_read() {
        let repo = Repo::new("tsuba");
        // Comillas simples, atributos en otro orden, varios `<path>` y un comentario.
        let svg = br##"<?xml version="1.0"?>
            <!-- un <circle> en un comentario no cuenta -->
            <svg xmlns="http://www.w3.org/2000/svg" width='48' viewBox='0 0 24 24' height='48'>
              <title>icono</title>
              <g fill="#fff"><path fill="#fff" d='M4 4h7v16H4z'/>
              <path
                 d="M13 4h7v16h-7z" stroke="none" /></g>
            </svg>"##;
        repo.write(".github/icon.svg", svg);
        let face = tramar(&repo.proyecto(None));
        assert_eq!(face.fuente, Fuente::Repo);
        // Dos barras de 7 × 16 en 24 × 24: un poco más de la mitad del cuadro, centradas.
        let n = ink(&face);
        assert!(n > 60 && n < 19 * 19 - 60, "{n}");
        assert_eq!(face.alfa[0], 0, "la esquina queda vacía");

        // Sin `viewBox`, el de `width` y `height`.
        let repo2 = Repo::new("tsuba");
        repo2.write(
            ".github/icon.svg",
            br#"<svg width="24px" height="24"><path d="M4 4h7v16H4z"/><path d="M13 4h7v16h-7z"/></svg>"#,
        );
        assert_eq!(tramar(&repo2.proyecto(None)), face);

        // Lo que no es `path`, un `transform` o un `d` que no se lee: cae al kanji del nombre.
        for svg in [
            r#"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4z"/><rect width="4" height="4"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><svg:polygon points="0,0 1,1"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><g transform="scale(2)"><path d="M4 4h16v16H4z"/></g></svg>"#,
            r#"<svg viewBox="0 0 24 24"><path transform="rotate(4)" d="M4 4h16v16H4z"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><path d="M4 4 K"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"></svg>"#,
            r#"<svg><path d="M4 4h16v16H4z"/></svg>"#,
            r#"<svg viewBox="0 0 0 24"><path d="M4 4h16v16H4z"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4z"#,
            "no es un svg",
        ] {
            repo.write(".github/icon.svg", svg.as_bytes());
            let face = tramar(&repo.proyecto(None));
            assert_eq!(face.fuente, Fuente::KanjiDelNombre, "{svg}");
        }
    }

    #[test]
    fn without_an_image_the_kanji() {
        ghost_font_installed();
        let repo = Repo::new("tsuba");
        let face = tramar(&repo.proyecto(None));
        assert_eq!(face.fuente, Fuente::KanjiDelNombre);
        let n = ink(&face);
        assert!(n > 40 && n < 19 * 19 / 2, "{n}");
        // Un nombre que no se traduce: el genérico.
        let repo = Repo::new("dotfiles");
        let face = tramar(&repo.proyecto(None));
        assert_eq!(face.fuente, Fuente::KanjiGenerico);
        assert!(ink(&face) > 20);
        // El nombre elegido manda sobre la carpeta, y con `origin` cuenta su repo.
        let mut p = repo.proyecto(None);
        p.nombre = Some("Kiosko".into());
        assert_eq!(tramar(&p).fuente, Fuente::KanjiDelNombre);
        let mut p = repo.proyecto(None);
        p.origin = Some("estudio-ana/mictlan".into());
        assert_eq!(tramar(&p).fuente, Fuente::KanjiDelNombre);
        // Un PNG que no se lee también cae al kanji.
        let repo = Repo::new("tsuba");
        repo.write("icon.png", b"no es un png");
        assert_eq!(tramar(&repo.proyecto(None)).fuente, Fuente::KanjiDelNombre);
    }

    #[test]
    fn a_chosen_face_wins() {
        ghost_font_installed();
        let repo = Repo::new("tsuba");
        repo.write(".github/icon.png", &disk_png(32));
        let face = tramar(&repo.proyecto(Some(Cara::Kanji('勇'))));
        assert_eq!(face.fuente, Fuente::Elegida);
        assert!(ink(&face) > 20);
        // Una imagen elegida que se lee, aunque el repo tenga la suya.
        let mine = repo.write("mia/cara.png", &disk_png(19));
        let chosen = tramar(&repo.proyecto(Some(Cara::Imagen(mine))));
        assert_eq!(chosen.fuente, Fuente::Elegida);
        assert!(ink(&chosen) > 100);
        // Una elegida que no está: el orden de siempre, primero la imagen del repo…
        let missing = Cara::Imagen(repo.root.join("no-existe.png"));
        assert_eq!(
            tramar(&repo.proyecto(Some(missing.clone()))).fuente,
            Fuente::Repo
        );
        // …y sin ella, el kanji del nombre.
        let bare = Repo::new("tsuba");
        assert_eq!(
            tramar(&bare.proyecto(Some(missing))).fuente,
            Fuente::KanjiDelNombre
        );
    }

    #[test]
    fn faces_are_dithered_ink() {
        ghost_font_installed();
        let repo = Repo::new("tsuba");
        let generic = Repo::new("dotfiles");
        let png = Repo::new("png");
        png.write("icon.png", &disk_png(300));
        let svg = Repo::new("svg");
        svg.write(
            "favicon.svg",
            br#"<svg viewBox="0 0 10 20"><path d="M0 0H10V20H0Z"/></svg>"#,
        );
        let faces = [
            tramar(&repo.proyecto(None)),
            tramar(&generic.proyecto(None)),
            tramar(&png.proyecto(None)),
            tramar(&svg.proyecto(None)),
            tramar(&repo.proyecto(Some(Cara::Kanji('忍')))),
            tramar_sueltas(),
        ];
        for face in &faces {
            let n = ink(face);
            assert!(n > 0, "{:?} vacía", face.fuente);
            assert!(n < 19 * 19, "{:?} sin tramar", face.fuente);
        }
        // Un rectángulo blanco de 10 × 20 ocupa la mitad del ancho, centrado: las columnas de los lados sin tinta.
        let svg = &faces[3];
        let column = |x: usize| (0..19).any(|y| svg.alfa[y * 19 + x] != 0);
        assert!(!column(0) && !column(18) && column(9));
        // 道 es de «Sueltas», con su kanji genérico.
        assert_eq!(faces[5].fuente, Fuente::KanjiGenerico);
        assert_ne!(faces[5].alfa, faces[0].alfa);
    }

    #[test]
    fn huge_svgs_fall_back() {
        let repo = Repo::new("tsuba");
        let many = format!(
            r#"<svg viewBox="0 0 24 24"><path d="M0 0{}V24z"/></svg>"#,
            "h0.0001".repeat(MAX_ARISTAS + 10)
        );
        for svg in [
            // Un control enorme: aplanarlo daría miles de millones de aristas.
            r#"<svg viewBox="0 0 24 24"><path d="M0 0Q1e18 1e18 0 1z"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><path d="M0 0C0 1e12 1e12 0 24 24z"/></svg>"#,
            // Un `viewBox` diminuto agranda las coordenadas de siempre.
            r#"<svg viewBox="0 0 1e-9 1e-9"><path d="M0 0H24V24z"/></svg>"#,
            r#"<svg viewBox="0 0 0.01 0.01"><path d="M0 0H24V24z"/></svg>"#,
            r#"<svg viewBox="0 0 24 -24"><path d="M0 0H24V24z"/></svg>"#,
            // Más aristas que `MAX_ARISTAS`, aunque cada una sea pequeña.
            &many,
        ] {
            repo.write(".github/icon.svg", svg.as_bytes());
            let face = tramar(&repo.proyecto(None));
            assert_eq!(face.fuente, Fuente::KanjiDelNombre, "{:.80}", svg);
        }
    }

    #[test]
    fn an_image_is_its_silhouette() {
        let repo = Repo::new("tsuba");
        // Un logo negro sobre transparente: su alfa es la cara.
        repo.write(".github/icon.png", &disk_of(64, [0, 0, 0]));
        let dark = tramar(&repo.proyecto(None));
        assert_eq!(dark.fuente, Fuente::Repo);
        assert!(ink(&dark) > 100, "{}", ink(&dark));
        // Opaco: blanco entero (casi lleno), negro entero (casi vacío) → no se lee y sigue el orden.
        for color in [[255, 255, 255, 255], [0, 0, 0, 255]] {
            repo.write(".github/icon.png", &png(32, 32, |_, _| color));
            assert_eq!(
                tramar(&repo.proyecto(None)).fuente,
                Fuente::KanjiDelNombre,
                "{color:?}"
            );
        }
        // Una elegida casi llena tampoco: sigue el orden de siempre.
        let mine = repo.write("mia.png", &png(16, 16, |_, _| [255, 255, 255, 255]));
        repo.write(".github/icon.png", &disk_of(64, [0, 0, 0]));
        let face = tramar(&repo.proyecto(Some(Cara::Imagen(mine))));
        assert_eq!(face.fuente, Fuente::Repo);
        // Un SVG que cubre todo su `viewBox`, igual. Va primero en el orden, así que tapa al PNG: el kanji.
        repo.write(
            ".github/icon.svg",
            br#"<svg viewBox="0 0 24 24"><path d="M0 0H24V24H0z"/></svg>"#,
        );
        assert_eq!(tramar(&repo.proyecto(None)).fuente, Fuente::KanjiDelNombre);
    }

    #[test]
    fn an_svg_without_fill_falls_back() {
        let repo = Repo::new("tsuba");
        for svg in [
            r#"<svg viewBox="0 0 24 24"><path fill="none" stroke="white" d="M4 4h7v16H4z"/></svg>"#,
            r#"<svg viewBox="0 0 24 24" fill="none"><path stroke="white" d="M4 4h7v16H4z"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><g style="stroke: white; fill : none"><path d="M4 4h7v16H4z"/></g></svg>"#,
            // Cualquiera de las dos formas basta, aunque la otra diga otra cosa.
            r#"<svg viewBox="0 0 24 24"><path fill="none" style="fill: white" d="M4 4h7v16H4z"/></svg>"#,
            r#"<svg viewBox="0 0 24 24"><path fill="white" style="fill:none" d="M4 4h7v16H4z"/></svg>"#,
            // Un ícono de contorno: el `<svg>` sin relleno y sus trazos sin el suyo, aunque otro sí lo tenga.
            r##"<svg viewBox="0 0 24 24" fill="none"><path fill="#fff" d="M4 4h7v16H4z"/><path stroke="#fff" d="M13 4h7v16h-7z"/></svg>"##,
            // Lo que se hereda es lo del `<g>` más cercano, no lo del `<svg>`.
            r##"<svg viewBox="0 0 24 24" fill="#fff"><g fill="none"><path stroke="#fff" d="M4 4h7v16H4z"/></g></svg>"##,
        ] {
            repo.write(".github/icon.svg", svg.as_bytes());
            assert_eq!(
                tramar(&repo.proyecto(None)).fuente,
                Fuente::KanjiDelNombre,
                "{svg}"
            );
        }
    }

    #[test]
    fn the_worker_trames_each_request() {
        use crate::backend::tests::eventually;

        ghost_font_installed();
        let repo = Repo::new("tsuba");
        repo.write(".github/icon.png", &disk_png(64));
        let generic = Repo::new("dotfiles");
        let sueltas = Proyecto {
            id: ProyectoId::Sueltas,
            ..generic.proyecto(None)
        };
        let tramador = Tramador::nuevo();
        // Dos encargos seguidos: el hilo los hace en orden, y cada uno vuelve por su lado.
        let mut caras = tramador.tramar(vec![repo.proyecto(None), generic.proyecto(None), sueltas]);
        let mut genericas = tramador.genericas();
        let mut got = None;
        assert!(eventually(|| {
            got = caras.try_recv().expect("el hilo sigue");
            got.is_some()
        }));
        let got = got.unwrap();
        let ids: Vec<&ProyectoId> = got.iter().map(|(id, _)| id).collect();
        assert_eq!(
            ids,
            [
                &ProyectoId::Repo(repo.root.clone()),
                &ProyectoId::Repo(generic.root.clone()),
                &ProyectoId::Sueltas
            ]
        );
        assert_eq!(got[0].1, tramar(&repo.proyecto(None)));
        assert_eq!(got[0].1.fuente, Fuente::Repo);
        assert_eq!(got[1].1.fuente, Fuente::KanjiGenerico);
        assert_eq!(got[2].1, tramar_sueltas());
        // Las genéricas: los siete de Bushidō y 道, cada uno como lo trama el orden de siempre.
        let mut got = None;
        assert!(eventually(|| {
            got = genericas.try_recv().expect("el hilo sigue");
            got.is_some()
        }));
        let got = got.unwrap();
        let kanji: Vec<char> = got.iter().map(|(k, _)| *k).collect();
        assert_eq!(kanji, ['義', '勇', '仁', '礼', '誠', '忠', '忍', '道']);
        assert_eq!(got[7].1, tramar_sueltas());
        let dotfiles = kanji_generico("dotfiles");
        let (_, cara) = got.iter().find(|(k, _)| *k == dotfiles).unwrap();
        assert_eq!(cara.alfa, tramar(&generic.proyecto(None)).alfa);
    }

    #[test]
    fn a_figma_export_is_a_silhouette() {
        let repo = Repo::new("tsuba");
        for svg in [
            // Como exporta Figma: `fill="none"` en el `<svg>` y el relleno en cada `<path>`.
            r##"<svg width="24" height="24" viewBox="0 0 24 24" fill="none" xmlns="http://www.w3.org/2000/svg">
              <path d="M4 4h7v16H4z" fill="#0F0F0F"/>
              <path fill-rule="evenodd" clip-rule="evenodd" d="M13 4h7v16h-7z" fill="#0F0F0F"/>
            </svg>"##,
            // El relleno en su `style`, o heredado de un `<g>` que lo pone bajo el `<svg>` sin relleno.
            r##"<svg viewBox="0 0 24 24" fill="none"><path style="fill:#fff" d="M4 4h7v16H4z"/><path d="M13 4h7v16h-7z" style="fill: #fff"/></svg>"##,
            r##"<svg viewBox="0 0 24 24" fill="none"><g fill="#fff"><path d="M4 4h7v16H4z"/><path d="M13 4h7v16h-7z"/></g></svg>"##,
            // Un `fill="none"` en algo que no es un trazo (un `<g>` vacío) no cuenta.
            r##"<svg viewBox="0 0 24 24"><g fill="none"/><path d="M4 4h7v16H4z"/><path d="M13 4h7v16h-7z"/></svg>"##,
        ] {
            repo.write(".github/icon.svg", svg.as_bytes());
            let face = tramar(&repo.proyecto(None));
            assert_eq!(face.fuente, Fuente::Repo, "{svg}");
            // Las dos barras de `a_simple_svg_is_read`.
            let n = ink(&face);
            assert!(n > 60 && n < 19 * 19 - 60, "{n}: {svg}");
        }
    }

    #[test]
    fn evenodd_keeps_its_hole() {
        // Dos cuadrados en el mismo sentido: con nonzero el de dentro se llena; con evenodd queda el hueco.
        const RING: &str = "M2 2h20v20H2z M7 7h10v10H7z";
        let repo = Repo::new("tsuba");
        let center = |svg: String| {
            repo.write(".github/icon.svg", svg.as_bytes());
            let face = tramar(&repo.proyecto(None));
            assert_eq!(face.fuente, Fuente::Repo, "{svg}");
            assert!(ink(&face) > 100, "{svg}");
            face.alfa[9 * 19 + 9] != 0
        };
        for hole in [
            format!(r#"<svg viewBox="0 0 24 24"><path fill-rule="evenodd" d="{RING}"/></svg>"#),
            format!(
                r#"<svg viewBox="0 0 24 24"><path style="fill-rule:evenodd" d="{RING}"/></svg>"#
            ),
            format!(
                r#"<svg viewBox="0 0 24 24"><g fill-rule="evenodd"><path d="{RING}"/></g></svg>"#
            ),
            format!(r#"<svg viewBox="0 0 24 24" fill-rule="evenodd"><path d="{RING}"/></svg>"#),
        ] {
            assert!(!center(hole.clone()), "{hole}");
        }
        for filled in [
            format!(r#"<svg viewBox="0 0 24 24"><path d="{RING}"/></svg>"#),
            // La regla de un `<g>` acaba con él, y un `<g/>` no abre nada.
            format!(
                r#"<svg viewBox="0 0 24 24"><g fill-rule="evenodd"></g><g fill-rule="evenodd"/><path d="{RING}"/></svg>"#
            ),
            format!(
                r#"<svg viewBox="0 0 24 24"><g fill-rule="evenodd"><path fill-rule="nonzero" d="{RING}"/></g></svg>"#
            ),
        ] {
            assert!(center(filled.clone()), "{filled}");
        }
    }

    #[test]
    fn images_are_read_with_limits() {
        // El lado se lee del encabezado: uno de más no se decodifica.
        assert!(leer_raster(&png(MAX_SIDE, 1, |_, _| [255; 4])).is_some());
        assert!(leer_raster(&png(MAX_SIDE + 1, 1, |_, _| [255; 4])).is_none());
        assert!(leer_raster(&png(1, MAX_SIDE + 1, |_, _| [255; 4])).is_none());
        // Un dispositivo sin fin elegido como imagen no se abre, y cae al orden de siempre.
        let repo = Repo::new("tsuba");
        let zero = Cara::Imagen(PathBuf::from("/dev/zero"));
        assert_eq!(
            tramar(&repo.proyecto(Some(zero))).fuente,
            Fuente::KanjiDelNombre
        );
        // Una carpeta tampoco se lee.
        let dir = Cara::Imagen(repo.root.clone());
        assert_eq!(
            tramar(&repo.proyecto(Some(dir))).fuente,
            Fuente::KanjiDelNombre
        );
    }

    #[test]
    fn a_fifo_is_not_read() {
        // Abrir un FIFO para leerlo espera a quien escriba: el hilo de las caras se quedaría ahí para siempre.
        let repo = Repo::new("tsuba");
        let fifo = repo.root.join("cara.png");
        let hecho = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo");
        assert!(hecho.success());
        let p = repo.proyecto(Some(Cara::Imagen(fifo.clone())));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send((tramar(&p).fuente, tramar_imagen(&fifo).is_none()));
        });
        let got = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("tramar no se queda esperando al FIFO");
        assert_eq!(got, (Fuente::KanjiDelNombre, true));
    }

    #[test]
    fn previews_trame_only_their_image() {
        let repo = Repo::new("tsuba");
        // Sin imagen en el repo: nada (la hoja dice que no trae).
        assert_eq!(tramar_del_repo(&repo.root), None);
        let icon = repo.write(".github/icon.png", &disk_png(64));
        let (path, cara) = tramar_del_repo(&repo.root).expect("la del repo");
        assert_eq!(path, icon);
        assert_eq!(cara, tramar(&repo.proyecto(None)));
        // Una imagen tuya: tramada como elegida; lo que no se lee, nada, sin caer al kanji.
        let tuya = repo.write("tuya.png", &disk_png(48));
        let vista = tramar_imagen(&tuya).expect("se lee");
        assert_eq!(vista.fuente, Fuente::Elegida);
        assert!(ink(&vista) > 0);
        assert_eq!(vista, tramar(&repo.proyecto(Some(Cara::Imagen(tuya)))));
        let texto = repo.write("notas.txt", b"hola");
        assert_eq!(tramar_imagen(&texto), None);
    }

    #[test]
    fn name_kanji_faces_carry_their_kanji() {
        ghost_font_installed();
        let repo = Repo::new("kiosko");
        let face = tramar(&repo.proyecto(None));
        assert_eq!(face.fuente, Fuente::KanjiDelNombre);
        assert_eq!(face.kanji, Some('店'));
        // La trama se sigue llenando: es el respaldo si ninguna fuente tiene el kanji.
        assert!(ink(&face) > 20);
        // Las otras caras de kanji también lo llevan: la genérica, la elegida y la de «Sueltas».
        let generic = tramar(&Repo::new("dotfiles").proyecto(None));
        assert_eq!(
            (generic.fuente, generic.kanji),
            (Fuente::KanjiGenerico, Some('仁'))
        );
        assert_eq!(
            tramar(&repo.proyecto(Some(Cara::Kanji('勇')))).kanji,
            Some('勇')
        );
        assert_eq!(tramar_sueltas().kanji, Some(SUELTAS));
        for (k, t) in tramar_genericas() {
            assert_eq!(t.kanji, Some(k));
        }
    }

    #[test]
    fn repo_images_carry_no_kanji() {
        let repo = Repo::new("kiosko");
        repo.write(
            ".github/icon.svg",
            br#"<svg viewBox="0 0 24 24"><path d="M4 4h7v16H4z"/><path d="M13 4h7v16h-7z"/></svg>"#,
        );
        let face = tramar(&repo.proyecto(None));
        assert_eq!((face.fuente, face.kanji), (Fuente::Repo, None));
        assert_eq!(
            tramar_del_repo(&repo.root).expect("la del repo").1.kanji,
            None
        );
        // Una imagen elegida tampoco.
        let mine = repo.write("mia/cara.png", &disk_png(19));
        let chosen = tramar(&repo.proyecto(Some(Cara::Imagen(mine))));
        assert_eq!((chosen.fuente, chosen.kanji), (Fuente::Elegida, None));
    }

    #[test]
    fn on_the_pill_the_dither_goes_black() {
        use iced::widget::container;

        use crate::header::tests::{is, px, render};
        use crate::look::NEGRO;

        // Una cara sin kanji (la imagen de un repo) sobre la pastilla hueso: donde lleva tinta, negro al 80 %; donde no,
        // el hueso. En tinta no se vería.
        let face = tramar_sueltas();
        let imagen = Tramada::new(face.alfa.clone(), Fuente::Repo, None);
        assert!(imagen.en_negro() != imagen.en_tinta());
        let side = 40.0;
        let sobre = container(dibujar_en_pastilla(&imagen, side, 1.0))
            .style(|_| container::Style::default().background(INK));
        let pixels = render(sobre.into(), iced::Size::new(side, side));
        let (mut tinta, mut hueso) = (0, 0);
        for y in 0..FACE_PX as usize {
            for x in 0..FACE_PX as usize {
                let seen = px(&pixels, side, (2 * x + 1) as f32, (2 * y + 1) as f32);
                if imagen.alfa[y * FACE_PX as usize + x] == 0 {
                    assert!(is(seen, INK), "({x}, {y}) {seen:?}");
                    hueso += 1;
                } else {
                    // Negro al 80 % sobre el hueso: la tinta al 20 %.
                    let [r, g, b, _] = INK.into_rgba8();
                    let casi = |c: u8| (f32::from(c) * 0.2).round() as u8;
                    assert!(
                        is(seen, Color::from_rgb8(casi(r), casi(g), casi(b))),
                        "({x}, {y}) {seen:?}"
                    );
                    assert!(!is(seen, NEGRO));
                    tinta += 1;
                }
            }
        }
        assert!(tinta > 0 && hueso > 0);
    }

    #[test]
    fn a_kanji_without_glyph_falls_back_to_dither() {
        use crate::header::tests::{px, render};

        ghost_font_installed();
        let face = tramar_sueltas();
        let side = 40.0;
        let size = iced::Size::new(side, side);
        let sin = render(dibujar_con(&face, side, true, 1.0, false), size);
        // Sin glifo, la trama: cada punto, un cuadro de 2 × 2 sin suavizar, con tinta donde la cara la lleva. La imagen
        // de 38 px va en (1, 1), pero tiny-skia la pone en un múltiplo de su escala (`rail::tests::face_matches`): en
        // (0, 0). Se mira el centro de cada cuadro.
        let (mut ink, mut empty) = (None, None);
        for y in 0..FACE_PX as usize {
            for x in 0..FACE_PX as usize {
                let at = |d: usize| (2 * d + 1) as f32;
                let seen = px(&sin, side, at(x), at(y));
                let slot = if face.alfa[y * FACE_PX as usize + x] != 0 {
                    &mut ink
                } else {
                    &mut empty
                };
                assert_eq!(*slot.get_or_insert(seen), seen, "pixel ({x}, {y})");
            }
        }
        assert!(ink.is_some() && empty.is_some() && ink != empty);
        // Con glifo, la letra: no es la trama.
        assert_ne!(render(dibujar_con(&face, side, true, 1.0, true), size), sin);
        // `dibujar` pregunta de verdad: 道 está en la mincho; un carácter que ninguna fuente tiene cae a la trama.
        assert!(tiene_glifo(SUELTAS));
        let nadie = '\u{10FFFD}';
        assert!(!tiene_glifo(nadie));
        let sin_fuente = Tramada {
            kanji: Some(nadie),
            ..face.clone()
        };
        assert_eq!(render(dibujar(&sin_fuente, side, true, 1.0), size), sin);
    }

    /// Una cara sin kanji: se dibuja tramada.
    fn de_imagen() -> Tramada {
        let repo = Repo::new("tsuba");
        tramar_imagen(&repo.write("cara.png", &disk_png(48))).expect("se lee")
    }

    #[test]
    fn a_face_dithered_elsewhere_takes_the_theme_ink() {
        use crate::header::tests::{is, px, render};

        let aztlan = tema("aztlan");
        let _hueso = poner(aztlan);
        // El hilo que la trama está en hueso, como los de la app.
        let face = std::thread::spawn(de_imagen).join().expect("tramada");
        assert_eq!(tintas(&face.en_tinta()), [[0xed, 0xe0, 0xc8]]);
        assert_eq!(tintas(&face.en_negro()), [[0x1b, 0x16, 0x12]]);
        // Y así se dibuja: el centro del disco, encendido, sobre el fondo del tema.
        let side = 40.0;
        let sobre = container(dibujar(&face, side, true, 1.0))
            .style(move |_| container::Style::default().background(aztlan.fondo));
        let pixels = render(sobre.into(), iced::Size::new(side, side));
        let seen = px(&pixels, side, 19.0, 19.0);
        let tinta = look::sobre(aztlan.tinta, ON_ALPHA, aztlan.fondo);
        assert!(is(seen, tinta), "{seen:?}");
    }

    #[test]
    fn changing_theme_retints_the_faces() {
        use crate::header::tests::render;

        let face = de_imagen();
        let side = 40.0;
        let dibujada = || render(dibujar(&face, side, true, 1.0), iced::Size::new(side, side));
        let antes = dibujada();
        {
            let _hueso = poner(tema("aztlan"));
            assert!(dibujada() != antes, "sigue en hueso");
            assert_eq!(tintas(&face.en_tinta()), [[0xed, 0xe0, 0xc8]]);
        }
        assert!(dibujada() == antes, "al volver no sale idéntica");
    }

    #[test]
    fn a_face_keeps_its_handle_while_the_ink_stays() {
        let face = de_imagen();
        let (tinta, negro) = (face.en_tinta(), face.en_negro());
        assert!(tinta != negro);
        // El riel clona la cara en cada cuadro: el clon que se suelta también la recuerda.
        for _ in 0..2 {
            assert!(face.clone().en_tinta() == tinta);
            assert!(face.clone().en_negro() == negro);
        }
        // Una cara que nadie ha dibujado, clonada antes de teñirse.
        let nueva = de_imagen();
        assert!(nueva.clone().en_tinta() == nueva.en_tinta());
        // Otro tema con la misma tinta no la vuelve a teñir.
        let _hueso = poner(Tema {
            peligro: Color::WHITE,
            ..Tema::hueso()
        });
        assert!(face.en_tinta() == tinta);
    }

    #[test]
    fn walking_the_themes_keeps_one_tint() {
        let face = de_imagen();
        let vistas: Vec<Handle> = (0..10)
            .map(|n| {
                let _hueso = poner(Tema {
                    tinta: Color::from_rgb8(200 + n, 0, 0),
                    ..Tema::hueso()
                });
                face.en_tinta()
            })
            .collect();
        solo_queda_la_ultima(&vistas);
    }
}
