//! El explorador: la página de una pestaña, un boceto o una dirección web en su propio panel a la derecha de las terminales
//! (boceto `explorador.html`). Lleva su barra (atrás, adelante, recargar, la dirección y ×) y se arrastra por el marco que
//! los separa. Una por pestaña, y solo mientras viva la app.
//!
//! En la Mac la dibuja WebKit (`pagina/nativa.rs`) debajo de lo que pinta Iced, que le deja un hueco en la placa. En Linux
//! no hay: ahí ⌘+clic abre el navegador.
//!
//! Lo que una página no puede: abrir un archivo de la Mac desde la web, salir de su carpeta si es un archivo
//! (`destino::lectura`), ni pedirle al sistema otro esquema que `http` y `https` (`destino::permite`).

mod agente;
mod destino;
#[cfg(all(target_os = "macos", not(test)))]
mod nativa;
#[cfg(not(any(target_os = "macos", test)))]
#[path = "pagina/nada.rs"]
mod nativa;
#[cfg(test)]
#[path = "pagina/falsa.rs"]
mod nativa;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Id, operate};
use iced::border::{Border, Radius};
use iced::futures::channel::mpsc;
use iced::widget::canvas::path::Builder;
use iced::widget::text::Wrapping;
use iced::widget::tooltip::Position;
use iced::widget::{column, container, mouse_area, operation, row, space, stack, text, text_input};
use iced::{Animation, Center, Color, Element, Fill, Padding, Point, Rectangle, Size, Task, mouse};

use crate::ajustes::atajos::junto;
use crate::app::{App, Message};
use crate::bindings::{Action, Os};
use crate::cajon::campo_estilo;
use crate::chrome::{BAR, Chrome, INSET, PANEL_GAP, RAIL};
use crate::dossier::{
    VALOR, VALOR_H, con_halo_fuerte, cortados, enmascarado, fila, lamina_de, linea, raya, rotulo,
};
use crate::frame::{Lado, TERMINAL_RADIUS, contains, paneles};
use crate::grabados::{Grabado, TODOS};
use crate::header::{cells, cortar, text_width};
use crate::icons::icon;
use crate::idioma::t;
use crate::input::shortcut;
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{self, DISPLAY_FONT, GHOST_FONT, RAPIDO, UI_FONT, UI_SIZE, ease, fade};
use crate::paths::Target;
use crate::plugins::web_url;
use crate::rail::hint;
use crate::salir::act;
use crate::tocable::{self, Tocable};
pub use agente::{Contesta, pedidos};
pub use destino::Suceso;
use destino::{Destino, Edicion, Estado, Falla, Motivo, Visto, de_archivo};
use nativa::{Tapa, Web};

/// Alto de la barra, el lado de sus botones y el de sus íconos.
const BARRA: f32 = 36.0;
const BOTON: f32 = 26.0;
const ICONO: f32 = 14.0;
/// La dirección: su letra, su margen, y su kanji con lo que lo separa de ella.
const DIR: f32 = 12.0;
const DIR_X: f32 = 8.0;
const KANJI: &str = "窓";
const KANJI_SIZE: f32 = 13.0;
const KANJI_GAP: f32 = 8.0;
/// El margen de la barra y entre sus partes.
const BARRA_X: f32 = 6.0;
const HUECO: f32 = 2.0;
/// Las esquinas de un botón.
const BOTON_RADIO: f32 = 6.0;

/// El botón del encabezado (`.abrir`): su lugar desde la esquina de arriba a la derecha, lo que mide y su ícono.
const ABRIR: Size = Size::new(30.0, 26.0);
const ABRIR_TOP: f32 = 13.0;
const ABRIR_RIGHT: f32 = 12.0;
const ABRIR_ICONO: f32 = 16.0;
/// Lo que la fila de fichas le deja: él, su margen y el hueco que lo separa del `+`.
const RESERVA: f32 = ABRIR.width + ABRIR_RIGHT + 8.0 - INSET;

/// La hoja de cuando no hay página que ver (`.dossier`): sus márgenes, el título y lo que hay bajo el rótulo y el título,
/// lo más que mide un renglón y lo que los separa, y lo que hay sobre el botón.
const HOJA_X: f32 = 28.0;
const HOJA_TOP: f32 = 34.0;
const ROTULO_GAP: f32 = 12.0;
const TITULO: f32 = 32.0;
const TITULO_H: f32 = 34.0;
const TITULO_GAP: f32 = 26.0;
const DATO_W: f32 = 360.0;
const DATO_GAP: f32 = 7.0;
const ACCION_TOP: f32 = 22.0;
/// Su grabado: lo menos que mide de alto, la parte del panel que ocupa si cabe (el alto, y a lo más el ancho), lo que se
/// sale a la derecha y abajo, y su opacidad.
const ARTE_H: f32 = 330.0;
const ARTE_PARTE: (f32, f32) = (0.66, 0.8);
const ARTE_FUERA: (f32, f32) = (24.0, 10.0);
const ARTE_ALPHA: f32 = 0.34;

/// La parte de la ventana con que nace la página, y lo menos que miden ella y el lugar de las terminales. Si no caben las
/// dos, la página no se ve.
const PARTE: f32 = 0.47;
const MINIMO: f32 = 280.0;
const MINIMO_TERMINAL: f32 = 220.0;
/// Cuánto se toma del divisor a cada lado del centro del marco: 12 px en total, más que los 6 que se ven.
const AGARRE: f32 = 6.0;

/// Cada cuánto se mira si cambió la carpeta de la página.
pub const REVISAR: Duration = Duration::from_secs(1);
/// Hasta dónde se mira: cuántas carpetas hacia adentro y cuántos archivos.
const HONDO: usize = 4;
const ARCHIVOS: usize = 2_000;
/// Las carpetas que no son del boceto y pesan. Tampoco las que empiezan con punto.
const AJENAS: [&str; 3] = ["node_modules", "target", "vendor"];

/// Cuánto se ve en el pie que lo escrito no es una dirección.
const AVISO: Duration = Duration::from_secs(4);

/// El campo de la dirección.
const DIRECCION: &str = "tsuba.pagina.direccion";

