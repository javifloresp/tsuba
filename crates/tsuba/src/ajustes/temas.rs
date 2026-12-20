//! Ajustes → Temas (boceto `temas-v2.html`, «B · Galería»; diseño «Temas y Aspecto», §6 y §7c): cada tema es una
//! terminal en chico con sus colores, y abajo van la opacidad de la placa y, en la Mac, el desenfoque de lo que se ve
//! detrás.
//!
//! Elegir uno lo pone en la interfaz, se lo manda a las terminales y lo guarda. Con la flecha apretada, cada repetición
//! solo recolorea la interfaz; las terminales y `tsuba.toml` esperan a que pase `ESPERA` sin otro cambio (T14), o a que
//! se cierre la ventana o la app. La carpeta se lee al mostrar la sección, en otro hilo (T4). El archivo del tema puesto
//! se mira cada `REVISAR_ARCHIVO`, también en otro hilo: si cambia, se vuelve a leer la carpeta y la app va con él. Así
//! sigue a quien lo reescribe, como Ryoku con cada fondo de pantalla.

use std::ops::RangeInclusive;
use std::path::Path;
use std::time::{Duration, SystemTime};

use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path as Trazado};
use iced::widget::scrollable::{AbsoluteOffset, Direction, Scrollbar};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Column, Row, canvas as lienzo, column, container, mouse_area, operation, pin, rich_text, row,
    scrollable, space, span, stack, text,
};
use iced::{
    Center, Color, Element, Fill, Font, Padding, Point, Rectangle, Renderer, Size, Task, Theme,
    mouse,
};
use tsuba_term::{HUESO as PALETA_HUESO, Palette, Rgb};

use super::vista::{BK, PALABRA, ROTULO, TITULO, Trazo, VERSION, bk_color, borde};
use crate::app::{App, CONFIG_NOTICE, Message, one_line};
use crate::bindings::Os;
use crate::config::{BLUR_RANGE, Cambio, OPACITY_RANGE};
use crate::dossier::{con_halo_fuerte, desvanece, linea, raya, rotulo};
use crate::header::{cells, cortar, text_width};
use crate::hojas::Pose;
use crate::idioma::t;
use crate::look::{self, DISPLAY_FONT, GHOST_FONT, UI_FONT, UI_SIZE, fade};
use crate::tema::{OPACIDAD_CLARO, Tema};
use crate::temas::{self, HUESO};

/// El id de la sección en `SECCIONES`.
pub const ID: &str = "temas";
/// Lo que esperan las terminales y `tsuba.toml` sin otro cambio, con la flecha apretada.
pub(super) const ESPERA: Duration = Duration::from_millis(150);
/// Cada cuánto se mira si cambió el archivo del tema puesto.
pub(crate) const REVISAR_ARCHIVO: Duration = Duration::from_secs(2);

/// Cuándo cambió un archivo por última vez y cuánto mide, siguiendo los enlaces; `None` si no está.
pub type Firma = Option<(SystemTime, u64)>;

/// La firma de `path`. Lee el disco: nunca en el hilo de la interfaz.
fn firma(path: &Path) -> Firma {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((m.modified().ok()?, m.len()))
}

// Las medidas del boceto, apretadas a los 620 px de la ventana (§7c). `[tamaño, espacio arriba]` en los textos.

/// El margen de la hoja (`.cuerpo`): el derecho es propio, para que quepa la galería.
pub(super) const HOJA: Padding = Padding {
    top: 30.0,
    right: 34.0,
    bottom: 24.0,
    left: 64.0,
};
/// La cuenta de los temas y la línea de los colores ajustados (`.quien`), en un renglón de `QUIEN_H`.
pub(super) const QUIEN: [f32; 2] = [12.5, 14.0];
pub(super) const QUIEN_H: f32 = 13.0;
/// La galería (`.galeria`): el espacio arriba, su ancho y sus columnas.
const GALERIA_ARRIBA: f32 = 10.0;
const GALERIA_W: f32 = 502.0;
const COLUMNAS: usize = 4;
/// «Oscuros ─── 12» (`.galeria .grupo`): la letra, el alto del renglón, lo que deja arriba y a los lados, y entre sus
/// partes.
const GRUPO: [f32; 2] = [10.5, 8.0];
const GRUPO_H: f32 = 11.0;
const GRUPO_X: f32 = 4.0;
const GRUPO_GAP: f32 = 10.0;
/// La terminal en chico (`.mini`), lo que hay entre una carta y otra, a los lados y abajo, y el nombre (`.carta >
/// span`).
const CARTA: [f32; 2] = [118.0, 48.0];
const CARTA_GAP: [f32; 2] = [10.0, 8.0];
const CARTA_NOMBRE: [f32; 2] = [11.0, 5.0];
const CARTA_H: f32 = CARTA[1] + CARTA_NOMBRE[1] + CARTA_NOMBRE[0];
const CARTA_RADIO: f32 = 6.0;
/// El borde de la elegida: el suyo y el `box-shadow` del boceto, por dentro.
const CARTA_BORDE: f32 = 2.0;
/// El texto de la terminal en chico: su letra, el alto de sus tres renglones y su margen.
const MINI: [f32; 2] = [9.5, 13.0];
const MINI_X: f32 = 8.0;
/// Lo que se ve de una que no se pudo leer.
const ROTA: f32 = 0.6;
const MARCA: &str = "//";
/// La placa (`.opacidad`): el espacio arriba, entre sus dos mitades, y el ancho de cada una.
const OPACIDAD_ARRIBA: f32 = 18.0;
const MITAD_GAP: f32 = 24.0;
const MITAD: f32 = (GALERIA_W - MITAD_GAP) / 2.0;
/// El número de una mitad.
const NUMERO: f32 = 24.0;
/// La etiqueta y el número de un dato (`.dato`): `[tamaño, alto, espacio arriba]`.
pub(super) const DATO_ETIQUETA: [f32; 3] = [10.5, 11.0, 0.0];
pub(super) const DATO_VALOR: [f32; 3] = [40.0, 40.0, 6.0];
/// La raya de 2 px con su punto de 12, en una franja que se puede apretar; su nota (`.cuantos`), y lo que
/// la raya deja arriba y abajo.
const RAYA: f32 = 2.0;
const RAYA_PUNTO: f32 = 6.0;
const RAYA_H: f32 = 16.0;
const RAYA_NOTA: f32 = 3.0;
const NOTA: f32 = 11.0;
/// Lo que miden los textos de arriba de la galería y los de abajo.
const ANTES: f32 = ROTULO + TITULO[2] + TITULO[1] + QUIEN[1] + QUIEN_H + GALERIA_ARRIBA;
const DESPUES: f32 =
    OPACIDAD_ARRIBA + NUMERO + RAYA_NOTA + RAYA_H + RAYA_NOTA + NOTA + QUIEN[1] + QUIEN_H;
/// El grabado (`.arte`), como `vista::ARTE`: más a la derecha y más tenue que el de una sección de plugin, porque la
/// galería le queda encima.
pub(super) const ARTE: [f32; 3] = [0.86, 30.0, 40.0];
pub(super) const ARTE_ALPHA: f32 = 0.4;
const PALABRA_TEMAS: &str = "CHROMA";
const KANJI: &str = "色";
const CARPETA: &str = "~/.config/tsuba/themes";
/// El `scrollable` de la galería.
const GALERIA_ID: &str = "ajustes-temas";

/// Un tema de la galería: su nombre y, si se pudo leer, sus colores.
#[derive(Clone, Debug, PartialEq)]
pub struct Carta {
    pub nombre: String,
    pub tema: Option<Tema>,
}

/// Lo que la app pone de suyo en sus secciones: la opacidad y el desenfoque elegidos, y la fuente de la rejilla con lo que avanza una
/// letra suya por px de tamaño.
#[derive(Clone, Copy)]
pub struct Propio {
    pub opacidad: f32,
    /// Solo en la Mac.
    pub desenfoque: Option<f32>,
    pub rejilla: Font,
    pub rejilla_avance: f32,
    /// El tamaño de la fuente de la rejilla, en puntos, y el alto de un renglón suyo, en px.
    pub tamano: f32,
    pub renglon: f32,
    /// El sistema de los atajos que se listan, y si un plugin atiende los de GitHub.
    pub os: Os,
    pub github: bool,
}

/// Lo que se recuerda de la sección.
#[derive(Debug)]
pub struct Temas {
    /// Los de la última lectura de la carpeta; vacía hasta la primera.
    cartas: Vec<Carta>,
    /// El nombre del tema puesto. Puede no estar en `cartas`, si su archivo se borró.
    pub elegido: String,
    /// El tema puesto todavía no va a las terminales ni a `tsuba.toml`.
    tema_espera: bool,
    /// La opacidad puesta todavía no va a `tsuba.toml`.
    opacidad_espera: bool,
    /// El desenfoque puesto todavía no va a `tsuba.toml`.
    desenfoque_espera: bool,
    /// El número del último cambio con la flecha apretada: el plazo de uno anterior no cuenta.
    pedido: u64,
    /// La última firma vista del archivo del tema puesto, con su nombre.
    archivo: Option<(String, Firma)>,
}

impl Default for Temas {
    fn default() -> Temas {
        Temas {
            cartas: Vec::new(),
            elegido: HUESO.to_owned(),
            tema_espera: false,
            opacidad_espera: false,
            desenfoque_espera: false,
            pedido: 0,
            archivo: None,
        }
    }
}

impl Temas {
    /// Los grupos de la galería, en su orden: la clave de su nombre y sus cartas. Uno que no se pudo leer va con los
    /// oscuros; un grupo sin cartas no sale.
    fn grupos(&self) -> impl Iterator<Item = (&'static str, Vec<&Carta>)> {
        let es_claro = |c: &Carta| c.tema.is_some_and(|t| t.claro);
        let (claros, oscuros): (Vec<_>, Vec<_>) = self.cartas.iter().partition(|c| es_claro(c));
        [("oscuros", oscuros), ("claros", claros)]
            .into_iter()
            .filter(|(_, cartas)| !cartas.is_empty())
    }

    /// El tema a `paso` (1 o −1) del puesto en el orden de la galería, dando la vuelta y sin los que no se pudieron
    /// leer. Si el puesto ya no está, se parte de hueso.
    fn al_lado(&self, paso: i32) -> Option<&Carta> {
        let cartas: Vec<&Carta> = self.grupos().flat_map(|(_, c)| c).collect();
        let lugar = |nombre: &str| cartas.iter().position(|c| c.nombre == nombre);
        let desde = lugar(&self.elegido).or_else(|| lugar(HUESO))? as i32;
        let n = cartas.len() as i32;
        (1..=n)
            .map(|i| cartas[(desde + paso * i).rem_euclid(n) as usize])
            .find(|c| c.tema.is_some() && c.nombre != self.elegido)
    }

