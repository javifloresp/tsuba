//! Lo que un agente le pide a la página de su pestaña con `tsuba-agentes pagina`: abrir algo, y ver cómo quedó. Llega por un
//! socket de la app, y siempre se le contesta.
//!
//! - **No le quita nada a la persona:** abre sin tomar el foco ni cambiar de pestaña, y si ella usa esa página, o lee en
//!   ella un sitio suyo, no se la cambia (`App::ocupada`). Solo `tsuba-agentes ir` cambia de pestaña: es el clic de la
//!   persona en la barra del escritorio.
//! - **No ve lo que es de ella** (`destino::Permiso`): solo lo que abrió un agente en esa pestaña, o lo de esta Mac, y solo
//!   mientras en esa página la persona no haya llegado a otro sitio, abierto uno de fuera, ni escrito en uno. Lo de fuera
//!   lo abre en una página nueva, sin cookies. Entrar a una cuenta sin teclear (un código QR, una llave de acceso) no se
//!   nota, y `localhost` siempre es de esta Mac.
//!
//! De qué panel viene lo dice el `TSUBA_PANE` del comando: evita errores, y no es un muro.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime};

use iced::Task;
use iced::futures::channel::mpsc::{UnboundedSender, unbounded};
use tsuba_plugin::pagina::{CONTESTA, MAX_PEDIDO, Pedido, Que, Respuesta, SOCK};
use tsuba_plugin::socket::{bind, read_line};

use super::destino::{Destino, Mira, Visto, es_de_aqui, lectura};
use super::nativa::{Web, una_forma};
use super::{Aviso, Pagina, es_html};
use crate::app::{App, Message};
use crate::bindings::Os;
use crate::idioma::t;
use crate::plugins::web_url;

/// Lo más que se espera a que cargue lo que abrió un agente, y a que la página enseñe algo.
const CARGA: Duration = Duration::from_secs(7);
const MIRA: Duration = Duration::from_secs(6);
/// Lo más que tarda en llegar un pedido, ya conectado.
const PIDE: Duration = Duration::from_secs(2);

/// Dónde quedan las capturas, en la carpeta de estado, y cuántas.
const CAPTURAS: &str = "paginas";
const CUANTAS: usize = 20;

/// Por dónde se le contesta a un comando. Solo vale la primera respuesta.
#[derive(Clone)]
pub struct Contesta(Arc<Mutex<Option<mpsc::Sender<Respuesta>>>>);

impl std::fmt::Debug for Contesta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Contesta")
    }
}

impl Contesta {
    pub fn nueva() -> (Contesta, mpsc::Receiver<Respuesta>) {
        let (tx, rx) = mpsc::channel();
        (Contesta(Arc::new(Mutex::new(Some(tx)))), rx)
    }

    fn es(&self, otra: &Contesta) -> bool {
        Arc::ptr_eq(&self.0, &otra.0)
    }

    fn di(&self, respuesta: Respuesta) {
        let tx = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(tx) = tx {
            let _ = tx.send(respuesta);
        }
    }
}

/// Los pedidos, desde que abre la app. Si otra app ya escucha ahí, esta no.
pub fn pedidos() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::{SinkExt, StreamExt};

    iced::stream::channel(8, async |mut out| {
        let (tx, mut rx) = unbounded();
        let sock = crate::config::state_dir().join(SOCK);
        let hilo = std::thread::Builder::new().name("tsuba: pagina.sock".into());
        let escucha = hilo.spawn(move || match bind(&sock) {
            Ok(oye) => escuchar(&oye, &tx, &de_la_app()),
            Err(err) => eprintln!(
                "tsuba: los agentes no pueden abrir páginas: {}: {err}",
                sock.display()
            ),
        });
        if let Err(err) = escucha {
            eprintln!("tsuba: los agentes no pueden abrir páginas: {err}");
        }
        while let Some((pedido, contesta)) = rx.next().await {
            let msg = Message::Pagina(Aviso::Pedido(pedido, contesta));
            if out.send(msg).await.is_err() {
                return;
            }
        }
    })
}

/// El `tsuba-agentes` de esta app, el de al lado de su binario (como `Entorno::de_la_app`), para nombrarlo cuando llega un
/// pedido de otra versión. `current_exe` lee el disco: se llama en el hilo del socket, no en el de la interfaz.
fn de_la_app() -> Arc<str> {
    std::env::current_exe()
        .map(|exe| exe.with_file_name("tsuba-agentes").display().to_string())
        .unwrap_or_else(|_| "tsuba-agentes".to_owned())
        .into()
}