#[derive(Clone, Debug)]
pub enum Aviso {
    /// Lo que cuenta la página de esa pestaña.
    Suceso(u64, Suceso),
    /// Abre `Destino` en esa pestaña; `None` si no existe.
    Abrir(u64, Option<Destino>),
    /// Lo mismo, para recargar: no toca lo que se escribe en la dirección.
    Reabrir(u64, Option<Destino>),
    /// Se buscó la página de un ⌘+clic y no está: la vista previa dice por qué.
    Previa(Vec<Target>, Rect, f32),
    /// El botón del encabezado.
    Alternar,
    Elegir,
    /// Un clic en la dirección: se vuelve un campo, con ella entera y seleccionada.
    Escribir,
    /// El mouse entró al botón del encabezado, o salió.
    Encima(bool),
    Campo(String),
    CampoPegado(String),
    CampoFoco(bool),
    Ir,
    Atras,
    Adelante,
    Recargar,
    Cerrar,
    /// Toca mirar si cambió la carpeta, y lo que se encontró.
    Revisar,
    Huella(u64, u64),
    /// De un agente (`agente.rs`): lo que pide; lo que abre, ya buscado; que ya se esperó bastante a que cargue; y lo que
    /// enseñó la página, con la vuelta en que se le preguntó y dónde estaba.
    Pedido(tsuba_plugin::pagina::Pedido, Contesta),
    AgenteAbre(u64, Result<Destino, &'static str>, Contesta),
    AgenteVence(u64, Contesta),
    AgenteVe(u64, u32, Option<(String, Visto)>, Contesta),
}

/// La página de una pestaña.
#[derive(Default)]
pub struct Pagina {
    /// `None` mientras no se ha abierto nada.
    web: Option<Web>,
    /// Lo que mide su panel; `None` hasta que se arrastra su divisor, y entonces es `PARTE` de la ventana.
    ancho: Option<f32>,
    escondida: bool,
    destino: Option<Destino>,
    /// Lo que había abierto la app antes de `destino`: si este no carga, es lo que sigue debajo.
    anterior: Option<Destino>,
    estado: Estado,
    fallo: Option<Falla>,
    /// Lo que se escribe en la dirección; `None` si no se toca, y se ve la de la página.
    escrito: Option<String>,
    foco: bool,
    /// Lo último que se vio de su carpeta, y si se está mirando ahora.
    huella: Option<u64>,
    mirando: bool,
    /// Se abrió algo desde su dirección: en cuanto esté, el foco es suyo.
    espera_foco: bool,
    /// Si lo último que se abrió lo abrió un agente, y los que esperan a que cargue.
    de_un_agente: bool,
    esperan: Vec<Contesta>,
    /// Cuántas páginas nuevas van en esta pestaña: lo que se le preguntó a una no es de la siguiente.
    vuelta: u32,
}

/// Las páginas y lo que solo hay de una a la vez.
pub struct Paginas {
    /// Por pestaña (`Tab::serie`).
    todas: std::collections::HashMap<u64, Pagina>,
    /// Si se arrastra el divisor de la que se ve.
    arrastra: bool,
    /// Si se escribe en la dirección: solo entonces es un campo, y tiene el foco de Iced.
    campo: bool,
    /// Si el mouse está sobre el botón del encabezado.
    encima: bool,
    /// La pestaña de la página a la que vuelve el foco cuando termina lo que pide las teclas (`App::piden_las_teclas`): lo
    /// tenía al empezar, o lo pidió mientras tanto. Se olvida si después se usó la terminal, o si al terminar se ve otra
    /// pestaña.
    regresa: Option<u64>,
    /// Lo mismo, para cuando se cierre el panel fijo de un proyecto.
    regresa_del_panel: Option<u64>,
    /// Si algo pedía las teclas, y si había un panel fijo, la última vez que se acomodó.
    pedian: bool,
    con_panel: bool,
    /// La pestaña cuya página se veía.
    vista: Option<u64>,
    /// El busto de la hoja sin nada abierto, por su lugar en `grabados::TODOS`: otro cada vez que sale. `None` hasta la
    /// primera, que empieza en uno cualquiera.
    busto: Option<usize>,
    /// Cuánto se ve que las teclas van a la página, de 0 a 1 (`App::pagina_encendida`).
    luz: Animation<f32>,
}

impl Default for Paginas {
    fn default() -> Paginas {
        Paginas {
            todas: Default::default(),
            arrastra: false,
            campo: false,
            encima: false,
            regresa: None,
            regresa_del_panel: None,
            pedian: false,
            con_panel: false,
            vista: None,
            busto: None,
            luz: luz(0.0),
        }
    }
}

/// La señal del foco, quieta en `v`: cambia en `RAPIDO` con `ease`.
fn luz(v: f32) -> Animation<f32> {
    Animation::new(v)
        .duration(RAPIDO)
        .easing(iced::animation::Easing::Custom(ease))
}

/// Lo que se escribió en la dirección.
#[derive(Debug, PartialEq, Eq)]
enum Escrito {
    Web(String),
    Archivo(PathBuf),
}

/// Lee lo escrito como lo haría un navegador, sin buscar en la web: una dirección con su esquema; una ruta que empieza con
/// `/` o `~/`; o un nombre de sitio, con `http` si es esta Mac y `https` si no. `None` si no es nada de eso.
fn leer(escrito: &str, home: Option<&Path>) -> Option<Escrito> {
    let s = escrito.trim();
    if web_url(s) {
        return Some(Escrito::Web(s.to_owned()));
    }
    if let Some(resto) = s.strip_prefix("~/") {
        return Some(Escrito::Archivo(home?.join(resto)));
    }
    if s.starts_with('/') {
        return Some(Escrito::Archivo(s.into()));
    }
    let sitio = s.split(['/', '?', '#']).next().unwrap_or_default();
    let (nombre, puerto) = match sitio.rsplit_once(':') {
        Some((nombre, puerto)) => (nombre, Some(puerto)),
        None => (sitio, None),
    };
    let local = nombre == "localhost" || nombre == "127.0.0.1" || nombre == "[::1]";
    let bien = !nombre.is_empty()
        && (local || nombre.trim_matches('.').contains('.'))
        && puerto.is_none_or(|p| p.parse::<u16>().is_ok());
    let url = format!("{}://{s}", if local { "http" } else { "https" });
    (bien && web_url(&url)).then_some(Escrito::Web(url))
}

/// Busca un archivo fuera del hilo de la interfaz y lo manda a la pestaña `serie`, para abrirlo o reabrirlo (`aviso`).
fn buscar_archivo(
    aviso: fn(u64, Option<Destino>) -> Aviso,
    serie: u64,
    ruta: impl Future<Output = Option<PathBuf>> + Send + 'static,
    home: Option<PathBuf>,
) -> Task<Message> {
    Task::future(async move {
        let ruta = ruta.await?;
        let destino = tokio::task::spawn_blocking(move || de_archivo(&ruta, home.as_deref()));
        Some(aviso(serie, destino.await.ok().flatten()))
    })
    .then(|a| a.map_or_else(Task::none, |a| Task::done(Message::Pagina(a))))
}

/// El sitio de una dirección web, con su puerto, y su ruta. Lo que va antes de una `@` no es el sitio: `https://x.dev@y.dev`
/// es de `y.dev`.
fn sitio_y_ruta(url: &str) -> Option<(String, String)> {
    let (_, resto) = url.split_once("://")?;
    let fin = resto.find(['/', '?', '#', '\\']).unwrap_or(resto.len());
    let (autoridad, ruta) = resto.split_at(fin);
    let sitio = autoridad.rsplit('@').next().unwrap_or_default();
    let ruta = if ruta == "/" { "" } else { ruta };
    (!sitio.is_empty()).then(|| (sitio.to_owned(), ruta.to_owned()))
}

/// Le quita el foco a la dirección y a nadie más: lo que se abrió encima pudo pedirlo para su campo.
struct SueltaLaDireccion;

impl Operation<Message> for SueltaLaDireccion {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn focusable(&mut self, id: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        if id == Some(&Id::new(DIRECCION)) {
            state.unfocus();
        }
    }
}

/// Si `ruta` es una página.
fn es_html(ruta: &Path) -> bool {
    ruta.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// Lo que se ve de los archivos de `raiz` (una carpeta o un archivo): cambia si alguno cambia, aparece o se va. `abierto`, el
/// que se ve en la página, cuenta primero: el tope de archivos no lo deja fuera. Lee el disco: se llama fuera del hilo de la
/// interfaz.
fn huella(raiz: &Path, abierto: Option<&Path>) -> u64 {
    let mut h = DefaultHasher::new();
    let mut quedan = ARCHIVOS;
    if let Some(abierto) = abierto {
        mirar(abierto, 0, &mut quedan, &mut h);
    }
    mirar(raiz, 0, &mut quedan, &mut h);
    h.finish()
}

fn mirar(ruta: &Path, hondo: usize, quedan: &mut usize, h: &mut DefaultHasher) {
    let Ok(meta) = ruta.symlink_metadata() else {
        return;
    };
    if !meta.is_dir() {
        *quedan = quedan.saturating_sub(1);
        (ruta, meta.len(), meta.modified().ok()).hash(h);
        return;
    }
    if hondo > HONDO {
        return;
    }
    let mut dentro: Vec<(bool, PathBuf)> = std::fs::read_dir(ruta)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let e = e.ok()?;
            Some((e.file_type().ok()?.is_dir(), e.path()))
        })
        .filter(|(_, p)| {
            let nombre = p.file_name().unwrap_or_default().to_string_lossy();
            !nombre.starts_with('.') && !AJENAS.contains(&&*nombre)
        })
        .collect();
    // `read_dir` no promete un orden. Los archivos, antes que las carpetas: el tope deja fuera lo más hondo.
    dentro.sort();
    for (_, p) in dentro {
        if *quedan == 0 {
            return;
        }
        mirar(&p, hondo + 1, quedan, h);
    }
}

