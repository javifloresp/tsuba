//! La página de una pestaña: un boceto o una dirección web a la derecha de sus terminales, con su barra (atrás, adelante,
//! recargar, la dirección y ×) y un divisor que se arrastra. Una por pestaña, y solo mientras viva la app.
//!
//! En la Mac la dibuja WebKit (`pagina/nativa.rs`) debajo de lo que pinta Iced, que le deja un hueco en la placa. En Linux
//! no hay: ahí ⌘+clic abre el navegador.
//!
//! Lo que una página no puede: abrir un archivo de la Mac desde la web, salir de su carpeta si es un archivo
//! (`destino::lectura`), ni pedirle al sistema otro esquema que `http` y `https` (`destino::permite`).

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
use std::time::Duration;

use iced::advanced::widget::operation::{Focusable, Operation};
use iced::advanced::widget::{Id, operate};
use iced::border::{Border, Radius};
use iced::futures::channel::mpsc;
use iced::widget::canvas::path::Builder;
use iced::widget::{button, column, container, operation, row, space, text, text_input};
use iced::{Animation, Center, Color, Element, Fill, Padding, Point, Rectangle, Size, Task};

use crate::app::{App, Message};
use crate::bindings::Os;
use crate::cajon::campo_estilo;
use crate::chrome::{BAR, FOOT, INSET};
use crate::dividers::snap;
use crate::icons::icon;
use crate::idioma::t;
use crate::layers::Layer;
use crate::layout::{Dir, Divider, Rect};
use crate::look::{self, SNAP, UI_FONT, ease_out, fade};
use crate::paths::Target;
use crate::plugins::web_url;
pub use destino::Suceso;
use destino::{Destino, Edicion, Estado, de_archivo};
use nativa::{Tapa, Web};

/// Alto de la barra, el lado de sus botones y el de sus íconos.
const BARRA: f32 = 36.0;
const BOTON: f32 = 26.0;
const ICONO: f32 = 14.0;
/// El campo de la dirección: su alto, su letra y su margen.
const CAMPO_H: f32 = 24.0;
const CAMPO_LETRA: f32 = 12.0;
const CAMPO_X: f32 = 10.0;
/// El margen de la barra y entre sus partes.
const BARRA_X: f32 = 6.0;
const HUECO: f32 = 2.0;
/// Las esquinas de la página y las del campo.
const RADIO: f32 = 8.0;
const CAMPO_RADIO: f32 = 6.0;
/// Lo que ni siquiera hay: sin historia, atrás y adelante se ven apagados.
const APAGADO: f32 = 0.35;

/// La parte del cuerpo con que nace una página, y lo menos que miden ella y las terminales. Si no caben las dos, la página
/// no se ve.
const PARTE: f32 = 0.45;
const MINIMO: f32 = 220.0;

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
    /// Se buscó la página de un ⌘+clic y no está: la vista previa dice por qué.
    Previa(Vec<Target>, Rect, f32),
    Elegir,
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
}

/// La página de una pestaña.
#[derive(Default)]
pub struct Pagina {
    /// `None` mientras no se ha abierto nada.
    web: Option<Web>,
    /// Lo que mide; `None` hasta que se arrastra su divisor, y entonces es `PARTE` del cuerpo.
    ancho: Option<f32>,
    escondida: bool,
    destino: Option<Destino>,
    estado: Estado,
    fallo: Option<String>,
    /// Lo que se escribe en la dirección; `None` si no se toca, y se ve la de la página.
    escrito: Option<String>,
    foco: bool,
    /// Lo último que se vio de su carpeta, y si se está mirando ahora.
    huella: Option<u64>,
    mirando: bool,
    /// Si al abrirse la capa de arriba tenía el foco: vuelve a ella al cerrarse.
    regresa: bool,
    /// Se abrió algo desde su dirección: en cuanto esté, el foco es suyo.
    espera_foco: bool,
}

/// Las páginas y lo que solo hay de una a la vez.
pub struct Paginas {
    /// Por pestaña (`Tab::serie`).
    todas: std::collections::HashMap<u64, Pagina>,
    /// Si se arrastra el divisor de la que se ve.
    arrastra: bool,
    /// Si el campo de la dirección tiene el foco de Iced.
    campo: bool,
    /// Si algo de Iced pedía las teclas la última vez que se acomodó: una capa, o el nombre de una pestaña.
    con_capa: bool,
    /// La pestaña cuya página se veía.
    vista: Option<u64>,
    /// Cuánto se ve que las teclas van a la página, de 0 a 1 (`App::pagina_encendida`).
    luz: Animation<f32>,
}