fn escuchar(oye: &UnixListener, tx: &UnboundedSender<(Pedido, Contesta)>, agentes: &Arc<str>) {
    for conexion in oye.incoming() {
        let Ok(conexion) = conexion else {
            // Sin descriptores libres, por ejemplo: no da vueltas en vano.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let (tx, agentes) = (tx.clone(), Arc::clone(agentes));
        std::thread::spawn(move || atender(conexion, &tx, CONTESTA, &agentes));
    }
}

/// Un pedido, en su hilo: aunque la app o la página no contesten, aquí se contesta a tiempo. Uno que no cabe o que llega a
/// medias también: el comando no se queda esperando. `agentes` es el `tsuba-agentes` de la app, para el pedido de otra
/// versión.
fn atender(
    mut conexion: UnixStream,
    tx: &UnboundedSender<(Pedido, Contesta)>,
    espera: Duration,
    agentes: &str,
) {
    let linea = read_line(&mut conexion, MAX_PEDIDO, Instant::now() + PIDE);
    let lang = crate::idioma::del_sistema();
    let no = |clave| Respuesta::No {
        por: t(lang, clave).to_owned(),
    };
    let roto = linea.is_none();
    let respuesta = match linea.map(|l| serde_json::from_slice(&l)) {
        None => no("agente-pedido-roto"),
        Some(Ok(pedido)) => {
            let (contesta, rx) = Contesta::nueva();
            let _ = tx.unbounded_send((pedido, contesta));
            rx.recv_timeout(espera)
                .unwrap_or_else(|_| no("agente-no-contesta"))
        }
        Some(Err(_)) => Respuesta::No {
            por: otra_version(lang, agentes),
        },
    };
    let mut linea = serde_json::to_vec(&respuesta).unwrap_or_default();
    linea.push(b'\n');
    let _ = conexion.set_write_timeout(Some(PIDE));
    let _ = conexion.write_all(&linea);
    if roto {
        tirar_lo_que_falta(&mut conexion);
    }
}

/// Lo que se le contesta a un `tsuba-agentes` de otra versión: el de la app es `agentes`.
fn otra_version(lang: &str, agentes: &str) -> String {
    t(lang, "agente-otra-version").replace("{ruta}", agentes)
}

/// Lee sin guardar lo que el comando siga mandando, hasta que termine o pase `PIDE`. Si la app cerrara con eso sin leer, el
/// comando no podría leer la respuesta: el sistema le diría que la conexión se cortó.
fn tirar_lo_que_falta(conexion: &mut UnixStream) {
    use std::io::Read;

    let _ = conexion.shutdown(std::net::Shutdown::Write);
    let fin = Instant::now() + PIDE;
    let mut tira = [0; 4096];
    while let Some(falta) = fin.checked_duration_since(Instant::now()) {
        if falta.is_zero() || conexion.set_read_timeout(Some(falta)).is_err() {
            return;
        }
        match conexion.read(&mut tira) {
            Ok(0) => return,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Lo que pide abrir un agente: una dirección con su esquema, un servidor de esta Mac, o una página (`.html` o `.htm`), de
/// `desde` si es relativa; lo que ella cargue de su carpeta, sí. El error es la clave de por qué no. Lee el disco: se llama
/// fuera del hilo de la interfaz.
fn que_abrir(que: &str, desde: &Path, home: Option<&Path>) -> Result<Destino, &'static str> {
    let que = que.trim();
    if web_url(que) {
        return Ok(Destino::Web(que.to_owned()));
    }
    let ruta = desde.join(que);
    if ruta.is_dir() {
        return Err("agente-carpeta");
    }
    if ruta.is_file() {
        return pagina_del_agente(&ruta, home);
    }
    // Después del archivo, que pudo llamarse así.
    let local = format!("http://{que}");
    if es_de_aqui(&local) && web_url(&local) {
        return Ok(Destino::Web(local));
    }
    // `javascript:`, `data:`, `mailto:`, `file:` y los de otras apps.
    let esquema = que.split_once(':').map_or("", |(esquema, _)| esquema);
    let es_esquema = esquema.starts_with(|c: char| c.is_ascii_alphabetic())
        && esquema
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    Err(if es_esquema {
        "agente-esquema"
    } else {
        "agente-no-existe"
    })
}

/// La página que pide abrir un agente, resuelta una sola vez: un enlace simbólico llamado `x.html` puede llevar a cualquier
/// archivo, y cambiarse en cualquier momento. Se mira el nombre del archivo al que lleva, y se abre ese, sin seguir otro
/// enlace; uno con más de un nombre en el disco (un enlace duro) no se abre, porque cualquiera de ellos puede ser el de un
/// secreto. Un boceto suelto se lee de lo que se abrió, y es lo que se revisó. Uno con carpeta lo vuelve a leer WebKit por
/// su ruta, igual que lo demás de ella: eso no se revisa (`docs/plugins.md`).
fn pagina_del_agente(ruta: &Path, home: Option<&Path>) -> Result<Destino, &'static str> {
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    let real = ruta.canonicalize().map_err(|_| "agente-no-existe")?;
    if !es_html(&real) {
        return Err("agente-solo-paginas");
    }
    let mut abierto = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&real)
        .map_err(|_| "agente-no-existe")?;
    let datos = abierto.metadata().map_err(|_| "agente-no-existe")?;
    if !datos.is_file() {
        return Err("agente-no-existe");
    }
    if datos.nlink() > 1 {
        return Err("agente-enlace-duro");
    }
    let home = home.and_then(|h| h.canonicalize().ok());
    Ok(match lectura(&real, home.as_deref()) {
        Some(carpeta) => Destino::Archivo {
            carpeta: carpeta.to_owned(),
            archivo: real,
        },
        None => {
            let mut dice = Vec::new();
            abierto
                .read_to_end(&mut dice)
                .map_err(|_| "agente-no-existe")?;
            Destino::Suelto {
                dice: dice.into(),
                archivo: real,
            }
        }
    })
}

/// Si los dos son lo mismo: la misma dirección o el mismo archivo.
fn es_lo_mismo(a: &Destino, b: &Destino) -> bool {
    use Destino::{Archivo, Suelto, Web};

    match (a, b) {
        (Web(a), Web(b)) => a == b,
        (
            Archivo { archivo: a, .. } | Suelto { archivo: a, .. },
            Archivo { archivo: b, .. } | Suelto { archivo: b, .. },
        ) => una_forma(a) == una_forma(b),
        _ => false,
    }
}

/// Guarda la captura en `dir`, solo para su dueño, y deja ahí las últimas `CUANTAS`. Va al disco: se llama fuera del hilo de
/// la interfaz.
fn guardar(dir: &Path, png: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let mut hay: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    // El nombre es la hora: el orden es el de llegada.
    hay.sort();
    let sobran = (hay.len() + 1).saturating_sub(CUANTAS);
    for vieja in hay.iter().take(sobran) {
        let _ = std::fs::remove_file(vieja);
    }
    let hora = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let ruta = dir.join(format!("{:020}.png", hora.as_nanos()));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&ruta)?
        .write_all(png)?;
    Ok(ruta)
}