/// Lo que les pasa a las páginas fuera de Iced.
pub fn sucesos() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::{SinkExt, StreamExt};

    iced::stream::channel(8, async |mut out| {
        let (tx, mut rx) = mpsc::unbounded();
        nativa::escucha(tx);
        while let Some((serie, suceso)) = rx.next().await {
            let msg = Message::Pagina(Aviso::Suceso(serie, suceso));
            if out.send(msg).await.is_err() {
                return;
            }
        }
    })
}

/// Agrega a `b` el hueco por donde se ve la página en una placa de `size`: su panel de `ancho` (`frame::paneles`), menos la
/// barra.
pub fn hueco(b: &mut Builder, size: Size, ancho: f32) {
    let (_, Some(panel)) = paneles(size, Some(ancho)) else {
        return;
    };
    let at = contenido(panel);
    if at.h > 0.0 && at.w > 0.0 {
        b.rounded_rectangle(
            Point::new(at.x, at.y),
            Size::new(at.w, at.h),
            Radius::default().bottom(TERMINAL_RADIUS),
        );
    }
}

impl App {
    fn serie_activa(&self) -> Option<u64> {
        self.tabs.get(self.active).map(|t| t.serie)
    }

    /// La página de la pestaña activa, escondida o no.
    fn pagina(&self) -> Option<&Pagina> {
        self.paginas.todas.get(&self.serie_activa()?)
    }

    fn pagina_mut(&mut self) -> Option<&mut Pagina> {
        let serie = self.serie_activa()?;
        self.paginas.todas.get_mut(&serie)
    }

    /// Si la pestaña activa tiene página, se vea o no.
    #[cfg(test)]
    pub fn con_pagina(&self) -> bool {
        self.pagina().is_some()
    }

    /// Lo que mide el panel de la página, si se ve.
    fn pagina_ancho(&self) -> Option<f32> {
        self.ancho_de(self.pagina().filter(|p| !p.escondida)?)
    }

    /// Lo que mide, o mediría, el panel de `p`; `None` si no cabe en la ventana.
    fn ancho_de(&self, p: &Pagina) -> Option<f32> {
        let w = self.window.width;
        let max = w - 2.0 * PANEL_GAP - RAIL - 2.0 * INSET - MINIMO_TERMINAL;
        let pide = p.ancho.unwrap_or(w * PARTE - PANEL_GAP);
        let px = |v: f32| (v * self.metrics.scale).round() / self.metrics.scale;
        (max >= MINIMO).then(|| px(pide.clamp(MINIMO, max)))
    }

    /// El panel de la página de `serie`, se vea o no. Si no cabe, con lo menos que mide.
    fn rect_de(&self, serie: u64) -> Rect {
        let ancho = self
            .paginas
            .todas
            .get(&serie)
            .and_then(|p| self.ancho_de(p));
        let (terminal, pagina) = paneles(self.window, Some(ancho.unwrap_or(MINIMO)));
        pagina.unwrap_or(terminal)
    }

    /// El panel de la página, con su barra, en px lógicos de la ventana; `None` si no se ve.
    fn pagina_rect(&self) -> Option<Rect> {
        paneles(self.window, Some(self.pagina_ancho()?)).1
    }

    /// El panel de la terminal, con el pie adentro: con la página abierta termina donde empieza el marco que los separa.
    pub(crate) fn panel_de_la_terminal(&self) -> Rect {
        paneles(self.window, self.pagina_ancho()).0
    }

    /// Donde van las terminales: el cuerpo, menos el panel de la página.
    pub fn cuerpo(&self) -> Rect {
        let b = self.body();
        if self.pagina_ancho().is_none() {
            return b;
        }
        let panel = self.panel_de_la_terminal();
        Rect {
            w: panel.x + panel.w - INSET - b.x,
            ..b
        }
    }

    /// Las franjas de la ventana para el pie, que va solo bajo la terminal.
    pub fn chrome_del_pie(&self) -> Chrome {
        let mut chrome = self.chrome;
        chrome.footer.w -= self.lado_de_la_pagina();
        chrome
    }

    /// Lo que la página le quita a la ventana por la derecha: su panel y el marco que la separa. Cero si no se ve.
    pub(crate) fn lado_de_la_pagina(&self) -> f32 {
        self.pagina_ancho().map_or(0.0, |w| w + PANEL_GAP)
    }

    /// Las franjas de la ventana para la fila de fichas, que le deja su lugar al botón del explorador.
    pub fn chrome_de_las_fichas(&self) -> Chrome {
        let mut chrome = self.chrome;
        if self.os == Os::Mac {
            chrome.header.w -= RESERVA;
        }
        chrome
    }

    /// El marco entre los dos paneles, por donde se arrastra: se toma desde un poco más allá de lo que se ve.
    pub fn divisor_de_la_pagina(&self) -> Option<Rect> {
        let p = self.pagina_rect()?;
        Some(Rect {
            x: p.x - PANEL_GAP / 2.0 - AGARRE,
            w: 2.0 * AGARRE,
            ..p
        })
    }

    pub fn arrastra_la_pagina(&self) -> bool {
        self.paginas.arrastra
    }

    /// Un clic en el divisor de la página lo toma.
    pub fn tomar_la_pagina(&mut self) {
        self.paginas.arrastra = self.layers.top().is_none()
            && self
                .divisor_de_la_pagina()
                .is_some_and(|d| contains(&d, self.pointer));
    }

    pub fn soltar_la_pagina(&mut self) {
        self.paginas.arrastra = false;
    }

    pub fn mover_la_pagina(&mut self, x: f32) {
        let ancho = self.window.width - x - 1.5 * PANEL_GAP;
        if let Some(p) = self.pagina_mut() {
            p.ancho = Some(ancho);
        }
        self.sync();
    }

    /// La página en la placa, con su hueco solo si hay algo que ver por él.
    pub fn pagina_en_la_placa(&self) -> Option<Lado> {
        let p = self.pagina()?;
        Some(Lado {
            ancho: self.pagina_ancho()?,
            hueco: p.web.is_some() && p.fallo.is_none(),
        })
    }

    /// Si las teclas son de la página o de su dirección, y no de la terminal.
    pub fn pagina_con_teclas(&self) -> bool {
        self.pagina_enfocada() || self.escribe_la_direccion()
    }

    fn pagina_enfocada(&self) -> bool {
        self.pagina().is_some_and(|p| p.foco && !p.escondida)
    }

    pub fn escribe_la_direccion(&self) -> bool {
        self.paginas.campo && self.pagina_rect().is_some()
    }

    /// Tras un clic, le pregunta a la dirección si tiene el foco: un `text_input` no avisa.
    pub fn pregunta_la_direccion(&self) -> Task<Message> {
        if self.pagina_rect().is_none() {
            return Task::none();
        }
        operation::is_focused(DIRECCION).map(|si| Message::Pagina(Aviso::CampoFoco(si)))
    }

    /// Si lo que se teclea ahora va a la página o a su dirección: es lo que dice su borde. Con una capa arriba que se queda
    /// las teclas, o con la ventana sin foco, no; el panel fijo de un proyecto no se las queda.
    pub fn pagina_encendida(&self) -> bool {
        let capa = self.layers.top();
        self.window_focused
            && self.pagina_con_teclas()
            && capa.is_none_or(|l| matches!(l, Layer::Proyecto(_)))
    }

    /// Si algo de Iced pide las teclas: una capa, o el nombre de una pestaña a medio escribir. El panel fijo de un proyecto,
    /// aunque es una capa, se las deja a quien tenga el foco.
    fn piden_las_teclas(&self) -> bool {
        self.renaming.is_some()
            || self
                .layers
                .top()
                .is_some_and(|l| !matches!(l, Layer::Proyecto(_)))
    }

    /// Se usó la terminal, con un clic o una tecla: el foco ya no es de ninguna página que lo esperaba.
    pub fn se_uso_la_terminal(&mut self) {
        self.paginas.regresa = None;
        self.paginas.regresa_del_panel = None;
        for p in self.paginas.todas.values_mut() {
            p.espera_foco = false;
        }
    }

