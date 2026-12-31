//! Dónde vive cada panel: en la app (`Local`, el `Pane` de tsuba-term, como hasta el plan 4) o en `tsuba-sesion`
//! (`Remote`), que lo deja corriendo aunque la ventana se cierre. Los dos con la misma API.
//!
//! Al arrancar, la app se conecta a `tsuba-sesion` en un hilo (`App::connect`); la primera pestaña espera a saber el
//! resultado. Si hay sesión, cada panel nuevo es `Remote`; si no, `Local`, y el pie lo dice. Si la conexión se cae,
//! los paneles remotos se dan por salidos y se cierran como cualquier panel que sale. Las pruebas de la app nunca
//! buscan ni lanzan `tsuba-sesion`: sus paneles son `Local` salvo que la prueba le dé una sesión (Ruling R7).

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iced::Task;
use tsuba_sesion::{
    ConnectError, OtraVersion, PaneInfo, RemotePane, Session, Welcome, otras_versiones,
};
use tsuba_term::{Cmd, Event, Foreground, Frame, Pane, Waker};

use crate::acomodo::{self, Acomodo, Saver};
use crate::app::{App, Message, Slot};
use crate::grid::PaneId;
use crate::lados::{self, Lados};
use crate::layers::Layer;
use crate::plugins::for_plugins;
use crate::proyecto::Ubicacion;
use crate::proyectos::{self, Proyectos};
use crate::salir::{AlVolver, Aviso, regreso};
use crate::tabs::Title;

/// El binario de `tsuba-sesion`: se busca junto al de la app y luego en `PATH`, como los plugins.
const SESION_BIN: &str = "tsuba-sesion";
/// Cuánto se ve en el pie un aviso de la sesión.
const SESSION_NOTICE: Duration = Duration::from_secs(10);
/// Lo que dice el pie sin sesión.
pub const NOT_KEPT: &str = "Las terminales de esta ventana no sobreviven a cerrarla";
/// Lo que dice el pie si otra Tsuba ya tiene la sesión.
pub const ALREADY_OPEN: &str =
    "Tsuba ya está abierta: las terminales de esta ventana no sobreviven a cerrarla";
/// Lo que dice el pie si la conexión con `tsuba-sesion` se cae.
pub const LOST: &str = "Se perdió la conexión con las terminales";

/// Un panel de la app, en ella misma o en `tsuba-sesion`.
pub enum Backend {
    Local(Pane),
    Remote(RemotePane),
}

impl Backend {
    pub fn send(&self, cmd: Cmd) {
        match self {
            Backend::Local(p) => p.send(cmd),
            Backend::Remote(p) => p.send(cmd),
        }
    }

    pub fn try_frame(&self) -> Option<Frame> {
        match self {
            Backend::Local(p) => p.try_frame(),
            Backend::Remote(p) => p.try_frame(),
        }
    }

    pub fn try_events(&self) -> Vec<Event> {
        match self {
            Backend::Local(p) => p.try_events(),
            Backend::Remote(p) => p.try_events(),
        }
    }

    pub fn exited(&self) -> Option<i32> {
        match self {
            Backend::Local(p) => p.exited(),
            Backend::Remote(p) => p.exited(),
        }
    }

    /// El programa en primer plano si no es la shell. El de un panel remoto es el del último `Where`: no espera al
    /// socket.
    pub fn busy(&self) -> Option<String> {
        match self {
            Backend::Local(p) => p.busy(),
            Backend::Remote(p) => p.busy(),
        }
    }

    pub fn process_cwd(&self) -> Option<PathBuf> {
        match self {
            Backend::Local(p) => p.process_cwd(),
            Backend::Remote(p) => p.process_cwd(),
        }
    }

    /// La línea de comando del programa en primer plano si no es la shell, para relanzarlo. La de un panel remoto es
    /// la del último `Where`; la de uno local se le pregunta al sistema, como `busy`.
    pub fn command(&self) -> Option<Vec<String>> {
        match self {
            Backend::Local(p) => p.command(),
            Backend::Remote(p) => p.command(),
        }
    }

    /// Para el vigía del primer plano (`plugins::watch_foregrounds`), que solo revisa los paneles locales: los
    /// remotos ya avisan con cada `Where` (`foreground_moved`).
    pub fn foreground(&self) -> Option<Foreground> {
        match self {
            Backend::Local(p) => p.foreground(),
            Backend::Remote(_) => None,
        }
    }

    /// Si cambió el programa en primer plano de un panel remoto desde la última vez que se preguntó: lo que en uno
    /// local nota el vigía del primer plano con `Message::ForegroundMoved`.
    pub fn foreground_moved(&self) -> bool {
        match self {
            Backend::Local(_) => false,
            Backend::Remote(p) => p.foreground_moved(),
        }
    }

    /// Por qué `tsuba-sesion` no pudo abrirlo. Uno local que no se pudo abrir no llega a existir.
    pub fn failure(&self) -> Option<String> {
        match self {
            Backend::Local(_) => None,
            Backend::Remote(p) => p.failure(),
        }
    }

    /// Salió porque se cayó la conexión con `tsuba-sesion`. Uno local nunca.
    pub fn lost(&self) -> bool {
        match self {
            Backend::Local(_) => false,
            Backend::Remote(p) => p.lost(),
        }
    }

    /// El panel se cierra: uno remoto se cierra en `tsuba-sesion`; uno local, al soltarse.
    pub fn close(&self) {
        if let Backend::Remote(p) = self {
            p.close();
        }
    }
}

/// Dónde se abren los paneles nuevos.
pub enum Terminals {
    /// Todavía no se intenta: falta el `Waker` de la app.
    Unknown,
    Connecting,
    Remote(Session),
    Local,
}

type Connection = Result<(Session, Welcome), ConnectError>;
/// Dónde está cada panel que vuelve y que el acomodo no ubica, con el `origin` de su proyecto (`acomodo::ubicar_paneles`).
type Ubicados = HashMap<PaneId, (Ubicacion, Option<String>)>;
/// La conexión, el acomodo guardado (que solo se lee si hubo sesión) con la ubicación de los paneles que vuelven, los
/// `tsuba-sesion` de otras versiones y las listas de proyectos y de lados (que se leen con sesión o sin ella; `None` si
/// la app no tiene dónde guardarlas, como en las pruebas).
type WithLayout = (
    Connection,
    Option<Acomodo>,
    Ubicados,
    Vec<OtraVersion>,
    Option<Proyectos>,
    Option<Lados>,
);

/// El resultado de `Session::connect`, con el acomodo guardado si hubo sesión, los `tsuba-sesion` de otras versiones y
/// las listas de proyectos y de lados, que llega una sola vez: `Message` se clona y `Session` no.
#[derive(Clone)]
pub struct Connected(Arc<Mutex<Option<WithLayout>>>);

impl Connected {
    /// En las pruebas, los paneles que vuelven se ubican aquí mismo, como lo haría el hilo de la conexión.
    #[cfg(test)]
    pub fn new(result: Connection, acomodo: Option<Acomodo>) -> Connected {
        let ubicados = ubicar(&result, acomodo.as_ref());
        Connected::found(result, acomodo, ubicados, Vec::new(), None, None)
    }

    /// Con la ubicación de los paneles que vuelven, los `tsuba-sesion` de otras versiones que se encontraron
    /// (`otras_versiones`) y las listas de proyectos y de lados.
    pub fn found(
        result: Connection,
        acomodo: Option<Acomodo>,
        ubicados: Ubicados,
        otras: Vec<OtraVersion>,
        proyectos: Option<Proyectos>,
        lados: Option<Lados>,
    ) -> Connected {
        Connected(Arc::new(Mutex::new(Some((
            result, acomodo, ubicados, otras, proyectos, lados,
        )))))
    }

    fn take(&self) -> Option<WithLayout> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl fmt::Debug for Connected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Connected")
    }
}