    /// Lo que mide la galería entera, y a qué altura empieza la carta del tema puesto, si está.
    fn medidas(&self) -> (f32, Option<f32>) {
        let (mut y, mut puesto) = (0.0, None);
        for (g, (_, cartas)) in self.grupos().enumerate() {
            if g > 0 {
                y += CARTA_GAP[1];
            }
            y += GRUPO[1] + GRUPO_H;
            for renglon in cartas.chunks(COLUMNAS) {
                y += CARTA_GAP[1];
                if renglon.iter().any(|c| c.nombre == self.elegido) {
                    puesto = Some(y);
                }
                y += CARTA_H;
            }
        }
        (y, puesto)
    }
}

/// Lo que se ve de una galería de `alto` en una ventana de `ventana`: entera si cabe con lo demás.
fn visible(alto: f32, ventana: f32) -> f32 {
    alto.min((ventana - HOJA.top - ANTES - DESPUES - HOJA.bottom).max(0.0))
}

/// Las cartas de los temas de `dir`. Lee el disco: nunca en el hilo de la interfaz.
fn leer(dir: &Path) -> Vec<Carta> {
    temas::lista(dir)
        .into_iter()
        .map(|e| Carta {
            tema: e.tema(),
            nombre: e.nombre,
        })
        .collect()
}

impl App {
    /// Vuelve a leer la carpeta en otro hilo. Mientras tanto se ve la lista de antes.
    pub(super) fn leer_temas(&self) -> Task<Message> {
        let dir = self.temas_dir.clone();
        Task::future(async move { tokio::task::spawn_blocking(move || leer(&dir)).await }).then(
            |leidas| leidas.map_or_else(|_| Task::none(), |c| Task::done(Message::TemasLeidos(c))),
        )
    }

    /// Si se mira el archivo del tema puesto: todos menos hueso, que no tiene archivo. Uno de la app sin archivo de la
    /// persona se mira igual, por si ella pone uno con su nombre.
    pub(crate) fn vigila_el_tema(&self) -> bool {
        let elegido = &self.ajustes.temas.elegido;
        !elegido.is_empty() && elegido != HUESO
    }

    /// Mira en otro hilo el archivo del tema puesto; vuelve con `Message::FirmaDelTema`.
    pub(crate) fn revisar_tema(&self) -> Task<Message> {
        let nombre = self.ajustes.temas.elegido.clone();
        let path = self.temas_dir.join(format!("{nombre}.toml"));
        Task::future(async move { tokio::task::spawn_blocking(move || firma(&path)).await }).then(
            move |f| {
                f.map_or_else(
                    |_| Task::none(),
                    |f| Task::done(Message::FirmaDelTema(nombre.clone(), f)),
                )
            },
        )
    }

    /// Llegó la firma del archivo de `nombre`. La primera de un tema solo se anota; si cambia (reescrito, nuevo o
    /// borrado), se vuelve a leer la carpeta y `temas_leidos` pone lo que haya. La de un tema que ya no es el puesto no
    /// cuenta.
    pub(crate) fn firma_del_tema(&mut self, nombre: String, f: Firma) -> Task<Message> {
        let temas = &mut self.ajustes.temas;
        if nombre != temas.elegido {
            return Task::none();
        }
        match temas.archivo.replace((nombre.clone(), f)) {
            Some((antes, vista)) if antes == nombre && vista != f => self.leer_temas(),
            _ => Task::none(),
        }
    }

    pub(crate) fn temas_leidos(&mut self, cartas: Vec<Carta>) -> Task<Message> {
        let temas = &mut self.ajustes.temas;
        temas.cartas = cartas;
        // La persona puede reescribir su archivo: si cambió el del tema puesto, la app va con él. El nombre es el
        // mismo, así que no se guarda. Uno roto o borrado deja los colores que había; uno en espera (T14) todavía no
        // es el puesto.
        let puesto = temas.cartas.iter().find(|c| c.nombre == temas.elegido);
        let nuevo = puesto
            .and_then(|c| c.tema)
            .filter(|&t| !temas.tema_espera && t != look::tema());
        if let Some(tema) = nuevo {
            self.cambiar_tema(tema);
        }
        self.mostrar_elegido()
    }

    /// Un clic en una carta: el tema va a todo de una vez.
    pub(crate) fn elegir_tema(&mut self, nombre: &str) -> Task<Message> {
        let cartas = &self.ajustes.temas.cartas;
        let Some(tema) = cartas
            .iter()
            .find(|c| c.nombre == nombre)
            .and_then(|c| c.tema)
        else {
            return Task::none();
        };
        self.poner(nombre.to_owned(), tema);
        self.asentar_tema()
    }

    /// ← (−1) o → (+1). Una pulsación suelta es como un clic; una repetición (`repite`) solo recolorea, y lo demás
    /// espera.
    pub(super) fn mover_tema(&mut self, paso: i32, repite: bool) -> Task<Message> {
        let lado = self.ajustes.temas.al_lado(paso);
        let Some((nombre, tema)) = lado.and_then(|c| Some((c.nombre.clone(), c.tema?))) else {
            return Task::none();
        };
        self.poner(nombre, tema);
        let sigue = if repite {
            self.ajustes.temas.pedido += 1;
            let pedido = self.ajustes.temas.pedido;
            Task::perform(async { tokio::time::sleep(ESPERA).await }, move |()| {
                Message::TemaQuieto(pedido)
            })
        } else {
            self.asentar_tema()
        };
        Task::batch([self.mostrar_elegido(), sigue])
    }

    /// Pone el tema en la interfaz. Lo demás queda en espera (`asentar_tema`).
    fn poner(&mut self, nombre: String, tema: Tema) {
        self.recolorear(tema);
        self.ajustes.temas.elegido = nombre;
        self.ajustes.temas.tema_espera = true;
    }

    /// Pasó `ESPERA` desde el cambio `pedido`: si fue el último, se asienta.
    pub(crate) fn tema_quieto(&mut self, pedido: u64) -> Task<Message> {
        if pedido != self.ajustes.temas.pedido {
            return Task::none();
        }
        self.asentar_tema()
    }

    /// La raya se movió: la placa la sigue.
    pub(crate) fn mover_opacidad(&mut self, opacidad: f32) {
        self.opacity = opacidad;
        self.ajustes.temas.opacidad_espera = true;
    }

    /// La raya del desenfoque se movió: lo de atrás la sigue.
    pub(crate) fn mover_desenfoque(&mut self, blur: f32) {
        self.blur = blur;
        self.ajustes.temas.desenfoque_espera = true;
        self.desenfocar();
    }

    /// Pone el desenfoque elegido en las ventanas de la app. En Linux es del compositor.
    pub(crate) fn desenfocar(&self) {
        #[cfg(all(target_os = "macos", not(test)))]
        crate::input::blur_windows(self.blur);
    }

    /// Manda y guarda todo lo que esté en espera, antes de cerrar la ventana de ajustes y de salir (`App::quit`).
    pub(crate) fn asentar_aspecto(&mut self) -> Task<Message> {
        Task::batch([
            self.asentar_tema(),
            self.asentar_placa(),
            self.asentar_fuente(),
        ])
    }

    /// El tema, si está en espera: a las terminales y a `tsuba.toml`.
    fn asentar_tema(&mut self) -> Task<Message> {
        if !std::mem::take(&mut self.ajustes.temas.tema_espera) {
            return Task::none();
        }
        self.mandar_paleta();
        self.guardar_config(Cambio::Tema(self.ajustes.temas.elegido.clone()))
    }

    /// La opacidad y el desenfoque, los que estén en espera, a `tsuba.toml`.
    pub(crate) fn asentar_placa(&mut self) -> Task<Message> {
        let temas = &mut self.ajustes.temas;
        let opacidad = std::mem::take(&mut temas.opacidad_espera);
        let desenfoque = std::mem::take(&mut temas.desenfoque_espera);
        let cambios = [
            opacidad.then_some(Cambio::Opacidad(self.opacity)),
            desenfoque.then_some(Cambio::Desenfoque(self.blur)),
        ];
        Task::batch(
            cambios
                .into_iter()
                .flatten()
                .map(|c| self.guardar_config(c)),
        )
    }

    /// Manda a guardar `cambio`; la tarea avisa si no se pudo.
    pub(super) fn guardar_config(&self, cambio: Cambio) -> Task<Message> {
        let Some(escritor) = &self.escritor else {
            return Task::none();
        };
        Task::future(escritor.guardar(cambio)).then(|quedo| match quedo {
            Ok(Err(err)) => Task::done(Message::NoSeGuardo(err)),
            _ => Task::none(),
        })
    }

    /// Lo dice en el pie, como lo que está mal en la configuración. Lo elegido se queda puesto.
    pub(crate) fn no_se_guardo(&mut self, err: &str) {
        let aviso = t(self.lang, "no-se-guardo").replace("{err}", &one_line(err));
        self.inform(aviso, CONFIG_NOTICE);
    }

    /// Corre la galería hasta la carta del tema puesto, si no caben todas: la deja a la mitad.
    pub(super) fn mostrar_elegido(&self) -> Task<Message> {
        let (alto, puesto) = self.ajustes.temas.medidas();
        let ve = visible(alto, self.ajustes.tamano.height);
        let Some(y) = puesto.filter(|_| alto > ve) else {
            return Task::none();
        };
        let y = (y + (CARTA_H - ve) / 2.0).clamp(0.0, alto - ve);
        operation::scroll_to(GALERIA_ID, AbsoluteOffset { x: 0.0, y })
    }
}

/// Un renglón en la letra de la interfaz con el halo ancho: el grabado pasa por debajo de casi toda la sección.
pub(super) fn sobre_arte<'a>(
    s: String,
    size: f32,
    alto: f32,
    color: Color,
    al: f32,
) -> Element<'a, Message> {
    let fondo = fade(look::alzado(), al);
    con_halo_fuerte(s, UI_FONT, size, alto, fade(color, al), fondo)
}