impl Default for Paginas {
    fn default() -> Paginas {
        Paginas {
            todas: Default::default(),
            arrastra: false,
            campo: false,
            con_capa: false,
            vista: None,
            luz: luz(0.0),
        }
    }
}

/// La señal del foco, quieta en `v`: cambia en `SNAP` con `ease_out`.
fn luz(v: f32) -> Animation<f32> {
    Animation::new(v)
        .duration(SNAP)
        .easing(iced::animation::Easing::Custom(ease_out))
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

/// Abre en la pestaña `serie` un archivo que la persona eligió o escribió, buscándolo fuera del hilo de la interfaz.
fn buscar_archivo(
    serie: u64,
    ruta: impl Future<Output = Option<PathBuf>> + Send + 'static,
    home: Option<PathBuf>,
) -> Task<Message> {
    Task::future(async move {
        let ruta = ruta.await?;
        let destino = tokio::task::spawn_blocking(move || de_archivo(&ruta, home.as_deref()));
        Some(Aviso::Abrir(serie, destino.await.ok().flatten()))
    })
    .then(|a| a.map_or_else(Task::none, |a| Task::done(Message::Pagina(a))))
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

/// Lo que se ve de los archivos de `raiz` (una carpeta o un archivo): cambia si alguno cambia, aparece o se va. Lee el
/// disco: se llama fuera del hilo de la interfaz.
fn huella(raiz: &Path) -> u64 {
    let mut h = DefaultHasher::new();
    let mut quedan = ARCHIVOS;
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
    let mut dentro: Vec<PathBuf> = std::fs::read_dir(ruta)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            let nombre = p.file_name().unwrap_or_default().to_string_lossy();
            !nombre.starts_with('.') && !AJENAS.contains(&&*nombre)
        })
        .collect();
    // `read_dir` no promete un orden.
    dentro.sort();
    for p in dentro {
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

/// Agrega a `b` el hueco de la página en una placa de `size`, de `ancho` px. Se mide desde la orilla de la ventana, como la
/// barra de abajo: al redimensionar, la placa se dibuja en el tamaño nuevo antes de que la app lo sepa.
pub fn hueco(b: &mut Builder, size: Size, ancho: f32) {
    let arriba = BAR + INSET / 2.0 + BARRA;
    let alto = size.height - FOOT - INSET / 2.0 - arriba;
    if alto > 0.0 && ancho > 0.0 {
        b.rounded_rectangle(
            Point::new(size.width - INSET - ancho, arriba),
            Size::new(ancho, alto),
            Radius::default().bottom(RADIO),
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

    /// Si la pestaña activa tiene página: con ella, «Página» sale en el buscador.
    pub fn con_pagina(&self) -> bool {
        self.pagina().is_some()
    }

    /// La página entera, con su barra, en px lógicos de la ventana; `None` si no se ve.
    fn pagina_rect(&self) -> Option<Rect> {
        let p = self.pagina().filter(|p| !p.escondida)?;
        let b = self.body();
        let max = b.w - INSET - MINIMO;
        if max < MINIMO {
            return None;
        }
        let w = p.ancho.unwrap_or(b.w * PARTE).clamp(MINIMO, max);
        let x = b.x + b.w - w;
        Some(snap(Rect { x, w, ..b }, self.metrics.scale))
    }

    /// Donde van las terminales: el cuerpo, menos la página.
    pub fn cuerpo(&self) -> Rect {
        let b = self.body();
        match self.pagina_rect() {
            Some(p) => Rect {
                w: p.x - INSET - b.x,
                ..b
            },
            None => b,
        }
    }

    /// El divisor entre las terminales y la página.
    pub fn divisor_de_la_pagina(&self) -> Option<Divider> {
        let p = self.pagina_rect()?;
        Some(Divider {
            path: Vec::new(),
            dir: Dir::Right,
            rect: Rect {
                x: p.x - INSET / 2.0,
                w: 1.0,
                ..p
            },
        })
    }

    pub fn arrastra_la_pagina(&self) -> bool {
        self.paginas.arrastra
    }

    /// Un clic en el divisor de la página lo toma.
    pub fn tomar_la_pagina(&mut self) {
        self.paginas.arrastra = self.layers.top().is_none()
            && !self.sobre_el_plan()
            && self
                .divisor_de_la_pagina()
                .is_some_and(|d| crate::dividers::grabs(&d, self.pointer));
    }

    pub fn soltar_la_pagina(&mut self) {
        self.paginas.arrastra = false;
    }

    pub fn mover_la_pagina(&mut self, x: f32) {
        let b = self.body();
        if let Some(p) = self.pagina_mut() {
            p.ancho = Some(b.x + b.w - x - INSET / 2.0);
        }
        self.sync();
    }

    /// El ancho del hueco de la placa: solo si hay algo que ver por él.
    pub fn hueco_de_la_pagina(&self) -> Option<f32> {
        self.pagina()
            .filter(|p| p.web.is_some() && p.fallo.is_none())?;
        self.pagina_rect().map(|r| r.w)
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

    /// Si la señal del foco está a medio cambiar: mientras tanto se piden cuadros.
    pub fn pagina_moviendo(&self) -> bool {
        self.paginas.luz.is_animating(self.now)
    }

    /// Con el foco en la página o en su dirección, lo que hace una acción que obra sobre el panel: es de ella. `false` si
    /// no lo tiene.
    pub fn accion_de_la_pagina(&mut self, action: crate::bindings::Action) -> bool {
        use crate::bindings::Action;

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

    /// Abre `destino` en la página de la pestaña `serie`, que nace si no la tiene.
    fn abrir_en_pagina(&mut self, serie: u64, destino: Destino) {
        if !self.tabs.iter().any(|t| t.serie == serie) {
            return;
        }
        let p = self.paginas.todas.entry(serie).or_default();
        p.destino = Some(destino.clone());
        p.escondida = false;
        p.fallo = None;
        p.escrito = None;
        p.huella = None;
        self.sync();
        let rect = self.pagina_rect().unwrap_or(self.body());
        if let Some(p) = self.paginas.todas.get_mut(&serie) {
            if p.web.is_none() {
                p.web = Web::nueva(serie, contenido(rect));
            }
            let enfoca = std::mem::take(&mut p.espera_foco);
            if let Some(web) = &p.web {
                web.abre(&destino);
                if enfoca {
                    web.enfoca(true);
                }
            }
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
            Aviso::Previa(targets, row, cell_w) => return self.show_preview(targets, row, cell_w),
            Aviso::Elegir => {
                // Aquí y no dentro del `async`, que corre en otro hilo.
                let elegido = crate::input::pick_page();
                if let Some(serie) = self.serie_activa() {
                    let home = self.home.clone();
                    return buscar_archivo(serie, async move { elegido.await.ok() }, home);
                }
            }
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
            Aviso::Atras => self.con_web(Web::atras),
            Aviso::Adelante => self.con_web(Web::adelante),
            Aviso::Recargar => {
                if let Some(serie) = self.serie_activa() {
                    return self.recargar(serie);
                }
            }
            Aviso::Cerrar => self.cerrar_pagina(),
            Aviso::Revisar => return self.revisar_carpeta(),
            Aviso::Huella(serie, nueva) => {
                if let Some(p) = self.paginas.todas.get_mut(&serie) {
                    p.mirando = false;
                    let antes = p.huella.replace(nueva);
                    if antes.is_some_and(|antes| antes != nueva) {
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

    /// Vuelve a cargar la página de la pestaña `serie`. Si la última carga falló no hay qué recargar, y un archivo suelto
    /// lo lee la app: los dos se abren otra vez.
    fn recargar(&mut self, serie: u64) -> Task<Message> {
        let Some(p) = self.paginas.todas.get(&serie) else {
            return Task::none();
        };
        match &p.destino {
            Some(Destino::Suelto { archivo, .. }) if p.en_su_destino() => {
                let (ruta, home) = (archivo.clone(), self.home.clone());
                buscar_archivo(serie, async move { Some(ruta) }, home)
            }
            Some(destino) if p.fallo.is_some() => {
                let destino = destino.clone();
                self.abrir_en_pagina(serie, destino);
                Task::none()
            }
            _ => {
                if let Some(web) = &p.web {
                    web.recarga();
                }
                Task::none()
            }
        }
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
            Some(Escrito::Archivo(ruta)) => buscar_archivo(serie, async move { Some(ruta) }, home),
            None => {
                self.inform(t(self.lang, "pagina-no-es").into(), AVISO);
                return Task::none();
            }
        };
        self.paginas.campo = false;
        Task::batch([va, operate(SueltaLaDireccion)])
    }

    /// Esc en la dirección: vuelve a ser la de la página, y las teclas a la terminal.
    pub fn dejar_la_direccion(&mut self) -> Task<Message> {
        self.paginas.campo = false;
        if let Some(p) = self.pagina_mut() {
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
            Suceso::Cambio => {
                if let Some(web) = &p.web {
                    p.estado = web.estado();
                }
                if p.estado.cargando {
                    p.fallo = None;
                }
            }
            Suceso::Fallo(por) => {
                let por = por.unwrap_or_else(|| t(self.lang, "pagina-se-cayo").into());
                p.fallo = Some(por);
                p.estado.cargando = false;
            }
        }
        Task::none()
    }

    /// Si hay que mirar la carpeta de la página que se ve: es un archivo.
    pub fn vigila_la_carpeta(&self) -> bool {
        self.pagina_rect().is_some() && self.pagina().is_some_and(|p| p.web.is_some())
    }

    fn revisar_carpeta(&mut self) -> Task<Message> {
        let Some(serie) = self.serie_activa() else {
            return Task::none();
        };
        let Some(p) = self.paginas.todas.get_mut(&serie) else {
            return Task::none();
        };
        // Una página puede cambiar su dirección sin navegar (`pushState`), y entonces nadie avisa.
        if let Some(web) = &p.web {
            p.estado = web.estado();
        }
        // Si de ahí se fue a otro lado, ya no.
        let raiz = match &p.destino {
            Some(Destino::Archivo { carpeta, .. }) if p.en_su_destino() => carpeta.clone(),
            Some(Destino::Suelto { archivo, .. }) if p.en_su_destino() => archivo.clone(),
            _ => return Task::none(),
        };
        if std::mem::replace(&mut p.mirando, true) {
            return Task::none();
        }
        Task::future(async move {
            let vista = tokio::task::spawn_blocking(move || huella(&raiz)).await;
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
            self.paginas.con_capa = arriba.is_some() || self.renaming.is_some();
            self.paginas.vista = None;
            self.encender_pagina(true);
            return Task::none();
        }
        let (rect, activa) = (self.pagina_rect(), self.serie_activa());
        let vista = activa.filter(|_| rect.is_some());
        let otra = std::mem::replace(&mut self.paginas.vista, vista) != vista;
        let mut suelta = Task::none();
        if self.paginas.campo && vista.is_none() {
            suelta = self.dejar_la_direccion();
        }
        nativa::tapa(self.tapa(arriba.as_ref()));
        for (serie, p) in &self.paginas.todas {
            let Some(web) = &p.web else { continue };
            match rect.filter(|_| Some(*serie) == activa) {
                Some(rect) => {
                    web.marco(contenido(rect));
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
        // Con una capa arriba o el nombre de una pestaña a medio escribir, las teclas son de Iced; al terminar, el foco
        // vuelve a la página si lo tenía.
        let abre = arriba.is_some() || self.renaming.is_some();
        let cambia = std::mem::replace(&mut self.paginas.con_capa, abre) != abre;
        if cambia && abre && self.paginas.campo {
            suelta = self.dejar_la_direccion();
        }
        let visible = rect.is_some();
        let p = self.pagina_mut();
        if let Some(p) = p
            && let Some(web) = &p.web
        {
            if cambia && abre {
                p.regresa = web.enfocada();
                if p.regresa {
                    web.enfoca(false);
                }
            } else if cambia && std::mem::take(&mut p.regresa) && visible {
                web.enfoca(true);
            }
        }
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
        rects.extend(self.tarjeta_rect());
        rects.extend(self.asomado.as_ref().map(|id| self.resumen_rect(id)));
        Tapa { todo, rects }
    }

    /// La barra de la página y su marco, o un hueco en su lugar. Pegados a la orilla de la ventana, como `hueco`.
    pub fn pagina_view(&self) -> Element<'_, Message> {
        let (Some(p), Some(r)) = (self.pagina(), self.pagina_rect()) else {
            return space().into();
        };
        let abajo: Element<'_, Message> = match (&p.web, &p.fallo) {
            (_, Some(por)) => self.en_lugar_de_la_pagina(por.clone(), None),
            (None, None) => self.en_lugar_de_la_pagina(
                t(self.lang, "pagina-vacia").into(),
                Some((t(self.lang, "pagina-elegir"), Aviso::Elegir)),
            ),
            _ => space().into(),
        };
        // Siempre de 1 px y pintado encima de la página: al encenderse no la mueve ni la encoge.
        let filo = self.con_luz(look::linea_suave(), look::acento());
        let marco = container(column![self.barra(p), abajo])
            .width(r.w)
            .height(Fill)
            .style(move |_| container::Style::default().border(borde(filo, RADIO)));
        container(marco)
            .padding(Padding {
                top: BAR + INSET / 2.0,
                right: INSET,
                bottom: FOOT + INSET / 2.0,
                left: 0.0,
            })
            .align_right(Fill)
            .height(Fill)
            .into()
    }

    fn barra<'a>(&'a self, p: &'a Pagina) -> Element<'a, Message> {
        let hay = p.web.is_some();
        let tinta = self.con_luz(look::apagado(), look::tinta());
        let campo = text_input(
            t(self.lang, "pagina-direccion"),
            &p.direccion(self.home.as_deref()),
        )
        .id(DIRECCION)
        .on_input(|s| Message::Pagina(Aviso::Campo(s)))
        .on_paste(|s| Message::Pagina(Aviso::CampoPegado(s)))
        .on_submit(Message::Pagina(Aviso::Ir))
        .font(UI_FONT)
        .size(CAMPO_LETRA)
        .padding(0)
        .style(move |_, _| text_input::Style {
            value: tinta,
            ..campo_estilo(1.0)
        });
        let campo = container(campo)
            .padding([0.0, CAMPO_X])
            .height(CAMPO_H)
            .width(Fill)
            .align_y(Center)
            .style(|_| container::Style::default().border(borde(look::linea(), CAMPO_RADIO)));
        container(
            row![
                boton("arrow-left", p.estado.atras, tinta, Aviso::Atras),
                boton("arrow-right", p.estado.adelante, tinta, Aviso::Adelante),
                boton("arrow-clockwise", hay, tinta, Aviso::Recargar),
                space().width(BARRA_X - HUECO),
                campo,
                space().width(BARRA_X - HUECO),
                boton("x", true, tinta, Aviso::Cerrar),
            ]
            .spacing(HUECO)
            .align_y(Center),
        )
        .padding([0.0, BARRA_X])
        .height(BARRA)
        .align_y(Center)
        .into()
    }

    /// Lo que se lee donde iría la página, con un botón si lo lleva.
    fn en_lugar_de_la_pagina(
        &self,
        dice: String,
        ofrece: Option<(&'static str, Aviso)>,
    ) -> Element<'_, Message> {
        let dice = text(dice)
            .font(UI_FONT)
            .size(CAMPO_LETRA)
            .color(look::apagado())
            .center();
        let boton = ofrece.map(|(texto, aviso)| {
            button(text(texto).font(UI_FONT).size(CAMPO_LETRA))
                .padding([5.0, 12.0])
                .on_press(Message::Pagina(aviso))
                .style(|_, _| button::Style {
                    text_color: look::tinta(),
                    border: borde(look::linea(), CAMPO_RADIO),
                    ..button::Style::default()
                })
        });
        container(column![dice].push(boton).spacing(14).align_x(Center))
            .padding(24)
            .center(Fill)
            .into()
    }
}

impl Pagina {
    /// Si sigue donde la app la abrió, o no llegó: en un archivo, también si fue a otro de los suyos.
    fn en_su_destino(&self) -> bool {
        let url = &self.estado.url;
        self.fallo.is_some()
            || url.is_empty()
            || match &self.destino {
                Some(Destino::Archivo { .. }) => self.estado.archivo.is_some(),
                Some(Destino::Suelto { .. }) => url.starts_with("about:"),
                _ => false,
            }
    }

    /// Lo que se lee en la dirección: lo que se escribe o, si no, dónde está; un archivo, con `~` por la casa.
    fn direccion(&self, home: Option<&Path>) -> String {
        if let Some(escrito) = &self.escrito {
            return escrito.clone();
        }
        if let Some(archivo) = &self.estado.archivo
            && self.fallo.is_none()
        {
            return crate::preview::tilde(archivo, home);
        }
        match &self.destino {
            Some(Destino::Web(url)) if self.en_su_destino() => url.clone(),
            Some(Destino::Archivo { archivo, .. } | Destino::Suelto { archivo, .. })
                if self.en_su_destino() =>
            {
                crate::preview::tilde(archivo, home)
            }
            _ => self.estado.url.clone(),
        }
    }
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

fn borde(color: Color, radio: f32) -> Border {
    Border {
        color,
        width: 1.0,
        radius: radio.into(),
    }
}

/// Un botón de la barra; apagado y sin clic si no `vale`.
fn boton<'a>(nombre: &str, vale: bool, tinta: Color, aviso: Aviso) -> Element<'a, Message> {
    let color = fade(tinta, if vale { 1.0 } else { APAGADO });
    button(container(icon(nombre, ICONO, color)).center(Fill))
        .width(BOTON)
        .height(BOTON)
        .padding(0)
        .on_press_maybe(vale.then_some(Message::Pagina(aviso)))
        .style(|_, estado| {
            let encima = matches!(estado, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: encima.then(|| look::linea_suave().into()),
                border: Border::default().rounded(CAMPO_RADIO),
                ..button::Style::default()
            }
        })
        .into()
}

#[cfg(test)]
mod tests;