impl App {
    /// Se conecta a `tsuba-sesion` en un hilo de tokio para lo que bloquea: buscar el binario, lanzarlo y esperar el
    /// socket (hasta `tsuba_sesion::client::CONNECT_WITHIN`) no son del hilo de la interfaz. Si hay sesión, en el mismo
    /// hilo se lee el acomodo guardado; las listas de proyectos y de lados, con sesión o sin ella, y con la de lados se
    /// preparan sus carpetas (`lados::leer_y_preparar`). Después, también ahí, se buscan
    /// los `tsuba-sesion` de otras versiones (`otras_versiones`, hasta 1 s por cada uno), que no cambian a cuál se
    /// conecta. El resultado vuelve como `Message::Connected`.
    ///
    /// La carpeta es la de esta build (`config::state_dir`), que en las de desarrollo es `tsuba-dev`, y el demonio que
    /// lance la recibe con `--estado` (Ruling R38): uno de otra build que esté en `PATH` usa igual la de la app.
    pub(crate) fn connect(&mut self) -> Task<Message> {
        let Some(wake) = self.waker() else {
            return Task::none();
        };
        self.terminals = Terminals::Connecting;
        let state = crate::config::state_dir();
        let layout = self.layout_file.clone();
        let proyectos_dir = self.proyectos_dir.clone();
        let lados_base = self.lados_base.clone();
        let (origen_claude, origen_codex) = self.origenes.clone();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let result = connect(&state, wake);
                    // Sin sesión no hay nada que rehacer.
                    let acomodo = result
                        .is_ok()
                        .then(|| layout.as_deref().and_then(acomodo::leer))
                        .flatten();
                    let ubicados = ubicar(&result, acomodo.as_ref());
                    let proyectos = proyectos_dir.as_deref().map(proyectos::leer);
                    let lados = proyectos_dir.as_deref().map(|dir| {
                        lados::leer_y_preparar(dir, &lados_base, &origen_claude, &origen_codex)
                    });
                    (
                        result,
                        acomodo,
                        ubicados,
                        otras_versiones(&state),
                        proyectos,
                        lados,
                    )
                })
                .await
                .unwrap_or_else(|e| {
                    // Sin la lista leída no hay `Guardador`: no se pisa la del disco con una vacía.
                    let error = ConnectError::Io(std::io::Error::other(e));
                    (Err(error), None, HashMap::new(), Vec::new(), None, None)
                })
            },
            |(result, acomodo, ubicados, otras, proyectos, lados)| {
                Message::Connected(Connected::found(
                    result, acomodo, ubicados, otras, proyectos, lados,
                ))
            },
        )
    }

    /// Llegó el resultado de conectarse. Con sesión, los paneles que ya tenía vuelven en su acomodo y desde ahora se
    /// guarda; sin ella, el pie lo dice. Después se abre la primera pestaña, si hace falta. Si un `tsuba-sesion` de otra
    /// versión tiene terminales, lo dice la hoja de `salir::hoja_otra` (el más viejo, si hay varios). La lista de
    /// proyectos, si se leyó, queda en la app y se guarda desde ahora, con sesión o sin ella; la de lados, si se leyó,
    /// queda en la app antes de abrir ningún panel.
    ///
    /// Con sesión, lo primero que se le manda es la paleta del tema (`mandar_paleta`). Además, un despertar: el que
    /// llegó mientras se conectaba se descartó (`wake` no tenía paneles), y lo que `tsuba-sesion` guardó para los paneles
    /// que vuelven esperaría a su siguiente salida.
    pub(crate) fn connected(&mut self, connected: &Connected) -> Task<Message> {
        let Some((result, acomodo, ubicados, otras, proyectos, lados)) = connected.take() else {
            return Task::none();
        };
        if let Some(lista) = proyectos {
            self.proyectos_leidos(lista);
        }
        if let Some(lados) = lados {
            self.lados = lados;
        }
        if let Some(otra) = otras.into_iter().find(|o| o.terminales > 0) {
            self.layers.open(Layer::Otra(otra), self.now);
        }
        let mut wake = Task::none();
        match result {
            Ok((session, welcome)) => {
                self.terminals = Terminals::Remote(session);
                self.pane_owner = welcome.sesion_pid;
                // Antes que `reattach`: los paneles que vuelven traen la paleta con la que se quedaron, y así su
                // primera pantalla ya sale con la del tema.
                self.mandar_paleta();
                self.saver = self.layout_file.clone().map(Saver::start);
                self.reattach(&welcome, acomodo, &ubicados);
                wake = Task::done(Message::Wake);
            }
            Err(err) => {
                eprintln!("tsuba: sin sesión: {err}");
                self.terminals = Terminals::Local;
                let text = match err {
                    ConnectError::Busy(_) => ALREADY_OPEN,
                    _ => NOT_KEPT,
                };
                self.inform(text.into(), SESSION_NOTICE);
            }
        }
        Task::batch([self.first_tab(), wake])
    }

    /// Ya se sabe dónde viven los paneles. Antes no se abre ninguno (Ruling R6): nacería con el prefijo de la app y,
    /// si la sesión trae un panel con su mismo id, `reattach` lo pisaría.
    pub(crate) fn terminals_known(&self) -> bool {
        matches!(self.terminals, Terminals::Remote(_) | Terminals::Local)
    }

    /// La primera pestaña, cuando ya se puede despertar a la app y ya se sabe dónde viven los paneles. Si la sesión
    /// trajo pestañas, ninguna.
    pub(crate) fn first_tab(&mut self) -> Task<Message> {
        if self.wake_tx.is_none() || !self.terminals_known() || !self.tabs.is_empty() {
            return Task::none();
        }
        #[cfg(feature = "medir")]
        if let Some(spec) = self.bench.as_ref().map(|b| b.spec) {
            return self.open_bench(spec);
        }
        self.new_tab()
    }

    /// Los paneles que `tsuba-sesion` ya tenía, en el acomodo guardado (`acomodo::rehacer`; sin acomodo, todos en
    /// «Recuperadas»). Cada uno vuelve con su título y su carpeta, y su último estado de programa se repite como si
    /// acabara de llegar. Los que salieron sin que la app los cerrara se cierran. Los ids nuevos siguen al más alto
    /// que `tsuba-sesion` haya aceptado, así no chocan con uno vivo ni repiten uno cerrado. Los paneles que se ven
    /// reciben `Activate` (`activar` → `sync`) y con él su pantalla completa; los demás, cuando se vean. Lo que
    /// pasó mientras no había ventana se ve en el aviso al volver, la marca «NUEVO» de las pestañas y el evento del pie
    /// (`salir::regreso`).
    ///
    /// Cada pestaña vuelve en su proyecto; las de la versión 1 y las «Recuperadas», en el de la carpeta de su panel
    /// (`ubicados`, que se ubicaron en el hilo de la conexión), y esos proyectos entran a la lista con su `origin`, sin
    /// tocar su `usado` (Ruling R18).
    /// La fila es la del proyecto de la pestaña activa, sin transición: ya está ahí al abrir la ventana.
    fn reattach(&mut self, welcome: &Welcome, acomodo: Option<Acomodo>, ubicados: &Ubicados) {
        let Terminals::Remote(session) = &self.terminals else {
            return;
        };
        // Ni uno de los que trae ni uno que ya se cerró en `tsuba-sesion` (`next_pane`, Ruling R39): un id no se
        // repite mientras vive la sesión.
        if let Some(top) = welcome.panes.iter().map(|p| p.pane).max() {
            self.next_pane = self.next_pane.max(top + 1);
        }
        self.next_pane = self.next_pane.max(welcome.next_pane);
        let (vivos, exited): (Vec<PaneInfo>, Vec<PaneInfo>) = welcome
            .panes
            .iter()
            .cloned()
            .partition(|p| p.exited.is_none());
        for info in &exited {
            session.adopt(info).close();
        }
        let adopted: Vec<RemotePane> = vivos.iter().map(|info| session.adopt(info)).collect();
        for (info, pane) in vivos.iter().zip(adopted) {
            let id: PaneId = info.pane;
            self.pane_opened(id, info.pwd.clone().or_else(|| info.cwd.clone()));
            for event in &info.status {
                if let Some(msg) = for_plugins(self.pane_ref(id), event) {
                    self.plugins.send(&msg);
                }
            }
            if let Some(v) = AlVolver::de(info, welcome.away_secs) {
                self.al_volver.insert(id, v);
            }
            let mut slot = Slot::adopted(Backend::Remote(pane), info.cwd.clone());
            slot.pwd = info.pwd.clone();
            slot.title = info.title.clone().map(|text| Title {
                text,
                by_program: info.program.is_some(),
            });
            self.panes.insert(id, slot);
            // Como en `wake`: un estado de programa pudo cambiar el primer plano.
            self.tell_where(id);
        }
        let acomodo = acomodo.unwrap_or_else(Acomodo::vacio);
        let (tabs, active, _) = acomodo::rehacer(&acomodo, &vivos, ubicados);
        // `tsuba-sesion` no devuelve el entorno de sus paneles: cada uno sigue en el lado con que nació, que guardó el
        // acomodo, aunque su proyecto haya cambiado de lado o ese lado ya no esté (sus cuentas son las de esa carpeta,
        // y la barra lo dice). Uno del acomodo sin lado guardado nació en el de por omisión y ahí sigue; solo los que
        // el acomodo no tenía toman el que su proyecto tiene ahora.
        let guardados = acomodo::lados_guardados(&acomodo);
        for tab in &tabs {
            let lado = self.lado_de(&tab.proyecto);
            for id in tab.root.leaves() {
                if let Some(slot) = self.panes.get_mut(&id) {
                    slot.lado = guardados.get(&id).cloned().unwrap_or_else(|| lado.clone());
                }
            }
        }
        // Rehacer la sesión no es usar sus proyectos (Ruling R18): se conocen, con su `origin`, sin tocarlos.
        for (ubicacion, origin) in ubicados.values() {
            if tabs.iter().any(|t| t.proyecto == ubicacion.proyecto) {
                self.proyectos.conocer(&ubicacion.proyecto, origin.clone());
                self.proyectos_changed = true;
            }
        }
        // Mientras se conecta no se abre ninguna pestaña (Ruling R6): estas son las primeras.
        let first = self.tabs.len();
        self.tabs.extend(tabs);
        self.layout_changed = true;
        if first < self.tabs.len() {
            self.proyecto_activo = self.tabs[first + active].proyecto.clone();
            self.activar(first + active);
        }
        // Después de elegir la pestaña: la que se ve al volver conserva su «NUEVO» mientras está el aviso, y lo pierde
        // con él (`App::aviso_visto`); sin aviso, ya (Ruling R35). Las demás, cuando se vean (`App::sync`).
        if welcome.away_secs > 0 {
            self.nuevos = vivos.iter().filter(|p| p.news).map(|p| p.pane).collect();
        }
        self.aviso = regreso(welcome).map(|r| Aviso::new(r, self.now));
        if self.aviso.is_none() {
            self.active_seen();
        }
    }

    /// Si la conexión con `tsuba-sesion` se cayó (`seen`: un panel salió por eso): los paneles nuevos son locales
    /// desde ahora y el pie lo dice, una vez. Los remotos ya se dieron por salidos; `wake` los cierra.
    pub(crate) fn session_lost(&mut self, seen: bool) {
        if matches!(&self.terminals, Terminals::Remote(s) if seen || s.lost()) {
            self.terminals = Terminals::Local;
            // Los paneles locales no sobreviven: lo pendiente del acomodo se escribe y después ya no se guarda.
            self.saver = None;
            self.inform(LOST.into(), SESSION_NOTICE);
        }
    }
}

