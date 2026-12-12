//! El cliente de `tsuba-sesion`: lo que usa la app para tener sus paneles en el demonio. `Session::connect` se conecta
//! (y lanza el demonio si nadie contesta); cada panel es un `RemotePane` con la misma forma que `tsuba_term::Pane`.
//!
//! Dos hilos por sesión. El **lector** lee el socket y reparte lo que llega en el buzón de cada panel: las pantallas
//! se juntan en una (`Frame::merge`, como `Pane::try_frame`), así que no crecen aunque la app no las lea; los eventos
//! sí se acumulan, y si un panel junta demasiados el lector espera a que la app los saque (no lee más del socket, y
//! `tsuba-sesion` espera a su vez). El **escritor** saca de una cola lo que la app manda y lo escribe; la app nunca
//! espera al socket ni a ninguno de los dos hilos. Lo que llega se avisa con el `Waker` de la app.
//!
//! Después del saludo el socket no tiene plazos de lectura, y cualquier error de lectura (`Bad::Io`, o un mensaje de
//! más de `MAX_MSG`) cierra la conexión: cada panel se da por salido y `lost` lo dice (docs/sesiones.md).

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::ffi::OsStr;
use std::fmt;
use std::fs::File;
use std::io;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tsuba_term::{Cmd, Event, Frame, MouseAction, Palette, Waker};

use crate::proto::{
    Bad, FromSession, PaneInfo, PaneN, SESSION_VERSION, Spawn, ToSession, WELCOME, Welcome, Wire,
    read_msg, write_msg,
};
use crate::{pid_of, socket_of, socket_path};

/// Lo más que tarda `Session::connect`, con el arranque de `tsuba-sesion` incluido.
pub const CONNECT_WITHIN: Duration = Duration::from_secs(2);
/// Lo que se espera a cada `tsuba-sesion` de otra versión (`otras_versiones`, `OtraVersion::cerrar`).
const OTHER_WITHIN: Duration = Duration::from_secs(1);
/// Cada cuánto se vuelve a probar el socket mientras `tsuba-sesion` arranca.
const RETRY_EVERY: Duration = Duration::from_millis(10);
/// Cuántos `tsuba-sesion` lanzados seguidos pueden salir con 0 sin que nadie conteste en el socket antes de dejar de
/// lanzar otro: uno que mira otra carpeta saldría con 0 cada vez, y relanzarlo cada `RETRY_EVERY` serían cientos.
const QUIET_LAUNCHES_MAX: usize = 3;
/// Los mensajes que esperan al escritor. Con la cola llena se tiran o se juntan los que se pueden perder
/// (`Outbox::push`); lo tecleado nunca se tira.
pub const QUEUE_MAX: usize = 1024;
/// Lo tecleado que se junta en un solo `Input` con la cola llena, a lo más.
const INPUT_MERGE_MAX: usize = 64 << 10;
/// Los eventos que junta un panel sin que la app los saque, en cuántos y en cuánto pesan; pasado eso el lector espera.
const EVENTS_MAX: usize = 4096;
const EVENT_BYTES_MAX: usize = 8 << 20;
/// El código de un panel que se dio por salido sin código: lo colgó `tsuba-sesion` o se cayó la conexión. Es el mismo
/// que da `Pane::exited` cuando no pudo recoger al proceso.
pub const EXIT_UNKNOWN: i32 = -1;

/// Por qué no hubo sesión.
#[derive(Debug)]
pub enum ConnectError {
    /// Ya hay otra app conectada.
    Busy(String),
    /// Nadie contesta en el socket y no hay `tsuba-sesion` que lanzar.
    NoBinary,
    /// Pasó `CONNECT_WITHIN` sin saludo.
    Timeout,
    Io(io::Error),
    /// Contestó un `tsuba-sesion` de otra versión del protocolo, con este pid.
    OtherVersion {
        pid: u32,
    },
}

impl fmt::Display for ConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConnectError::Busy(reason) => write!(f, "tsuba-sesion está ocupada: {reason}"),
            ConnectError::NoBinary => write!(f, "no encontré tsuba-sesion"),
            ConnectError::Timeout => write!(
                f,
                "tsuba-sesion no contestó en {} s",
                CONNECT_WITHIN.as_secs()
            ),
            ConnectError::Io(e) => write!(f, "tsuba-sesion: {e}"),
            ConnectError::OtherVersion { pid } => {
                write!(f, "tsuba-sesion {pid} es de otra versión del protocolo")
            }
        }
    }
}

impl std::error::Error for ConnectError {}

/// La conexión con `tsuba-sesion`. Al soltarse, el escritor manda lo que quedaba en la cola y cierra el socket: los
/// paneles siguen en el demonio (cerrar el socket es irse sin `Detach`).
pub struct Session {
    shared: Arc<Shared>,
}

/// Un panel que vive en `tsuba-sesion`: la misma forma que `tsuba_term::Pane`. Nada de lo que hace espera al socket.
/// Soltarlo no cierra el panel en el demonio: eso lo hace `close`. Así una app que sale (o se cae) no se lleva las
/// terminales.
pub struct RemotePane {
    pane: PaneN,
    mailbox: Arc<Mailbox>,
    shared: Arc<Shared>,
}

struct Shared {
    /// El buzón de cada panel que la app tiene. Lo que llega para un panel que no está aquí se ignora.
    panes: Mutex<HashMap<PaneN, Arc<Mailbox>>>,
    out: Mutex<Outbox>,
    /// Avisa al escritor que hay algo en la cola o que ya se cierra.
    out_ready: Condvar,
    /// Se cayó la conexión.
    lost: AtomicBool,
    /// La app se va (`detach` o se soltó la `Session`): lo que pase con el socket ya no se le avisa.
    closing: AtomicBool,
    wake: Waker,
}

/// Lo que llegó para un panel y la app todavía no saca.
struct Mailbox {
    inbox: Mutex<Inbox>,
    /// Avisa al lector que la app sacó los eventos o que ya no hace falta esperar.
    drained: Condvar,
}

#[derive(Default)]
struct Inbox {
    /// Todas las pantallas que llegaron, juntas.
    frame: Option<Frame>,
    events: Vec<Event>,
    /// Lo que pesan `events`, más o menos (`weight`).
    event_bytes: usize,
    /// Lo último que dijo `Where`.
    program: Option<String>,
    cwd: Option<PathBuf>,
    command: Option<Vec<String>>,
    /// `Where` cambió el programa en primer plano y la app no lo ha visto (`foreground_moved`).
    moved: bool,
    /// El panel salió; `Some(None)` sin código. Es final: lo que llegue después para él se ignora.
    exited: Option<Option<i32>>,
    /// `tsuba-sesion` no lo pudo abrir, y por qué.
    failed: Option<String>,
    /// La app lo cerró: el lector ya no lo espera.
    closed: bool,
    /// Salió porque se cayó la conexión (`lose`): la razón viaja con la salida, así la app nunca ve una sin la otra.
    lost: bool,
}

impl Inbox {
    /// Se cayó la conexión: si no había salido, sale ahora sin código.
    fn lose(&mut self) {
        if self.exited.is_none() {
            self.exited = Some(None);
            self.lost = true;
        }
    }
}

/// La cola del escritor.
#[derive(Default)]
struct Outbox {
    queue: VecDeque<ToSession>,
    /// Ya no se escribe nada más: lo que quedaba se manda y se cierra.
    closed: bool,
}