/// La hoja de la sección en `pose`, de `caja`.
pub(super) fn hoja<'a>(
    a: &'a Temas,
    propio: Propio,
    pose: Pose,
    responde: bool,
    caja: Size,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let al = pose.alpha;
    let cuantos = match a.cartas.len() {
        // Todavía no se lee la carpeta.
        0 => String::new(),
        1 => t(lang, "solo-hueso").to_owned(),
        n => t(lang, "cuantos-temas").replace("{n}", &(n - 1).to_string()),
    };
    let ajustados = match look::tema().ajustados {
        0 => String::new(),
        1 => t(lang, "un-color-ajustado").to_owned(),
        n => t(lang, "colores-ajustados").replace("{n}", &n.to_string()),
    };
    let quien = |s: String| sobre_arte(s, QUIEN[0], QUIEN_H, look::apagado(), al);
    let izq = column![
        rotulo(format!("{KANJI} · {}", t(lang, "aspecto")), al),
        space().height(TITULO[2]),
        linea(
            t(lang, ID),
            DISPLAY_FONT,
            TITULO[0],
            TITULO[1],
            look::tinta(),
            pose.grande,
        ),
        space().height(QUIEN[1]),
        quien(cuantos),
        space().height(GALERIA_ARRIBA),
        galeria(a, propio.rejilla, al, responde, caja.height, avance, lang),
        space().height(OPACIDAD_ARRIBA),
        placa(propio, al, responde, lang),
        space().height(QUIEN[1]),
        quien(ajustados),
    ]
    .width(GALERIA_W);
    let meta = [VERSION, t(lang, "aspecto"), t(lang, ID), CARPETA].join(" · ");
    con_fondo(
        container(izq).padding(HOJA).into(),
        PALABRA_TEMAS,
        KANJI,
        meta,
        pose,
        caja,
    )
}

/// Una hoja de la app: `texto` sobre la palabra fantasma, el kanji y la meta vertical, en `pose`.
pub(super) fn con_fondo<'a>(
    texto: Element<'a, Message>,
    palabra: &'static str,
    kanji: &'static str,
    meta: String,
    pose: Pose,
    caja: Size,
) -> Element<'a, Message> {
    let grande = |s: &'static str, fuente, [x, y, size]: [f32; 3], color| {
        let letras = text(s)
            .font(fuente)
            .size(size)
            .line_height(1.0)
            .wrapping(Wrapping::None)
            .color(fade(color, pose.grande));
        pin(letras).position(Point::new(x, y))
    };
    let capas = stack![
        grande(palabra, DISPLAY_FONT, PALABRA, look::palabra()),
        grande(kanji, GHOST_FONT, BK, bk_color()),
        lienzo(Trazo::Lineas(
            Vec::new(),
            meta.to_uppercase(),
            pose.lineas,
            pose.alpha
        ))
        .width(Fill)
        .height(Fill),
        texto,
    ]
    .width(caja.width)
    .height(caja.height);
    pin(capas).position(Point::new(pose.x, 0.0)).into()
}

/// Los grupos con sus cartas. Si no caben en una ventana de `ventana` de alto, se desplazan por dentro.
fn galeria<'a>(
    a: &'a Temas,
    rejilla: Font,
    al: f32,
    responde: bool,
    ventana: f32,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let mut todo = Column::new().spacing(CARTA_GAP[1]).width(GALERIA_W);
    for (clave, cartas) in a.grupos() {
        todo = todo.push(grupo(t(lang, clave), cartas.len(), al));
        for renglon in cartas.chunks(COLUMNAS) {
            let cartas = renglon.iter().map(|c| {
                let puesta = c.nombre == a.elegido;
                carta(c, puesta, rejilla, al, responde, avance, lang)
            });
            todo = todo.push(Row::with_children(cartas).spacing(CARTA_GAP[0]));
        }
    }
    let lista = scrollable(todo)
        .id(GALERIA_ID)
        .direction(Direction::Vertical(Scrollbar::hidden()))
        .width(GALERIA_W)
        .height(visible(a.medidas().0, ventana));
    desvanece(lista, fade(look::alzado(), al))
}

/// «OSCUROS ─── 12».
fn grupo<'a>(nombre: &str, n: usize, al: f32) -> Element<'a, Message> {
    let letra = |s: String| sobre_arte(s, GRUPO[0], GRUPO_H, look::tenue(), al);
    container(
        row![
            letra(nombre.to_uppercase()),
            raya(Fill, 1.0, fade(look::linea_suave(), al)),
            letra(n.to_string()),
        ]
        .spacing(GRUPO_GAP)
        .align_y(Center),
    )
    .padding(Padding {
        top: GRUPO[1],
        right: GRUPO_X,
        bottom: 0.0,
        left: GRUPO_X,
    })
    .into()
}

/// Un tema: la terminal en chico y su nombre. La puesta lleva el borde de tinta y «//»; una que no se pudo leer va
/// atenuada y no se elige.
fn carta<'a>(
    c: &Carta,
    puesta: bool,
    rejilla: Font,
    al: f32,
    responde: bool,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let alfa = if c.tema.is_some() { al } else { al * ROTA };
    let dentro = match &c.tema {
        Some(tema) => mini(&tema.rejilla, rejilla, alfa),
        None => sobre_arte(
            t(lang, "no-se-pudo-leer").to_owned(),
            MINI[0],
            MINI[1],
            look::tenue(),
            alfa,
        ),
    };
    let fondo = c.tema.map(|t| t.fondo);
    let marco = if puesta {
        let mut marco = borde(fade(look::tinta(), alfa), CARTA_RADIO);
        marco.width = CARTA_BORDE;
        marco
    } else {
        // Ya mezclado: iced no compone un borde translúcido sobre el fondo de su caja (`look::filo`).
        let suave = look::linea_suave();
        let suave = fondo.map_or(suave, |f| look::sobre(suave, suave.a, f));
        borde(fade(suave, alfa), CARTA_RADIO)
    };
    let caja = container(dentro)
        .padding([0.0, MINI_X])
        .width(CARTA[0])
        .height(CARTA[1])
        .align_y(Center)
        .clip(true)
        .style(move |_| container::Style {
            background: fondo.map(|f| fade(f, alfa).into()),
            border: marco,
            ..container::Style::default()
        });

    let [size, arriba] = CARTA_NOMBRE;
    let letra = |s: String, color| sobre_arte(s, size, size, color, alfa);
    let paso = avance * size / UI_SIZE;
    let mut cabe = CARTA[0];
    let mut nombre = Row::new();
    if puesta {
        let marca = text_width(cells(MARCA) + 1, paso);
        nombre = nombre.push(container(letra(MARCA.to_owned(), look::tenue())).width(marca));
        cabe -= marca;
    }
    let color = if puesta {
        look::tinta()
    } else {
        look::apagado()
    };
    nombre = nombre.push(letra(cortar(&c.nombre, paso, cabe), color));
    // Sumi es hueso con otro nombre.
    if c.nombre != HUESO && c.tema.is_some_and(|t| t.rejilla == PALETA_HUESO) {
        nombre = nombre.push(letra(format!(" = {HUESO}"), color));
    }
    let todo = column![caja, space().height(arriba), nombre].width(CARTA[0]);
    if !responde || c.tema.is_none() {
        return todo.into();
    }
    mouse_area(todo)
        .on_press(Message::ElegirTema(c.nombre.clone()))
        .interaction(mouse::Interaction::Pointer)
        .into()
}

/// Lo que dice la terminal en chico, con los colores de `p` tal cual y en la fuente de la rejilla.
fn mini<'a>(p: &Palette, rejilla: Font, al: f32) -> Element<'a, Message> {
    let [_, rojo, verde, amarillo, azul, ..] = p.ansi;
    let ruta = p.ansi[8];
    let trozo = |s: &'static str, [r, g, b]: Rgb| {
        span::<(), Font>(s).color(fade(Color::from_rgb8(r, g, b), al))
    };
    rich_text![
        trozo("~/tsuba", ruta),
        trozo(" ", p.fg),
        trozo("❯", rojo),
        trozo(" cargo\n ", p.fg),
        trozo("Compiling", verde),
        trozo(" tsuba\n", p.fg),
        trozo("warning", amarillo),
        trozo(": ", p.fg),
        trozo("app.rs", azul),
    ]
    .font(rejilla)
    .size(MINI[0])
    .line_height(LineHeight::Absolute(MINI[1].into()))
    .wrapping(Wrapping::None)
    .into()
}

/// La placa: la opacidad y, en la Mac, el desenfoque de lo que se ve detrás, en dos mitades iguales.
fn placa<'a>(propio: Propio, al: f32, responde: bool, lang: &'static str) -> Element<'a, Message> {
    let claros =
        t(lang, "opacidad-en-claros").replace("{n}", &(OPACIDAD_CLARO * 100.0).round().to_string());
    let nota = if look::tema().claro {
        claros
    } else {
        t(lang, "opacidad-de-la-placa").to_owned()
    };
    let opacidad = Raya {
        valor: propio.opacidad,
        rango: OPACITY_RANGE,
        mueve: Message::Opacidad,
        al,
        responde,
    };
    let desenfoque = propio.desenfoque.map(|valor| {
        let raya = Raya {
            valor,
            rango: BLUR_RANGE,
            mueve: Message::Desenfoque,
            al,
            responde,
        };
        let nota = t(lang, "desenfoque-de-atras").to_owned();
        mitad("desenfoque", raya, nota, propio.rejilla, lang)
    });
    row![mitad("opacidad", opacidad, nota, propio.rejilla, lang)]
        .push(desenfoque)
        .spacing(MITAD_GAP)
        .width(GALERIA_W)
        .into()
}

/// Una mitad de la placa: su nombre y su número en un renglón, la raya que lo mueve y su nota.
fn mitad<'a>(
    nombre: &'static str,
    raya: Raya,
    nota: String,
    rejilla: Font,
    lang: &'static str,
) -> Element<'a, Message> {
    let al = raya.al;
    let numero = t(lang, "por-ciento").replace("{n}", &(raya.valor * 100.0).round().to_string());
    column![
        row![
            linea(
                t(lang, nombre).to_uppercase(),
                UI_FONT,
                DATO_ETIQUETA[0],
                DATO_ETIQUETA[1],
                look::tenue(),
                al
            ),
            space().width(Fill),
            linea(numero, rejilla, NUMERO, NUMERO, look::tinta(), al),
        ]
        .align_y(iced::alignment::Vertical::Bottom),
        space().height(RAYA_NOTA),
        lienzo(raya).width(Fill).height(RAYA_H),
        space().height(RAYA_NOTA),
        sobre_arte(nota, NOTA, NOTA, look::tenue(), al),
    ]
    .width(MITAD)
    .into()
}