/// Los paneles que vuelven con la sesión, si la hubo, ubicados por su carpeta (`acomodo::ubicar_paneles`).
fn ubicar(result: &Connection, acomodo: Option<&Acomodo>) -> Ubicados {
    result.as_ref().map_or_else(
        |_| HashMap::new(),
        |(_, welcome)| acomodo::ubicar_paneles(acomodo, &welcome.panes),
    )
}

/// Busca `tsuba-sesion` y se conecta. Sin binario se prueba igual el socket: puede haber un demonio corriendo.
fn connect(state: &Path, wake: Waker) -> Result<(Session, Welcome), ConnectError> {
    let bin = crate::plugins::find(Path::new(SESION_BIN)).unwrap_or_else(|| SESION_BIN.into());
    Session::connect(state, &bin, wake)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;
    use std::net::Shutdown;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread::JoinHandle;
    use std::time::Instant;

    use iced::futures::channel::mpsc;
    use tsuba_sesion::{
        FromSession, SESSION_VERSION, Server, Spawn, ToSession, read_msg, socket_path, write_msg,
    };
    use tsuba_term::{CommandSpec, GridSize, HUESO, Palette, Rgb};

    use super::*;
    use crate::acomodo::NodoGuardado;
    use crate::acomodo::tests::vivo;
    use crate::app::tests::app;
    use crate::lados::{Lado, LadoId};
    use crate::layout::Dir;
    use crate::look;
    use crate::proyecto::ProyectoId;
    use crate::screen::Screen;
    use crate::tema::tests::tema;

    const WITHIN: Duration = Duration::from_secs(10);

    /// Un `Server` en este proceso, en el socket de una carpeta corta (la ruta de un socket Unix no pasa de ~104
    /// bytes en macOS), que atiende cada conexión en su hilo. Al soltarse corta las conexiones y espera al hilo que
    /// acepta: los paneles mueren con el servidor.
    pub(crate) struct Fixture {
        dir: PathBuf,
        conns: Arc<Mutex<Vec<UnixStream>>>,
        stop: Arc<AtomicBool>,
        accepting: Option<JoinHandle<()>>,
    }

    impl Fixture {
        pub(crate) fn new() -> Fixture {
            static N: AtomicUsize = AtomicUsize::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = PathBuf::from(format!("/tmp/tsa-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let listener = UnixListener::bind(socket_path(&dir)).unwrap();
            let conns = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let (keep, stopped) = (conns.clone(), stop.clone());
            let accepting = std::thread::spawn(move || {
                let server = Server::new();
                for c in listener.incoming() {
                    if stopped.load(Ordering::Acquire) {
                        return;
                    }
                    let Ok(c) = c else { continue };
                    keep.lock().unwrap().push(c.try_clone().unwrap());
                    let server = server.clone();
                    std::thread::spawn(move || server.serve(c));
                }
            });
            Fixture {
                dir,
                conns,
                stop,
                accepting: Some(accepting),
            }
        }

        pub(crate) fn session(&self) -> (Session, Welcome) {
            Session::connect(&self.dir, Path::new("/no/hay"), Arc::new(|| {}))
                .unwrap_or_else(|e| panic!("no se conectó al servidor de la prueba: {e}"))
        }

        /// La sesión de una app nueva. La anterior se fue cerrando su socket, y `tsuba-sesion` la suelta en su hilo:
        /// hasta entonces contesta `Busy`.
        pub(crate) fn next_session(&self) -> (Session, Welcome) {
            let mut got = None;
            let free = eventually(|| {
                match Session::connect(&self.dir, Path::new("/no/hay"), Arc::new(|| {})) {
                    Ok(s) => got = Some(s),
                    Err(ConnectError::Busy(_)) => {}
                    Err(e) => panic!("no se conectó al servidor de la prueba: {e}"),
                }
                got.is_some()
            });
            assert!(free, "el servidor de la prueba no soltó a la app anterior");
            got.unwrap()
        }

        /// Como si `tsuba-sesion` muriera: se cortan las conexiones.
        fn kill(&self) {
            for c in self.conns.lock().unwrap().iter() {
                let _ = c.shutdown(Shutdown::Both);
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.kill();
            self.stop.store(true, Ordering::Release);
            let _ = UnixStream::connect(socket_path(&self.dir));
            if let Some(accepting) = self.accepting.take() {
                let _ = accepting.join();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Un `tsuba-sesion` de mentiras que anota lo que le manda la app: así se sabe si se fue con `Detach` o pidió
    /// `KillAll`, que en el de verdad se ven igual que cerrar el socket o que los paneles salgan. Atiende una sola
    /// conexión: la saluda con un `Welcome` sin paneles (y el pid 4127) y, como el de verdad, a `KillAll` le contesta
    /// un `Exited` sin código por cada panel que se abrió y no se cerró. Ningún panel corre de verdad.
    pub(crate) struct Recorder {
        dir: PathBuf,
        got: Arc<Mutex<Vec<ToSession>>>,
        conn: Arc<Mutex<Option<UnixStream>>>,
    }

    impl Recorder {
        pub(crate) fn new() -> Recorder {
            static N: AtomicUsize = AtomicUsize::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = PathBuf::from(format!("/tmp/tsr-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let listener = UnixListener::bind(socket_path(&dir)).unwrap();
            let got = Arc::new(Mutex::new(Vec::new()));
            let conn: Arc<Mutex<Option<UnixStream>>> = Arc::new(Mutex::new(None));
            let (record, out) = (got.clone(), conn.clone());
            std::thread::spawn(move || {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = stream.try_clone().unwrap();
                if !matches!(
                    read_msg::<ToSession>(&mut reader),
                    Ok(ToSession::Hello { .. })
                ) {
                    return;
                }
                let welcome = FromSession::Welcome(Welcome {
                    version: SESSION_VERSION,
                    sesion_pid: 4127,
                    away_secs: 0,
                    panes: Vec::new(),
                    next_pane: 0,
                });
                // Con el candado tomado: en cuanto la app lee el saludo, la prueba ya puede pedir `tell`.
                let mut conn = out.lock().unwrap();
                let _ = write_msg(&mut &stream, &welcome);
                *conn = Some(stream);
                drop(conn);
                let mut open = std::collections::BTreeSet::new();
                while let Ok(msg) = read_msg::<ToSession>(&mut reader) {
                    match &msg {
                        ToSession::Spawn(spawn) => _ = open.insert(spawn.pane),
                        ToSession::Close { pane } => _ = open.remove(pane),
                        ToSession::KillAll => {
                            // La app pudo irse ya (`Detach` tras `KillAll`): no importa que no le llegue.
                            for pane in std::mem::take(&mut open) {
                                let _ = tell(&out, &FromSession::Exited { pane, code: None });
                            }
                        }
                        _ => {}
                    }
                    record.lock().unwrap().push(msg);
                }
            });
            Recorder { dir, got, conn }
        }

        pub(crate) fn session(&self) -> (Session, Welcome) {
            Session::connect(&self.dir, Path::new("/no/hay"), Arc::new(|| {}))
                .unwrap_or_else(|e| panic!("no se conectó a la sesión de la prueba: {e}"))
        }

        /// Lo que la app le ha mandado, sin el saludo.
        pub(crate) fn got(&self) -> Vec<ToSession> {
            self.got.lock().unwrap().clone()
        }

        /// Le manda `msg` a la app, como si viniera de `tsuba-sesion`.
        pub(crate) fn tell(&self, msg: &FromSession) {
            tell(&self.conn, msg).unwrap();
        }
    }

    fn tell(conn: &Mutex<Option<UnixStream>>, msg: &FromSession) -> std::io::Result<()> {
        let conn = conn.lock().unwrap();
        let stream = conn.as_ref().expect("la app todavía no se conecta");
        write_msg(&mut &*stream, msg)
    }

    impl Drop for Recorder {
        fn drop(&mut self) {
            // Si nadie se conectó, esto suelta al hilo que espera.
            let _ = UnixStream::connect(socket_path(&self.dir));
            if let Some(stream) = self.conn.lock().unwrap().as_ref() {
                let _ = stream.shutdown(Shutdown::Both);
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Una app de prueba que ya puede despertar, con esta conexión.
    pub(crate) fn connected(result: Connection) -> App {
        let mut app = app();
        let _ = app.update(Message::Connected(Connected::new(result, None)));
        let (tx, _rx) = mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
        app
    }

    pub(crate) fn remote(app: &App) -> Vec<PaneId> {
        let mut ids: Vec<PaneId> = app
            .panes
            .iter()
            .filter(|(_, s)| matches!(s.pane, Backend::Remote(_)))
            .map(|(id, _)| *id)
            .collect();
        ids.sort();
        ids
    }

    /// Alguna fila de la pantalla dice `text`.
    pub(crate) fn shows(screen: &Screen, text: &str) -> bool {
        screen.rows.iter().any(|(_, row)| {
            row.iter()
                .map(|c| c.text.as_str())
                .collect::<String>()
                .contains(text)
        })
    }

    /// La tinta de la letra `letra` en la pantalla del panel `id`, ya con lo que haya llegado; `None` si no está.
    fn tinta_de(app: &mut App, id: PaneId, letra: &str) -> Option<Rgb> {
        let _ = app.update(Message::Wake);
        let filas = &app.panes[&id].screen.rows;
        let mut celdas = filas.iter().flat_map(|(_, fila)| fila.iter());
        celdas.find(|c| c.text == letra).map(|c| c.fg)
    }

    pub(crate) fn eventually(mut ok: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + WITHIN;
        while !ok() {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    #[test]
    fn without_a_session_the_app_still_works() {
        let dir = PathBuf::from(format!("/tmp/tsa-{}-sin", std::process::id()));
        let result = Session::connect(&dir, Path::new("/no/hay/tsuba-sesion"), Arc::new(|| {}));
        assert!(matches!(result, Err(ConnectError::NoBinary)));
        let app = connected(result);
        assert_eq!(app.tabs.len(), 1, "la primera pestaña se abre igual");
        let slot = &app.panes[&app.tabs[0].focus];
        assert!(matches!(slot.pane, Backend::Local(_)));
        assert_eq!(app.info.as_ref().map(|i| i.text.as_str()), Some(NOT_KEPT));
        // Otra Tsuba con la sesión: lo dice.
        let app = connected(Err(ConnectError::Busy("Tsuba ya está abierta".into())));
        assert_eq!(
            app.info.as_ref().map(|i| i.text.as_str()),
            Some(ALREADY_OPEN)
        );
        assert!(remote(&app).is_empty());
    }

    #[test]
    fn the_first_tab_waits_for_the_session() {
        // Fuera de las pruebas la app empieza sin saber dónde viven sus paneles.
        let mut app = app();
        app.terminals = Terminals::Unknown;
        let t = Fixture::new();
        let (tx, _rx) = mpsc::unbounded();
        // Con el `Waker` empieza a conectarse, pero la pestaña espera.
        let _ = app.update(Message::WakerReady(tx));
        assert!(matches!(app.terminals, Terminals::Connecting));
        assert!(app.tabs.is_empty());
        let _ = app.update(Message::Connected(Connected::new(Ok(t.session()), None)));
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(remote(&app), vec![app.tabs[0].focus]);
        assert!(app.info.is_none(), "con sesión, el pie no dice nada");
    }

    #[test]
    fn no_pane_opens_while_connecting() {
        // ⌘T o un `open_tab` de un plugin antes de saber dónde viven los paneles no abren nada; un despertar de la
        // sesión que llega antes que `Connected` no cierra la ventana. Al conectarse, todos los paneles llevan el pid de
        // la sesión (otro que el de este proceso, donde corre el servidor de la prueba).
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = before.spawn(sh(1, "exec cat"));
        before.detach();
        drop((kept, before));
        let mut app = app();
        app.terminals = Terminals::Connecting;
        let (tx, _rx) = mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
        let _ = app.update(Message::NewTab);
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            tsuba_plugin::FromPlugin::OpenTab {
                cwd: None,
                text: None,
            },
        ));
        let _ = app.update(Message::Wake);
        assert!(app.tabs.is_empty() && app.panes.is_empty());
        assert!(
            app.plugins.sent.borrow().is_empty(),
            "ni un panel ni un bye"
        );
        let (session, mut welcome) = t.next_session();
        welcome.sesion_pid = 4127;
        let _ = app.update(Message::Connected(Connected::new(
            Ok((session, welcome)),
            None,
        )));
        let _ = app.update(Message::NewTab);
        assert_eq!(
            remote(&app),
            vec![1, 2],
            "el panel 1 de la sesión no se pisa"
        );
        assert_eq!(app.tabs.len(), 2);
        let opened: Vec<String> = app
            .plugins
            .sent
            .borrow()
            .iter()
            .filter_map(|(_, m)| match m {
                tsuba_plugin::ToPlugin::PaneOpened { pane, .. } => Some(pane.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(opened, ["4127-1", "4127-2"]);
    }

    #[test]
    fn a_dead_session_closes_its_panes() {
        let t = Fixture::new();
        let mut app = connected(Ok(t.session()));
        let first = app.tabs[0].focus;
        assert_eq!(remote(&app), vec![first]);
        // Un panel que escribe algo, para saber que la sesión anda.
        app.panes[&first]
            .pane
            .send(Cmd::Input(b"echo vivo\n".to_vec()));
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            shows(&app.panes[&first].screen, "vivo")
        }));
        t.kill();
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            !app.panes.contains_key(&first)
        }));
        assert_eq!(app.info.as_ref().map(|i| i.text.as_str()), Some(LOST));
        // La ventana sigue, con una pestaña local en lugar de la que se perdió.
        assert_eq!(app.tabs.len(), 1);
        assert!(remote(&app).is_empty());
        assert!(matches!(app.terminals, Terminals::Local));
    }

    #[test]
    fn after_a_loss_the_ids_keep_the_session_prefix() {
        // Ruling: el prefijo no cambia al caerse la sesión. El que se cierra se nombra como lo conocían los plugins, y
        // el local que lo reemplaza sigue la cuenta con el mismo prefijo. Otro pid que el de este proceso (aquí el
        // servidor corre en él) muestra que no es el de la app.
        let t = Fixture::new();
        let (session, mut welcome) = t.session();
        welcome.sesion_pid = 4127;
        let mut app = connected(Ok((session, welcome)));
        let first = app.tabs[0].focus;
        t.kill();
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            !app.panes.contains_key(&first)
        }));
        let closed = tsuba_plugin::ToPlugin::PaneClosed {
            pane: format!("4127-{first}"),
        };
        assert!(app.plugins.sent.borrow().iter().any(|(_, m)| *m == closed));
        let local = app.tabs[0].focus;
        assert!(local > first);
        assert_eq!(app.pane_ref(local), format!("4127-{local}"));
        assert_eq!(app.pane_of(&format!("4127-{local}")), Some(local));
    }

    #[test]
    fn a_loss_noticed_in_an_earlier_wake_still_keeps_the_window() {
        // La caída se notó en un despertar (el pie ya lo dice y los paneles nuevos son locales), pero los paneles
        // remotos se marcaron salidos después de que ese despertar los revisó: los cierra uno posterior. Al quedarse
        // sin pestañas, la ventana sigue con una local en lugar de salir.
        let t = Fixture::new();
        let mut app = connected(Ok(t.session()));
        let _ = app.update(Message::NewTab);
        let ids = remote(&app);
        assert_eq!(ids.len(), 2);
        t.kill();
        assert!(eventually(
            || matches!(&app.terminals, Terminals::Remote(s) if s.lost())
        ));
        // Lo que hizo aquel despertar.
        app.terminals = Terminals::Local;
        app.inform(LOST.into(), SESSION_NOTICE);
        let _ = app.update(Message::Wake);
        assert!(ids.iter().all(|id| !app.panes.contains_key(id)));
        assert_eq!(app.tabs.len(), 1, "no salió");
        assert!(remote(&app).is_empty());
        assert_eq!(app.info.as_ref().map(|i| i.text.as_str()), Some(LOST));
    }

    #[test]
    fn the_panes_of_a_session_come_back() {
        let t = Fixture::new();
        // Una app anterior abrió tres paneles y se fue; uno salió mientras no estaba.
        let (before, _) = t.session();
        let kept = [
            before.spawn(sh(5, "exec cat")),
            before.spawn(sh(7, "exec cat")),
        ];
        let gone = before.spawn(sh(6, "exit 3"));
        assert!(eventually(|| gone.exited().is_some()));
        before.detach();
        drop((kept, gone, before));
        let (session, welcome) = t.next_session();
        let mut ids: Vec<PaneId> = welcome.panes.iter().map(|p| p.pane).collect();
        ids.sort();
        assert_eq!(ids, vec![5, 6, 7]);
        let mut app = connected(Ok((session, welcome)));
        // Sin acomodo guardado, los dos van a «Recuperadas» (`acomodo::rehacer`).
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(
            app.tabs[0].root.leaves(),
            vec![5, 7],
            "el que salió no vuelve"
        );
        assert_eq!(remote(&app), vec![5, 7]);
        assert_eq!(app.next_pane, 8);
        // Uno nuevo no choca con los vivos.
        let _ = app.update(Message::NewTab);
        assert_eq!(remote(&app), vec![5, 7, 8]);
        // Los que volvieron contestan.
        app.panes[&5].pane.send(Cmd::Input(b"sigo\n".to_vec()));
        let _ = app.update(Message::SelectTab(0));
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            shows(&app.panes[&5].screen, "sigo")
        }));
        // El que salió ya se cerró en `tsuba-sesion`.
        let (_, again) = {
            drop(app);
            t.next_session()
        };
        assert!(again.panes.iter().all(|p| p.pane != 6), "{:?}", again.panes);
    }

    /// Un `Spawn` de `sh -c script` para el panel `pane`, como lo pediría una app.
    pub(crate) fn sh(pane: PaneId, script: &str) -> Spawn {
        Spawn {
            pane,
            size: GridSize {
                cols: 40,
                rows: 6,
                cell_w: 9,
                cell_h: 18,
            },
            palette: HUESO,
            cwd: None,
            program: Some(("sh".into(), vec!["-c".into(), script.into()])),
            env: Vec::new(),
        }
    }

    #[test]
    fn an_id_closed_in_an_earlier_run_is_not_handed_out_again() {
        // Ruling R39: el 6 se cerró con el 5 vivo; el más alto de los vivos diría 6, pero `tsuba-sesion` lo recuerda.
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = before.spawn(sh(5, "exec cat"));
        before.spawn(sh(6, "exec cat")).close();
        before.detach();
        drop((kept, before));
        let (session, welcome) = t.next_session();
        assert_eq!(welcome.panes.len(), 1);
        let mut app = connected(Ok((session, welcome)));
        assert_eq!(app.next_pane, 7);
        let _ = app.update(Message::NewTab);
        assert_eq!(remote(&app), vec![5, 7]);
    }

    #[test]
    fn the_focused_pane_gets_its_focus_back() {
        // La app que se fue le quitó el foco (`tsuba-sesion` lo hace al soltarla); la que vuelve se lo devuelve al
        // panel con foco, aunque al conectarse ninguno lo tuviera.
        let t = Fixture::new();
        let out = t.dir.join("foco");
        let (before, _) = t.session();
        let script = format!(
            r#"stty -icanon -echo; printf '\033[?1004h'; exec dd bs=1 of='{}' 2>/dev/null"#,
            out.display()
        );
        let pane = before.spawn(sh(1, &script));
        let read = || std::fs::read(&out).unwrap_or_default();
        // Hasta que el modo 1004 está puesto, `Focus` no manda nada.
        assert!(
            eventually(|| {
                pane.send(Cmd::Focus(true));
                read().ends_with(b"\x1b[I")
            }),
            "nunca se puso el modo 1004"
        );
        before.detach();
        drop((pane, before));
        assert!(eventually(|| read().ends_with(b"\x1b[O")), "no lo perdió");
        let app = connected(Ok(t.next_session()));
        assert_eq!(app.focused, Some(1));
        assert!(
            eventually(|| read().ends_with(b"\x1b[O\x1b[I")),
            "no lo recuperó"
        );
    }

    #[test]
    fn new_panes_follow_the_old_ones() {
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = [
            before.spawn(sh(3, "exec cat")),
            before.spawn(sh(9, "exec cat")),
        ];
        before.detach();
        drop((kept, before));
        let mut app = connected(Ok(t.next_session()));
        assert_eq!(remote(&app), vec![3, 9]);
        let _ = app.update(Message::NewTab);
        assert_eq!(remote(&app), vec![3, 9, 10]);
    }

    #[test]
    fn the_pane_ref_survives_a_new_app() {
        // El id que ven los plugins lleva el pid de `tsuba-sesion`, que vive lo que la sesión: una app nueva nombra
        // igual al mismo panel, y es el `TSUBA_PANE` que el panel tiene en su entorno.
        let t = Fixture::new();
        let out = t.dir.join("pane");
        let mut first = connected(Ok(t.session()));
        let size = first.grid_size(first.body());
        let script = tsuba_term::CommandSpec {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                format!(r#"printf %s "$TSUBA_PANE" > '{}'; exec cat"#, out.display()),
            ],
        };
        first.spawn(900, size, None, Some(script), None).unwrap();
        let pane = first.pane_ref(900);
        assert!(
            eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == pane)),
            "el panel no tiene {pane} en su entorno"
        );
        drop(first);
        let second = connected(Ok(t.next_session()));
        assert_eq!(second.pane_ref(900), pane);
        assert_eq!(second.pane_of(&pane), Some(900));
        // A los plugins se les dice con ese mismo id.
        assert!(second.plugins.sent.borrow().iter().any(
            |(_, m)| matches!(m, tsuba_plugin::ToPlugin::PaneOpened { pane: p, .. } if *p == pane)
        ));
        drop(second);
        // El prefijo es el `sesion_pid` del `Welcome`. Aquí el servidor corre en este proceso y su pid es el de la
        // app: otro pid muestra de dónde sale.
        let (session, mut welcome) = t.next_session();
        welcome.sesion_pid = 4127;
        let third = connected(Ok((session, welcome)));
        assert_eq!(third.pane_ref(900), "4127-900");
        assert_eq!(third.pane_of("4127-900"), Some(900));
        assert_eq!(
            third.pane_of(&pane),
            None,
            "el de otra sesión no es de esta"
        );
    }

    #[test]
    fn every_pane_knows_the_state_dir() {
        // Ruling R8: local o remoto, cada panel tiene `TSUBA_STATE_DIR`.
        let t = Fixture::new();
        let script = |out: &Path| tsuba_term::CommandSpec {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                format!(r#"printf %s "$TSUBA_STATE_DIR" > '{}'"#, out.display()),
            ],
        };
        let want = crate::config::state_dir().display().to_string();
        for (name, result) in [
            ("local", Err(ConnectError::NoBinary)),
            ("remoto", Ok(t.session())),
        ] {
            let mut app = connected(result);
            let out = t.dir.join(name);
            let size = app.grid_size(app.body());
            app.spawn(900, size, None, Some(script(&out)), None)
                .unwrap();
            assert!(
                eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
                "{name}"
            );
        }
    }

    #[test]
    fn every_pane_knows_how_long_avisos_wait() {
        // El hook espera lo que de verdad usa la app, no lo que diga el archivo.
        let t = Fixture::new();
        let script = |out: &Path| tsuba_term::CommandSpec {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                format!(
                    r#"printf %s "${}" > '{}'"#,
                    tsuba_plugin::ESPERAR_ENV,
                    out.display()
                ),
            ],
        };
        for (name, result, esperar, want) in [
            ("local", Err(ConnectError::NoBinary), 45.0, "45"),
            ("remoto", Ok(t.session()), 12.5, "12.5"),
        ] {
            let mut app = connected(result);
            app.avisos_cfg.esperar = esperar;
            let out = t.dir.join(format!("espera-{name}"));
            let size = app.grid_size(app.body());
            app.spawn(900, size, None, Some(script(&out)), None)
                .unwrap();
            assert!(
                eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
                "{name}"
            );
        }
    }

    #[test]
    fn every_pane_gets_the_tsuba_environment() {
        // Local o remoto, cada panel sabe dónde están `tsuba-agentes` y el plugin, como los calculó la app.
        let t = Fixture::new();
        let script = |out: &Path| tsuba_term::CommandSpec {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                format!(
                    r#"printf '%s\n%s\n%s' "$TSUBA_AGENTES" "$TSUBA_PLUGIN" "$CLAUDE_CODE_PLUGIN_DIRS" > '{}'"#,
                    out.display()
                ),
            ],
        };
        let entorno = crate::entorno::Entorno::de(
            Some(Path::new("/Users/ana/tsuba/target/debug/tsuba-agentes")),
            Some(Path::new("/Users/ana/tsuba/paneles")),
            &|k| match k {
                "PATH" => Some("/usr/bin:/bin".into()),
                "CLAUDE_CODE_PLUGIN_DIRS" => Some("/Users/ana/mis-plugins".into()),
                _ => None,
            },
            None,
        );
        let want = "/Users/ana/tsuba/target/debug/tsuba-agentes\n\
                    /Users/ana/tsuba/paneles/tsuba\n\
                    /Users/ana/tsuba/paneles/tsuba:/Users/ana/mis-plugins";
        for (name, result) in [
            ("local", Err(ConnectError::NoBinary)),
            ("remoto", Ok(t.session())),
        ] {
            let mut app = connected(result);
            app.entorno = entorno.clone();
            let out = t.dir.join(format!("entorno-{name}"));
            let size = app.grid_size(app.body());
            app.spawn(900, size, None, Some(script(&out)), None)
                .unwrap();
            assert!(
                eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
                "{name}: {:?}",
                std::fs::read_to_string(&out)
            );
        }
    }

    #[test]
    fn a_pane_without_the_zsh_start_reads_the_person_files() {
        // La app decide `ZDOTDIR` al abrirse; si después se va `paneles/zsh` (un worktree borrado, una mudanza, una
        // instalación encima con la app abierta), cada panel nuevo nace sin él y con los archivos de la persona, nunca
        // con un zsh pelón. Local o remoto. Casa falsa: no se leen los archivos de quien corre las pruebas.
        if !Path::new("/bin/zsh").is_file() {
            return;
        }
        let t = Fixture::new();
        let home = t.dir.join("casa");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".zshenv"), "export A=1\n").unwrap();
        std::fs::write(home.join(".zshrc"), "export RC=1\n").unwrap();
        let paneles = t.dir.join("paneles");
        std::fs::create_dir_all(paneles.join("zsh")).unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../paneles/zsh/.zshenv"),
            paneles.join("zsh").join(".zshenv"),
        )
        .unwrap();
        let mut entorno = crate::entorno::Entorno::de(
            Some(&t.dir.join("MacOS").join("tsuba-agentes")),
            Some(&paneles),
            &|k| (k == "PATH").then(|| "/usr/bin:/bin".into()),
            Some("/bin/zsh"),
        );
        assert!(entorno.vars.iter().any(|(k, _)| k == "ZDOTDIR"));
        entorno
            .vars
            .push(("HOME".to_owned(), home.display().to_string()));
        let script = |out: &Path| tsuba_term::CommandSpec {
            program: "/bin/zsh".into(),
            args: vec![
                "-i".into(),
                "-c".into(),
                format!(
                    r#"print -r -- "A=${{A-}} RC=${{RC-}} Z=${{ZDOTDIR-sin}} T=${{TSUBA_ZDOTDIR-sin}}" > '{}'"#,
                    out.display()
                ),
            ],
        };
        let want = "A=1 RC=1 Z=sin T=sin\n";
        for (antes, paso) in [(true, "con paneles/zsh"), (false, "sin paneles/zsh")] {
            if !antes {
                std::fs::remove_dir_all(paneles.join("zsh")).unwrap();
            }
            // Un `tsuba-sesion` por vuelta: el de la vuelta anterior todavía puede tener vivo su panel 900 (nadie lo
            // cierra), y otro `Spawn` con ese id fallaría con «ya hay un panel 900».
            let sesion = Fixture::new();
            for (name, result) in [
                ("local", Err(ConnectError::NoBinary)),
                ("remoto", Ok(sesion.session())),
            ] {
                let mut app = connected(result);
                app.entorno = entorno.clone();
                let out = t.dir.join(format!("zsh-{name}-{antes}"));
                let size = app.grid_size(app.body());
                app.spawn(900, size, None, Some(script(&out)), None)
                    .unwrap();
                assert!(
                    eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
                    "{paso}, {name}: {:?}",
                    std::fs::read_to_string(&out)
                );
            }
        }
    }

    /// El proyecto de las pruebas de los lados.
    fn proyecto_a() -> ProyectoId {
        ProyectoId::Repo(PathBuf::from("/x/a"))
    }

    fn lado(id: &str) -> LadoId {
        LadoId(id.into())
    }

    /// Una app con `result` que conoce el lado «personal», con sus carpetas en `base`, y el proyecto «a» en `en`.
    fn con_lados(result: Connection, base: &Path, en: Option<&str>) -> App {
        let mut app = connected(result);
        app.lados_base = base.to_path_buf();
        app.lados.otros.push(Lado {
            id: lado("personal"),
            nombre: "Personal".into(),
            kanji: '私',
        });
        app.proyectos
            .cambiar(&proyecto_a(), None, None, None, None, en.map(lado));
        app
    }

    /// Un panel que escribe en `out` las dos variables de las cuentas, o «unset» por la que no tiene.
    fn cuentas(out: &Path) -> CommandSpec {
        CommandSpec {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                format!(
                    r#"printf '%s %s' "${{CLAUDE_CONFIG_DIR-unset}}" "${{CODEX_HOME-unset}}" > '{}'"#,
                    out.display()
                ),
            ],
        }
    }

    /// Lo que escribe `cuentas` en un panel que no recibió nada: lo mismo que tiene este proceso, que el panel hereda.
    fn sin_variables() -> String {
        let de = |var: &str| {
            std::env::var_os(var)
                .map_or_else(|| "unset".to_owned(), |v| v.to_string_lossy().into_owned())
        };
        format!("{} {}", de("CLAUDE_CONFIG_DIR"), de("CODEX_HOME"))
    }

    fn en_el_lado(base: &Path, id: &str) -> String {
        format!(
            "{} {}",
            base.join(id).join("claude").display(),
            base.join(id).join("codex").display()
        )
    }

    #[test]
    fn a_side_reaches_the_shell() {
        let t = Fixture::new();
        for (name, result) in [
            ("local", Err(ConnectError::NoBinary)),
            ("remoto", Ok(t.session())),
        ] {
            let base = t.dir.join(format!("lados-{name}"));
            std::fs::create_dir_all(base.join("personal")).unwrap();
            let mut app = con_lados(result, &base, Some("personal"));
            let en = app.lado_de(&proyecto_a());
            assert_eq!(en, Some(lado("personal")), "{name}");
            let out = t.dir.join(name);
            let size = app.grid_size(app.body());
            app.spawn(900, size, None, Some(cuentas(&out)), en).unwrap();
            assert_eq!(app.panes[&900].lado, Some(lado("personal")), "{name}");
            let want = en_el_lado(&base, "personal");
            assert!(
                eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
                "{name}: {:?}",
                std::fs::read_to_string(&out)
            );
        }
    }

    #[test]
    fn the_default_side_adds_nothing() {
        // El panel hereda el entorno de la app, como hoy: si este proceso trae las variables, el panel trae las
        // mismas; si no, ninguna.
        let t = Fixture::new();
        for (name, result) in [
            ("local", Err(ConnectError::NoBinary)),
            ("remoto", Ok(t.session())),
        ] {
            let base = t.dir.join(format!("lados-{name}"));
            let mut app = con_lados(result, &base, None);
            let en = app.lado_de(&proyecto_a());
            assert_eq!(en, None, "{name}");
            let out = t.dir.join(name);
            let size = app.grid_size(app.body());
            app.spawn(900, size, None, Some(cuentas(&out)), en).unwrap();
            assert_eq!(app.panes[&900].lado, None, "{name}");
            let want = sin_variables();
            assert!(
                eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
                "{name}: {:?}",
                std::fs::read_to_string(&out)
            );
        }
    }

    #[test]
    fn the_footer_names_the_focused_panes_side() {
        let t = Fixture::new();
        let base = t.dir.join("lados");
        std::fs::create_dir_all(base.join("personal")).unwrap();
        let mut app = con_lados(Err(ConnectError::NoBinary), &base, None);
        let size = app.grid_size(app.body());
        let out = t.dir.join("pie");
        app.spawn(900, size, None, Some(cuentas(&out)), Some(lado("personal")))
            .unwrap();
        app.spawn(901, size, None, Some(cuentas(&out)), None)
            .unwrap();
        app.focused = Some(900);
        assert_eq!(app.pie().lado, Some((Some('私'), "Personal")));
        app.focused = Some(901);
        assert_eq!(app.pie().lado, None);
        app.focused = None;
        assert_eq!(app.pie().lado, None);
    }

    #[test]
    fn an_unknown_side_falls_back() {
        // Un lado que ya no está en `lados.json` (o un valor escrito a mano) es el de por omisión.
        let t = Fixture::new();
        let base = t.dir.join("lados");
        for id in ["borrado", "", "../x"] {
            let app = con_lados(Err(ConnectError::NoBinary), &base, Some(id));
            assert_eq!(app.lado_de(&proyecto_a()), None, "{id:?}");
        }
        // Y si llega a `spawn`, tampoco suma nada.
        let mut app = con_lados(Err(ConnectError::NoBinary), &base, Some("borrado"));
        let out = t.dir.join("borrado");
        let size = app.grid_size(app.body());
        app.spawn(900, size, None, Some(cuentas(&out)), Some(lado("borrado")))
            .unwrap();
        assert_eq!(app.panes[&900].lado, None);
        let want = sin_variables();
        assert!(
            eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
            "{:?}",
            std::fs::read_to_string(&out)
        );
    }

    #[test]
    fn a_missing_folder_still_isolates() {
        // La carpeta del lado no existe: el panel recibe sus variables igual, y abrirlo no la crea (no se toca el disco
        // en el hilo de la interfaz).
        let t = Fixture::new();
        for (name, result) in [
            ("local", Err(ConnectError::NoBinary)),
            ("remoto", Ok(t.session())),
        ] {
            let base = t.dir.join(format!("no-existe-{name}"));
            let mut app = con_lados(result, &base, Some("personal"));
            let out = t.dir.join(name);
            let size = app.grid_size(app.body());
            let en = app.lado_de(&proyecto_a());
            app.spawn(900, size, None, Some(cuentas(&out)), en).unwrap();
            let want = en_el_lado(&base, "personal");
            assert!(
                eventually(|| std::fs::read_to_string(&out).is_ok_and(|s| s == want)),
                "{name}: {:?}",
                std::fs::read_to_string(&out)
            );
            assert!(std::fs::symlink_metadata(&base).is_err(), "{name}");
        }
    }

    #[test]
    fn a_split_opens_in_the_projects_side() {
        // Una división es una terminal nueva: abre en el lado que el proyecto tiene ahora, no en el de su panel.
        let t = Fixture::new();
        let base = t.dir.join("lados");
        let mut app = con_lados(Err(ConnectError::NoBinary), &base, Some("personal"));
        let tab = app
            .abrir_arbol(&NodoGuardado::Leaf(None), proyecto_a(), None, None, None)
            .unwrap()
            .unwrap();
        let primero = app.tabs[tab].focus;
        assert_eq!(app.panes[&primero].lado, Some(lado("personal")));
        app.split(Dir::Right);
        let nuevo = app.tabs[tab].focus;
        assert_ne!(nuevo, primero);
        assert_eq!(app.panes[&nuevo].lado, Some(lado("personal")));
        // Un panel sin lado anotado (uno que volvió con la sesión, por ejemplo) de un proyecto en «personal»: la
        // división abre igual en «personal».
        app.panes.get_mut(&nuevo).unwrap().lado = None;
        app.split(Dir::Down);
        let tercero = app.tabs[tab].focus;
        assert_ne!(tercero, nuevo);
        assert_eq!(app.panes[&tercero].lado, Some(lado("personal")));
    }

    #[test]
    fn a_split_of_a_sign_in_tab_keeps_its_side() {
        // La pestaña de «Entrar» es de «Sueltas», que no tiene lado: su división abre en el del panel con foco.
        let t = Fixture::new();
        let base = t.dir.join("lados");
        let mut app = con_lados(Err(ConnectError::NoBinary), &base, None);
        let _ = app.abrir_en_lado(None, "entrar".into(), Some(lado("personal")), "");
        let tab = app.tabs.len() - 1;
        assert_eq!(app.tabs[tab].proyecto, ProyectoId::Sueltas);
        let primero = app.tabs[tab].focus;
        assert_eq!(app.panes[&primero].lado, Some(lado("personal")));
        app.split(Dir::Right);
        let nuevo = app.tabs[tab].focus;
        assert_ne!(nuevo, primero);
        assert_eq!(app.panes[&nuevo].lado, Some(lado("personal")));
        // Una de «Sueltas» en el de por omisión sigue ahí.
        app.panes.get_mut(&nuevo).unwrap().lado = None;
        app.split(Dir::Down);
        let tercero = app.tabs[tab].focus;
        assert_ne!(tercero, nuevo);
        assert_eq!(app.panes[&tercero].lado, None);
    }

    #[test]
    fn a_new_project_is_born_in_the_chosen_side() {
        // Ajustes → Lados eligió «personal» para los proyectos nuevos: uno que no estaba en la lista abre ahí y se queda
        // en él; uno que ya estaba sigue en el suyo.
        let t = Fixture::new();
        let base = t.dir.join("lados");
        let mut app = con_lados(Err(ConnectError::NoBinary), &base, None);
        app.lados.nacen = Some(lado("personal"));
        let nuevo = ProyectoId::Repo(PathBuf::from("/x/b"));
        let tab = app
            .abrir_arbol(&NodoGuardado::Leaf(None), nuevo.clone(), None, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(app.panes[&app.tabs[tab].focus].lado, Some(lado("personal")));
        assert_eq!(app.proyectos.lado(&nuevo), Some(&lado("personal")));
        let tab = app
            .abrir_arbol(&NodoGuardado::Leaf(None), proyecto_a(), None, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(app.panes[&app.tabs[tab].focus].lado, None);
        assert_eq!(app.proyectos.lado(&proyecto_a()), None);
        // «Sueltas» no es un proyecto de la lista: abre en el de por omisión.
        let tab = app
            .abrir_arbol(
                &NodoGuardado::Leaf(None),
                ProyectoId::Sueltas,
                None,
                None,
                None,
            )
            .unwrap()
            .unwrap();
        assert_eq!(app.panes[&app.tabs[tab].focus].lado, None);
    }

    #[test]
    fn a_project_born_in_a_side_is_saved_there() {
        // El lado con que nació va a `proyectos.json`, y se queda aunque después se elija otro para los nuevos.
        let t = Fixture::new();
        let base = t.dir.join("lados");
        let estado = t.dir.join("estado");
        let mut app = con_lados(Err(ConnectError::NoBinary), &base, None);
        app.guardador = Some(crate::proyectos::Guardador::start(&estado));
        app.lados.nacen = Some(lado("personal"));
        let nuevo = ProyectoId::Repo(PathBuf::from("/x/b"));
        let _ = app
            .abrir_arbol(&NodoGuardado::Leaf(None), nuevo.clone(), None, None, None)
            .unwrap();
        app.save_proyectos();
        assert!(eventually(|| {
            crate::proyectos::leer(&estado).lado(&nuevo) == Some(&lado("personal"))
        }));
        app.lados.nacen = None;
        let tab = app
            .abrir_arbol(&NodoGuardado::Leaf(None), nuevo.clone(), None, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(app.panes[&app.tabs[tab].focus].lado, Some(lado("personal")));
    }

    #[test]
    fn a_new_project_falls_back_when_its_side_is_gone() {
        let t = Fixture::new();
        let base = t.dir.join("lados");
        let mut app = con_lados(Err(ConnectError::NoBinary), &base, None);
        app.lados.nacen = Some(lado("borrado"));
        let nuevo = ProyectoId::Repo(PathBuf::from("/x/b"));
        let tab = app
            .abrir_arbol(&NodoGuardado::Leaf(None), nuevo.clone(), None, None, None)
            .unwrap()
            .unwrap();
        assert_eq!(app.panes[&app.tabs[tab].focus].lado, None);
        assert_eq!(app.proyectos.lado(&nuevo), None);
    }

    /// Una «P» en el rojo de la paleta y una «D» en un RGB directo.
    const ROJO_Y_RGB: &str = r"printf '\033[31mP\033[38;2;1;2;3mD'; exec cat";

    #[test]
    fn open_panes_take_the_new_palette() {
        let aztlan = tema("aztlan");
        let rojo = aztlan.rejilla.ansi[1];
        let t = Fixture::new();
        for (donde, result) in [
            ("local", Err(ConnectError::NoBinary)),
            ("remoto", Ok(t.session())),
        ] {
            let _hueso = look::tests::Hueso;
            let mut app = connected(result);
            let size = app.grid_size(app.body());
            let script = CommandSpec {
                program: "sh".into(),
                args: vec!["-c".into(), ROJO_Y_RGB.into()],
            };
            // En el lugar de la shell de la primera pestaña, que es la que se ve.
            let id = app.tabs[0].focus;
            app.panes.remove(&id).unwrap().pane.close();
            app.spawn(id, size, None, Some(script), None).unwrap();
            app.sync();
            assert!(
                eventually(|| tinta_de(&mut app, id, "P") == Some(HUESO.ansi[1])),
                "{donde}"
            );
            app.cambiar_tema(aztlan);
            assert!(
                eventually(|| tinta_de(&mut app, id, "P") == Some(rojo)),
                "{donde}"
            );
            assert_eq!(tinta_de(&mut app, id, "D"), Some([1, 2, 3]), "{donde}");
        }
    }

    #[test]
    fn the_terminals_can_wait_for_their_palette() {
        // T14: la interfaz se recolorea ya y las terminales reciben la paleta después, con un solo mensaje.
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let _ = app.update(Message::NewTab);
        let paletas = || -> Vec<Palette> {
            let de = |m| match m {
                ToSession::SetPalette { palette } => Some(palette),
                _ => None,
            };
            t.got().into_iter().filter_map(de).collect()
        };
        assert!(eventually(|| paletas() == [HUESO]), "la de conectarse");
        let aztlan = tema("aztlan");
        let _hueso = look::tests::Hueso;
        app.recolorear(aztlan);
        // Un panel que se abre mientras tanto nace con la nueva.
        let _ = app.update(Message::NewTab);
        let nuevo = app.tabs[app.active].focus;
        assert!(eventually(|| t.got().iter().any(
            |m| matches!(m, ToSession::Spawn(s) if s.pane == nuevo && s.palette == aztlan.rejilla)
        )));
        assert_eq!(paletas(), [HUESO]);
        app.mandar_paleta();
        assert!(eventually(|| paletas() == [HUESO, aztlan.rejilla]));
    }

    #[test]
    fn reattaching_sends_the_palette() {
        let aztlan = tema("aztlan");
        let _hueso = look::tests::poner(aztlan);
        // Va antes que todo lo de los paneles: el `Activate` de cada uno ya lo encuentra con ella.
        let t = Recorder::new();
        let (session, mut welcome) = t.session();
        welcome.panes = vec![vivo(5)];
        let app = connected(Ok((session, welcome)));
        assert_eq!(remote(&app), [5]);
        let se_ve = ToSession::Cmd {
            pane: 5,
            cmd: Cmd::Activate,
        };
        assert!(eventually(|| t.got().contains(&se_ve)));
        assert_eq!(
            t.got()[0],
            ToSession::SetPalette {
                palette: aztlan.rejilla
            }
        );
        // Con un panel de verdad, que quedó en hueso: su primera pantalla ya viene en aztlan.
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = before.spawn(sh(5, ROJO_Y_RGB));
        kept.send(Cmd::Activate);
        assert!(eventually(|| kept.try_frame().is_some_and(|f| {
            let mut celdas = f.rows.iter().flat_map(|(_, fila)| fila.iter());
            celdas.any(|c| c.text == "P" && c.fg == HUESO.ansi[1])
        })));
        before.detach();
        drop((kept, before));
        let mut app = connected(Ok(t.next_session()));
        let mut primera = None;
        assert!(eventually(|| {
            primera = tinta_de(&mut app, 5, "P");
            primera.is_some()
        }));
        assert_eq!(primera, Some(aztlan.rejilla.ansi[1]));
    }

    /// Un `tsuba-sesion` de la versión 1 en `dir`, con `panes` terminales vivas: a quien saluda le contesta su
    /// `Welcome`, escrito a mano, y cierra.
    fn version_1(dir: &Path, panes: usize) -> JoinHandle<()> {
        let listener = UnixListener::bind(dir.join("sesion-v1.sock")).unwrap();
        std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let saludo = read_msg::<ToSession>(&mut c).unwrap();
            assert!(matches!(saludo, ToSession::Hello { .. }), "{saludo:?}");
            let vivas = vec![r#"{"pane":3,"title":"claude"}"#; panes].join(",");
            let pid = std::process::id();
            let cuerpo =
                format!(r#"{{"version":1,"sesion_pid":{pid},"away_secs":9,"panes":[{vivas}]}}"#);
            c.write_all(&(cuerpo.len() as u32 + 1).to_le_bytes())
                .unwrap();
            c.write_all(&[0x81]).unwrap();
            c.write_all(cuerpo.as_bytes()).unwrap();
        })
    }

    #[test]
    fn a_v1_session_gets_the_other_version_sheet() {
        // La app se actualizó con un `tsuba-sesion` de antes corriendo: se conecta al suyo y lo dice.
        let t = Recorder::new();
        let v1 = version_1(&t.dir, 5);
        let result = Ok(t.session());
        let otras = otras_versiones(&t.dir);
        v1.join().unwrap();
        let mut app = app();
        let _ = app.update(Message::Connected(Connected::found(
            result,
            None,
            HashMap::new(),
            otras,
            None,
            None,
        )));
        assert!(matches!(app.terminals, Terminals::Remote(_)));
        assert_eq!(
            app.layers.top(),
            Some(&Layer::Otra(OtraVersion {
                version: 1,
                pid: std::process::id(),
                terminales: 5,
            }))
        );
    }

    #[test]
    fn the_backend_gives_the_command() {
        // Un panel remoto da la línea de comando del último `Where`.
        let t = Recorder::new();
        let app = connected(Ok(t.session()));
        let id = app.tabs[0].focus;
        assert!(matches!(app.panes[&id].pane, Backend::Remote(_)));
        assert_eq!(app.panes[&id].pane.command(), None);
        let want = Some(vec!["claude".to_owned(), "--resume".to_owned()]);
        t.tell(&FromSession::Where {
            pane: id,
            program: Some("claude".into()),
            cwd: None,
            command: want.clone(),
        });
        assert!(eventually(|| app.panes[&id].pane.command() == want));
    }
}