impl Session {
    /// Se conecta a `tsuba-sesion` en la carpeta `state`. Si nadie contesta, lanza `sesion_bin` y vuelve a probar
    /// hasta `CONNECT_WITHIN`, como dice docs/sesiones.md («Cómo lo lanza la app»): un lanzamiento puede salir con 0
    /// antes de que escuche *este* demonio (otro estaba arrancando o terminando), y una conexión que se cierra antes
    /// del `Welcome` (el demonio estaba terminando) se reintenta lanzándolo otra vez. Se lanza con `--estado state`,
    /// así uno de otra build usa esta carpeta (Ruling R38). Si `QUIET_LAUNCHES_MAX` lanzados seguidos salen con 0 y
    /// nadie contesta, ya no se lanza otro: solo se reintenta conectar hasta el plazo. Espera al socket: nunca en el
    /// hilo de la interfaz.
    pub fn connect(
        state: &Path,
        sesion_bin: &Path,
        wake: Waker,
    ) -> Result<(Session, Welcome), ConnectError> {
        let deadline = Instant::now() + CONNECT_WITHIN;
        let socket = socket_path(state);
        let mut launcher: Option<Child> = None;
        // Los lanzados seguidos que salieron con 0 sin que nadie conteste.
        let mut quiet = 0;
        let result = loop {
            let greeted = greet(&socket, deadline);
            // Alguien escuchaba (y estaba terminando): el próximo lanzado sí puede llegar a escuchar.
            if matches!(greeted, Greeted::Hung) {
                quiet = 0;
            }
            match greeted {
                Greeted::Welcome(stream, welcome) => {
                    break Session::start(stream, &welcome, wake)
                        .map(|s| (s, welcome))
                        .map_err(ConnectError::Io);
                }
                Greeted::Busy(reason) => break Err(ConnectError::Busy(reason)),
                Greeted::Other { pid, .. } => break Err(ConnectError::OtherVersion { pid }),
                Greeted::Failed(e) => break Err(ConnectError::Io(e)),
                Greeted::Timeout => break Err(ConnectError::Timeout),
                Greeted::Nobody | Greeted::Hung => {
                    // Se lanza otro solo si no hay uno arrancando; el que salió con error no va a escuchar.
                    let launch_again = match &mut launcher {
                        None => true,
                        Some(child) => match child.try_wait() {
                            Ok(Some(status)) if status.success() => {
                                if quiet < QUIET_LAUNCHES_MAX {
                                    quiet += 1;
                                }
                                quiet < QUIET_LAUNCHES_MAX
                            }
                            Ok(Some(status)) => {
                                break Err(ConnectError::Io(io::Error::other(format!(
                                    "tsuba-sesion no arrancó ({status}); lo que pasó está en {}",
                                    state.join("sesion.log").display()
                                ))));
                            }
                            Ok(None) => false,
                            Err(e) => break Err(ConnectError::Io(e)),
                        },
                    };
                    if launch_again {
                        match launch(sesion_bin, state) {
                            Ok(child) => launcher = Some(child),
                            Err(e) => break Err(e),
                        }
                    }
                }
            }
            let now = Instant::now();
            if now >= deadline {
                break Err(ConnectError::Timeout);
            }
            std::thread::sleep(RETRY_EVERY.min(deadline - now));
        };
        // El que se lanzó y no ha salido se espera en otro hilo: no queda como zombi.
        if let Some(mut child) = launcher
            && !matches!(child.try_wait(), Ok(Some(_)))
        {
            let _ = std::thread::Builder::new()
                .name("tsuba-sesion-lanzador".into())
                .spawn(move || child.wait());
        }
        result
    }

    /// Arranca el lector y el escritor. Los paneles del `Welcome` ya tienen buzón: lo que llega para ellos antes de
    /// que la app los adopte (los avisos guardados vienen justo detrás del saludo) no se pierde.
    fn start(stream: UnixStream, welcome: &Welcome, wake: Waker) -> io::Result<Session> {
        stream.set_read_timeout(None)?;
        stream.set_write_timeout(None)?;
        let panes = welcome
            .panes
            .iter()
            .map(|info| {
                let inbox = Inbox {
                    program: info.program.clone(),
                    cwd: info.cwd.clone(),
                    command: info.command.clone(),
                    exited: info.exited.map(Some),
                    ..Inbox::default()
                };
                (info.pane, Arc::new(Mailbox::new(inbox)))
            })
            .collect();
        let shared = Arc::new(Shared {
            panes: Mutex::new(panes),
            out: Mutex::new(Outbox::default()),
            out_ready: Condvar::new(),
            lost: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            wake,
        });
        let reader = stream.try_clone()?;
        let writer = stream;
        let to_read = shared.clone();
        std::thread::Builder::new()
            .name("tsuba-sesion-lector".into())
            .spawn(move || read(&to_read, reader))?;
        let to_write = shared.clone();
        std::thread::Builder::new()
            .name("tsuba-sesion-escritor".into())
            .spawn(move || write(&to_write, writer))?;
        Ok(Session { shared })
    }

    /// Abre un panel en `tsuba-sesion`. No espera: si no se pudo abrir, el panel da `failure` y `exited`.
    pub fn spawn(&self, spawn: Spawn) -> RemotePane {
        let inbox = Inbox {
            cwd: spawn.cwd.clone(),
            ..Inbox::default()
        };
        let pane = spawn.pane;
        let mailbox = Arc::new(Mailbox::new(inbox));
        {
            // Con el candado de los paneles, como `lose`: o este buzón ya está cuando `lose` los recorre, o aquí ya
            // se ve `lost`.
            let mut panes = self.shared.lock_panes();
            if self.lost() {
                let mut inbox = mailbox.lock();
                inbox.lose();
                inbox.failed = Some("se perdió la conexión con tsuba-sesion".into());
            }
            panes.insert(pane, mailbox.clone());
        }
        self.shared.push(ToSession::Spawn(spawn));
        RemotePane {
            pane,
            mailbox,
            shared: self.shared.clone(),
        }
    }

    /// Un panel que ya estaba en `tsuba-sesion` (uno del `Welcome`). Uno salido se adopta para cerrarlo (`close`).
    pub fn adopt(&self, info: &PaneInfo) -> RemotePane {
        let mailbox = {
            let mut panes = self.shared.lock_panes();
            let mailbox = panes
                .entry(info.pane)
                .or_insert_with(|| Arc::new(Mailbox::new(Inbox::default())))
                .clone();
            // Como en `spawn`: con el candado de los paneles.
            if self.lost() {
                mailbox.lock().lose();
            }
            mailbox
        };
        RemotePane {
            pane: info.pane,
            mailbox,
            shared: self.shared.clone(),
        }
    }

    /// Los colores por omisión de todos los paneles abiertos en `tsuba-sesion`, adoptados o no. No espera. Lo que se
    /// mande después a un panel lo encuentra ya con ellos.
    pub fn set_palette(&self, palette: Palette) {
        self.shared.push(ToSession::SetPalette { palette });
    }

    /// La app se va y deja todo corriendo. Después ya no se manda nada.
    pub fn detach(&self) {
        self.shared.closing.store(true, Ordering::Release);
        self.shared.push(ToSession::Detach);
        self.shared.close_out();
    }

    /// Cuelga todos los paneles; cada uno vuelve con su `Exited`.
    pub fn kill_all(&self) {
        self.shared.push(ToSession::KillAll);
    }

    /// Se cayó la conexión: los paneles ya se dieron por salidos.
    pub fn lost(&self) -> bool {
        self.shared.lost.load(Ordering::Acquire)
    }

    /// Lo que el cliente tiene guardado sin que la app lo saque: pantallas, eventos y la cola del escritor, en bytes
    /// aproximados.
    #[cfg(test)]
    fn queued_bytes(&self) -> usize {
        let panes: usize = self
            .shared
            .lock_panes()
            .values()
            .map(|m| {
                let inbox = m.lock();
                inbox.frame.as_ref().map_or(0, frame_bytes) + inbox.event_bytes
            })
            .sum();
        let out: usize = self.shared.lock_out().queue.iter().map(message_bytes).sum();
        panes + out
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::Release);
        self.shared.close_out();
        // Un lector que espera a que la app saque eventos ya no tiene por qué. Con el candado del buzón un momento:
        // `until_room` revisa `closing` con él tomado, así el aviso no puede caer entre esa revisión y su espera.
        for mailbox in self.shared.lock_panes().values() {
            drop(mailbox.lock());
            mailbox.drained.notify_all();
        }
    }
}

impl RemotePane {
    pub fn send(&self, cmd: Cmd) {
        self.shared.push(ToSession::Cmd {
            pane: self.pane,
            cmd,
        });
    }

    /// Todas las pantallas que llegaron, juntas en una; `None` si no hay.
    pub fn try_frame(&self) -> Option<Frame> {
        self.mailbox.lock().frame.take()
    }

    /// Los eventos que llegaron desde la llamada anterior, en orden.
    pub fn try_events(&self) -> Vec<Event> {
        let events = {
            let mut inbox = self.mailbox.lock();
            inbox.event_bytes = 0;
            std::mem::take(&mut inbox.events)
        };
        self.mailbox.drained.notify_all();
        events
    }

    /// El código de salida, una vez que el panel salió: el de su programa, o `EXIT_UNKNOWN` si no lo hay (lo colgó
    /// `tsuba-sesion`, no se pudo abrir o se cayó la conexión).
    pub fn exited(&self) -> Option<i32> {
        self.mailbox
            .lock()
            .exited
            .map(|code| code.unwrap_or(EXIT_UNKNOWN))
    }

    /// El programa en primer plano si no es la shell, según el último `Where`.
    pub fn busy(&self) -> Option<String> {
        self.mailbox.lock().program.clone()
    }

    /// La carpeta de la shell según el último `Where`.
    pub fn process_cwd(&self) -> Option<PathBuf> {
        self.mailbox.lock().cwd.clone()
    }

    /// La línea de comando del programa en primer plano según el último `Where`; `None` con la shell o si
    /// `tsuba-sesion` no la mandó.
    pub fn command(&self) -> Option<Vec<String>> {
        self.mailbox.lock().command.clone()
    }

    /// Si `Where` cambió el programa en primer plano desde la última vez que se preguntó.
    pub fn foreground_moved(&self) -> bool {
        std::mem::take(&mut self.mailbox.lock().moved)
    }

    /// Por qué `tsuba-sesion` no pudo abrirlo, si no pudo.
    pub fn failure(&self) -> Option<String> {
        self.mailbox.lock().failed.clone()
    }