    /// Si la señal del foco está a medio cambiar: mientras tanto se piden cuadros.
    pub fn pagina_moviendo(&self) -> bool {
        self.paginas.luz.is_animating(self.now)
    }

    /// Con el foco en la página o en su dirección, lo que hace una acción que obra sobre el panel: es de ella. `false` si
    /// no lo tiene.
    pub fn accion_de_la_pagina(&mut self, action: crate::bindings::Action) -> bool {
        if !self.pagina_con_teclas() || !action.on_pane() {
            return false;
        }
        // En la dirección, copiar y pegar los hace el campo con sus teclas.
        let enfocada = self.pagina_enfocada();
        let edicion = match action {
            Action::ClosePane => {
                self.cerrar_pagina();
                return true;
            }
            Action::Copy => Edicion::Copiar,
            Action::Paste => Edicion::Pegar,
            Action::SelectAll => Edicion::Seleccionar,
            _ => return true,
        };
        if enfocada && let Some(web) = self.pagina().and_then(|p| p.web.as_ref()) {
            web.edita(edicion);
        }
        true
    }

    /// Mover el foco con el teclado entra y sale de la página: a la derecha del último panel, y de regreso a la izquierda.
    /// `true` si lo hizo.
    pub fn foco_de_la_pagina(&self, entra: bool) -> bool {
        let Some(p) = self.pagina().filter(|p| !p.escondida && p.foco != entra) else {
            return false;
        };
        match &p.web {
            Some(web) => {
                web.enfoca(entra);
                true
            }
            None => false,
        }
    }

    /// ⌘⇧B: esconde la página o la trae; si la pestaña no tiene, abre una vacía.
    pub fn alternar_pagina(&mut self) -> Task<Message> {
        if self.os != Os::Mac {
            return Task::none();
        }
        let Some(p) = self.pagina_mut() else {
            return self.pagina_vacia();
        };
        p.escondida = !p.escondida;
        self.sync();
        Task::none()
    }

    /// «Abrir página…»: la de la pestaña, o una vacía, con la dirección lista para escribir.
    pub fn pagina_vacia(&mut self) -> Task<Message> {
        let Some(serie) = self.serie_activa() else {
            return Task::none();
        };
        self.paginas.todas.entry(serie).or_default().escondida = false;
        self.layers.close(self.now);
        self.sync();
        self.escribir_la_direccion()
    }

    fn escribir_la_direccion(&mut self) -> Task<Message> {
        if let Some(web) = self.pagina().and_then(|p| p.web.as_ref()) {
            web.enfoca(false);
        }
        self.paginas.campo = true;
        Task::batch([
            operation::focus(DIRECCION),
            operation::select_all(DIRECCION),
        ])
    }

    fn cerrar_pagina(&mut self) {
        if let Some(serie) = self.serie_activa() {
            self.paginas.todas.remove(&serie);
        }
        self.paginas.campo = false;
        self.sync();
    }

    /// Un ⌘+clic en una dirección web: en la Mac abre la página; en Linux, el navegador.
    pub fn abrir_direccion(&mut self, url: String) {
        match self.serie_activa() {
            Some(serie) if self.os == Os::Mac => self.abrir_en_pagina(serie, Destino::Web(url)),
            _ => (self.opener)(&url),
        }
    }

    /// Un ⌘+clic en una ruta: si es una página sin línea, la busca para abrirla, y si no está deja que la vista previa lo
    /// diga. `None` si no es una página.
    pub fn abrir_html(&self, targets: &[Target], row: Rect, cell_w: f32) -> Option<Task<Message>> {
        let serie = self.serie_activa()?;
        let es = |t: &Target| es_html(&t.path) && t.line.is_none();
        if self.os != Os::Mac || !targets.iter().any(es) {
            return None;
        }
        let (targets, home) = (targets.to_vec(), self.home.clone());
        Some(Task::future(async move {
            let busca = targets.clone();
            let hallada = tokio::task::spawn_blocking(move || {
                // La misma que abriría la vista previa: la primera que existe.
                let primera = busca.iter().find(|t| t.path.exists())?;
                es(primera)
                    .then(|| de_archivo(&primera.path, home.as_deref()))
                    .flatten()
            });
            Message::Pagina(match hallada.await.ok().flatten() {
                Some(destino) => Aviso::Abrir(serie, Some(destino)),
                None => Aviso::Previa(targets, row, cell_w),
            })
        }))
    }

    /// La persona abre `destino` en la página de la pestaña `serie`, que nace si no la tiene.
    fn abrir_en_pagina(&mut self, serie: u64, destino: Destino) {
        if !self.tabs.iter().any(|t| t.serie == serie) {
            return;
        }
        self.ya_no_carga(serie);
        let p = self.paginas.todas.entry(serie).or_default();
        p.escondida = false;
        p.de_un_agente = false;
        p.escrito = None;
        p.huella = None;
        self.sync();
        self.cargar(serie, destino.clone());
        if let Some(web) = self.paginas.todas.get(&serie).and_then(|p| p.web.as_ref()) {
            web.permiso().la_abre_la_persona(&destino);
        }
        let espera = self.paginas.todas.get_mut(&serie);
        if espera.is_some_and(|p| std::mem::take(&mut p.espera_foco)) {
            self.darle_el_foco(serie);
        }
    }

    /// Carga `destino` en la página de `serie`, sin tocar lo que se escribe en su dirección.
    fn cargar(&mut self, serie: u64, destino: Destino) {
        // La de su pestaña, aunque no sea la que se ve: si no, se acomodaría a otro ancho y al mostrarla saltaría.
        let rect = self.rect_de(serie);
        let Some(p) = self.paginas.todas.get_mut(&serie) else {
            return;
        };
        p.fallo = None;
        if p.web.is_none() {
            p.nace(Web::nueva(serie, contenido(rect)));
        }
        if let Some(web) = &p.web {
            web.abre(&destino);
        }
        // Uno que no llegó a verse no tapa al que sí.
        let antes = p.destino.replace(destino);
        if antes.as_ref().is_some_and(|d| p.estado.es_de(d)) {
            p.anterior = antes;
        }
    }

    /// El foco a la página de `serie`, que lo pidió al abrirse. Si algo pide las teclas, cuando termine; si ya se ve otra
    /// pestaña, nada.
    fn darle_el_foco(&mut self, serie: u64) {
        if self.serie_activa() != Some(serie) {
            return;
        }
        if self.piden_las_teclas() {
            self.paginas.regresa = Some(serie);
        } else {
            self.con_web(|web| web.enfoca(true));
        }
    }