/// La raya de una mitad de la placa (`.opacidad input`). No es el `slider` de iced: ese se queda con ↑ y ↓ si tiene el
/// mouse encima, y aquí las flechas son de las secciones y de los temas.
struct Raya {
    valor: f32,
    rango: RangeInclusive<f32>,
    /// El mensaje de moverla a un valor.
    mueve: fn(f32) -> Message,
    al: f32,
    responde: bool,
}

impl Raya {
    /// El valor, en por cientos enteros, con el mouse en la `x` de la raya de ancho `w`.
    fn valor_en(&self, x: f32, w: f32) -> f32 {
        let t = ((x - RAYA_PUNTO) / (w - 2.0 * RAYA_PUNTO)).clamp(0.0, 1.0);
        let (min, max) = (*self.rango.start(), *self.rango.end());
        ((min + t * (max - min)) * 100.0).round() / 100.0
    }
}

impl canvas::Program<Message> for Raya {
    /// Si se está arrastrando.
    type State = bool;

    fn update(
        &self,
        arrastra: &mut bool,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
                if self.responde && cursor.is_over(bounds) =>
            {
                *arrastra = true;
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) if *arrastra => {}
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) if *arrastra => {
                *arrastra = false;
                return Some(Action::publish(Message::RayaLista).and_capture());
            }
            _ => return None,
        }
        let valor = self.valor_en(cursor.position()?.x - bounds.x, bounds.width);
        Some(if valor == self.valor {
            Action::capture()
        } else {
            Action::publish((self.mueve)(valor)).and_capture()
        })
    }

    fn draw(
        &self,
        _: &bool,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (min, max) = (*self.rango.start(), *self.rango.end());
        let t = ((self.valor - min) / (max - min)).clamp(0.0, 1.0);
        let x = RAYA_PUNTO + t * (bounds.width - 2.0 * RAYA_PUNTO);
        let medio = bounds.height / 2.0;
        let mut tramo = |desde: f32, hasta: f32, color| {
            frame.fill_rectangle(
                Point::new(desde, medio - RAYA / 2.0),
                Size::new(hasta - desde, RAYA),
                fade(color, self.al),
            );
        };
        tramo(0.0, x, look::acento());
        tramo(x, bounds.width, look::linea_suave());
        let punto = Trazado::circle(Point::new(x, medio), RAYA_PUNTO);
        frame.fill(&punto, fade(look::acento(), self.al));
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        arrastra: &bool,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if *arrastra {
            mouse::Interaction::Grabbing
        } else if self.responde && cursor.is_over(bounds) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::mpsc::Receiver;
    use std::time::Instant;

    use iced::advanced::widget::{Id, Operation, Tree, operation};
    use iced::advanced::{Layout, Shell, clipboard, layout::Limits};
    use iced::keyboard::key::Named;
    use iced::{Color, Point, Rectangle, Vector, keyboard, mouse, window};
    use iced_runtime::Action as Hace;
    use iced_runtime::futures::futures::StreamExt;
    use tsuba_sesion::ToSession;

    use super::super::tests::{abierta, en, flecha, mandado, seccion, vista_de};
    use super::super::{SECCIONES, TAMANO};
    use super::*;
    use crate::acomodo::SAVE_WAIT;
    use crate::app::tests::app;
    use crate::backend::tests::{Recorder, connected, eventually};
    use crate::bindings::Os;
    use crate::config::{self, Escritor};
    use crate::header::tests::{headless, is, px, render};
    use crate::look::LENTO;
    use crate::look::tests::{Hueso, poner};
    use crate::palette::tests::{fraunces, space_mono};
    use crate::panel_proyecto::tests::{donde, hay, textos_de};
    use crate::tab_life::tests::with_tabs;
    use crate::tema::tests::{los_14, tema};
    use crate::temas::tests::{AZTLAN, SIN_PRIMARY, carpeta};

    pub(crate) fn lugar(id: &str) -> usize {
        SECCIONES.iter().position(|s| s.0 == id).expect("está")
    }

    fn catorce() -> Vec<Carta> {
        los_14()
            .into_iter()
            .map(|(nombre, tema)| Carta {
                nombre: nombre.to_owned(),
                tema: Some(tema),
            })
            .collect()
    }

    /// Solo la carta de hueso, como si los demás se hubieran borrado: la app siempre trae los suyos.
    fn solo_hueso() -> Vec<Carta> {
        let todas = leer(Path::new(""));
        todas.into_iter().filter(|c| c.nombre == HUESO).collect()
    }

    /// Las catorce y, en su lugar, una que no se pudo leer.
    fn con_una_rota() -> Vec<Carta> {
        let mut cartas = catorce();
        let i = cartas.iter().position(|c| c.nombre == "aztlan").unwrap();
        cartas.insert(
            i + 1,
            Carta {
                nombre: "babel".into(),
                tema: None,
            },
        );
        cartas
    }

    /// La ventana de ajustes de `app` abierta en Temas, con `cartas` y la hoja quieta.
    fn en_temas(app: &mut App, cartas: Vec<Carta>) -> window::Id {
        space_mono();
        fraunces();
        let id = abierta(app);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        let _ = app.update(Message::TemasLeidos(cartas));
        app.ajustes.cambio = None;
        id
    }

    fn repetida(n: Named) -> keyboard::Event {
        let keyboard::Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
            text,
            ..
        } = flecha(n)
        else {
            unreachable!()
        };
        keyboard::Event::KeyPressed {
            key,
            modified_key,
            physical_key,
            location,
            modifiers,
            text,
            repeat: true,
        }
    }

    pub(crate) fn textos(app: &App) -> Vec<(String, Rectangle)> {
        textos_de(vista_de(app), app.ajustes.tamano)
    }

    /// El texto del nombre de la carta `nombre`.
    fn carta(ts: &[(String, Rectangle)], nombre: &str) -> Rectangle {
        donde(ts, nombre)
    }

    /// Lo que mandan los widgets de la ventana con estos eventos del mouse, cada uno en su punto.
    pub(crate) fn eventos(app: &App, eventos: &[(mouse::Event, Point)]) -> Vec<Message> {
        let renderer = headless();
        let mut element = vista_de(app);
        let mut tree = Tree::new(element.as_widget());
        let limits = Limits::new(Size::ZERO, app.ajustes.tamano);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let mut mandan = Vec::new();
        for &(ev, p) in eventos {
            element.as_widget_mut().update(
                &mut tree,
                &iced::Event::Mouse(ev),
                Layout::new(&node),
                mouse::Cursor::Available(p),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut mandan),
                &Rectangle::with_size(app.ajustes.tamano),
            );
        }
        mandan
    }

    pub(crate) const BAJA: mouse::Event = mouse::Event::ButtonPressed(mouse::Button::Left);
    const SUBE: mouse::Event = mouse::Event::ButtonReleased(mouse::Button::Left);

    /// Lo que mide la ventana de una lista que se desplaza, lo que mide lo de adentro y cuánto se corrió.
    type Lista = (Rectangle, Rectangle, Vector);

    struct Rueda(Vec<Lista>);

    impl Operation for Rueda {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn scrollable(
            &mut self,
            _: Option<&Id>,
            bounds: Rectangle,
            adentro: Rectangle,
            corrido: Vector,
            _: &mut dyn operation::Scrollable,
        ) {
            self.0.push((bounds, adentro, corrido));
        }
    }

    /// La lista de la sección que se ve después de las operaciones de `task`.
    pub(crate) fn rueda(app: &App, task: Task<Message>) -> Lista {
        let listas = rueda_en(app, &mut Tree::empty(), task);
        *listas.first().expect("la sección se desplaza")
    }

    /// Las listas de las hojas que se ven, con el estado de los widgets en `tree`, como la app de un cuadro a otro.
    pub(crate) fn rueda_en(app: &App, tree: &mut Tree, task: Task<Message>) -> Vec<Lista> {
        let renderer = headless();
        let mut element = vista_de(app);
        tree.diff(element.as_widget());
        let limits = Limits::new(Size::ZERO, app.ajustes.tamano);
        let node = element.as_widget_mut().layout(tree, &renderer, &limits);
        let mut opera = |op: &mut dyn Operation| {
            element
                .as_widget_mut()
                .operate(tree, Layout::new(&node), &renderer, op);
        };
        for hace in super::super::tests::acciones(task) {
            if let Hace::Widget(mut op) = hace {
                opera(op.as_mut());
            }
        }
        let mut rueda = Rueda(Vec::new());
        opera(&mut rueda);
        rueda.0
    }

    /// Corre `task` hasta que mande un mensaje.
    pub(crate) fn primer_mensaje(task: Task<Message>) -> Option<Message> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        rt.block_on(async {
            let mut s = iced_runtime::task::into_stream(task)?;
            while let Some(hace) = s.next().await {
                if let Hace::Output(m) = hace {
                    return Some(m);
                }
            }
            None
        })
    }

    /// Lo que guarda la app, sin disco.
    pub(crate) fn anota(app: &mut App) -> impl Fn() -> Vec<Cambio> + use<> {
        let (escritor, pedidos, _): (_, Receiver<_>, _) = Escritor::de_prueba();
        app.escritor = Some(escritor);
        let vistos = std::cell::RefCell::new(Vec::new());
        move || {
            vistos
                .borrow_mut()
                .extend(pedidos.try_iter().map(|(cambio, _)| cambio));
            vistos.borrow().clone()
        }
    }

    fn puesto(nombre: &str) -> Cambio {
        Cambio::Tema(nombre.to_owned())
    }

    #[test]
    fn the_gallery_shows_all_fourteen() {
        let mut app = app();
        en_temas(&mut app, catorce());
        let ts = textos(&app);
        let (vista, adentro, _) = rueda(&app, Task::none());
        assert!(
            adentro.height <= vista.height,
            "{adentro:?} no cabe en {vista:?}"
        );
        let nombres: Vec<&str> = los_14().into_iter().map(|t| t.0).collect();
        let cartas: Vec<Rectangle> = nombres.iter().map(|n| carta(&ts, n)).collect();
        let columna = |r: &Rectangle| ((r.x - vista.x) / (CARTA[0] + CARTA_GAP[0])) as usize;
        // Doce oscuros en tres renglones de cuatro, y los dos claros en el suyo.
        let claros = ["apple-light", "timbre"];
        let oscuros: Vec<_> = nombres.iter().filter(|n| !claros.contains(n)).collect();
        for (i, n) in oscuros.iter().enumerate() {
            let r = carta(&ts, n);
            assert_eq!(columna(&r), i % 4, "{n}");
            assert_eq!(r.y, carta(&ts, oscuros[i - i % 4]).y, "{n}");
        }
        assert_eq!(claros.map(|n| columna(&carta(&ts, n))), [0, 1]);
        assert!(carta(&ts, "timbre").y > carta(&ts, "whittier").y);
        assert!(cartas.iter().all(|r| vista.contains(r.center())));
        // Cada grupo dice cuántos trae, en su renglón.
        for (grupo, cuantos) in [("OSCUROS", "12"), ("CLAROS", "2")] {
            let y = donde(&ts, grupo).y;
            assert!(
                ts.iter().any(|(t, r)| t == cuantos && r.y == y),
                "{grupo} {cuantos}"
            );
        }
        assert!(hay(
            &ts,
            "13 temas + hueso de fábrica · los tuyos en ~/.config/tsuba/themes"
        ));
        // Sumi es hueso con otro nombre.
        assert!(hay(&ts, " = hueso"));
        // Todo lo de abajo cabe en la ventana.
        assert!(ts.iter().all(|(_, r)| r.y + r.height <= TAMANO.height));
    }

    /// Un px del fondo de la terminal en chico de la carta `nombre`, lejos de su texto.
    fn fondo_de(app: &App, pixels: &[u8], nombre: &str) -> [u8; 3] {
        let r = carta(&textos(app), nombre);
        let (galeria, ..) = rueda(app, Task::none());
        let paso = CARTA[0] + CARTA_GAP[0];
        let x = galeria.x + ((r.x - galeria.x) / paso).floor() * paso;
        let y = r.y - CARTA_NOMBRE[1];
        px(pixels, TAMANO.width, x + CARTA[0] - 4.0, y - 5.0)
    }

    #[test]
    fn each_card_wears_its_theme() {
        // Con otro tema puesto: la tarjeta lleva los suyos, sin ajustar.
        let _hueso = poner(tema("timbre"));
        let mut app = app();
        en_temas(&mut app, catorce());
        let pixels = render(vista_de(&app), TAMANO);
        for (nombre, t) in los_14() {
            let p = fondo_de(&app, &pixels, nombre);
            assert!(is(p, t.fondo), "{nombre}: {p:?}");
        }
    }

    #[test]
    fn the_chosen_card_has_its_mark() {
        let _hueso = Hueso;
        let mut app = app();
        en_temas(&mut app, catorce());
        for elegido in ["hueso", "aztlan", "timbre"] {
            let _ = app.update(Message::ElegirTema(elegido.into()));
            let ts = textos(&app);
            let (galeria, ..) = rueda(&app, Task::none());
            let pixels = render(vista_de(&app), TAMANO);
            let paso = CARTA[0] + CARTA_GAP[0];
            for nombre in ["hueso", "aztlan", "timbre"] {
                let r = carta(&ts, nombre);
                let x = galeria.x + ((r.x - galeria.x) / paso).floor() * paso;
                // La marca va delante del nombre, en su renglón.
                let marca = ts
                    .iter()
                    .any(|(t, m)| t == "//" && m.y == r.y && m.x == x && m.x + m.width < r.x + 0.5);
                assert_eq!(marca, nombre == elegido, "{nombre} con {elegido}");
                let medio = r.y - CARTA_NOMBRE[1] - CARTA[1] / 2.0;
                let borde = px(&pixels, TAMANO.width, x, medio);
                assert_eq!(
                    is(borde, look::tinta()),
                    nombre == elegido,
                    "{nombre} con {elegido}: {borde:?}"
                );
            }
        }
    }

    #[test]
    fn a_broken_theme_is_dimmed() {
        let _hueso = Hueso;
        let mut app = app();
        en_temas(&mut app, con_una_rota());
        let guardado = anota(&mut app);
        let ts = textos(&app);
        let rota = carta(&ts, "babel");
        let dice = donde(&ts, "no se pudo leer");
        assert!(dice.y < rota.y && dice.y > rota.y - CARTA[1] - CARTA_NOMBRE[1]);
        // Ningún px del nombre llega al tono de los demás.
        let pixels = render(vista_de(&app), TAMANO);
        let mas_claro = |r: Rectangle| {
            (r.y as u32..(r.y + r.height) as u32)
                .flat_map(|y| (r.x as u32..(r.x + r.width) as u32).map(move |x| (x, y)))
                .map(|(x, y)| px(&pixels, TAMANO.width, x as f32, y as f32)[0])
                .max()
                .unwrap()
        };
        assert!(mas_claro(rota) + 30 < mas_claro(carta(&ts, "cutlass")));
        // Un clic en ella no hace nada, y el mensaje, si llegara, tampoco.
        let mini = Point::new(dice.center_x(), dice.center_y());
        assert!(eventos(&app, &[(BAJA, mini), (SUBE, mini)]).is_empty());
        let _ = app.update(Message::ElegirTema("babel".into()));
        assert_eq!(app.ajustes.temas.elegido, "hueso");
        assert_eq!(look::tema(), Tema::hueso());
        assert_eq!(guardado(), []);
        // En una que sí se leyó, la elige.
        let r = carta(&ts, "cutlass");
        let mini = Point::new(r.x + 20.0, r.y - 20.0);
        assert!(matches!(
            eventos(&app, &[(BAJA, mini)]).as_slice(),
            [Message::ElegirTema(n)] if n == "cutlass"
        ));
    }

    #[test]
    fn choosing_recolors_everything() {
        let _hueso = Hueso;
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        app.opacity = 1.0;
        en_temas(&mut app, catorce());
        let guardado = anota(&mut app);
        let placa = |app: &App| {
            let principal = render(app.view(), app.window);
            let ajustes = render(vista_de(app), TAMANO);
            // El marco de una, en su esquina de abajo, y la hoja de la otra, entre la columna y el dossier.
            [
                px(
                    &principal,
                    app.window.width,
                    app.window.width - 4.0,
                    app.window.height - 4.0,
                ),
                px(&ajustes, TAMANO.width, 310.0, 10.0),
            ]
        };
        let de_tema = |t: Tema| [look::sobre(t.tinta, 0.07, t.superficie), t.superficie];
        for (p, color) in placa(&app).into_iter().zip(de_tema(Tema::hueso())) {
            assert!(is(p, color), "{p:?}");
        }
        let _ = app.update(Message::ElegirTema("aztlan".into()));
        let aztlan = tema("aztlan");
        assert_eq!(look::tema(), aztlan);
        for (p, color) in placa(&app).into_iter().zip(de_tema(aztlan)) {
            assert!(is(p, color), "{p:?}");
        }
        assert_eq!(app.tema_iced(window::Id::unique()), aztlan.para_iced());
        // Va a las terminales y se guarda de una vez.
        let va = ToSession::SetPalette {
            palette: aztlan.rejilla,
        };
        assert!(eventually(|| t.got().contains(&va)));
        assert_eq!(guardado(), [puesto("aztlan")]);
        // De vuelta a hueso, el de fábrica y no uno derivado.
        let _ = app.update(Message::ElegirTema("hueso".into()));
        assert_eq!(look::tema(), Tema::hueso());
    }

    #[test]
    fn light_themes_hold_94() {
        let _hueso = Hueso;
        let mut app = app();
        en_temas(&mut app, catorce());
        let guardado = anota(&mut app);
        assert!(hay(&textos(&app), "de la placa · el texto no cambia"));
        assert!(hay(&textos(&app), "86 %"));
        let _ = app.update(Message::ElegirTema("timbre".into()));
        let _ = app.update(Message::Opacidad(0.6));
        let ts = textos(&app);
        assert!(hay(&ts, "en temas claros, mín. 94 %"));
        // El número es el que se eligió; la placa no baja de 0.94.
        assert!(hay(&ts, "60 %"));
        assert_eq!((app.opacity, app.opacidad()), (0.6, 0.94));
        let pixels = render(app.view(), app.window);
        let p = px(
            &pixels,
            app.window.width,
            app.window.width - 4.0,
            app.window.height - 4.0,
        );
        let timbre = tema("timbre");
        let marco = look::sobre(timbre.tinta, 0.07, timbre.superficie);
        let esperado = look::sobre(marco, 0.94, Color::BLACK);
        assert!(is(p, esperado), "{p:?}");
        // Mientras se arrastra no se guarda; al soltar, lo elegido.
        assert_eq!(guardado(), [puesto("timbre")]);
        let _ = app.update(Message::RayaLista);
        assert_eq!(guardado()[1..], [Cambio::Opacidad(0.6)]);
        // En uno oscuro vuelve a valer.
        let _ = app.update(Message::ElegirTema("aztlan".into()));
        assert_eq!(app.opacidad(), 0.6);
    }

    #[test]
    fn the_opacity_follows_the_drag() {
        let mut app = app();
        en_temas(&mut app, catorce());
        let nota = donde(&textos(&app), "de la placa · el texto no cambia");
        // La raya, justo encima de su nota y de su mismo ancho.
        let y = nota.y - RAYA_NOTA - RAYA_H / 2.0;
        let (x0, x1) = (nota.x, nota.x + MITAD);
        let va = |x: f32| {
            let p = Point::new(x, y);
            (mouse::Event::CursorMoved { position: p }, p)
        };
        let mandan = eventos(
            &app,
            &[
                // Sin apretar no mueve nada.
                va(x0 + 50.0),
                (BAJA, Point::new(x0 + 1.0, y)),
                va((x0 + x1) / 2.0),
                // Fuera de la raya sigue, hasta el tope.
                va(x1 + 40.0),
                (SUBE, Point::new(x1 + 40.0, y)),
                va(x0),
            ],
        );
        let valores: Vec<f32> = mandan
            .iter()
            .filter_map(|m| match m {
                Message::Opacidad(o) => Some(*o),
                _ => None,
            })
            .collect();
        // De 55 a 100, en enteros.
        assert!(
            matches!(valores[..], [a, b, c] if a == 0.55 && (0.77..=0.78).contains(&b) && c == 1.0),
            "{valores:?}"
        );
        assert!(
            matches!(mandan.last(), Some(Message::RayaLista)),
            "{mandan:?}"
        );
        assert_eq!(mandan.len(), 4);
    }

    /// Solo en la Mac: en Linux el desenfoque es del compositor.
    #[test]
    fn the_blur_sits_beside_the_opacity_on_the_mac() {
        let mut app = app();
        app.en_os(Os::Mac);
        en_temas(&mut app, catorce());
        let guardado = anota(&mut app);
        let ts = textos(&app);
        let placa = donde(&ts, "de la placa · el texto no cambia");
        let detras = donde(&ts, "de lo que se ve detrás");
        // Dos mitades iguales, a la misma altura; la segunda termina con la galería.
        assert_eq!(placa.y, detras.y);
        assert_eq!(detras.x + MITAD, placa.x + GALERIA_W);
        let y = detras.y - RAYA_NOTA - RAYA_H / 2.0;
        let mandan = eventos(
            &app,
            &[
                (BAJA, Point::new(detras.x + 1.0, y)),
                (SUBE, Point::new(detras.x + 1.0, y)),
            ],
        );
        assert!(
            matches!(mandan[..], [Message::Desenfoque(0.0), Message::RayaLista]),
            "{mandan:?}"
        );
        // Mientras se arrastra no se guarda; al soltar, solo lo que se movió.
        let _ = app.update(Message::Desenfoque(0.4));
        assert!(hay(&textos(&app), "40 %"));
        assert_eq!((app.blur, guardado()), (0.4, vec![]));
        let _ = app.update(Message::RayaLista);
        assert_eq!(guardado(), [Cambio::Desenfoque(0.4)]);
        app.en_os(Os::Linux);
        assert!(!hay(&textos(&app), "DESENFOQUE"));
    }

    #[test]
    fn the_adjusted_line_only_when_needed() {
        let _hueso = Hueso;
        let mut app = app();
        // Ninguno de los 14 mueve solo uno.
        let mut cartas = catorce();
        cartas.push(Carta {
            nombre: "uno".into(),
            tema: Some(Tema {
                ajustados: 1,
                ..tema("graphite")
            }),
        });
        en_temas(&mut app, cartas);
        let linea = |app: &App| {
            let dice = |t: &String| t.contains("a la tinta");
            textos(app).into_iter().map(|t| t.0).find(dice)
        };
        for (nombre, esperada) in [
            ("hueso", None),
            ("graphite", None),
            (
                "uno",
                Some("1 color de este tema se acercó a la tinta para leerse"),
            ),
            (
                "cutlass",
                Some("2 colores de este tema se acercaron a la tinta para leerse"),
            ),
            (
                "timbre",
                Some("3 colores de este tema se acercaron a la tinta para leerse"),
            ),
        ] {
            let _ = app.update(Message::ElegirTema(nombre.into()));
            assert_eq!(linea(&app).as_deref(), esperada, "{nombre}");
        }
    }

    #[test]
    fn arrows_walk_the_gallery() {
        let _hueso = Hueso;
        let mut app = app();
        let id = en_temas(&mut app, con_una_rota());
        let guardado = anota(&mut app);
        let mut va = |n: Named| {
            let _ = app.update(en(id, Message::Key(flecha(n))));
            assert_eq!(app.ajustes.elegida, lugar(ID));
            app.ajustes.temas.elegido.clone()
        };
        // Los oscuros y luego los claros; después del último, el primero. «babel» no se pudo leer.
        let orden = [
            "apache",
            "apple-dark",
            "aztlan",
            "cutlass",
            "graphite",
            "impala",
            "placa",
            "rocola",
            "sumi",
            "terciopelo",
            "whittier",
            "apple-light",
            "timbre",
            "hueso",
        ];
        for n in orden {
            assert_eq!(va(Named::ArrowRight), n);
            let esperado = match n {
                "hueso" => Tema::hueso(),
                n => tema(n),
            };
            assert_eq!(look::tema(), esperado, "{n}");
        }
        for n in orden.iter().rev().skip(1) {
            assert_eq!(va(Named::ArrowLeft), *n);
        }
        // Cada pulsación suelta se guarda en el momento.
        assert_eq!(guardado().len(), 27);
        // ↑ y ↓ cambian de sección, y ahí ← y → también.
        for (n, seccion) in [
            (Named::ArrowDown, "fuente"),
            (Named::ArrowRight, "atajos"),
            (Named::ArrowLeft, "fuente"),
            (Named::ArrowUp, "temas"),
            (Named::ArrowUp, "agentes"),
            (Named::ArrowRight, "temas"),
        ] {
            let _ = app.update(en(id, Message::Key(flecha(n))));
            assert_eq!(app.ajustes.elegida, lugar(seccion), "{n:?}");
        }
        assert_eq!(app.ajustes.temas.elegido, "apache");
        assert_eq!(guardado().len(), 27);
    }

    #[test]
    fn a_deleted_theme_in_use_is_not_marked() {
        let _hueso = Hueso;
        let mut app = app();
        let id = en_temas(&mut app, catorce());
        let _ = app.update(Message::ElegirTema("impala".into()));
        let sin_impala = catorce().into_iter().filter(|c| c.nombre != "impala");
        let _ = app.update(Message::TemasLeidos(sin_impala.collect()));
        assert_eq!(look::tema(), tema("impala"), "sigue puesto");
        let galeria = rueda(&app, Task::none()).0;
        assert!(
            !textos(&app)
                .iter()
                .any(|(t, r)| t == "//" && galeria.contains(r.center()))
        );
        // Las flechas parten de hueso.
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowRight))));
        assert_eq!(app.ajustes.temas.elegido, "apache");
        // Y si ya solo queda hueso, van a él.
        let _ = app.update(Message::TemasLeidos(solo_hueso()));
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowRight))));
        assert_eq!(app.ajustes.temas.elegido, "hueso");
    }

    /// La app conectada, en Temas, con el aztlan de `cartas` puesto y asentado; y las paletas que reciben sus
    /// terminales.
    fn con_aztlan(cartas: Vec<Carta>) -> (App, window::Id, impl Fn() -> Vec<Palette> + use<>) {
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let id = en_temas(&mut app, cartas);
        let _ = app.update(Message::ElegirTema("aztlan".into()));
        let paletas = move || {
            let de = |m| match m {
                ToSession::SetPalette { palette } => Some(palette),
                _ => None,
            };
            t.got().into_iter().filter_map(de).collect::<Vec<_>>()
        };
        assert!(
            eventually(|| paletas().len() == 2),
            "la de conectarse y la suya"
        );
        (app, id, paletas)
    }

    #[test]
    fn the_theme_in_use_follows_its_file() {
        let _hueso = Hueso;
        let dir = carpeta("reescrito", &[("aztlan.toml", AZTLAN)]);
        let (mut app, id, paletas) = con_aztlan(leer(&dir));
        let guardado = anota(&mut app);
        // La persona lo reescribe, ahora en claro.
        let claro = "[colors.primary]\nbackground = '#fdf8d8'\nforeground = '#232429'\n";
        std::fs::write(dir.join("aztlan.toml"), claro).unwrap();
        let nuevo = Tema::de(&crate::tema::leer(claro).unwrap());
        assert_ne!(look::tema(), nuevo);
        let _ = app.update(Message::TemasLeidos(leer(&dir)));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(look::tema(), nuevo);
        assert_eq!(app.tema_iced(id), nuevo.para_iced());
        assert_eq!(app.ajustes.temas.elegido, "aztlan");
        assert!(eventually(|| paletas().len() == 3), "las terminales");
        assert_eq!(paletas()[2], nuevo.rejilla);
        // El nombre no cambió: no hay nada que guardar, ni ahora ni al cerrar.
        let _ = app.asentar_aspecto();
        assert_eq!(guardado(), []);
    }

    #[test]
    fn the_file_of_the_theme_in_use_is_watched() {
        let dir = carpeta("vigilado", &[("aztlan.toml", AZTLAN)]);
        let mut app = app();
        app.temas_dir = dir.clone();
        app.ajustes.temas.elegido = "aztlan".into();
        assert!(app.vigila_el_tema());
        let mirar = |app: &App| match primer_mensaje(app.revisar_tema()) {
            Some(Message::FirmaDelTema(nombre, f)) => (nombre, f),
            _ => panic!("sin firma"),
        };
        let (nombre, primera) = mirar(&app);
        assert_eq!(nombre, "aztlan");
        assert!(primera.is_some());
        // La primera solo se anota, y la misma otra vez no hace nada.
        for _ in 0..2 {
            let task = app.update(Message::FirmaDelTema(nombre.clone(), primera));
            assert!(primer_mensaje(task).is_none());
        }
        // Otro lo reescribe, como Ryoku con cada fondo: se vuelve a leer la carpeta.
        let claro =
            "[colors.primary]\nbackground = '#fdf8d8'\nforeground = '#232429'\n# otro fondo\n";
        std::fs::write(dir.join("aztlan.toml"), claro).unwrap();
        let (_, segunda) = mirar(&app);
        assert_ne!(segunda, primera);
        let task = app.update(Message::FirmaDelTema(nombre.clone(), segunda));
        assert!(matches!(
            primer_mensaje(task),
            Some(Message::TemasLeidos(_))
        ));
        // La de otro tema, ya no el puesto, no cuenta.
        let task = app.update(Message::FirmaDelTema("timbre".into(), None));
        assert!(primer_mensaje(task).is_none());
        // Hueso no tiene archivo.
        app.ajustes.temas.elegido = HUESO.into();
        assert!(!app.vigila_el_tema());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn deleting_the_users_file_goes_back_to_the_apps() {
        let _hueso = Hueso;
        let claro = "[colors.primary]\nbackground = '#fdf8d8'\nforeground = '#232429'\n";
        let dir = carpeta("vuelve", &[("aztlan.toml", claro)]);
        let (mut app, id, paletas) = con_aztlan(leer(&dir));
        let guardado = anota(&mut app);
        assert_eq!(look::tema(), Tema::de(&crate::tema::leer(claro).unwrap()));
        // Sin su archivo, aztlan es el que trae la app.
        std::fs::remove_dir_all(&dir).unwrap();
        let _ = app.update(Message::TemasLeidos(leer(&dir)));
        let de_la_app = tema("aztlan");
        assert_eq!(look::tema(), de_la_app);
        assert_eq!(app.tema_iced(id), de_la_app.para_iced());
        assert_eq!(app.ajustes.temas.elegido, "aztlan");
        assert!(eventually(|| paletas().len() == 3), "las terminales");
        assert_eq!(paletas()[2], de_la_app.rejilla);
        // El nombre no cambió: no hay nada que guardar.
        let _ = app.asentar_aspecto();
        assert_eq!(guardado(), []);
    }

    #[test]
    fn an_unchanged_or_broken_file_sends_nothing() {
        let _hueso = Hueso;
        let dir = carpeta("sin-cambio", &[("aztlan.toml", AZTLAN)]);
        let (mut app, _, paletas) = con_aztlan(leer(&dir));
        let guardado = anota(&mut app);
        let aztlan = look::tema();
        let _ = app.update(Message::TemasLeidos(leer(&dir)));
        assert_eq!(look::tema(), aztlan, "sin cambios");
        std::fs::write(dir.join("aztlan.toml"), SIN_PRIMARY).unwrap();
        let _ = app.update(Message::TemasLeidos(leer(&dir)));
        assert_eq!(look::tema(), aztlan, "roto");
        // Borrado: aztlan también viene en la app, así que se quita a mano, como uno que no viene en ella.
        std::fs::remove_dir_all(&dir).unwrap();
        let sin_aztlan = leer(&dir).into_iter().filter(|c| c.nombre != "aztlan");
        let _ = app.update(Message::TemasLeidos(sin_aztlan.collect()));
        assert_eq!(look::tema(), aztlan, "borrado");
        assert_eq!(app.ajustes.temas.elegido, "aztlan");
        assert_eq!(guardado(), []);
        // Lo mandado llega en orden: si hubiera salido otra paleta, estaría antes que esta.
        let _ = app.update(Message::ElegirTema("hueso".into()));
        assert!(eventually(|| paletas().last() == Some(&PALETA_HUESO)));
        assert_eq!(paletas(), [PALETA_HUESO, aztlan.rejilla, PALETA_HUESO]);
    }

    #[test]
    fn a_pending_theme_does_not_follow_its_file() {
        let _hueso = Hueso;
        let (mut app, id, paletas) = con_aztlan(catorce());
        let guardado = anota(&mut app);
        let _ = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
        let mut cartas = catorce();
        for c in cartas.iter_mut().filter(|c| c.nombre == "cutlass") {
            c.tema = Some(tema("timbre"));
        }
        let _ = app.update(Message::TemasLeidos(cartas.clone()));
        assert_eq!(look::tema(), tema("cutlass"));
        let _ = app.update(Message::TemaQuieto(1));
        let esperadas = [
            PALETA_HUESO,
            tema("aztlan").rejilla,
            tema("cutlass").rejilla,
        ];
        assert!(eventually(|| paletas().len() == 3));
        assert_eq!(paletas(), esperadas);
        assert_eq!(guardado(), [puesto("cutlass")]);
        // Ya asentado, la siguiente lectura sí lo pone.
        let _ = app.update(Message::TemasLeidos(cartas));
        assert_eq!(look::tema(), tema("timbre"));
        assert_eq!(guardado().len(), 1);
    }

    #[test]
    fn holding_an_arrow_saves_once() {
        let _hueso = Hueso;
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let id = en_temas(&mut app, catorce());
        let guardado = anota(&mut app);
        let paletas = || {
            let es = |m: &ToSession| matches!(m, ToSession::SetPalette { .. });
            t.got().into_iter().filter(es).collect::<Vec<_>>()
        };
        assert!(eventually(|| paletas().len() == 1), "la de conectarse");
        let mut ultima = Task::none();
        for n in ["apache", "apple-dark", "aztlan", "cutlass", "graphite"]
            .iter()
            .chain(&["impala", "placa", "rocola", "sumi", "terciopelo"])
        {
            ultima = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
            // La interfaz va con cada una.
            assert_eq!(look::tema(), tema(n));
        }
        // El plazo de la última, que es el único que cuenta.
        let empezo = Instant::now();
        let vence = primer_mensaje(ultima).expect("el plazo");
        assert!(empezo.elapsed() >= ESPERA);
        assert!(matches!(vence, Message::TemaQuieto(10)), "{vence:?}");
        for n in 1..10 {
            let _ = app.update(Message::TemaQuieto(n));
        }
        assert_eq!(guardado(), []);
        assert_eq!(paletas().len(), 1);
        let _ = app.update(vence.clone());
        let _ = app.update(vence);
        assert_eq!(guardado(), [puesto("terciopelo")]);
        let va = ToSession::SetPalette {
            palette: tema("terciopelo").rejilla,
        };
        assert!(eventually(|| paletas().len() == 2));
        assert_eq!(paletas()[1], va);
        // Una suelta después de la espera manda y guarda por ella: el plazo que quedaba no repite.
        let _ = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowRight))));
        let _ = app.update(Message::TemaQuieto(11));
        assert_eq!(guardado()[1..], [puesto("apple-light")]);
    }

    #[test]
    fn closing_settings_flushes_the_pending_theme() {
        let cmd_w = |app: &App| {
            let mods = match app.os {
                crate::bindings::Os::Mac => keyboard::Modifiers::LOGO,
                crate::bindings::Os::Linux => {
                    keyboard::Modifiers::CTRL | keyboard::Modifiers::SHIFT
                }
            };
            super::super::tests::tecla(keyboard::Key::Character("w".into()), mods)
        };
        type Cierra = fn(&App, window::Id, keyboard::Event) -> Message;
        let modos: [(&str, Cierra); 4] = [
            ("Esc", |_, id, _| {
                en(id, Message::Key(flecha(Named::Escape)))
            }),
            ("Cmd+W", |_, id, w| en(id, Message::Key(w))),
            ("su botón", |_, id, _| en(id, Message::CloseRequested)),
            ("el sistema", |_, id, _| Message::VentanaCerrada(id)),
        ];
        for (modo, cierra) in modos {
            let _hueso = Hueso;
            let t = Recorder::new();
            let mut app = connected(Ok(t.session()));
            let id = en_temas(&mut app, catorce());
            let guardado = anota(&mut app);
            let _ = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
            let _ = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
            // Y la raya, sin soltar.
            let _ = app.update(Message::Opacidad(0.7));
            assert_eq!(guardado(), []);
            let m = cierra(&app, id, cmd_w(&app));
            let _ = app.update(m);
            assert_eq!(app.ajustes.ventana, None, "{modo}");
            assert_eq!(
                guardado(),
                [puesto("apple-dark"), Cambio::Opacidad(0.7)],
                "{modo}"
            );
            let va = ToSession::SetPalette {
                palette: tema("apple-dark").rejilla,
            };
            assert!(eventually(|| t.got().contains(&va)), "{modo}");
            // El plazo llega con la ventana ya cerrada: no hay nada que hacer.
            let _ = app.update(Message::TemaQuieto(2));
            assert_eq!(guardado().len(), 2, "{modo}");
        }
    }

    #[test]
    fn quitting_flushes_the_pending_theme() {
        for modo in ["cerrar la principal", "salir y dejarlas", "cerrarlas todas"] {
            let _hueso = Hueso;
            let t = Recorder::new();
            let mut app = connected(Ok(t.session()));
            let id = en_temas(&mut app, catorce());
            let dir = carpeta(&format!("salir-{}", modo.len()), &[]);
            let path = dir.join("tsuba.toml");
            app.escritor = Some(Escritor::nuevo(path.clone()));
            let _ = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
            let _ = app.update(Message::Opacidad(0.7));
            match modo {
                "cerrar la principal" => {
                    let principal = app.window_id.expect("la principal");
                    let _ = app.update(en(principal, Message::CloseRequested));
                }
                "salir y dejarlas" => _ = app.update(Message::SalirDejando),
                _ => {
                    let _ = app.update(Message::SalirCerrando);
                    let _ = app.update(Message::SalirVence);
                }
            }
            // La paleta va antes de despedirse: las terminales que se quedan ya la tienen.
            let va = ToSession::SetPalette {
                palette: tema("apache").rejilla,
            };
            assert!(
                eventually(|| t.got().contains(&ToSession::Detach)),
                "{modo}"
            );
            let got = t.got();
            let en_que = |m: &ToSession| got.iter().position(|g| g == m);
            assert!(en_que(&va).is_some(), "{modo}: {got:?}");
            assert!(en_que(&va) < en_que(&ToSession::Detach), "{modo}");
            let guardada = || {
                let look = config::load(&path).expect("se lee").0.look;
                (look.theme, look.opacity)
            };
            assert!(
                eventually(|| guardada() == (Some("apache".into()), 0.7)),
                "{modo}: {:?}",
                guardada()
            );
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn quitting_waits_for_the_writer() {
        // Cuánto tarda en salir si el hilo que guarda ya terminó, o si no contesta nunca.
        let sale = |contesta: bool| {
            let mut app = app();
            let (escritor, _pedidos, hecho) = Escritor::de_prueba();
            app.escritor = Some(escritor);
            if contesta {
                hecho.send(()).unwrap();
            }
            let empezo = Instant::now();
            let _ = app.quit();
            empezo.elapsed()
        };
        let sin_respuesta = sale(false);
        assert!(sin_respuesta >= SAVE_WAIT, "{sin_respuesta:?}");
        assert!(sin_respuesta < SAVE_WAIT * 20, "{sin_respuesta:?}");
        // En cuanto termina, sale. La máquina puede ir cargada: basta con que una vez sea antes del plazo.
        assert!((0..5).any(|_| sale(true) < SAVE_WAIT));
    }

    #[test]
    fn the_theme_settles_without_the_opacity() {
        let _hueso = Hueso;
        let mut app = app();
        let id = en_temas(&mut app, catorce());
        let guardado = anota(&mut app);
        // La raya, a medio arrastre: ni el plazo de la flecha, ni una suelta, ni un clic la guardan.
        let _ = app.update(Message::Opacidad(0.7));
        let _ = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
        let _ = app.update(Message::TemaQuieto(1));
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowRight))));
        let _ = app.update(Message::ElegirTema("aztlan".into()));
        let temas = ["apache", "apple-dark", "aztlan"].map(puesto);
        assert_eq!(guardado(), temas);
        // Y soltarla no asienta el tema que espera.
        let _ = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
        let _ = app.update(Message::RayaLista);
        assert_eq!(guardado()[3..], [Cambio::Opacidad(0.7)]);
        let _ = app.update(Message::TemaQuieto(2));
        assert_eq!(guardado()[4..], [puesto("cutlass")]);
    }

    #[test]
    fn the_opacity_is_written_in_the_grid_font() {
        let mut app = app();
        // Fraunces no es monoespaciada, pero mide distinto y viene con la app.
        app.family = cosmic_text::FamilyOwned::Name(look::DISPLAY_FONT_NAME.into());
        en_temas(&mut app, catorce());
        let ts = textos(&app);
        let numero = donde(&ts, "86 %");
        let mide = crate::font::ancho("86 %", DISPLAY_FONT, NUMERO);
        assert!((numero.width - mide).abs() < 1.0, "{numero:?}: {mide}");
        // Termina donde su raya.
        let nota = donde(&ts, "de la placa · el texto no cambia");
        let fin = numero.x + numero.width;
        assert!((fin - nota.x - MITAD).abs() <= 1.0, "{fin}");
    }

    #[test]
    fn a_broken_theme_reads_over_the_engraving() {
        let _hueso = Hueso;
        space_mono();
        // Sobre blanco, más claro que cualquier raya del grabado: lo oscuro que se vea es el halo.
        let rota = Carta {
            nombre: "babel".into(),
            tema: None,
        };
        let blanco = container(space())
            .width(Fill)
            .height(Fill)
            .style(|_| container::Style::default().background(Color::WHITE));
        let dibujo = stack![
            blanco,
            super::carta(&rota, false, UI_FONT, 1.0, true, 7.0, "es")
        ];
        let size = Size::new(CARTA[0], CARTA_H);
        let pixels = render(dibujo.into(), size);
        let oscuro = |y: f32| {
            (0..size.width as u32)
                .filter(|&x| px(&pixels, size.width, x as f32, y)[0] < 0x40)
                .count()
        };
        // Su renglón, a la mitad de la terminal en chico.
        assert!(oscuro(CARTA[1] / 2.0) > 40, "{}", oscuro(CARTA[1] / 2.0));
        assert_eq!(oscuro(6.0), 0, "lejos del texto sigue el blanco");
    }

    #[test]
    fn a_failed_save_keeps_the_theme_and_says_so() {
        let _hueso = Hueso;
        let dir = carpeta("no-se-guarda", &[("tsuba.toml", "[look\nopacity = 0.6\n")]);
        let path = dir.join("tsuba.toml");
        let mut app = app();
        let id = en_temas(&mut app, catorce());
        app.escritor = Some(Escritor::nuevo(path.clone()));
        let mut avisos = 0;
        let mut ultima = Task::none();
        for _ in 0..10 {
            ultima = app.update(en(id, Message::Key(repetida(Named::ArrowRight))));
            avisos += usize::from(app.info.is_some());
        }
        assert_eq!(avisos, 0, "no avisa en cada repetición");
        let vence = primer_mensaje(ultima).expect("el plazo");
        let falla = primer_mensaje(app.update(vence)).expect("no se guardó");
        assert!(matches!(falla, Message::NoSeGuardo(_)), "{falla:?}");
        let _ = app.update(falla);
        assert_eq!(look::tema(), tema("terciopelo"), "el tema se queda puesto");
        let dice = app.info.as_ref().map(|i| i.text.clone()).unwrap();
        assert!(
            dice.starts_with("no se pudo guardar en tsuba.toml · "),
            "{dice}"
        );
        assert!(!dice.contains('\n'), "{dice}");
        // El archivo que no se entiende queda como estaba.
        let texto = std::fs::read_to_string(&path).unwrap();
        assert_eq!(texto, "[look\nopacity = 0.6\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_folder_is_read_when_the_section_shows() {
        let dir = carpeta(
            "al-mostrar",
            &[("aztlan.toml", AZTLAN), ("roto.toml", SIN_PRIMARY)],
        );
        let mut app = app();
        app.temas_dir = dir.clone();
        let _ = abierta(&mut app);
        let lee = |task: Task<Message>| match primer_mensaje(task) {
            Some(Message::TemasLeidos(cartas)) => cartas
                .iter()
                .map(|c| (c.nombre.clone(), c.tema.is_some()))
                .collect(),
            _ => Vec::new(),
        };
        // Hueso, los doce de la app (aztlan es el de la carpeta) y el roto en su lugar.
        let mut esperada: Vec<(String, bool)> = temas::DE_LA_APP
            .iter()
            .map(|(n, _)| ((*n).to_owned(), true))
            .chain([("roto".to_owned(), false)])
            .collect();
        esperada.sort();
        esperada.insert(0, (HUESO.to_owned(), true));
        // Al llegar a ella, y al abrir los ajustes en ella; en otra, no.
        assert_eq!(lee(app.update(Message::AjustesElegir(lugar(ID)))), esperada);
        assert_eq!(lee(app.update(Message::AjustesElegir(lugar("fuente")))), []);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        let id = app.ajustes.ventana.unwrap();
        let _ = app.update(en(id, Message::CloseRequested));
        let task = app.update(Message::AbrirAjustes);
        assert_eq!(
            lee(super::super::tests::hasta_abrir(&mut app, task)),
            esperada
        );
        // Ningún plugin se entera de las secciones de la app ni las llena.
        let vio = |(_, m): (Option<String>, tsuba_plugin::ToPlugin)| match m {
            tsuba_plugin::ToPlugin::SettingsOpened { id } => id,
            otro => panic!("{otro:?}"),
        };
        let vistas: Vec<String> = mandado(&app).into_iter().map(vio).collect();
        assert_eq!(vistas, ["github"]);
        for s in [ID, "fuente"] {
            let _ = app.update(Message::Plugin("github".into(), seccion(s, "")));
        }
        assert!(app.ajustes.dossiers.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
        // Sin carpeta, hueso y los doce de la app, y lo dice.
        let cartas = leer(&dir);
        assert_eq!(cartas.len(), 13);
        let _ = app.update(Message::TemasLeidos(cartas));
        assert!(hay(
            &textos(&app),
            "12 temas + hueso de fábrica · los tuyos en ~/.config/tsuba/themes"
        ));
        // Con hueso solo, que ya no sale de leer la carpeta, dice que no hay más.
        let _ = app.update(Message::TemasLeidos(solo_hueso()));
        assert!(hay(
            &textos(&app),
            "hueso de fábrica · ~/.config/tsuba/themes no tiene temas"
        ));
    }

    #[test]
    fn more_themes_scroll_and_keep_the_chosen_in_sight() {
        let _hueso = Hueso;
        let mut app = app();
        let muchas = (0..40).map(|n| Carta {
            nombre: format!("tema-{n:02}"),
            tema: Some(tema("aztlan")),
        });
        let id = en_temas(&mut app, solo_hueso().into_iter().chain(muchas).collect());
        let (vista, adentro, corrido) = rueda(&app, Task::none());
        assert!(adentro.height > vista.height && corrido.y == 0.0);
        // La opacidad sigue en la ventana.
        let nota = donde(&textos(&app), "de la placa · el texto no cambia");
        assert!(nota.y + nota.height < TAMANO.height);
        for n in [Named::ArrowLeft, Named::ArrowLeft, Named::ArrowRight] {
            let task = app.update(en(id, Message::Key(flecha(n))));
            let (vista, _, corrido) = rueda(&app, task);
            let nombre = app.ajustes.temas.elegido.clone();
            let y = carta(&textos(&app), &nombre).y - corrido.y;
            let (arriba, abajo) = (y - CARTA_NOMBRE[1] - CARTA[1], y + CARTA_NOMBRE[0]);
            assert!(
                arriba >= vista.y && abajo <= vista.y + vista.height,
                "{nombre}: {arriba} a {abajo} en {vista:?}"
            );
        }
        assert_eq!(app.ajustes.temas.elegido, "tema-39");
    }

    #[test]
    fn the_texts_come_in_both_languages() {
        let _hueso = Hueso;
        let mut app = app();
        // En la Mac, para que salga también el desenfoque.
        app.en_os(Os::Mac);
        en_temas(&mut app, con_una_rota());
        let _ = app.update(Message::ElegirTema("timbre".into()));
        let hay_todos = |app: &App, lista: &[&str]| {
            let ts = textos(app);
            for t in lista {
                donde(&ts, t);
            }
        };
        hay_todos(
            &app,
            &[
                "Temas",
                "色 · ASPECTO",
                "14 temas + hueso de fábrica · los tuyos en ~/.config/tsuba/themes",
                "OSCUROS",
                "CLAROS",
                "no se pudo leer",
                "OPACIDAD",
                "86 %",
                "DESENFOQUE",
                "100 %",
                "de lo que se ve detrás",
                "en temas claros, mín. 94 %",
                "3 colores de este tema se acercaron a la tinta para leerse",
                "CHROMA",
            ],
        );
        app.lang = "en";
        hay_todos(
            &app,
            &[
                "Themes",
                "色 · APPEARANCE",
                "14 themes + built-in hueso · yours in ~/.config/tsuba/themes",
                "DARK",
                "LIGHT",
                "couldn't be read",
                "OPACITY",
                "86%",
                "BLUR",
                "100%",
                "of what shows behind",
                "min. 94% in light themes",
                "3 colors in this theme moved toward the ink to be readable",
                "CHROMA",
                "timbre",
            ],
        );
    }

    /// `TSUBA_TEMA=aztlan TSUBA_TEMAS_PNG=temas.png cargo test -p tsuba paints_the_themes -- --ignored`: la sección con
    /// ese tema puesto, como en el boceto.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_themes() {
        let _hueso = Hueso;
        let out = std::env::var("TSUBA_TEMAS_PNG").expect("falta TSUBA_TEMAS_PNG");
        let mut app = with_tabs(&["a"], 0);
        en_temas(&mut app, catorce());
        if let Ok(nombre) = std::env::var("TSUBA_TEMA") {
            let _ = app.update(Message::ElegirTema(nombre));
        }
        let _ = app.update(Message::Frame(app.now + LENTO));
        ::image::save_buffer(
            out,
            &render(vista_de(&app), TAMANO),
            TAMANO.width as u32,
            TAMANO.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }

    /// `TSUBA_TEMAS_PNG=galeria.png cargo test -p tsuba --bin tsuba paints_the_built_in_gallery -- --ignored`: la
    /// sección con lo que trae la app sin carpeta de temas, como en una Mac recién instalada.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_built_in_gallery() {
        let _hueso = Hueso;
        let out = std::env::var("TSUBA_TEMAS_PNG").expect("falta TSUBA_TEMAS_PNG");
        let mut app = with_tabs(&["a"], 0);
        en_temas(&mut app, leer(Path::new("")));
        let _ = app.update(Message::Frame(app.now + LENTO));
        ::image::save_buffer(
            out,
            &render(vista_de(&app), TAMANO),
            TAMANO.width as u32,
            TAMANO.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