impl App {
    fn no(&self, clave: &'static str) -> Respuesta {
        Respuesta::No {
            por: t(self.lang, clave).to_owned(),
        }
    }

    fn listo(&self, clave: &'static str) -> Respuesta {
        Respuesta::Listo {
            dice: t(self.lang, clave).to_owned(),
        }
    }

    /// La pestaña del panel que pide.
    fn pestana_de(&self, pane: &str) -> Option<u64> {
        let es = |id: &crate::grid::PaneId| self.pane_ref(*id) == pane;
        let tab = self.tabs.iter().find(|t| t.root.leaves().iter().any(es))?;
        Some(tab.serie)
    }

    pub(super) fn pedido(&mut self, pedido: Pedido, contesta: Contesta) -> Task<Message> {
        let Some(serie) = self.pestana_de(&pedido.pane) else {
            contesta.di(self.no("agente-sin-panel"));
            return Task::none();
        };
        let mira = match pedido.que {
            Que::Abrir { que, desde } => {
                let home = self.home.clone();
                return Task::future(async move {
                    let busca = move || que_abrir(&que, &desde, home.as_deref());
                    let hallado = tokio::task::spawn_blocking(busca).await;
                    let hallado = hallado.unwrap_or(Err("agente-no-existe"));
                    Message::Pagina(Aviso::AgenteAbre(serie, hallado, contesta))
                });
            }
            Que::Ir => {
                contesta.di(self.listo("agente-fue"));
                return self.llevar_al_panel(&pedido.pane, None);
            }
            Que::Captura => Mira::Captura,
            Que::Texto => Mira::Texto,
            Que::Consola => Mira::Consola,
        };
        self.agente_mira(serie, mira, contesta)
    }