    pub fn pagina_aviso(&mut self, aviso: Aviso) -> Task<Message> {
        match aviso {
            Aviso::Suceso(serie, suceso) => return self.suceso(serie, suceso),
            Aviso::Abrir(serie, Some(destino)) => self.abrir_en_pagina(serie, destino),
            Aviso::Abrir(serie, None) => {
                if let Some(p) = self.paginas.todas.get_mut(&serie) {
                    p.espera_foco = false;
                }
                self.inform(t(self.lang, "pagina-no-existe").into(), AVISO);
            }
            Aviso::Reabrir(serie, Some(destino)) => self.cargar(serie, destino),
            // Ya no está: se queda lo que se ve.
            Aviso::Reabrir(_, None) => {}
            Aviso::Previa(targets, row, cell_w) => return self.show_preview(targets, row, cell_w),
            Aviso::Elegir => {
                // Aquí y no dentro del `async`, que corre en otro hilo.
                let elegido = crate::input::pick_page();
                if let Some(serie) = self.serie_activa() {
                    let home = self.home.clone();
                    let elegido = async move { elegido.await.ok() };
                    return buscar_archivo(Aviso::Abrir, serie, elegido, home);
                }
            }
            Aviso::Alternar => return self.alternar_pagina(),
            Aviso::Escribir => return self.escribir_la_direccion(),
            Aviso::Encima(si) => self.paginas.encima = si,
            Aviso::Campo(escrito) => {
                let antes = self.pagina().map(|p| p.direccion(self.home.as_deref()));
                if self.typed(&antes.unwrap_or_default(), &escrito) {
                    return self.pagina_aviso(Aviso::CampoPegado(escrito));
                }
            }
            Aviso::CampoPegado(escrito) => {
                self.paginas.campo = true;
                if let Some(p) = self.pagina_mut() {
                    p.escrito = Some(escrito);
                }
            }
            Aviso::CampoFoco(si) => {
                self.paginas.campo = si;
                if !si && let Some(p) = self.pagina_mut() {
                    p.escrito = None;
                }
            }
            Aviso::Ir => return self.ir_a_lo_escrito(),
            Aviso::Atras => self.atras(),
            Aviso::Adelante => self.con_web(Web::adelante),
            Aviso::Recargar => {
                if let Some(serie) = self.serie_activa() {
                    return self.recargar(serie);
                }
            }
            Aviso::Cerrar => self.cerrar_pagina(),
            Aviso::Revisar => return self.revisar_carpeta(),
            Aviso::Pedido(pedido, contesta) => return self.pedido(pedido, contesta),
            Aviso::AgenteAbre(serie, destino, contesta) => {
                return self.agente_abre(serie, destino, contesta);
            }
            Aviso::AgenteVence(serie, contesta) => self.agente_vence(serie, &contesta),
            Aviso::AgenteVe(serie, vuelta, visto, contesta) => {
                return self.agente_ve(serie, vuelta, visto, contesta);
            }
            Aviso::Huella(serie, nueva) => {
                if let Some(p) = self.paginas.todas.get_mut(&serie) {
                    p.mirando = false;
                    let antes = p.huella.replace(nueva);
                    if antes.is_some_and(|antes| antes != nueva) {
                        // Lo que cambió es el boceto, y no lo que falló al seguir un enlace suyo.
                        if p.fallo_un_enlace() {
                            p.vuelve_a_la_de_abajo();
                        }
                        return self.recargar(serie);
                    }
                }
            }
        }
        Task::none()
    }

    fn con_web(&self, hace: fn(&Web)) {
        if let Some(web) = self.pagina().and_then(|p| p.web.as_ref()) {
            hace(web);
        }
    }

    /// Atrás. Si algo no cargó, la página desde donde se salió sigue debajo de la hoja: se vuelve a ella, y no a la de antes.
    fn atras(&mut self) {
        match self.pagina_mut() {
            Some(p) if p.hay_debajo() => p.vuelve_a_la_de_abajo(),
            _ => self.con_web(Web::atras),
        }
    }

    /// Vuelve a cargar la página de la pestaña `serie`: lo que falló, si algo falló. Un archivo suelto lo lee la app, así que
    /// se abre otra vez; y uno que falló también, porque un enlace no le da permiso de leer su carpeta.
    fn recargar(&mut self, serie: u64) -> Task<Message> {
        let Some(p) = self.paginas.todas.get(&serie) else {
            return Task::none();
        };
        let busca = |archivo: &PathBuf| {
            let (ruta, home) = (archivo.clone(), self.home.clone());
            buscar_archivo(Aviso::Reabrir, serie, async move { Some(ruta) }, home)
        };
        match (&p.fallo, &p.destino) {
            (
                Some(Falla {
                    archivo: Some(a), ..
                }),
                _,
            ) => return busca(a),
            (Some(f), _) if web_url(&f.url) => {
                let destino = Destino::Web(f.url.clone());
                self.cargar(serie, destino);
            }
            // No se sabe qué falló: se recarga la que sigue debajo.
            (Some(_), _) if p.hay_debajo() => {
                self.atras();
                self.con_web(Web::recarga);
            }
            (Some(_), Some(destino)) => {
                let destino = destino.clone();
                self.cargar(serie, destino);
            }
            (None, Some(Destino::Suelto { archivo, .. })) if p.en_su_destino() => {
                return busca(archivo);
            }
            _ => {
                if let Some(web) = &p.web {
                    web.recarga();
                }
            }
        }
        Task::none()
    }

    fn ir_a_lo_escrito(&mut self) -> Task<Message> {
        // Como en la paleta: el campo dispara su `on_submit` con cualquier Enter.
        let m = self.modifiers;
        if m.logo() || m.alt() || m.control() {
            return Task::none();
        }
        let home = self.home.clone();
        let (Some(serie), Some(p)) = (self.serie_activa(), self.pagina()) else {
            return Task::none();
        };
        let escrito = leer(&p.direccion(home.as_deref()), home.as_deref());
        if let Some(p) = self.pagina_mut() {
            p.espera_foco = escrito.is_some();
        }
        let va = match escrito {
            Some(Escrito::Web(url)) => {
                self.abrir_en_pagina(serie, Destino::Web(url));
                Task::none()
            }
            Some(Escrito::Archivo(ruta)) => {
                buscar_archivo(Aviso::Abrir, serie, async move { Some(ruta) }, home)
            }
            None => {
                self.inform(t(self.lang, "pagina-no-es").into(), AVISO);
                return Task::none();
            }
        };
        self.paginas.campo = false;
        Task::batch([va, operate(SueltaLaDireccion)])
    }

    /// Esc en la dirección: vuelve a ser la de la página, y las teclas a la terminal. Lo que se escribía en la de otra
    /// pestaña también se olvida: solo se escribe en una.
    pub fn dejar_la_direccion(&mut self) -> Task<Message> {
        self.paginas.campo = false;
        for p in self.paginas.todas.values_mut() {
            p.escrito = None;
        }
        operate(SueltaLaDireccion)
    }

    fn suceso(&mut self, serie: u64, suceso: Suceso) -> Task<Message> {
        let Some(p) = self.paginas.todas.get_mut(&serie) else {
            return Task::none();
        };
        match suceso {
            Suceso::Foco(si) => {
                p.foco = si;
                if si {
                    self.renaming = None;
                    // El clic en la página no pasa por Iced: su campo creería que todavía tiene el foco.
                    p.escrito = None;
                    self.paginas.campo = false;
                    return operate(SueltaLaDireccion);
                }
            }
            Suceso::Navega { pedida } => {
                p.fallo = None;
                p.lee_el_estado();
                // La persona, o la página por su cuenta, se fue a otro lado: lo que esperaba el agente ya no llega.
                if !pedida {
                    self.ya_no_carga(serie);
                }
            }
            Suceso::Llega => {
                p.fallo = None;
                p.lee_el_estado();
                p.reconoce_donde_esta();
            }
            Suceso::Cambio => p.lee_el_estado(),
            Suceso::Termina { pedida } => {
                p.lee_el_estado();
                if pedida {
                    self.contestar_carga(serie);
                }
            }
            Suceso::Fallo { mut falla, pedida } => {
                // Se cerró sola: es la que se veía.
                if falla.url.is_empty() && falla.motivo == Motivo::SeCerro {
                    falla.url.clone_from(&p.estado.url);
                    falla.archivo.clone_from(&p.estado.archivo);
                }
                p.fallo = Some(falla);
                p.lee_el_estado();
                if pedida {
                    self.contestar_carga(serie);
                }
            }
        }
        Task::none()
    }

    /// Si hay que mirar la carpeta de la página que se ve: solo si es un archivo. La web no la mira nadie, y la app no
    /// despierta por ella.
    pub fn vigila_la_carpeta(&self) -> bool {
        self.pagina_rect().is_some() && self.pagina().is_some_and(|p| p.vigilada().is_some())
    }

    fn revisar_carpeta(&mut self) -> Task<Message> {
        let Some(serie) = self.serie_activa() else {
            return Task::none();
        };
        let Some(p) = self.paginas.todas.get_mut(&serie) else {
            return Task::none();
        };
        let Some((raiz, abierto)) = p.vigilada() else {
            return Task::none();
        };
        if std::mem::replace(&mut p.mirando, true) {
            return Task::none();
        }
        Task::future(async move {
            let vista = tokio::task::spawn_blocking(move || huella(&raiz, Some(&abierto))).await;
            Message::Pagina(Aviso::Huella(serie, vista.unwrap_or_default()))
        })
    }