    /// Salió porque se cayó la conexión con `tsuba-sesion`. Se lee junto con `exited`: un panel que da esto ya salió.
    pub fn lost(&self) -> bool {
        self.mailbox.lock().lost
    }

    /// Cierra el panel en `tsuba-sesion` y cuelga su programa. También es como la app dice que ya vio su `Exited`.
    pub fn close(&self) {
        self.shared.lock_panes().remove(&self.pane);
        self.mailbox.lock().closed = true;
        self.mailbox.drained.notify_all();
        self.shared.push(ToSession::Close { pane: self.pane });
    }
}

impl Shared {
    fn lock_panes(&self) -> MutexGuard<'_, HashMap<PaneN, Arc<Mailbox>>> {
        self.panes.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_out(&self) -> MutexGuard<'_, Outbox> {
        self.out.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A la cola del escritor. Nunca espera.
    fn push(&self, msg: ToSession) {
        if self.lock_out().push(msg) {
            self.out_ready.notify_one();
        }
    }

    fn close_out(&self) {
        self.lock_out().closed = true;
        self.out_ready.notify_all();
    }

    fn closing(&self) -> bool {
        self.closing.load(Ordering::Acquire)
    }

    /// Se cayó la conexión: cada panel se da por salido y se avisa a la app. Si la app ya se iba, no hace falta.
    ///
    /// Todo con el candado de los paneles, y `lost` al final: quien ve `lost` ya ve salido cada buzón, y `spawn` y
    /// `adopt` (que revisan `lost` con el mismo candado) no dejan uno nuevo sin salir.
    fn lose(&self) {
        self.close_out();
        if self.closing() {
            return;
        }
        {
            let panes = self.lock_panes();
            for mailbox in panes.values() {
                mailbox.lock().lose();
                mailbox.drained.notify_all();
            }
            self.lost.store(true, Ordering::Release);
        }
        (self.wake)();
    }
}

impl Mailbox {
    fn new(inbox: Inbox) -> Mailbox {
        Mailbox {
            inbox: Mutex::new(inbox),
            drained: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inbox> {
        self.inbox.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Deja lo que llegó. Lo que llega después de `Exited` se ignora: el panel ya salió.
    fn deliver(&self, msg: FromSession) {
        let mut inbox = self.lock();
        if inbox.exited.is_some() {
            return;
        }
        match msg {
            FromSession::Frame { frame, .. } => match &mut inbox.frame {
                Some(acc) => acc.merge(frame),
                None => inbox.frame = Some(frame),
            },
            FromSession::Events { events, .. } => {
                inbox.event_bytes += events.iter().map(weight).sum::<usize>();
                inbox.events.extend(events);
            }
            FromSession::Where {
                program,
                cwd,
                command,
                ..
            } => {
                if program != inbox.program {
                    inbox.moved = true;
                }
                inbox.program = program;
                inbox.cwd = cwd;
                inbox.command = command;
            }
            FromSession::Exited { code, .. } => inbox.exited = Some(code),
            FromSession::SpawnFailed { why, .. } => {
                inbox.failed = Some(why);
                inbox.exited = Some(None);
            }
            FromSession::Welcome(_) | FromSession::Busy { .. } => {}
        }
    }

    /// Espera a que la app saque los eventos si ya son demasiados, o a que esperar ya no sirva.
    fn until_room(&self, shared: &Shared) {
        let mut inbox = self.lock();
        while (inbox.events.len() >= EVENTS_MAX || inbox.event_bytes >= EVENT_BYTES_MAX)
            && !inbox.closed
            && !shared.closing()
        {
            inbox = self.drained.wait(inbox).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl Outbox {
    /// Pone `msg` en la cola; `false` si no hay nada nuevo que escribir. Con la cola llena (`QUEUE_MAX`):
    ///
    /// - el movimiento del ratón, la rueda y mover el historial se tiran: el siguiente los repone;
    /// - un `Resize` reemplaza al que ya esperaba para el mismo panel, en su lugar;
    /// - lo tecleado (`Input`) se junta con el `Input` del mismo panel que esté al final de la cola;
    /// - todo lo demás (teclas, pegados, clics, abrir y cerrar paneles…) entra aunque pase del tope: nunca se tira lo
    ///   que la persona hizo. Ese exceso lo marca lo que una persona alcanza a hacer, no lo que escribe un programa.
    fn push(&mut self, msg: ToSession) -> bool {
        if self.closed {
            return false;
        }
        if self.queue.len() >= QUEUE_MAX {
            match &msg {
                ToSession::Cmd {
                    cmd: Cmd::Wheel(_) | Cmd::Scroll(_),
                    ..
                } => return false,
                ToSession::Cmd {
                    cmd: Cmd::Mouse(m), ..
                } if m.action == MouseAction::Motion => return false,
                ToSession::Cmd {
                    pane,
                    cmd: Cmd::Resize(size),
                } => {
                    let queued = self.queue.iter_mut().rev().find_map(|m| match m {
                        ToSession::Cmd {
                            pane: p,
                            cmd: Cmd::Resize(old),
                        } if p == pane => Some(old),
                        _ => None,
                    });
                    if let Some(old) = queued {
                        *old = *size;
                        return false;
                    }
                }
                ToSession::Cmd {
                    pane,
                    cmd: Cmd::Input(bytes),
                } => {
                    if let Some(ToSession::Cmd {
                        pane: p,
                        cmd: Cmd::Input(tail),
                    }) = self.queue.back_mut()
                        && p == pane
                        && tail.len() + bytes.len() <= INPUT_MERGE_MAX
                    {
                        tail.extend_from_slice(bytes);
                        return false;
                    }
                }
                _ => {}
            }
        }
        self.queue.push_back(msg);
        true
    }
}

/// El hilo lector: reparte cada mensaje en el buzón de su panel y despierta a la app. Un mensaje que no se entiende
/// se descarta; un error de lectura cierra la conexión.
fn read(shared: &Shared, mut conn: UnixStream) {
    loop {
        let msg = match read_msg::<FromSession>(&mut conn) {
            Ok(msg) => msg,
            Err(Bad::Malformed(why)) => {
                eprintln!("tsuba: un mensaje de tsuba-sesion que no se entiende: {why}");
                continue;
            }
            Err(Bad::Version(v)) => {
                eprintln!("tsuba: un saludo de tsuba-sesion de la versión {v}");
                continue;
            }
            Err(Bad::TooLong(n)) => {
                eprintln!("tsuba: tsuba-sesion mandó un mensaje de {n} bytes; cierro la conexión");
                break;
            }
            Err(Bad::Io(e)) => {
                if e.kind() != io::ErrorKind::UnexpectedEof && !shared.closing() {
                    eprintln!("tsuba: se cortó la conexión con tsuba-sesion: {e}");
                }
                break;
            }
        };
        let pane = match &msg {
            FromSession::Frame { pane, .. }
            | FromSession::Events { pane, .. }
            | FromSession::Where { pane, .. }
            | FromSession::Exited { pane, .. }
            | FromSession::SpawnFailed { pane, .. } => *pane,
            FromSession::Welcome(_) | FromSession::Busy { .. } => continue,
        };
        let Some(mailbox) = shared.lock_panes().get(&pane).cloned() else {
            continue;
        };
        mailbox.deliver(msg);
        (shared.wake)();
        mailbox.until_room(shared);
    }
    let _ = conn.shutdown(Shutdown::Both);
    shared.lose();
}

/// El hilo escritor: escribe la cola en orden. Cuando se cierra, manda lo que quedaba y cierra el socket. Un mensaje
/// que no cabe (un pegado de más de `MAX_MSG`) se descarta; cualquier otro error es que la conexión se cayó, y el
/// lector lo nota.
fn write(shared: &Shared, mut conn: UnixStream) {
    loop {
        let msg = {
            let mut out = shared.lock_out();
            loop {
                if let Some(msg) = out.queue.pop_front() {
                    break Some(msg);
                }
                if out.closed {
                    break None;
                }
                out = shared
                    .out_ready
                    .wait(out)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(msg) = msg else { break };
        match write_msg(&mut conn, &msg) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => {
                eprintln!("tsuba: no le mando a tsuba-sesion un mensaje que no cabe: {e}");
            }
            Err(_) => break,
        }
    }
    let _ = conn.shutdown(Shutdown::Both);
    shared.close_out();
}

/// Lo que contestó `tsuba-sesion` (o no) al `Hello`.
enum Greeted {
    Welcome(UnixStream, Welcome),
    Busy(String),
    /// Un `tsuba-sesion` de otra versión, con lo que dicen las claves de su `Welcome` que no cambian.
    Other {
        version: u32,
        pid: u32,
        panes: usize,
    },
    /// Nadie escucha en el socket.
    Nobody,
    /// Alguien escuchaba, pero la conexión se cerró antes del `Welcome` (el demonio estaba terminando).
    Hung,
    Timeout,
    Failed(io::Error),
}

/// Se conecta y saluda, con plazo hasta `deadline`.
fn greet(socket: &Path, deadline: Instant) -> Greeted {
    let stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Greeted::Nobody;
        }
        Err(e) => return Greeted::Failed(e),
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Greeted::Timeout;
    }
    if let Err(e) = stream
        .set_read_timeout(Some(left))
        .and_then(|()| stream.set_write_timeout(Some(left)))
    {
        return Greeted::Failed(e);
    }
    let hello = ToSession::Hello {
        version: SESSION_VERSION,
    };
    if write_msg(&mut &stream, &hello).is_err() {
        return Greeted::Hung;
    }
    match read_msg::<Answer>(&mut &stream) {
        Ok(Answer::Welcome(welcome)) => Greeted::Welcome(stream, welcome),
        Ok(Answer::Busy(reason)) => Greeted::Busy(reason),
        Ok(Answer::Other {
            version,
            pid,
            panes,
        }) => Greeted::Other {
            version,
            pid,
            panes,
        },
        Err(Bad::Io(e))
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
            ) =>
        {
            Greeted::Timeout
        }
        Err(Bad::Io(_)) => Greeted::Hung,
        Err(Bad::Malformed(why)) => Greeted::Failed(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("un saludo que no se entiende: {why}"),
        )),
        Err(Bad::TooLong(n)) => Greeted::Failed(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("un saludo de {n} bytes"),
        )),
        Err(Bad::Version(v)) => Greeted::Failed(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("un saludo de la versión {v}"),
        )),
    }
}

/// La respuesta al `Hello`. Un `Welcome` de otra versión se lee solo por las claves que no cambian
/// (docs/sesiones.md, «Si las versiones no coinciden»).
#[derive(Debug, PartialEq)]
enum Answer {
    Welcome(Welcome),
    Busy(String),
    Other {
        version: u32,
        pid: u32,
        panes: usize,
    },
}

/// Las claves de un `Welcome` que no cambian entre versiones.
#[derive(Deserialize)]
struct Lasting {
    version: u32,
    sesion_pid: u32,
    panes: Vec<serde::de::IgnoredAny>,
}

impl Wire for Answer {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Answer::Welcome(w) => FromSession::Welcome(w.clone()).encode(out),
            Answer::Busy(reason) => FromSession::Busy {
                reason: reason.clone(),
            }
            .encode(out),
            Answer::Other {
                version,
                pid,
                panes,
            } => {
                out.push(WELCOME);
                let body = serde_json::json!({
                    "version": version,
                    "sesion_pid": pid,
                    "panes": vec![serde_json::json!({}); *panes],
                });
                serde_json::to_writer(out, &body).expect("un JSON de números siempre se escribe");
            }
        }
    }

    fn decode(b: &[u8]) -> Result<Answer, Bad> {
        match FromSession::decode(b) {
            Ok(FromSession::Welcome(w)) => Ok(Answer::Welcome(w)),
            Ok(FromSession::Busy { reason }) => Ok(Answer::Busy(reason)),
            Ok(_) => Err(Bad::Malformed("en vez del saludo llegó otra cosa".into())),
            Err(Bad::Version(_)) => {
                let lasting: Lasting =
                    serde_json::from_slice(&b[1..]).map_err(|e| Bad::Malformed(e.to_string()))?;
                Ok(Answer::Other {
                    version: lasting.version,
                    pid: lasting.sesion_pid,
                    panes: lasting.panes.len(),
                })
            }
            Err(e) => Err(e),
        }
    }
}