    /// Si la persona usa la página de `serie`, o lee en ella un sitio suyo.
    fn ocupada(&self, serie: u64) -> bool {
        let Some(p) = self.paginas.todas.get(&serie) else {
            return false;
        };
        let escribe = self.serie_activa() == Some(serie) && self.escribe_la_direccion();
        let web = p.web.as_ref();
        // La que todavía no llega, también.
        let va_a_lo_suyo = p.fallo.is_none()
            && !p.de_un_agente
            && matches!(&p.destino, Some(Destino::Web(url)) if !es_de_aqui(url));
        escribe
            || va_a_lo_suyo
            || web.is_some_and(|w| w.enfocada() || w.permiso().la_lee_la_persona())
    }

    pub(super) fn agente_abre(
        &mut self,
        serie: u64,
        destino: Result<Destino, &'static str>,
        contesta: Contesta,
    ) -> Task<Message> {
        let destino = match destino {
            Ok(destino) => destino,
            Err(clave) => {
                contesta.di(self.no(clave));
                return Task::none();
            }
        };
        if !self.tabs.iter().any(|t| t.serie == serie) {
            contesta.di(self.no("agente-sin-panel"));
            return Task::none();
        }
        if self.os != Os::Mac {
            match &destino {
                Destino::Web(url) => (self.opener)(url),
                Destino::Archivo { archivo, .. } | Destino::Suelto { archivo, .. } => {
                    (self.opener)(&archivo.to_string_lossy());
                }
            }
            contesta.di(self.listo("agente-en-el-navegador"));
            return Task::none();
        }
        if self.ocupada(serie) {
            contesta.di(self.no("agente-ocupada"));
            return Task::none();
        }
        // Lo que esperaba un pedido anterior ya no se va a ver: este lo cambia.
        self.ya_no_carga(serie);
        let p = self.paginas.todas.entry(serie).or_default();
        // Si la escondió mientras el agente sigue con lo mismo, se queda escondida.
        let lo_mismo = p.destino.as_ref().is_some_and(|d| es_lo_mismo(d, &destino));
        p.escondida &= lo_mismo;
        let de_aqui = match &destino {
            Destino::Web(url) => es_de_aqui(url),
            _ => true,
        };
        if !de_aqui
            || p.web
                .as_ref()
                .is_some_and(|w| w.permiso().es_de_la_persona())
        {
            p.web = None;
        }
        p.de_un_agente = true;
        p.espera_foco = false;
        p.escrito = None;
        p.huella = None;
        p.esperan.push(contesta.clone());
        self.sync();
        self.cargar(serie, destino.clone());
        // Aquí y no en `cargar`, que también reintenta: un enlace que siguió la persona no lo abrió un agente.
        let web = self.paginas.todas.get(&serie).and_then(|p| p.web.as_ref());
        if let (Some(web), Destino::Web(url)) = (web, &destino) {
            web.permiso().la_abre_un_agente(url);
        }
        Task::perform(async { tokio::time::sleep(CARGA).await }, move |()| {
            Message::Pagina(Aviso::AgenteVence(serie, contesta.clone()))
        })
    }

    /// Ya se esperó bastante lo que abrió un agente: se le dice, y la página sigue cargando sin que él espere.
    pub(super) fn agente_vence(&mut self, serie: u64, contesta: &Contesta) {
        if let Some(p) = self.paginas.todas.get_mut(&serie) {
            p.esperan.retain(|c| !c.es(contesta));
        }
        contesta.di(match self.paginas.todas.get(&serie) {
            None => self.no("agente-cambio"),
            Some(p) if p.escondida => self.listo("agente-escondida"),
            Some(_) => self.listo("agente-sigue-cargando"),
        });
    }

    /// Lo que abrió un agente terminó de cargar, o no cargó.
    pub(super) fn contestar_carga(&mut self, serie: u64) {
        let Some(p) = self.paginas.todas.get_mut(&serie) else {
            return;
        };
        let esperan = std::mem::take(&mut p.esperan);
        if esperan.is_empty() {
            return;
        }
        let dice = match &p.fallo {
            Some(_) => self.no_cargo(serie),
            None if p.escondida => self.listo("agente-escondida"),
            None => self.listo("agente-abierta"),
        };
        for contesta in esperan {
            contesta.di(dice.clone());
        }
    }