    /// Al final de cada mensaje (`App::update`): suelta las páginas de las pestañas que ya no están, y acomoda la que se ve
    /// y lo que la tapa. La tarea le quita el foco a la dirección si era de una página que ya no se ve.
    pub fn acomodar_pagina(&mut self) -> Task<Message> {
        let tabs = &self.tabs;
        self.paginas
            .todas
            .retain(|serie, _| tabs.iter().any(|t| t.serie == *serie));
        let arriba = self.layers.top().cloned();
        if self.paginas.todas.is_empty() {
            self.paginas.pedian = self.piden_las_teclas();
            self.paginas.con_panel = matches!(arriba, Some(Layer::Proyecto(_)));
            self.paginas.vista = None;
            self.encender_pagina(true);
            return Task::none();
        }
        let (rect, activa) = (self.pagina_rect(), self.serie_activa());
        let vista = activa.filter(|_| rect.is_some());
        let antes = std::mem::replace(&mut self.paginas.vista, vista);
        let otra = antes != vista;
        if otra && vista.is_some() && self.pagina().is_some_and(|p| p.web.is_none()) {
            let hora = self.hora.duration_since(UNIX_EPOCH).unwrap_or_default();
            let busto = self
                .paginas
                .busto
                .map_or(hora.as_secs() as usize, |n| n + 1);
            self.paginas.busto = Some(busto % TODOS.len());
        }
        let mut suelta = Task::none();
        // La dirección que se escribía era de la página que se veía, y no de la de ahora.
        if self.paginas.campo && (vista.is_none() || (otra && antes.is_some())) {
            suelta = self.dejar_la_direccion();
        }
        nativa::tapa(self.tapa(arriba.as_ref()));
        for (serie, p) in &self.paginas.todas {
            let Some(web) = &p.web else { continue };
            match rect.filter(|_| Some(*serie) == activa) {
                Some(rect) => {
                    web.marco(contenido(rect));
                    // Sin página que ver, las teclas no pueden ser de ella.
                    if p.fallo.is_some() && web.enfocada() {
                        web.enfoca(false);
                    }
                    web.oculta(p.fallo.is_some());
                }
                None => {
                    if web.enfocada() {
                        web.enfoca(false);
                    }
                    web.oculta(true);
                }
            }
        }
        let visible = rect.is_some();
        suelta = Task::batch([
            suelta,
            self.repartir_el_foco(arriba.as_ref(), activa, visible),
        ]);
        let web = self.pagina().filter(|_| visible);
        nativa::activa(web.and_then(|p| p.web.as_ref()));
        // El foco lo tiene quien dice la ventana: los avisos solo despiertan a la app.
        for p in self.paginas.todas.values_mut() {
            if let Some(web) = &p.web {
                p.foco = web.enfocada();
            }
        }
        self.encender_pagina(otra);
        suelta
    }

    /// Le quita el foco a la página mientras algo de Iced pide las teclas, y se lo devuelve al terminar. El panel fijo de un
    /// proyecto solo se lo quita al abrirse: después, un clic en la página la enfoca, y las teclas son de ella.
    fn repartir_el_foco(
        &mut self,
        arriba: Option<&Layer>,
        activa: Option<u64>,
        visible: bool,
    ) -> Task<Message> {
        let piden = self.piden_las_teclas();
        let panel = matches!(arriba, Some(Layer::Proyecto(_)));
        let pedian = std::mem::replace(&mut self.paginas.pedian, piden);
        let habia_panel = std::mem::replace(&mut self.paginas.con_panel, panel);
        let abre_el_panel = panel && !habia_panel;
        let vuelve = |app: &App, de: Option<u64>| {
            if visible && de.is_some() && de == activa {
                app.con_web(|web| web.enfoca(true));
            }
        };
        if pedian && !piden {
            let de = self.paginas.regresa.take();
            vuelve(self, de);
        }
        if habia_panel && !panel {
            let de = self.paginas.regresa_del_panel.take();
            // Se cambió por algo que pide las teclas, como el buscador: cuando eso termine.
            if piden {
                self.paginas.regresa = self.paginas.regresa.or(de);
            } else {
                vuelve(self, de);
            }
        }
        if !piden && !abre_el_panel {
            return Task::none();
        }
        let web = self.pagina().and_then(|p| p.web.as_ref());
        if let Some(web) = web.filter(|web| web.enfocada()) {
            web.enfoca(false);
            if piden {
                self.paginas.regresa = activa;
            } else {
                self.paginas.regresa_del_panel = activa;
            }
        }
        if self.paginas.campo {
            return self.dejar_la_direccion();
        }
        Task::none()
    }

    /// Lleva la señal del foco a donde va; de golpe con «reducir movimiento» o si la página que se ve es otra.
    fn encender_pagina(&mut self, de_golpe: bool) {
        let va = if self.pagina_encendida() { 1.0 } else { 0.0 };
        if de_golpe || self.reducir {
            self.paginas.luz = luz(va);
        } else {
            self.paginas.luz.go_mut(va, self.now);
        }
    }

    /// De `apagado` a `encendido` según la señal del foco en este cuadro.
    fn con_luz(&self, apagado: Color, encendido: Color) -> Color {
        let luz = self.paginas.luz.interpolate_with(|v| v, self.now);
        entre(apagado, encendido, luz)
    }

    /// Dónde un clic sobre la página no es de ella.
    fn tapa(&self, arriba: Option<&Layer>) -> Tapa {
        let mut rects = Vec::new();
        let todo = match arriba {
            // El panel fijo de un proyecto deja pasar los clics de fuera.
            Some(panel @ Layer::Proyecto(_)) => {
                rects = self.layer_controls(panel);
                false
            }
            Some(_) => true,
            None => self.paginas.arrastra || self.drag.is_some() || self.arrastre.is_some(),
        };
        rects.extend(self.aviso_rect());
        rects.extend(self.asomado.as_ref().map(|id| self.resumen_rect(id)));
        Tapa { todo, rects }
    }