/// Un `tsuba-sesion` de otra versión del protocolo que sigue corriendo: su versión, su pid y cuántas terminales
/// tiene. Las terminales son los elementos de `panes` de su `Welcome`, la única clave de los paneles que no cambia entre
/// versiones; a otra versión solo le cuenta las vivas (Ruling R40).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OtraVersion {
    pub version: u32,
    pub pid: u32,
    pub terminales: usize,
}

impl OtraVersion {
    /// «Cerrarlas y empezar»: `SIGTERM` a este `tsuba-sesion`, que cuelga sus terminales y termina (docs/sesiones.md,
    /// «Fin»). Antes le vuelve a preguntar su pid por su socket: si ya contesta otro, o nadie, no le manda nada a
    /// nadie. Espera al socket hasta `OTHER_WITHIN`: nunca en el hilo de la interfaz.
    pub fn cerrar(&self, state: &Path) -> io::Result<()> {
        let still = matches!(
            greet(&socket_of(state, self.version), Instant::now() + OTHER_WITHIN),
            Greeted::Other { version, pid, .. } if version == self.version && pid == self.pid
        );
        let Some(pid) = target(self.pid).filter(|_| still && self.pid != std::process::id()) else {
            return Err(io::Error::other(format!(
                "el tsuba-sesion de la versión {} ya no es el {}",
                self.version, self.pid
            )));
        };
        if unsafe { libc::kill(pid, libc::SIGTERM) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

/// Los `tsuba-sesion` de otras versiones del protocolo que contestan en su socket de `state` (`sesion-v<N>.sock`), de
/// la versión más vieja a la más nueva. A cada uno se le manda el `Hello` de esta versión, y contesta con su `Welcome`
/// y cierra sin tomarlo por su app (docs/sesiones.md, «Si las versiones no coinciden»); hasta `OTHER_WITHIN` por
/// socket. Uno cuyo pid no es el de su archivo no se cuenta. Lo que dejó uno que ya no corre se borra (`clean`); lo
/// de esta versión es de su demonio y no se toca. Lee el disco y espera a los sockets: nunca en el hilo de la
/// interfaz.
pub fn otras_versiones(state: &Path) -> Vec<OtraVersion> {
    let Ok(entries) = std::fs::read_dir(state) else {
        return Vec::new();
    };
    let versions: BTreeSet<u32> = entries
        .flatten()
        .filter_map(|e| version_of(&e.file_name()))
        .filter(|&v| v != SESSION_VERSION)
        .collect();
    versions.into_iter().filter_map(|v| ask(state, v)).collect()
}

/// La versión de `sesion-v<N>.sock` o `sesion-v<N>.pid`.
fn version_of(name: &OsStr) -> Option<u32> {
    let rest = name.to_str()?.strip_prefix("sesion-v")?;
    let n = rest
        .strip_suffix(".sock")
        .or_else(|| rest.strip_suffix(".pid"))?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// Le pregunta al `tsuba-sesion` de la versión `version`. `None` si contesta otra cosa (una app de esa versión ya lo
/// tiene, `Busy`), si su pid no cuadra con su archivo o si nadie contesta; entonces se limpia lo que dejó.
fn ask(state: &Path, version: u32) -> Option<OtraVersion> {
    match greet(&socket_of(state, version), Instant::now() + OTHER_WITHIN) {
        Greeted::Other {
            version: said,
            pid,
            panes,
        } if said == version => {
            let file = read_pid(&pid_of(state, version));
            if target(pid).is_none() || file.is_some_and(|f| f != pid) {
                eprintln!(
                    "tsuba: el tsuba-sesion de la versión {version} dice ser el {pid} y su archivo dice {file:?}"
                );
                return None;
            }
            Some(OtraVersion {
                version,
                pid,
                terminales: panes,
            })
        }
        Greeted::Nobody => {
            clean(state, version);
            None
        }
        _ => None,
    }
}

/// Borra lo que dejó un `tsuba-sesion` de la versión `version` en el que nadie escucha: su socket, y su pid si ese
/// proceso ya no existe. Uno que arranca o termina tiene el candado de su pid (`flock`, como el de esta versión) y
/// quizá todavía no escucha: entonces no se toca nada.
fn clean(state: &Path, version: u32) {
    let pid_file = pid_of(state, version);
    let held = match File::open(&pid_file) {
        Ok(file) => {
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                return;
            }
            Some(file)
        }
        Err(_) => None,
    };
    let _ = std::fs::remove_file(socket_of(state, version));
    if read_pid(&pid_file).is_some_and(|pid| !alive(pid)) {
        let _ = std::fs::remove_file(&pid_file);
    }
    drop(held);
}

fn read_pid(file: &Path) -> Option<u32> {
    std::fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// Un pid al que se le puede mandar una señal sin que signifique otra cosa: ni 0 ni negativo (un grupo o todos), ni
/// el 1.
fn target(pid: u32) -> Option<libc::pid_t> {
    libc::pid_t::try_from(pid).ok().filter(|&p| p > 1)
}

/// El proceso `pid` existe, aunque no sea nuestro.
fn alive(pid: u32) -> bool {
    let Some(pid) = libc::pid_t::try_from(pid).ok().filter(|&p| p > 0) else {
        return false;
    };
    let r = unsafe { libc::kill(pid, 0) };
    r == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Lanza `tsuba-sesion` en la carpeta `state` sin esperarlo. Su stderr es el de la app: si no arranca, lo dice ahí.
fn launch(bin: &Path, state: &Path) -> Result<Child, ConnectError> {
    Command::new(bin)
        .arg("--estado")
        .arg(state)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied => ConnectError::NoBinary,
            _ => ConnectError::Io(e),
        })
}

/// Lo que pesa un evento en memoria, más o menos: lo que basta para acotar lo que se junta.
fn weight(event: &Event) -> usize {
    let text = match event {
        Event::Title(s)
        | Event::Clipboard(s)
        | Event::Copied(s)
        | Event::PasteRejected(s)
        | Event::ProgramStatusClear { id: s } => s.len(),
        Event::Pwd(p) => p.as_os_str().len(),
        Event::ProgramStatus {
            id,
            app,
            title,
            message,
            ..
        } => id.len() + app.len() + title.len() + message.len(),
        Event::Notify { title, body } => title.len() + body.len(),
        Event::Bell | Event::CommandEnd { .. } => 0,
    };
    std::mem::size_of::<Event>() + text
}

#[cfg(test)]
fn frame_bytes(frame: &Frame) -> usize {
    use tsuba_term::Cell;
    frame
        .rows
        .iter()
        .map(|(_, row)| {
            std::mem::size_of::<(u16, Arc<[Cell]>)>()
                + row
                    .iter()
                    .map(|c| std::mem::size_of::<Cell>() + c.text.len())
                    .sum::<usize>()
        })
        .sum()
}

#[cfg(test)]
fn message_bytes(msg: &ToSession) -> usize {
    let mut out = Vec::new();
    msg.encode(&mut out);
    out.len()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread::JoinHandle;

    use tsuba_term::{
        CommandSpec, GridSize, HUESO, MouseInput, Pane, PaneConfig, Scroll, WheelInput,
    };

    use std::os::fd::AsRawFd;

    use super::*;
    use crate::{Server, pid_path};

    const LIMIT: Duration = Duration::from_secs(10);

    /// Una carpeta corta en `/tmp`: la ruta de un socket Unix no pasa de ~104 bytes en macOS.
    fn short_dir() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = PathBuf::from(format!("/tmp/tsc-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Un `Waker` que cuenta en un canal.
    fn waker() -> (Waker, Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        let wake: Waker = Arc::new(move || {
            let _ = tx.send(());
        });
        (wake, rx)
    }

    /// Un `Server` en este proceso que atiende una conexión en el socket de una carpeta propia. Al soltarse cierra
    /// la conexión y espera a que el servidor la suelte: sus paneles mueren con él.
    struct Fixture {
        dir: PathBuf,
        conn: Arc<Mutex<Option<UnixStream>>>,
        serving: Option<JoinHandle<()>>,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = short_dir();
            let listener = UnixListener::bind(socket_path(&dir)).unwrap();
            let conn = Arc::new(Mutex::new(None));
            let keep = conn.clone();
            let serving = std::thread::spawn(move || {
                let server = Server::new();
                let (c, _) = listener.accept().unwrap();
                *keep.lock().unwrap() = Some(c.try_clone().unwrap());
                let _ = server.serve(c);
            });
            Fixture {
                dir,
                conn,
                serving: Some(serving),
            }
        }

        fn connect(&self) -> (Session, Welcome, Receiver<()>) {
            let (wake, wakes) = waker();
            let (s, w) = Session::connect(&self.dir, Path::new("/no/hay/tsuba-sesion"), wake)
                .expect("se conecta al servidor de la prueba");
            (s, w, wakes)
        }

        /// Como si `tsuba-sesion` muriera: la conexión se corta.
        fn kill(&self) {
            if let Some(c) = self.conn.lock().unwrap().as_ref() {
                let _ = c.shutdown(Shutdown::Both);
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.kill();
            if let Some(serving) = self.serving.take() {
                let _ = serving.join();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn size(cols: u16, rows: u16) -> GridSize {
        GridSize {
            cols,
            rows,
            cell_w: 9,
            cell_h: 18,
        }
    }

    fn sh(pane: PaneN, script: &str) -> Spawn {
        Spawn {
            pane,
            size: size(40, 6),
            palette: HUESO,
            cwd: None,
            program: Some(("sh".into(), vec!["-c".into(), script.into()])),
            env: Vec::new(),
        }
    }

    fn local(script: &str) -> Pane {
        let config = PaneConfig {
            size: size(40, 6),
            palette: HUESO,
            cwd: None,
            command: Some(CommandSpec {
                program: "sh".into(),
                args: vec!["-c".into(), script.into()],
            }),
            pane_id: "prueba".into(),
            env: Vec::new(),
        };
        Pane::spawn(config, Arc::new(|| {})).unwrap()
    }

    /// Lo que la prueba usa de un panel, local o remoto.
    trait Panel {
        fn send(&self, cmd: Cmd);
        fn try_frame(&self) -> Option<Frame>;
        fn try_events(&self) -> Vec<Event>;
        fn exited(&self) -> Option<i32>;
    }

    impl Panel for Pane {
        fn send(&self, cmd: Cmd) {
            Pane::send(self, cmd);
        }
        fn try_frame(&self) -> Option<Frame> {
            Pane::try_frame(self)
        }
        fn try_events(&self) -> Vec<Event> {
            Pane::try_events(self)
        }
        fn exited(&self) -> Option<i32> {
            Pane::exited(self)
        }
    }

    impl Panel for RemotePane {
        fn send(&self, cmd: Cmd) {
            RemotePane::send(self, cmd);
        }
        fn try_frame(&self) -> Option<Frame> {
            RemotePane::try_frame(self)
        }
        fn try_events(&self) -> Vec<Event> {
            RemotePane::try_events(self)
        }
        fn exited(&self) -> Option<i32> {
            RemotePane::exited(self)
        }
    }

    /// Lo que se ve de un panel: su pantalla, fila por fila, y los eventos que dio.
    #[derive(Default)]
    struct Seen {
        rows: BTreeMap<u16, String>,
        cols: usize,
        events: Vec<Event>,
    }

    impl Seen {
        fn take(&mut self, p: &dyn Panel) {
            if let Some(f) = p.try_frame() {
                if f.full {
                    self.rows.clear();
                }
                for (y, row) in f.rows {
                    self.cols = row.len();
                    let text: String = row.iter().map(|c| c.text.as_str()).collect();
                    self.rows.insert(y, text.trim_end().to_string());
                }
            }
            self.events.extend(p.try_events());
        }

        /// Saca lo que llegue hasta que `ok` se cumpla.
        fn until(&mut self, p: &dyn Panel, what: &str, mut ok: impl FnMut(&Seen) -> bool) {
            let end = Instant::now() + LIMIT;
            loop {
                self.take(p);
                if ok(self) {
                    return;
                }
                assert!(Instant::now() < end, "nunca pasó: {what}");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    const SCRIPT: &str = r#"printf '\033]2;guion\007'; read a; echo "eco $a"; read b; exit 2"#;

    /// El guion de la prueba: título, eco, `Resize`, copiar y salir con 2. Da la pantalla al final, los eventos y
    /// el código de salida.
    fn run(p: &dyn Panel) -> (Vec<String>, Vec<Event>, i32) {
        let mut seen = Seen::default();
        p.send(Cmd::Activate);
        seen.until(p, "el título", |s| {
            s.events.contains(&Event::Title("guion".into()))
        });
        p.send(Cmd::Input(b"hola\r".to_vec()));
        seen.until(p, "el eco", |s| s.rows.values().any(|r| r == "eco hola"));
        p.send(Cmd::Resize(size(30, 5)));
        seen.until(p, "el tamaño nuevo", |s| s.cols == 30);
        p.send(Cmd::SelectAll);
        p.send(Cmd::Copy);
        seen.until(p, "lo copiado", |s| {
            s.events.iter().any(|e| matches!(e, Event::Copied(_)))
        });
        p.send(Cmd::Input(b"x\r".to_vec()));
        let end = Instant::now() + LIMIT;
        let code = loop {
            seen.take(p);
            if let Some(code) = p.exited() {
                break code;
            }
            assert!(Instant::now() < end, "no salió");
            std::thread::sleep(Duration::from_millis(2));
        };
        seen.take(p);
        let rows = seen
            .rows
            .into_iter()
            .filter(|(y, _)| *y < 5)
            .map(|(_, r)| r);
        (rows.collect(), seen.events, code)
    }

    #[test]
    fn a_remote_pane_behaves_like_a_local_one() {
        let want = run(&local(SCRIPT));
        let t = Fixture::new();
        let (s, w, _wakes) = t.connect();
        assert!(w.panes.is_empty());
        let got = run(&s.spawn(sh(1, SCRIPT)));
        assert_eq!(got, want);
        assert_eq!(got.2, 2);
        assert!(got.0.iter().any(|r| r == "eco hola"), "{:?}", got.0);
    }

    /// 50 MB de `yes`. El `cat` del final escribe en bloques: `head` hacia una terminal escribe línea por línea, 25
    /// millones de `write` de dos bytes que miden al sistema y no al cliente.
    #[test]
    fn a_flood_never_blocks_the_ui() {
        let t = Fixture::new();
        let (s, _, wakes) = t.connect();
        let p = s.spawn(Spawn {
            size: size(80, 24),
            ..sh(1, "yes | head -c 50000000 | cat")
        });
        p.send(Cmd::Activate);
        let mut calls = Vec::new();
        let (mut peak, mut frames) = (0, 0);
        let mut stalled = false;
        let end = Instant::now() + Duration::from_secs(300);
        let code = loop {
            if let Some(code) = p.exited() {
                break code;
            }
            assert!(Instant::now() < end, "el diluvio nunca terminó");
            let _ = wakes.recv_timeout(Duration::from_millis(20));
            // Una vez, la interfaz se tarda en dibujar: lo que llega mientras tanto se junta sin crecer.
            if frames == 20 && !stalled {
                stalled = true;
                std::thread::sleep(Duration::from_millis(300));
            }
            // Lo que se juntó desde la vez anterior, antes de sacarlo.
            peak = peak.max(s.queued_bytes());
            let at = Instant::now();
            let frame = p.try_frame();
            calls.push(at.elapsed());
            frames += usize::from(frame.is_some());
            drop(frame);
            let at = Instant::now();
            let events = p.try_events();
            calls.push(at.elapsed());
            drop(events);
        };
        assert_eq!(code, 0);
        assert!(frames > 20, "llegaron {frames} pantallas");
        calls.sort();
        let p99 = calls[calls.len() * 99 / 100];
        let max = *calls.last().unwrap();
        eprintln!(
            "diluvio: {} llamadas, p99 {p99:?}, máx {max:?}, {frames} pantallas, lo guardado llegó a {peak} bytes",
            calls.len()
        );
        assert!(p99 < Duration::from_millis(2), "p99 {p99:?}");
        assert!(max < Duration::from_millis(50), "máx {max:?}");
        assert!(peak <= 64 << 20, "lo guardado llegó a {peak} bytes");
    }

    /// Un `tsuba-sesion` de mentira: saluda con `welcome` y luego escribe lo que la prueba le pase. Nunca lee nada
    /// después del `Hello`.
    fn fake(dir: &Path, welcome: Welcome) -> (Sender<FromSession>, JoinHandle<()>) {
        let listener = UnixListener::bind(socket_path(dir)).unwrap();
        let (tx, rx) = mpsc::channel::<FromSession>();
        let serving = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let _: ToSession = read_msg(&mut c).unwrap();
            write_msg(&mut c, &FromSession::Welcome(welcome)).unwrap();
            for m in rx {
                write_msg(&mut c, &m).unwrap();
            }
            let _ = c.shutdown(Shutdown::Both);
        });
        (tx, serving)
    }

    fn info(pane: PaneN) -> PaneInfo {
        PaneInfo {
            pane,
            title: None,
            pwd: None,
            program: None,
            cwd: None,
            command: None,
            exited: None,
            news: false,
            status: Vec::new(),
        }
    }

    fn welcome(panes: Vec<PaneInfo>) -> Welcome {
        Welcome {
            version: SESSION_VERSION,
            sesion_pid: 4127,
            away_secs: 0,
            panes,
            next_pane: 0,
        }
    }

    fn eventually(mut ok: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + LIMIT;
        while !ok() {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }

    #[test]
    fn busy_comes_from_where() {
        let dir = short_dir();
        // El `Welcome` ya trae la línea de comando del panel.
        let mut first = info(1);
        first.command = Some(vec!["sh".into()]);
        let (tx, serving) = fake(&dir, welcome(vec![first.clone()]));
        let (wake, _wakes) = waker();
        let (s, _) = Session::connect(&dir, Path::new("/no/hay"), wake).unwrap();
        let p = s.adopt(&first);
        assert_eq!(p.busy(), None);
        assert_eq!(p.command(), first.command);
        let nvim = Some(vec!["nvim".to_owned(), "lib.rs".to_owned()]);
        tx.send(FromSession::Where {
            pane: 1,
            program: Some("nvim".into()),
            cwd: Some("/x/tsuba".into()),
            command: nvim.clone(),
        })
        .unwrap();
        assert!(eventually(|| p.busy().is_some()));
        // El demonio de mentira no lee nada: lo que se pregunta no toca el socket.
        let at = Instant::now();
        assert_eq!(p.busy().as_deref(), Some("nvim"));
        assert_eq!(p.process_cwd(), Some(PathBuf::from("/x/tsuba")));
        assert_eq!(p.command(), nvim);
        assert!(at.elapsed() < Duration::from_millis(50));
        // El programa cambió una vez.
        assert!(p.foreground_moved());
        assert!(!p.foreground_moved());
        // Otra carpeta con el mismo programa no es un cambio de primer plano.
        tx.send(FromSession::Where {
            pane: 1,
            program: Some("nvim".into()),
            cwd: Some("/x".into()),
            command: nvim.clone(),
        })
        .unwrap();
        assert!(eventually(|| p.process_cwd() == Some(PathBuf::from("/x"))));
        assert!(!p.foreground_moved());
        drop(tx);
        serving.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_exit_is_final() {
        // Lo que llega para un panel después de su `Exited`, o para uno que la app no tiene, se ignora.
        let dir = short_dir();
        let (tx, serving) = fake(&dir, welcome(vec![info(1), info(2)]));
        let (wake, _wakes) = waker();
        let (s, _) = Session::connect(&dir, Path::new("/no/hay"), wake).unwrap();
        let (one, two) = (s.adopt(&info(1)), s.adopt(&info(2)));
        let script = [
            FromSession::Exited {
                pane: 1,
                code: Some(0),
            },
            FromSession::Where {
                pane: 1,
                program: Some("vim".into()),
                cwd: None,
                command: None,
            },
            FromSession::Events {
                pane: 1,
                events: vec![Event::Bell],
            },
            FromSession::Exited {
                pane: 1,
                code: Some(5),
            },
            FromSession::Where {
                pane: 9,
                program: Some("nadie".into()),
                cwd: None,
                command: None,
            },
            // La señal de que todo lo anterior ya se leyó.
            FromSession::Where {
                pane: 2,
                program: Some("fin".into()),
                cwd: None,
                command: None,
            },
        ];
        for m in script {
            tx.send(m).unwrap();
        }
        assert!(eventually(|| two.busy().is_some()));
        assert_eq!(one.exited(), Some(0));
        assert_eq!(one.busy(), None);
        assert!(one.try_events().is_empty());
        assert!(one.try_frame().is_none());
        drop(tx);
        serving.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cuántos eventos guarda el buzón de `p` sin que la app los saque.
    fn held(p: &RemotePane) -> usize {
        p.mailbox.lock().events.len()
    }

    #[test]
    fn too_many_events_hold_the_reader_until_the_app_takes_them() {
        let dir = short_dir();
        let listener = UnixListener::bind(socket_path(&dir)).unwrap();
        // Un aviso de 1 MiB: ocho llegan al tope en bytes.
        let big = Event::Notify {
            title: String::new(),
            body: "x".repeat(1 << 20),
        };
        let sent = big.clone();
        let serving = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let _: ToSession = read_msg(&mut c).unwrap();
            let mut send = |m: FromSession| write_msg(&mut c, &m).unwrap();
            send(FromSession::Welcome(welcome(vec![
                info(1),
                info(2),
                info(3),
            ])));
            // Diez más del tope en cuántos, en el panel 1; diez avisos grandes en el 2; y la señal en el 3.
            for _ in 0..EVENTS_MAX + 10 {
                send(FromSession::Events {
                    pane: 1,
                    events: vec![Event::Bell],
                });
            }
            for _ in 0..10 {
                send(FromSession::Events {
                    pane: 2,
                    events: vec![sent.clone()],
                });
            }
            send(FromSession::Where {
                pane: 3,
                program: Some("fin".into()),
                cwd: None,
                command: None,
            });
        });
        let (wake, _wakes) = waker();
        let (s, _) = Session::connect(&dir, Path::new("/no/hay"), wake).unwrap();
        let (one, two, three) = (s.adopt(&info(1)), s.adopt(&info(2)), s.adopt(&info(3)));
        // El lector se detiene en el tope y no lee nada más: ni lo del panel 2 ni la señal.
        assert!(eventually(|| held(&one) == EVENTS_MAX));
        assert_eq!(held(&two), 0);
        assert_eq!(three.busy(), None);
        // La app los saca: el lector sigue, hasta el tope en bytes del panel 2.
        assert_eq!(one.try_events().len(), EVENTS_MAX);
        assert!(eventually(|| held(&one) == 10 && held(&two) == 8));
        assert_eq!(three.busy(), None);
        assert_eq!(two.try_events(), vec![big; 8]);
        assert!(eventually(|| three.busy().is_some()));
        assert_eq!(held(&two), 2);
        serving.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn letting_go_of_the_session_frees_a_waiting_reader() {
        let dir = short_dir();
        let listener = UnixListener::bind(socket_path(&dir)).unwrap();
        let serving = std::thread::spawn(move || {
            let (mut c, _) = listener.accept().unwrap();
            let _: ToSession = read_msg(&mut c).unwrap();
            write_msg(&mut c, &FromSession::Welcome(welcome(vec![info(1)]))).unwrap();
            for _ in 0..EVENTS_MAX {
                write_msg(
                    &mut c,
                    &FromSession::Events {
                        pane: 1,
                        events: vec![Event::Bell],
                    },
                )
                .unwrap();
            }
            // Hasta que la sesión cierre el socket.
            let _ = read_msg::<ToSession>(&mut c);
        });
        let (wake, _wakes) = waker();
        let (s, _) = Session::connect(&dir, Path::new("/no/hay"), wake).unwrap();
        let one = s.adopt(&info(1));
        assert!(eventually(|| held(&one) == EVENTS_MAX));
        // El lector espera a que la app saque los eventos; la app suelta la sesión sin sacarlos, con el panel todavía
        // en la mano. Solo `Drop for Session` puede despertar al lector.
        drop(s);
        assert!(
            eventually(|| Arc::strong_count(&one.shared) == 1),
            "el lector o el escritor siguen vivos"
        );
        drop(one);
        serving.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn once_lost_every_pane_has_exited() {
        // Una sesión sobre un par de sockets: el otro lado saluda y la prueba lo corta cuando quiere.
        let (ours, theirs) = UnixStream::pair().unwrap();
        let w = welcome(vec![info(1), info(2)]);
        let (wake, _wakes) = waker();
        let s = Session::start(ours, &w, wake).unwrap();
        let one = s.adopt(&info(1));
        let gone = s.spawn(sh(3, "exec cat"));
        // Uno salió antes de la caída: sigue con su código y no cuenta como perdido.
        write_msg(
            &mut &theirs,
            &FromSession::Exited {
                pane: 1,
                code: Some(0),
            },
        )
        .unwrap();
        assert!(eventually(|| one.exited().is_some()));
        // Mientras la prueba tenga el candado de los paneles, `lose` no puede marcar nada ni decir `lost`.
        {
            let _panes = s.shared.lock_panes();
            theirs.shutdown(Shutdown::Both).unwrap();
            assert!(!s.lost());
        }
        assert!(eventually(|| s.lost()));
        // Visto `lost`, todos ya salieron.
        let two = s.adopt(&info(2));
        assert_eq!(gone.exited(), Some(EXIT_UNKNOWN));
        assert!(gone.lost());
        assert_eq!(two.exited(), Some(EXIT_UNKNOWN));
        assert!(two.lost());
        assert_eq!(one.exited(), Some(0));
        assert!(!one.lost());
        // Lo que se abre o se adopta después ya nace salido.
        let late = s.spawn(sh(4, "exec cat"));
        assert_eq!(late.exited(), Some(EXIT_UNKNOWN));
        assert!(late.lost());
        assert!(late.failure().is_some());
        let unknown = s.adopt(&info(9));
        assert_eq!(unknown.exited(), Some(EXIT_UNKNOWN));
    }

    #[test]
    fn a_full_queue_keeps_what_was_typed() {
        let mut out = Outbox::default();
        for _ in 0..QUEUE_MAX {
            assert!(out.push(ToSession::Cmd {
                pane: 1,
                cmd: Cmd::Focus(true),
            }));
        }
        let input = |pane, text: &str| ToSession::Cmd {
            pane,
            cmd: Cmd::Input(text.as_bytes().to_vec()),
        };
        let resize = |cols| ToSession::Cmd {
            pane: 1,
            cmd: Cmd::Resize(size(cols, 6)),
        };
        // Lo tecleado entra aunque esté llena, y se junta con lo tecleado de antes.
        assert!(out.push(input(1, "a")));
        assert!(!out.push(input(1, "b")));
        // Un `Resize` entra una vez; el siguiente reemplaza al que espera.
        assert!(out.push(resize(50)));
        assert!(out.push(input(1, "c")));
        assert!(!out.push(resize(60)));
        // Lo que se repone solo se tira.
        let wheel = WheelInput {
            lines: 1,
            cell: (0, 0),
            px: (0.0, 0.0),
            mods: Default::default(),
        };
        assert!(!out.push(ToSession::Cmd {
            pane: 1,
            cmd: Cmd::Wheel(wheel),
        }));
        assert!(!out.push(ToSession::Cmd {
            pane: 1,
            cmd: Cmd::Scroll(Scroll::Lines(1)),
        }));
        let motion = MouseInput {
            action: MouseAction::Motion,
            button: None,
            cell: (0, 0),
            px: (0.0, 0.0),
            mods: Default::default(),
            clicks: 1,
        };
        assert!(!out.push(ToSession::Cmd {
            pane: 1,
            cmd: Cmd::Mouse(motion),
        }));
        // Un clic no se tira, ni lo tecleado en otro panel.
        let press = MouseInput {
            action: MouseAction::Press,
            ..motion
        };
        assert!(out.push(ToSession::Cmd {
            pane: 1,
            cmd: Cmd::Mouse(press),
        }));
        assert!(out.push(input(2, "d")));
        let tail: Vec<&ToSession> = out.queue.iter().skip(QUEUE_MAX).collect();
        assert_eq!(
            tail,
            [
                &input(1, "ab"),
                &resize(60),
                &input(1, "c"),
                &ToSession::Cmd {
                    pane: 1,
                    cmd: Cmd::Mouse(press),
                },
                &input(2, "d"),
            ]
        );
    }

    #[test]
    fn another_version_is_read_by_its_lasting_keys() {
        let other = Answer::Other {
            version: 1,
            pid: 4127,
            panes: 5,
        };
        let mut b = Vec::new();
        other.encode(&mut b);
        assert_eq!(Answer::decode(&b).unwrap(), other);
        // Con claves que esta versión no conoce.
        let b = b"\x81{\"version\":7,\"sesion_pid\":9,\"panes\":[{\"id\":\"x\"}],\"nuevo\":true}";
        assert_eq!(
            Answer::decode(b).unwrap(),
            Answer::Other {
                version: 7,
                pid: 9,
                panes: 1
            }
        );
    }

    /// Un `tsuba-sesion` de mentira de la versión `version` en `dir`: a cada una de las `times` conexiones que espera le
    /// contesta un `Welcome` de esa versión con `pid` y `panes` paneles, y cierra, como dice «Si las versiones no
    /// coinciden».
    fn other_version(
        dir: &Path,
        version: u32,
        pid: u32,
        panes: usize,
        times: usize,
    ) -> JoinHandle<()> {
        let listener = UnixListener::bind(socket_of(dir, version)).unwrap();
        std::thread::spawn(move || {
            for _ in 0..times {
                let (mut c, _) = listener.accept().unwrap();
                let hello: ToSession = read_msg(&mut c).unwrap();
                assert!(matches!(hello, ToSession::Hello { .. }), "{hello:?}");
                let answer = Answer::Other {
                    version,
                    pid,
                    panes,
                };
                write_msg(&mut c, &answer).unwrap();
            }
        })
    }

    /// Un pid que ningún sistema da.
    const NO_PID: u32 = 2_000_000_000;

    #[test]
    fn an_old_session_is_found() {
        let dir = short_dir();
        let me = std::process::id();
        std::fs::write(pid_of(&dir, 0), format!("{me}\n")).unwrap();
        let serving = other_version(&dir, 0, me, 5, 1);
        assert_eq!(
            otras_versiones(&dir),
            vec![OtraVersion {
                version: 0,
                pid: me,
                terminales: 5,
            }]
        );
        serving.join().unwrap();
        // Contestó: no se borra nada.
        assert!(socket_of(&dir, 0).exists() && pid_of(&dir, 0).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pid_that_does_not_match_its_file_is_not_offered() {
        let dir = short_dir();
        std::fs::write(pid_of(&dir, 1), format!("{}\n", std::process::id())).unwrap();
        let serving = other_version(&dir, 1, NO_PID, 3, 1);
        assert!(otras_versiones(&dir).is_empty());
        serving.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_the_old_one_sends_sigterm() {
        use std::os::unix::process::ExitStatusExt;

        let dir = short_dir();
        let mut old = Command::new("sleep").arg("30").spawn().unwrap();
        let pid = old.id();
        // Una vez para encontrarlo y dos para cerrarlo: antes de la señal se le vuelve a preguntar su pid.
        let serving = other_version(&dir, 0, pid, 2, 3);
        let found = otras_versiones(&dir);
        assert_eq!(
            found,
            vec![OtraVersion {
                version: 0,
                pid,
                terminales: 2,
            }]
        );
        // Si en el socket ya contesta otro pid, no se le manda nada a nadie.
        let other = OtraVersion {
            pid: NO_PID,
            ..found[0].clone()
        };
        assert!(other.cerrar(&dir).is_err());
        assert!(old.try_wait().unwrap().is_none(), "sigue vivo");
        found[0].cerrar(&dir).unwrap();
        let status = old.wait().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGTERM), "{status:?}");
        serving.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dead_leftovers_are_cleaned() {
        let dir = short_dir();
        // Un socket sin nadie detrás. Otra prueba que lanza un proceso justo ahora se lleva una copia del socket
        // hasta su `exec`; mientras, alguien contesta.
        drop(UnixListener::bind(socket_of(&dir, 0)).unwrap());
        assert!(eventually(
            || UnixStream::connect(socket_of(&dir, 0)).is_err()
        ));
        // Pids que no existen, uno con su socket y otro solo.
        std::fs::write(pid_of(&dir, 0), format!("{NO_PID}\n")).unwrap();
        std::fs::write(pid_of(&dir, 7), format!("{NO_PID}\n")).unwrap();
        // El de un proceso vivo se queda, aunque nadie conteste.
        std::fs::write(pid_of(&dir, 8), format!("{}\n", std::process::id())).unwrap();
        // Los de esta versión son del demonio: no se tocan.
        drop(UnixListener::bind(socket_path(&dir)).unwrap());
        std::fs::write(pid_path(&dir), format!("{NO_PID}\n")).unwrap();
        assert!(otras_versiones(&dir).is_empty(), "no hay hoja");
        assert!(!socket_of(&dir, 0).exists());
        assert!(!pid_of(&dir, 0).exists());
        assert!(!pid_of(&dir, 7).exists());
        assert!(pid_of(&dir, 8).exists());
        assert!(socket_path(&dir).exists() && pid_path(&dir).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_leftover_being_started_is_left_alone() {
        // Un `tsuba-sesion` de esa versión que arranca tiene el candado de su pid y todavía no escucha.
        let dir = short_dir();
        drop(UnixListener::bind(socket_of(&dir, 0)).unwrap());
        assert!(eventually(
            || UnixStream::connect(socket_of(&dir, 0)).is_err()
        ));
        std::fs::write(pid_of(&dir, 0), format!("{NO_PID}\n")).unwrap();
        let held = std::fs::File::open(pid_of(&dir, 0)).unwrap();
        assert_eq!(
            unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
            0
        );
        assert!(otras_versiones(&dir).is_empty());
        assert!(socket_of(&dir, 0).exists() && pid_of(&dir, 0).exists());
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_a_daemon_or_its_binary_there_is_no_session() {
        let dir = short_dir();
        let (wake, _) = waker();
        let at = Instant::now();
        let err = Session::connect(&dir, Path::new("/no/hay/tsuba-sesion"), wake)
            .err()
            .expect("no hay sesión");
        assert!(matches!(err, ConnectError::NoBinary), "{err:?}");
        assert!(at.elapsed() < CONNECT_WITHIN);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn launches_that_never_listen_stop_being_retried() {
        // Un `tsuba-sesion` que sale con 0 sin que nadie conteste en este socket (uno de otra build, que mira el suyo):
        // se lanza `QUIET_LAUNCHES_MAX` veces y después solo se reintenta conectar hasta el plazo.
        let dir = short_dir();
        let count = dir.join("lanzado");
        let bin = dir.join("sale");
        std::fs::write(
            &bin,
            format!("#!/bin/sh\necho \"$@\" >> '{}'\n", count.display()),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let (wake, _) = waker();
        let err = Session::connect(&dir, &bin, wake)
            .err()
            .expect("no hay sesión");
        assert!(matches!(err, ConnectError::Timeout), "{err:?}");
        let said = std::fs::read_to_string(&count).unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), QUIET_LAUNCHES_MAX, "{said}");
        // Cada vez con la carpeta de la app (Ruling R38).
        let want = format!("--estado {}", dir.display());
        assert!(lines.iter().all(|l| *l == want), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_app_is_busy() {
        let dir = short_dir();
        let listener = UnixListener::bind(socket_path(&dir)).unwrap();
        let server = Server::new();
        let serving = {
            let server = server.clone();
            std::thread::spawn(move || {
                for _ in 0..2 {
                    let (c, _) = listener.accept().unwrap();
                    let server = server.clone();
                    std::thread::spawn(move || server.serve(c));
                }
            })
        };
        let (wake, _) = waker();
        let (first, _) = Session::connect(&dir, Path::new("/no/hay"), wake.clone()).unwrap();
        let err = Session::connect(&dir, Path::new("/no/hay"), wake)
            .err()
            .expect("no hay sesión");
        assert!(
            matches!(&err, ConnectError::Busy(r) if r == "Tsuba ya está abierta"),
            "{err:?}"
        );
        serving.join().unwrap();
        drop(first);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// R20: lo que tarda un `cat` largo en un panel remoto contra uno local. No es una prueba: se corre a mano, en
    /// release, y anota los números (`cargo test -p tsuba-sesion --release -- --ignored --nocapture
    /// a_long_cat_remote_vs_local`).
    #[test]
    #[ignore = "medición: se corre a mano"]
    fn a_long_cat_remote_vs_local() {
        let dir = short_dir();
        let file = dir.join("largo.txt");
        let line = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor 0123456789\n";
        let text = line.repeat(40 << 20 >> 7);
        std::fs::write(&file, &text).unwrap();
        let script = format!("cat '{}'", file.display());
        let measure = |p: &dyn Panel, wakes: &Receiver<()>| {
            p.send(Cmd::Activate);
            let at = Instant::now();
            let mut frames = 0u32;
            let mut gaps = Vec::new();
            let mut last = at;
            while p.exited().is_none() {
                let _ = wakes.recv_timeout(Duration::from_millis(16));
                if p.try_frame().is_some() {
                    frames += 1;
                    gaps.push(last.elapsed());
                    last = Instant::now();
                }
                p.try_events();
            }
            let took = at.elapsed();
            gaps.sort();
            let median = gaps.get(gaps.len() / 2).copied().unwrap_or_default();
            let p99 = gaps.get(gaps.len() * 99 / 100).copied().unwrap_or_default();
            (took, frames, median, p99)
        };
        let (wake, wakes) = waker();
        let config = PaneConfig {
            size: size(200, 60),
            palette: HUESO,
            cwd: None,
            command: Some(CommandSpec {
                program: "sh".into(),
                args: vec!["-c".into(), script.clone()],
            }),
            pane_id: "medir".into(),
            env: Vec::new(),
        };
        let local = Pane::spawn(config, wake).unwrap();
        let l = measure(&local, &wakes);
        let t = Fixture::new();
        let (s, _, wakes) = t.connect();
        let remote = s.spawn(Spawn {
            size: size(200, 60),
            ..sh(1, &script)
        });
        let r = measure(&remote, &wakes);
        let mb = text.len() as f64 / (1 << 20) as f64;
        for (name, (took, frames, median, p99)) in [("local", l), ("remoto", r)] {
            eprintln!(
                "{name}: {mb:.0} MiB en {took:?} ({:.1} MiB/s), {frames} pantallas, entre pantallas mediana {median:?} p99 {p99:?}",
                mb / took.as_secs_f64()
            );
        }
        // Lo que tarda una tecla en volver como pantalla, con `cat` haciendo eco.
        let echo = |p: &dyn Panel, wakes: &Receiver<()>| {
            p.send(Cmd::Activate);
            let mut seen = Seen::default();
            seen.until(p, "la primera pantalla", |s| !s.rows.is_empty());
            let mut took = Vec::new();
            for i in 0..200 {
                let c = (b'a' + (i % 26) as u8) as char;
                let at = Instant::now();
                p.send(Cmd::Input(vec![c as u8]));
                loop {
                    let _ = wakes.recv_timeout(Duration::from_millis(16));
                    if let Some(f) = p.try_frame()
                        && f.rows.iter().any(|(_, row)| {
                            row.iter().any(|cell| cell.text == c.to_string().as_str())
                        })
                    {
                        break;
                    }
                }
                took.push(at.elapsed());
                p.send(Cmd::Input(b"\r".to_vec()));
                while p.try_frame().is_none() {
                    let _ = wakes.recv_timeout(Duration::from_millis(16));
                }
            }
            took.sort();
            (took[took.len() / 2], took[took.len() * 99 / 100])
        };
        let (wake, wakes) = waker();
        let config = PaneConfig {
            size: size(80, 24),
            palette: HUESO,
            cwd: None,
            command: Some(CommandSpec {
                program: "cat".into(),
                args: Vec::new(),
            }),
            pane_id: "medir".into(),
            env: Vec::new(),
        };
        let local = Pane::spawn(config, wake).unwrap();
        let (median, p99) = echo(&local, &wakes);
        eprintln!("local: una tecla vuelve en mediana {median:?}, p99 {p99:?}");
        let t = Fixture::new();
        let (s, _, wakes) = t.connect();
        let remote = s.spawn(Spawn {
            size: size(80, 24),
            program: Some(("cat".into(), Vec::new())),
            ..sh(1, "")
        });
        let (median, p99) = echo(&remote, &wakes);
        eprintln!("remoto: una tecla vuelve en mediana {median:?}, p99 {p99:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