    /// Se abrió o se fue a otra cosa en la página de `serie`: lo que esperaba un agente ya no se va a ver.
    pub(super) fn ya_no_carga(&mut self, serie: u64) {
        let Some(p) = self.paginas.todas.get_mut(&serie) else {
            return;
        };
        let esperan = std::mem::take(&mut p.esperan);
        for contesta in esperan {
            contesta.di(self.no("agente-cambio"));
        }
    }

    fn no_cargo(&self, serie: u64) -> Respuesta {
        let falla = self
            .paginas
            .todas
            .get(&serie)
            .and_then(|p| p.fallo.as_ref());
        let motivo = falla.map_or("pagina-no-se-pudo", |f| f.motivo.clave());
        let por = t(self.lang, "agente-no-cargo").replace("{motivo}", t(self.lang, motivo));
        Respuesta::No { por }
    }

    fn agente_mira(&self, serie: u64, que: Mira, contesta: Contesta) -> Task<Message> {
        let p = self.paginas.todas.get(&serie);
        let no = match p.and_then(|p| Some((p, p.web.as_ref()?))) {
            _ if self.os != Os::Mac => self.no("agente-en-linux"),
            None => self.no("agente-nada-abierto"),
            Some((_, web)) if web.permiso().es_de_la_persona() => self.no("agente-de-la-persona"),
            Some((p, _)) if p.fallo.is_some() => self.no_cargo(serie),
            Some((p, web)) => {
                let (vuelta, visto) = (p.vuelta, web.mira(que));
                return Task::future(async move {
                    let visto = tokio::time::timeout(MIRA, visto).await;
                    let visto = visto.ok().flatten();
                    Message::Pagina(Aviso::AgenteVe(serie, vuelta, visto, contesta))
                });
            }
        };
        contesta.di(no);
        Task::none()
    }

    /// Volvió lo que enseñó la página. Se decide aquí si el agente puede verlo, con lo que pasó mientras tanto: es la misma
    /// página, y ni se fue a otro lado ni la persona escribió en ella.
    pub(super) fn agente_ve(
        &self,
        serie: u64,
        vuelta: u32,
        visto: Option<(String, Visto)>,
        contesta: Contesta,
    ) -> Task<Message> {
        let p = self
            .paginas
            .todas
            .get(&serie)
            .filter(|p| p.vuelta == vuelta);
        let no = match (p.and_then(|p| p.web.as_ref()), visto) {
            (None, _) => "agente-cambio",
            (Some(web), None) if web.permiso().es_de_la_persona() => "agente-de-la-persona",
            (Some(_), None) => "agente-no-se-ve",
            (Some(_), Some((url, _))) if url.is_empty() => "agente-no-ha-llegado",
            (Some(web), Some((url, _))) if !web.permiso().deja_ver(&url) => "agente-de-la-persona",
            (Some(_), Some((_, Visto::Texto(texto, cortado)))) => {
                contesta.di(Respuesta::Texto { texto, cortado });
                return Task::none();
            }
            (Some(_), Some((_, Visto::Captura(png)))) => {
                let no = self.no("agente-no-se-guardo");
                let Some(dir) = self.capturas_dir.clone() else {
                    contesta.di(no);
                    return Task::none();
                };
                return Task::future(async move {
                    let guarda = tokio::task::spawn_blocking(move || guardar(&dir, &png)).await;
                    contesta.di(match guarda {
                        Ok(Ok(ruta)) => Respuesta::Captura { ruta },
                        _ => no,
                    });
                })
                .discard();
            }
        };
        contesta.di(self.no(no));
        Task::none()
    }

    /// Dónde quedan las capturas de los agentes.
    pub(crate) fn capturas_de_fabrica() -> PathBuf {
        crate::config::state_dir().join(CAPTURAS)
    }
}

impl Pagina {
    /// Una página nueva, sin nada de la anterior.
    pub(super) fn nace(&mut self, web: Option<Web>) {
        self.web = web;
        self.vuelta += 1;
        self.estado = super::Estado::default();
    }
}

#[cfg(test)]
#[path = "agente_tests.rs"]
mod tests;