    /// Lo que se dibuja del panel de la página, o un hueco en su lugar: la barra, la hoja si no hay página que ver, y el
    /// borde del foco. Pegado a la orilla de la ventana, como la placa (`frame::paneles`).
    pub fn pagina_view(&self) -> Element<'_, Message> {
        let (Some(p), Some(r)) = (self.pagina(), self.pagina_rect()) else {
            return space().into();
        };
        let abajo: Element<'_, Message> = match (&p.web, &p.fallo) {
            (_, Some(falla)) => self.no_contesta(p, falla, contenido(r)),
            (None, None) => self.nada_abierto(contenido(r)),
            _ => space().into(),
        };
        // Siempre de 1 px y pintado encima de la página: al encenderse no la mueve ni la encoge.
        let filo = self.con_luz(fade(look::acento(), 0.0), look::acento());
        let marco = container(space()).width(Fill).height(Fill).style(move |_| {
            container::Style::default().border(Border {
                color: filo,
                width: 1.0,
                radius: TERMINAL_RADIUS.into(),
            })
        });
        let panel = stack![column![self.barra(p, r.w), abajo], marco]
            .width(r.w)
            .height(Fill);
        container(panel)
            .padding(Padding {
                top: BAR,
                right: PANEL_GAP,
                bottom: PANEL_GAP,
                left: 0.0,
            })
            .align_right(Fill)
            .height(Fill)
            .into()
    }

    /// El botón del explorador, en la orilla derecha del encabezado: hace lo mismo que ⌘⇧B. Encendido mientras la pestaña
    /// tiene la página a la vista.
    pub fn boton_del_explorador(&self) -> Element<'_, Message> {
        if self.os != Os::Mac {
            return space().into();
        }
        let on = self.pagina_rect().is_some();
        let color = if on || self.paginas.encima {
            look::tinta()
        } else {
            look::apagado()
        };
        // Responde como una opción sin borde; mientras la página está a la vista, como lo elegido, con su fondo
        // `linea_suave` de siempre, que cruza en `MEDIO`. El ícono trae su color.
        let boton = Tocable::new(
            container(icon("globe", ABRIR_ICONO, color)).center(Fill),
            tocable::opcion(tocable::nada(), color, color),
        )
        .elegida(
            tocable::quieto(look::linea_suave(), tocable::nada(), color),
            on,
        )
        .width(ABRIR.width)
        .height(ABRIR.height)
        .radio(BOTON_RADIO)
        .on_press(Some(Message::Pagina(Aviso::Alternar)))
        .reducir(self.reducir);
        // Entrar y salir van por fuera, en un `mouse_area` sin clic, que no se queda con él.
        let boton = mouse_area(Element::new(boton))
            .on_enter(Message::Pagina(Aviso::Encima(true)))
            .on_exit(Message::Pagina(Aviso::Encima(false)));
        let teclas = junto(self.os, shortcut(self.os, Action::Pagina));
        let dice = format!("{} · {teclas}", t(self.lang, "pagina"));
        container(hint(boton, dice, Position::Bottom))
            .padding(Padding::ZERO.top(ABRIR_TOP).right(ABRIR_RIGHT))
            .align_right(Fill)
            .into()
    }

    /// Dónde está el botón: ahí un clic no arrastra la ventana.
    pub fn boton_del_explorador_rect(&self) -> Option<Rect> {
        (self.os == Os::Mac).then_some(Rect {
            x: self.window.width - ABRIR_RIGHT - ABRIR.width,
            y: ABRIR_TOP,
            w: ABRIR.width,
            h: ABRIR.height,
        })
    }

    fn barra<'a>(&'a self, p: &'a Pagina, ancho: f32) -> Element<'a, Message> {
        let tinta = self.con_luz(look::apagado(), look::tinta());
        let room =
            ancho - 2.0 * BARRA_X - 4.0 * (BOTON + HUECO) - 2.0 * DIR_X - KANJI_SIZE - KANJI_GAP;
        let kanji = text(KANJI)
            .font(GHOST_FONT)
            .size(KANJI_SIZE)
            .wrapping(Wrapping::None)
            .color(tinta);
        let dir = container(
            row![kanji, self.direccion_view(p, tinta, room)]
                .spacing(KANJI_GAP)
                .align_y(Center),
        )
        .padding([0.0, DIR_X])
        .width(Fill)
        .height(Fill)
        .align_y(Center)
        .clip(true);
        // El clic en lo que no es el campo, como el kanji, también lo abre. Al soltar y no al oprimir: tras cada pulsación
        // se le pregunta al campo si tiene el foco (`pregunta_la_direccion`), y todavía no lo tendría.
        let dir: Element<'a, Message> = if self.escribe_la_direccion() {
            dir.into()
        } else {
            mouse_area(dir)
                .on_release(Message::Pagina(Aviso::Escribir))
                .interaction(mouse::Interaction::Text)
                .into()
        };
        let barra = container(
            row![
                boton(
                    "arrow-left",
                    p.estado.atras || p.hay_debajo(),
                    tinta,
                    Aviso::Atras,
                    self.reducir,
                ),
                boton(
                    "arrow-right",
                    p.estado.adelante,
                    tinta,
                    Aviso::Adelante,
                    self.reducir
                ),
                boton(
                    "arrow-clockwise",
                    p.web.is_some(),
                    tinta,
                    Aviso::Recargar,
                    self.reducir
                ),
                dir,
                boton("x", true, tinta, Aviso::Cerrar, self.reducir),
            ]
            .spacing(HUECO)
            .align_y(Center),
        )
        .padding([0.0, BARRA_X])
        .height(BARRA - 1.0)
        .align_y(Center);
        column![barra, raya(Fill, 1.0, look::linea_suave())].into()
    }

    /// La dirección: un campo mientras se escribe en ella y, si no, el nombre en `tinta` y la ruta en gris, en `room` px.
    fn direccion_view<'a>(
        &'a self,
        p: &'a Pagina,
        tinta: Color,
        room: f32,
    ) -> Element<'a, Message> {
        let vacia = t(self.lang, "pagina-direccion");
        if self.escribe_la_direccion() {
            return text_input(vacia, &p.direccion(self.home.as_deref()))
                .id(DIRECCION)
                .on_input(|s| Message::Pagina(Aviso::Campo(s)))
                .on_paste(|s| Message::Pagina(Aviso::CampoPegado(s)))
                .on_submit(Message::Pagina(Aviso::Ir))
                .font(UI_FONT)
                .size(DIR)
                .padding(0)
                .style(move |_, _| text_input::Style {
                    placeholder: look::apagado(),
                    value: tinta,
                    ..campo_estilo(1.0)
                })
                .into();
        }
        let advance = self.ui_advance * DIR / UI_SIZE;
        let (nombre, ruta) = p
            .partes(self.home.as_deref())
            .unwrap_or_else(|| (String::new(), vacia.to_owned()));
        let nombre = cortar(&nombre, advance, room);
        let queda = room - text_width(cells(&nombre), advance);
        // Con menos de unas letras, la ruta no dice nada.
        let ruta = if queda > 6.0 * advance {
            cortar(&ruta, advance, queda)
        } else {
            String::new()
        };
        let letra = |s: String, color| {
            text(s)
                .font(UI_FONT)
                .size(DIR)
                .wrapping(Wrapping::None)
                .color(color)
        };
        row![letra(nombre, tinta), letra(ruta, look::apagado())].into()
    }

    /// Sin nada abierto: un busto de la colección, y las maneras de abrir algo.
    fn nada_abierto(&self, at: Rect) -> Element<'_, Message> {
        let t = |clave| t(self.lang, clave);
        self.hoja(
            at,
            TODOS[self.paginas.busto.unwrap_or_default()],
            t("pagina-nada"),
            [
                (t("pagina-desde"), t("pagina-clic").to_owned()),
                (t("pagina-una"), t("pagina-arriba").to_owned()),
            ],
            (t("pagina-elegir"), Aviso::Elegir),
        )
    }

    /// Cuando no carga: el espartano, y qué pasó. Si no se sabe qué fue, no hay qué reintentar, y se vuelve.
    fn no_contesta(&self, p: &Pagina, falla: &Falla, at: Rect) -> Element<'_, Message> {
        let t = |clave| t(self.lang, clave);
        let (sitio, accion) = if falla.motivo == Motivo::Fuera {
            (
                t("pagina-otro-archivo").to_owned(),
                (t("pagina-volver"), Aviso::Atras),
            )
        } else {
            let sitio = p.partes(self.home.as_deref()).map(|(sitio, _)| sitio);
            (
                sitio.unwrap_or_default(),
                (t("pagina-reintentar"), Aviso::Recargar),
            )
        };
        self.hoja(
            at,
            Grabado::Casco,
            t("pagina-no-contesta"),
            [
                (t("pagina-sitio"), sitio),
                (t("pagina-motivo"), t(falla.motivo.clave()).to_owned()),
            ],
            accion,
        )
    }

    /// La hoja que va en lugar de la página, en `at`: el rótulo, el título, dos renglones y un botón, sobre un grabado.
    fn hoja(
        &self,
        at: Rect,
        grabado: Grabado,
        titulo: &'static str,
        datos: [(&'static str, String); 2],
        (accion, aviso): (&'static str, Aviso),
    ) -> Element<'_, Message> {
        let room = (at.w - 2.0 * HOJA_X).clamp(0.0, DATO_W);
        let dato = |(que, valor): (&str, String)| {
            let (que, valor) = cortados(self.ui_advance, (que, VALOR), (&valor, VALOR), room);
            fila(
                linea(que, UI_FONT, VALOR, VALOR_H, look::tinta(), 1.0),
                con_halo_fuerte(
                    valor,
                    UI_FONT,
                    VALOR,
                    VALOR_H,
                    look::suave(),
                    look::alzado(),
                ),
                room,
                1.0,
            )
        };
        let [uno, dos] = datos.map(dato);
        let letras = column![
            rotulo(format!("{KANJI} · {}", t(self.lang, "pagina")), 1.0),
            space().height(ROTULO_GAP),
            linea(titulo, DISPLAY_FONT, TITULO, TITULO_H, look::tinta(), 1.0),
            space().height(TITULO_GAP),
            uno,
            space().height(DATO_GAP),
            dos,
            space().height(ACCION_TOP),
            act(
                None,
                accion,
                true,
                Message::Pagina(aviso),
                1.0,
                false,
                self.reducir
            ),
        ]
        .padding(Padding::from([HOJA_TOP, HOJA_X]));
        let Size { width, height } = arte_de_hoja(grabado, at);
        let lugar = Rectangle::new(
            Point::new(at.w + ARTE_FUERA.0 - width, at.h + ARTE_FUERA.1 - height),
            Size::new(width, height),
        );
        let arte = lamina_de(enmascarado(grabado, look::tinta()), lugar, ARTE_ALPHA);
        container(stack![space().width(Fill).height(Fill), arte, letras])
            .width(Fill)
            .height(Fill)
            .clip(true)
            .style(|_| container::Style {
                background: Some(look::alzado().into()),
                border: Border {
                    radius: Radius::default().bottom(TERMINAL_RADIUS),
                    ..Border::default()
                },
                ..container::Style::default()
            })
            .into()
    }
}

impl Pagina {
    fn lee_el_estado(&mut self) {
        if let Some(web) = &self.web {
            self.estado = web.estado();
        }
    }

    /// Si bajo la hoja de lo que falló sigue la página desde donde se salió.
    fn hay_debajo(&self) -> bool {
        let falla = self.fallo.as_ref();
        falla.is_some_and(|f| f.motivo != Motivo::SeCerro) && !self.estado.url.is_empty()
    }

    /// Quita la hoja de lo que falló.
    fn vuelve_a_la_de_abajo(&mut self) {
        self.fallo = None;
        self.reconoce_donde_esta();
    }

    /// Si está en lo de antes y no en lo último que abrió la app, como al volver con Atrás, lo abierto es eso; y lo último
    /// queda de antes, para Adelante.
    fn reconoce_donde_esta(&mut self) {
        let es_de = |d: &Option<Destino>| d.as_ref().is_some_and(|d| self.estado.es_de(d));
        if !es_de(&self.destino) && es_de(&self.anterior) {
            std::mem::swap(&mut self.destino, &mut self.anterior);
        }
    }

    /// Si lo que falló es un enlace de la página, que sigue debajo, y no lo que abrió la app.
    fn fallo_un_enlace(&self) -> bool {
        let (Some(falla), Some(destino)) = (&self.fallo, &self.destino) else {
            return false;
        };
        let lo_abrio_la_app = match destino {
            Destino::Archivo { archivo, .. } | Destino::Suelto { archivo, .. } => {
                let fallo = falla.archivo.as_deref();
                fallo.is_some_and(|f| nativa::una_forma(f) == nativa::una_forma(archivo))
            }
            Destino::Web(url) => falla.url == *url,
        };
        self.hay_debajo() && self.estado.es_de(destino) && !lo_abrio_la_app
    }

    /// Si sigue donde la app la abrió, o todavía no llega: en un archivo, también si fue a otro de los suyos.
    fn en_su_destino(&self) -> bool {
        let es_de = |d: &Destino| !matches!(d, Destino::Web(_)) && self.estado.es_de(d);
        self.estado.url.is_empty() || self.destino.as_ref().is_some_and(es_de)
    }

    /// Lo que hay que mirar para recargarla sola, y el archivo que se ve; `None` si no es un archivo, o si de ahí se fue a
    /// otro lado.
    fn vigilada(&self) -> Option<(PathBuf, PathBuf)> {
        let (raiz, archivo) = match &self.destino {
            Some(Destino::Archivo { archivo, carpeta }) => (carpeta, archivo),
            Some(Destino::Suelto { archivo, .. }) => (archivo, archivo),
            _ => return None,
        };
        let abierto = self.estado.archivo.as_ref().unwrap_or(archivo);
        self.en_su_destino()
            .then(|| (raiz.clone(), abierto.clone()))
    }

    /// Dónde está, o lo que falló: la dirección y, si es un archivo, su ruta. Vacía si no hay nada abierto.
    fn donde(&self) -> (&str, Option<&Path>) {
        // Si no se sabe qué falló, la página de donde salió.
        if let Some(f) = self.fallo.as_ref().filter(|f| !f.url.is_empty()) {
            return (&f.url, f.archivo.as_deref());
        }
        match &self.destino {
            _ if self.estado.archivo.is_some() => {
                (&self.estado.url, self.estado.archivo.as_deref())
            }
            Some(Destino::Web(url)) if self.en_su_destino() => (url, None),
            Some(Destino::Archivo { archivo, .. } | Destino::Suelto { archivo, .. })
                if self.en_su_destino() =>
            {
                ("", Some(archivo))
            }
            _ => (&self.estado.url, None),
        }
    }

    /// La dirección en reposo: el nombre del archivo o el sitio, y lo demás. `None` si no hay nada abierto.
    fn partes(&self, home: Option<&Path>) -> Option<(String, String)> {
        let (url, archivo) = self.donde();
        let Some(archivo) = archivo else {
            return sitio_y_ruta(url);
        };
        let nombre = archivo.file_name()?.to_string_lossy().into_owned();
        let carpeta = archivo.parent().map(|d| crate::preview::tilde(d, home));
        Some((nombre, format!(" · {}", carpeta.unwrap_or_default())))
    }

    /// Lo que se lee al escribir en la dirección: lo que se escribe o, si no, dónde está; un archivo, con `~` por la casa.
    fn direccion(&self, home: Option<&Path>) -> String {
        if let Some(escrito) = &self.escrito {
            return escrito.clone();
        }
        match self.donde() {
            (_, Some(archivo)) => crate::preview::tilde(archivo, home),
            (url, None) => url.to_owned(),
        }
    }
}

/// Lo que mide el grabado de una hoja en `at`: crece con ella.
fn arte_de_hoja(grabado: Grabado, at: Rect) -> Size {
    let (iw, ih) = grabado.tamano();
    let h = (at.h * ARTE_PARTE.0).min(at.w * ARTE_PARTE.1 * ih / iw);
    let h = h.max(ARTE_H);
    Size::new(h * iw / ih, h)
}

/// El color a `parte` del camino de `a` a `b`.
fn entre(a: Color, b: Color, parte: f32) -> Color {
    let va = |a: f32, b: f32| a + (b - a) * parte;
    Color {
        r: va(a.r, b.r),
        g: va(a.g, b.g),
        b: va(a.b, b.b),
        a: va(a.a, b.a),
    }
}

/// La página sin su barra.
fn contenido(r: Rect) -> Rect {
    Rect {
        y: r.y + BARRA,
        h: (r.h - BARRA).max(0.0),
        ..r
    }
}

/// Un botón de la barra, que responde como una opción sin borde (`tocable::opcion`); apagado y sin clic si no `vale`.
/// Su ícono trae su color y no toma el de `Tocable`: sin `vale`, se apaga aparte, al 40 % como lo demás (H12).
fn boton<'a>(
    nombre: &str,
    vale: bool,
    tinta: Color,
    aviso: Aviso,
    reducir: bool,
) -> Element<'a, Message> {
    let color = if vale {
        tinta
    } else {
        fade(tinta, tocable::APAGADO)
    };
    Element::new(
        Tocable::new(
            container(icon(nombre, ICONO, color)).center(Fill),
            tocable::opcion(tocable::nada(), tinta, tinta),
        )
        .width(BOTON)
        .height(BOTON)
        .radio(BOTON_RADIO)
        .on_press(vale.then_some(Message::Pagina(aviso)))
        .reducir(reducir),
    )
}

#[cfg(test)]
mod tests;
