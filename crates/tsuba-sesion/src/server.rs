//! El servidor de `tsuba-sesion`: es dueño de los paneles y atiende a una app a la vez. Sin app, los paneles siguen
//! corriendo (el hilo de cada uno lee y le contesta al programa) y aquí se guarda lo que la app querrá saber al
//! volver: si hubo salida, el título, el último estado de cada programa, los avisos y quién salió. Lo explica
//! `docs/sesiones.md`.
//!
//! Además del hilo de cada conexión hay dos: el que vacía los paneles cuando su `Waker` avisa y el que revisa cada
//! segundo el primer plano y la carpeta. Ninguno escribe al socket con el estado tomado.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use tsuba_term::{Cmd, CommandSpec, Event, Foreground, Pane, PaneConfig, RunState, Waker};

use crate::proto::{
    Bad, FromSession, PaneInfo, PaneN, SESSION_VERSION, Spawn, ToSession, Welcome, read_msg,
    write_msg,
};

/// Lo que dice `Busy`.
const BUSY: &str = "Tsuba ya está abierta";
/// Cuánto se espera el `Hello` de una conexión nueva; después, la conexión ya no tiene plazos de lectura.
const HELLO_WITHIN: Duration = Duration::from_secs(5);
/// Cada cuánto se revisan el programa en primer plano y la carpeta de cada panel.
const WHERE_EVERY: Duration = Duration::from_secs(1);
/// Los avisos (OSC 9 y 777) que se guardan por panel mientras no hay app; si llegan más, se tiran los viejos.
const MISSED_MAX: usize = 64;

/// Los paneles y la app conectada. Se clona para atender cada conexión en su hilo.
#[derive(Clone)]
pub struct Server {
    inner: Arc<Inner>,
}

struct Inner {
    state: Mutex<State>,
    /// El `Waker` de cada panel manda aquí su número; del otro lado espera el hilo que los vacía.
    wake: Sender<PaneN>,
    /// Lo que revisa el hilo del primer plano.
    watch: Sender<Watch>,
}

struct State {
    panes: BTreeMap<PaneN, Slot>,
    client: Option<Arc<Client>>,
    /// La app conectada ya recibió su `Welcome` (`greeted`). Mientras no, se puede caer sin haber visto nada.
    greeted: bool,
    /// Cuándo se fue la última app; `None` mientras no se haya ido ninguna.
    left: Option<Instant>,
    /// `tsuba-sesion` está terminando: no recibe apps ni abre paneles.
    closing: bool,
    /// No termina solo (`--primer-plano`): su vida la maneja otro (systemd).
    stays: bool,
    /// Uno más que el id más alto que se aceptó en un `Spawn`, aunque ya se haya cerrado (Ruling R39).
    next_pane: PaneN,
}

/// Un panel y lo que se sabe de él aunque no haya app.
struct Slot {
    pane: Pane,
    title: Option<String>,
    pwd: Option<PathBuf>,
    program: Option<String>,
    cwd: Option<PathBuf>,
    command: Option<Vec<String>>,
    /// Su programa salió. El panel se queda, con su código, hasta que la app lo cierra (`Close` o `KillAll`): así un
    /// `Exited` que no llegó lo repite el `Welcome` siguiente.
    exited: Option<i32>,
    /// `Pane::output_bytes` cuando se fue la app: si creció, hubo salida sin ella.
    seen: u64,
    /// El último `ProgramStatus` de cada id, mientras corre su comando (`command_ended`).
    status: Vec<Status>,
    /// Los `Notify` que llegaron sin app.
    missed: Vec<Event>,
}

struct Status {
    event: Event,
    /// Su comando acabó sin app: se guarda hasta que una lo reciba o empiece otro comando (`forget_ended`).
    ended: bool,
}

/// La app conectada: su lado del socket para escribirle. Se escribe con este candado y nunca con el del estado.
struct Client {
    conn: Mutex<UnixStream>,
}

/// Lo que le llega al hilo del primer plano.
enum Watch {
    Add(PaneN, Foreground),
    Remove(PaneN),
}

impl Default for Server {
    fn default() -> Server {
        Server::new()
    }
}

impl Server {
    /// Arranca el hilo que vacía los paneles y el del primer plano. Ambos terminan cuando se suelta el último
    /// `Server` y con él los paneles.
    pub fn new() -> Server {
        Server::with(false)
    }

    /// El de `--primer-plano`, que no termina solo: tampoco cuando una app de otra versión lo encuentra sin paneles
    /// vivos.
    pub fn in_foreground() -> Server {
        Server::with(true)
    }

    fn with(stays: bool) -> Server {
        let (wake, wakes) = mpsc::channel();
        let (watch, watched) = mpsc::channel();
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                panes: BTreeMap::new(),
                client: None,
                greeted: false,
                left: None,
                closing: false,
                stays,
                next_pane: 0,
            }),
            wake,
            watch,
        });
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("tsuba-sesion-paneles".into())
            .spawn(move || pump(&weak, &wakes))
            .expect("no se pudo arrancar el hilo de los paneles");
        let weak = Arc::downgrade(&inner);
        std::thread::Builder::new()
            .name("tsuba-sesion-primer-plano".into())
            .spawn(move || watch_where(&weak, &watched))
            .expect("no se pudo arrancar el hilo del primer plano");
        Server { inner }
    }

    /// Atiende a una app hasta que se va. Lee su `Hello` y, si ya hay otra conectada, le contesta `Busy`; así dos
    /// conexiones a la vez nunca son dos apps. Una app de otra versión recibe un `Welcome` con solo los paneles vivos y
    /// nada más; si no queda ninguno vivo ni hay app, `tsuba-sesion` termina después de contestarle (Ruling R40).
    ///
    /// El `Hello` tiene que llegar en `HELLO_WITHIN`; si no, se cierra la conexión. Después no hay plazos.
    ///
    /// Es `Ok` si la app se fue con `Detach` o cerrando el socket, y `Err` si la conexión se rompió. Cualquier error
    /// de lectura (`Bad::Io`) termina la conexión: `read_msg` cortado a media lectura ya no sabe dónde empieza el
    /// mensaje siguiente. Un mensaje que no se entiende (`Bad::Malformed`) se descarta y se sigue.
    ///
    /// Cerrar sin saludar también es `Ok`: es lo que hace quien solo pregunta si hay alguien.
    pub fn serve(&self, conn: UnixStream) -> io::Result<()> {
        let mut reader = conn.try_clone()?;
        if let Err(e) = reader.set_read_timeout(Some(HELLO_WITHIN)) {
            return if closed_already(&e) { Ok(()) } else { Err(e) };
        }
        let other_version = match read_msg::<ToSession>(&mut reader) {
            Ok(ToSession::Hello { .. }) => false,
            Err(Bad::Version(_)) => true,
            Ok(_) => return Err(broken("la app no empezó con Hello")),
            Err(Bad::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(bad(e)),
        };
        if let Err(e) = reader.set_read_timeout(None) {
            return if closed_already(&e) { Ok(()) } else { Err(e) };
        }
        let client = Arc::new(Client {
            conn: Mutex::new(conn),
        });
        {
            // El candado de la conexión primero: lo que el hilo de los paneles junte para esta app espera a que
            // salga el `Welcome`.
            let mut conn = client.lock();
            let mut st = self.inner.lock();
            // Terminando: se cierra sin contestar y la app vuelve a lanzar `tsuba-sesion`.
            if st.closing {
                return Ok(());
            }
            if st.client.is_some() {
                drop(st);
                return send_all(&mut conn, &[busy()]);
            }
            if other_version {
                let mut welcome = st.welcome(&self.inner.watch);
                welcome.panes.retain(|p| p.exited.is_none());
                // Ninguna app de su versión viene a cerrar los salidos (la persona ya usa otra): sin vivos, termina.
                // No antes de que haya venido una app: uno recién lanzado espera a la que lo lanzó.
                if welcome.panes.is_empty() && !st.stays && st.left.is_some() {
                    st.closing = true;
                }
                drop(st);
                return send_all(&mut conn, &[FromSession::Welcome(welcome)]);
            }
            let mut first = vec![FromSession::Welcome(st.welcome(&self.inner.watch))];
            first.extend(st.missed());
            st.client = Some(client.clone());
            st.greeted = false;
            drop(st);
            if let Err(e) = send_all(&mut conn, &first) {
                // No le llegó: lo guardado sigue guardado para la próxima.
                let mut st = self.inner.lock();
                if st.client.as_ref().is_some_and(|c| Arc::ptr_eq(c, &client)) {
                    st.client = None;
                }
                return Err(e);
            }
            self.inner.lock().greeted();
        }
        let end = loop {
            match read_msg::<ToSession>(&mut reader) {
                Ok(ToSession::Detach) => break Ok(()),
                Ok(msg) => self.handle(msg, &client),
                Err(Bad::Malformed(why)) => {
                    eprintln!("tsuba-sesion: un mensaje que no se entiende: {why}")
                }
                // Un segundo `Hello`, de otra versión: tampoco se entiende.
                Err(Bad::Version(v)) => eprintln!("tsuba-sesion: un Hello de la versión {v}"),
                Err(Bad::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => break Ok(()),
                Err(e) => break Err(bad(e)),
            }
        };
        // Sin tomar el candado de la conexión: si el hilo de los paneles está atorado escribiéndole a una app que no
        // lee, el cierre lo destraba.
        let _ = reader.shutdown(Shutdown::Both);
        self.leave(&client);
        end
    }

    /// Le contesta `Busy` a una app y cierra.
    pub fn refuse(conn: UnixStream) {
        let _ = write_msg(&mut &conn, &busy());
    }

    /// Sin paneles y sin app: `tsuba-sesion` ya puede terminar. Un panel que salió cuenta hasta que la app lo cierra.
    pub fn idle(&self) -> bool {
        let st = self.inner.lock();
        st.panes.is_empty() && st.client.is_none()
    }

    /// Si está sin paneles y sin app, y además ya pasó el plazo para la primera app (`first_wait_over`) o ya vino y
    /// se fue una, deja de recibir apps y devuelve `true`: `tsuba-sesion` termina. Lo decide con el estado tomado,
    /// así ninguna app entra entre la revisión y el cierre.
    pub fn close_if_idle(&self, first_wait_over: bool) -> bool {
        let mut st = self.inner.lock();
        let idle = st.panes.is_empty() && st.client.is_none();
        if idle && (first_wait_over || st.left.is_some()) {
            st.closing = true;
        }
        st.closing
    }

    /// Cuelga todos los paneles, como `KillAll`, y deja de recibir apps: para cuando `tsuba-sesion` termina por una
    /// señal. La app conectada, si hay, recibe los `Exited`. Espera hasta `within` a que sus programas terminen; el
    /// que no hace caso al SIGHUP recibe SIGKILL (`Drop for Pane`) mientras tanto.
    ///
    /// A la app tampoco se le espera más de `within`: los `Exited` van en otro hilo, así una app detenida con el socket
    /// lleno no deja a `tsuba-sesion` sin terminar (ni sin borrar su socket y su pid).
    pub fn shut_down(&self, within: Duration) {
        let end = Instant::now() + within;
        let client = {
            let mut st = self.inner.lock();
            st.closing = true;
            st.client.clone()
        };
        let (exits, pids) = self.hang_up_all();
        let said = client.map(|client| {
            let (sent, said) = mpsc::channel::<()>();
            let _ = std::thread::Builder::new()
                .name("tsuba-sesion-adios".into())
                .spawn(move || {
                    client.send(&exits);
                    drop(sent);
                });
            said
        });
        while !pids.iter().all(|&pid| gone(pid)) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        if let Some(said) = said {
            let _ = said.recv_timeout(end.saturating_duration_since(Instant::now()));
        }
    }

    /// Suelta todos los paneles, lo que los cuelga: SIGHUP y, si no basta, SIGKILL (`Drop for Pane`). Devuelve un
    /// `Exited` por panel y los pids de los programas que seguían vivos.
    fn hang_up_all(&self) -> (Vec<FromSession>, Vec<i32>) {
        let panes = std::mem::take(&mut self.inner.lock().panes);
        let exits = panes
            .iter()
            .map(|(&pane, slot)| FromSession::Exited {
                pane,
                code: slot.exited.or(slot.pane.exited()),
            })
            .collect();
        let pids = panes.values().filter_map(|slot| slot.pane.pid()).collect();
        for &pane in panes.keys() {
            let _ = self.inner.watch.send(Watch::Remove(pane));
        }
        drop(panes);
        (exits, pids)
    }

    fn handle(&self, msg: ToSession, client: &Client) {
        match msg {
            ToSession::Hello { .. } | ToSession::Detach => {}
            ToSession::Spawn(spawn) => {
                let pane = spawn.pane;
                if let Err(why) = self.spawn(spawn) {
                    client.send(&[FromSession::SpawnFailed { pane, why }]);
                }
            }
            ToSession::Cmd { pane, cmd } => {
                if let Some(slot) = self.inner.lock().panes.get(&pane) {
                    slot.pane.send(cmd);
                }
            }
            ToSession::Close { pane } => {
                let slot = self.inner.lock().panes.remove(&pane);
                if slot.is_some() {
                    let _ = self.inner.watch.send(Watch::Remove(pane));
                }
            }
            ToSession::KillAll => {
                let (exits, _) = self.hang_up_all();
                client.send(&exits);
            }
            // No se guarda: cada `Spawn` trae la del tema de ese momento, y llega en orden con los `SetPalette`.
            ToSession::SetPalette { palette } => {
                for slot in self.inner.lock().panes.values() {
                    slot.pane.send(Cmd::SetPalette(palette));
                }
            }
        }
    }

    fn spawn(&self, spawn: Spawn) -> Result<(), String> {
        let n = spawn.pane;
        {
            let mut st = self.inner.lock();
            if st.closing {
                return Err("tsuba-sesion está terminando".into());
            }
            if st.panes.contains_key(&n) {
                return Err(format!("ya hay un panel {n}"));
            }
            // Aunque no llegue a abrirse: la app ya pudo nombrarlo.
            st.next_pane = st.next_pane.max(n.saturating_add(1));
        }
        let wake = self.inner.wake.clone();
        let waker: Waker = Arc::new(move || {
            let _ = wake.send(n);
        });
        let config = PaneConfig {
            size: spawn.size,
            palette: spawn.palette,
            cwd: spawn.cwd,
            command: spawn
                .program
                .map(|(program, args)| CommandSpec { program, args }),
            pane_id: format!("{}-{n}", std::process::id()),
            env: spawn.env,
        };
        let pane = Pane::spawn(config, waker).map_err(|e| e.to_string())?;
        let fg = pane.foreground();
        {
            let mut st = self.inner.lock();
            // Empezó a terminar mientras se abría: `hang_up_all` ya pasó, así que este panel se cuelga aquí, al
            // soltarse.
            if st.closing {
                drop(st);
                drop(pane);
                return Err("tsuba-sesion está terminando".into());
            }
            st.panes.insert(n, Slot::new(pane));
        }
        if let Some(fg) = fg {
            let _ = self.inner.watch.send(Watch::Add(n, fg));
        }
        // Lo que el panel avisó antes de estar en la lista (un programa que sale enseguida) se recoge ahora.
        let _ = self.inner.wake.send(n);
        Ok(())
    }

    /// La app se fue: los paneles pierden el foco (para quien lo pidió con el modo 1004) y dejan de hacer pantallas,
    /// y se anota desde cuándo y cuánto habían escrito.
    fn leave(&self, client: &Arc<Client>) {
        let mut st = self.inner.lock();
        if !st.client.as_ref().is_some_and(|c| Arc::ptr_eq(c, client)) {
            return;
        }
        st.client = None;
        st.left = Some(Instant::now());
        for slot in st.panes.values_mut() {
            slot.pane.send(Cmd::Focus(false));
            slot.pane.send(Cmd::Deactivate);
            slot.seen = slot.pane.output_bytes();
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl State {
    /// El saludo para una app, con lo último de cada panel.
    fn welcome(&mut self, watch: &Sender<Watch>) -> Welcome {
        let ids: Vec<PaneN> = self.panes.keys().copied().collect();
        let mut out = Vec::new();
        for n in ids {
            if let Some(gone) = self.drain(n, &mut out) {
                let _ = watch.send(Watch::Remove(gone));
            }
        }
        let away_secs = self.left.map_or(0, |at| at.elapsed().as_secs());
        let away = self.left.is_some();
        Welcome {
            version: SESSION_VERSION,
            sesion_pid: std::process::id(),
            away_secs,
            panes: self
                .panes
                .iter()
                .map(|(&pane, slot)| PaneInfo {
                    pane,
                    title: slot.title.clone(),
                    pwd: slot.pwd.clone(),
                    program: slot.program.clone(),
                    cwd: slot.cwd.clone(),
                    command: slot.command.clone(),
                    exited: slot.exited,
                    news: away && slot.pane.output_bytes() > slot.seen,
                    status: slot.status.iter().map(|s| s.event.clone()).collect(),
                })
                .collect(),
            next_pane: self.next_pane,
        }
    }

    /// Los avisos que la app se perdió, un `Events` por panel, para mandarlos detrás del `Welcome`. Siguen guardados
    /// hasta `greeted`.
    fn missed(&self) -> Vec<FromSession> {
        self.panes
            .iter()
            .filter(|(_, slot)| !slot.missed.is_empty())
            .map(|(&pane, slot)| FromSession::Events {
                pane,
                events: slot.missed.clone(),
            })
            .collect()
    }

    /// La app ya tiene su `Welcome` y los avisos que se perdió: se olvidan, con los «terminó» de comandos que ya
    /// acabaron. Los que se marcaron mientras salía el `Welcome` no van en él, sino en los `Events` que salen justo
    /// detrás. Con la app conectada no se guardan avisos nuevos.
    fn greeted(&mut self) {
        self.greeted = true;
        for slot in self.panes.values_mut() {
            slot.missed.clear();
            slot.forget_ended();
        }
    }

    /// Hay una app y ya recibió su `Welcome`: lo que pasa desde ahora le llega.
    fn seen_by_app(&self) -> bool {
        self.client.is_some() && self.greeted
    }

    /// Recoge lo que dejó el hilo del panel `n`. Con app, va en `out`; sin ella, se guarda lo que la app querrá saber
    /// al volver. Devuelve `n` si su programa acaba de salir, para que el vigía del primer plano deje de preguntar
    /// por él.
    fn drain(&mut self, n: PaneN, out: &mut Vec<FromSession>) -> Option<PaneN> {
        let connected = self.client.is_some();
        let seen = self.seen_by_app();
        let slot = self.panes.get_mut(&n)?;
        // Antes de recoger: si ya salió, lo último que escribió ya está en el panel y va delante del `Exited`. Al
        // revés, podría llegar después de recoger y la app, que ya vio el `Exited`, lo ignora.
        let exit = slot.pane.exited();
        if let Some(frame) = slot.pane.try_frame()
            && connected
        {
            out.push(FromSession::Frame { pane: n, frame });
        }
        let events = slot.pane.try_events();
        for event in &events {
            slot.note(event, connected);
            if matches!(event, Event::CommandEnd { .. }) {
                slot.command_ended(seen);
            }
        }
        if connected && !events.is_empty() {
            out.push(FromSession::Events { pane: n, events });
        }
        if slot.exited.is_none()
            && let Some(code) = exit
        {
            slot.exited = Some(code);
            if connected {
                out.push(FromSession::Exited {
                    pane: n,
                    code: Some(code),
                });
            }
            return Some(n);
        }
        None
    }
}

impl Slot {
    fn new(pane: Pane) -> Slot {
        Slot {
            pane,
            title: None,
            pwd: None,
            program: None,
            cwd: None,
            command: None,
            exited: None,
            seen: 0,
            status: Vec::new(),
            missed: Vec::new(),
        }
    }

    fn note(&mut self, event: &Event, connected: bool) {
        match event {
            Event::Title(title) => self.title = Some(title.clone()),
            Event::Pwd(pwd) => self.pwd = Some(pwd.clone()),
            Event::ProgramStatus { id, .. } => {
                let new = Status {
                    event: event.clone(),
                    ended: false,
                };
                let mut kept = self.status.iter_mut();
                match kept.find(|s| status_id(&s.event) == Some(id)) {
                    Some(old) => *old = new,
                    None => self.status.push(new),
                }
            }
            // Ese id y los que cuelgan de él (`id/…`); el vacío, todos.
            Event::ProgramStatusClear { id } => self.status.retain(|s| {
                let under = status_id(&s.event)
                    .and_then(|s| s.strip_prefix(id.as_str()))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
                !(id.is_empty() || under)
            }),
            Event::Notify { .. } if !connected => {
                if self.missed.len() == MISSED_MAX {
                    self.missed.remove(0);
                }
                self.missed.push(event.clone());
            }
            _ => {}
        }
    }

    /// El comando del panel acabó (OSC 133;D, o la shell volvió al primer plano): sus estados se van con él. Si ninguna
    /// app lo ve (`seen`, `State::seen_by_app`) se queda el «terminó», hasta `forget_ended`.
    fn command_ended(&mut self, seen: bool) {
        self.status.retain(|s| {
            let done = matches!(
                s.event,
                Event::ProgramStatus {
                    state: RunState::Done,
                    ..
                }
            );
            done && !seen
        });
        for s in &mut self.status {
            s.ended = true;
        }
    }

    /// Lo que vio el sondeo. Si la shell ya no está en primer plano, empezó otro comando.
    fn moved(
        &mut self,
        program: &Option<String>,
        cwd: &Option<PathBuf>,
        command: &Option<Vec<String>>,
    ) {
        if self.program.is_none() && program.is_some() {
            self.forget_ended();
        }
        self.program.clone_from(program);
        self.cwd.clone_from(cwd);
        self.command.clone_from(command);
    }

    /// Una app ya recibió los «terminó» de comandos que acabaron, o en el panel empezó otro.
    fn forget_ended(&mut self) {
        self.status.retain(|s| !s.ended);
    }
}

fn status_id(event: &Event) -> Option<&String> {
    match event {
        Event::ProgramStatus { id, .. } => Some(id),
        _ => None,
    }
}

impl Client {
    fn lock(&self) -> MutexGuard<'_, UnixStream> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Si no se puede escribir, la app ya no está: se cierra el socket y su lector lo nota.
    fn send(&self, msgs: &[FromSession]) {
        let _ = send_all(&mut self.lock(), msgs);
    }
}

/// Escribe en orden. Un mensaje que pasa de `MAX_MSG` no se manda y se anota, y la conexión sigue: un `Events` así
/// se parte en mitades hasta que cabe, y solo se tira el evento que solo ya no cabe (un `Copied` enorme). Un `Welcome`
/// así sí es un error: sin saludo la app no puede seguir. Cualquier otro error cierra la conexión.
fn send_all(conn: &mut UnixStream, msgs: &[FromSession]) -> io::Result<()> {
    for m in msgs {
        let sent = match m {
            FromSession::Events { pane, events } => send_events(conn, *pane, events),
            FromSession::Welcome(_) => write_msg(conn, m),
            _ => write_msg(conn, m).or_else(|e| left_out(e, m)),
        };
        if let Err(e) = sent {
            let _ = conn.shutdown(Shutdown::Both);
            return Err(e);
        }
    }
    Ok(())
}

/// Un `Events`, partido si no cabe en un mensaje.
fn send_events(conn: &mut UnixStream, pane: PaneN, events: &[Event]) -> io::Result<()> {
    let m = FromSession::Events {
        pane,
        events: events.to_vec(),
    };
    match write_msg(conn, &m) {
        Err(e) if e.kind() == io::ErrorKind::InvalidInput && events.len() > 1 => {
            let (a, b) = events.split_at(events.len() / 2);
            send_events(conn, pane, a)?;
            send_events(conn, pane, b)
        }
        sent => sent.or_else(|e| left_out(e, &m)),
    }
}

/// Un mensaje que no cabe (`write_msg` da `InvalidInput` sin escribir nada) se anota y se sigue; otro error, no.
fn left_out(e: io::Error, m: &FromSession) -> io::Result<()> {
    if e.kind() != io::ErrorKind::InvalidInput {
        return Err(e);
    }
    let what = match m {
        FromSession::Events { pane, .. } => format!("un evento del panel {pane}"),
        FromSession::Frame { pane, .. } => format!("una pantalla del panel {pane}"),
        _ => "un mensaje".into(),
    };
    eprintln!("tsuba-sesion: no le mando a la app {what} que no cabe: {e}");
    Ok(())
}

fn busy() -> FromSession {
    FromSession::Busy {
        reason: BUSY.into(),
    }
}

/// El otro lado ya cerró: en macOS, ponerle o quitarle plazo a un socket así da EINVAL.
fn closed_already(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::EINVAL)
}

fn broken(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// El proceso `pid` ya no existe (ni como zombi).
fn gone(pid: i32) -> bool {
    let r = unsafe { libc::kill(pid, 0) };
    r == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

fn bad(e: Bad) -> io::Error {
    match e {
        Bad::Io(e) => e,
        Bad::TooLong(n) => broken(&format!("un mensaje de {n} bytes pasa del tope")),
        Bad::Malformed(why) => broken(&why),
        Bad::Version(v) => broken(&format!("la versión {v} del protocolo")),
    }
}

/// El hilo que vacía los paneles: cada vez que un `Waker` avisa, recoge lo de ese panel (y lo de los que avisaron
/// mientras tanto) y se lo manda a la app, si hay.
fn pump(inner: &Weak<Inner>, wakes: &Receiver<PaneN>) {
    while let Ok(first) = wakes.recv() {
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let mut panes = BTreeSet::from([first]);
        panes.extend(wakes.try_iter());
        let mut out = Vec::new();
        let client = {
            let mut st = inner.lock();
            for n in panes {
                if let Some(gone) = st.drain(n, &mut out) {
                    let _ = inner.watch.send(Watch::Remove(gone));
                }
            }
            st.client.clone()
        };
        if let Some(client) = client
            && !out.is_empty()
        {
            client.send(&out);
        }
    }
}

/// Lo que el hilo del primer plano sabe de un panel: con qué preguntar y lo último que mandó.
struct Watched {
    fg: Foreground,
    program: Option<String>,
    cwd: Option<PathBuf>,
    command: Option<Vec<String>>,
    /// La shell volvió al primer plano en la vuelta anterior.
    back: bool,
}

impl Watched {
    /// Si con este programa en primer plano el comando del panel ya acabó: la shell acaba de volver. Lo dice también
    /// en la vuelta siguiente, si sigue la shell: lo último que escribió el comando llega por el hilo del panel, que
    /// pudo quedar atrás de este.
    fn ended(&mut self, program: Option<&str>) -> bool {
        let shell = program.is_none();
        let back = shell && self.program.is_some();
        let ended = back || (shell && self.back);
        self.back = back;
        ended
    }
}

/// El hilo del primer plano: cada `WHERE_EVERY` pregunta el programa en primer plano y la carpeta de cada panel, y
/// solo si cambiaron los anota y se los manda a la app (`Where`). La línea de comando se lee solo cuando cambia el
/// programa. Pregunta sin el estado tomado.
fn watch_where(inner: &Weak<Inner>, watched: &Receiver<Watch>) {
    let mut seen: HashMap<PaneN, Watched> = HashMap::new();
    let mut next = Instant::now() + WHERE_EVERY;
    loop {
        match watched.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Watch::Add(n, fg)) => {
                let fresh = Watched {
                    fg,
                    program: None,
                    cwd: None,
                    command: None,
                    back: false,
                };
                seen.insert(n, fresh);
            }
            Ok(Watch::Remove(n)) => _ = seen.remove(&n),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                next = Instant::now() + WHERE_EVERY;
                let mut moved = Vec::new();
                let mut ended = Vec::new();
                for (&pane, w) in &mut seen {
                    let (program, cwd) = (w.fg.busy(), w.fg.cwd());
                    if w.ended(program.as_deref()) {
                        ended.push(pane);
                    }
                    if (&program, &cwd) == (&w.program, &w.cwd) {
                        continue;
                    }
                    if program != w.program {
                        w.command = if program.is_some() {
                            w.fg.command()
                        } else {
                            None
                        };
                    }
                    (w.program, w.cwd) = (program, cwd);
                    moved.push(FromSession::Where {
                        pane,
                        program: w.program.clone(),
                        cwd: w.cwd.clone(),
                        command: w.command.clone(),
                    });
                }
                if moved.is_empty() && ended.is_empty() {
                    continue;
                }
                let Some(inner) = inner.upgrade() else {
                    return;
                };
                let client = {
                    let mut st = inner.lock();
                    // Un panel que se cerró o salió mientras se preguntaba ya no tiene dónde.
                    moved.retain(|m| match m {
                        FromSession::Where {
                            pane,
                            program,
                            cwd,
                            command,
                        } => match st.panes.get_mut(pane).filter(|s| s.exited.is_none()) {
                            Some(slot) => {
                                slot.moved(program, cwd, command);
                                true
                            }
                            None => false,
                        },
                        _ => false,
                    });
                    let seen = st.seen_by_app();
                    for pane in ended {
                        if let Some(slot) = st.panes.get_mut(&pane) {
                            slot.command_ended(seen);
                        }
                    }
                    st.client.clone()
                };
                if let Some(client) = client
                    && !moved.is_empty()
                {
                    client.send(&moved);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::Receiver;
    use std::thread::JoinHandle;

    use tsuba_term::pruebas::como_agente;
    use tsuba_term::{BlockedKind, Frame, GridSize, HUESO};

    use super::*;

    const LIMIT: Duration = Duration::from_secs(10);

    /// Un servidor con su socket en una carpeta propia, que se borra al final.
    struct Fixture {
        server: Server,
        dir: PathBuf,
        listener: UnixListener,
    }

    impl Fixture {
        fn new() -> Fixture {
            static N: AtomicUsize = AtomicUsize::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("tsuba-sesion-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let listener = UnixListener::bind(dir.join("s.sock")).unwrap();
            Fixture {
                server: Server::new(),
                dir,
                listener,
            }
        }

        /// Una app que se conecta y saluda; el servidor la atiende en otro hilo.
        fn connect(&self) -> (App, FromSession) {
            let stream = UnixStream::connect(self.dir.join("s.sock")).unwrap();
            let (conn, _) = self.listener.accept().unwrap();
            let server = self.server.clone();
            let serving = std::thread::spawn(move || server.serve(conn));
            let app = App::new(stream, serving);
            app.send(ToSession::Hello {
                version: SESSION_VERSION,
            });
            let first = app.rx.recv_timeout(LIMIT).expect("no llegó el saludo");
            (app, first)
        }

        fn welcome(&self) -> (App, Welcome) {
            match self.connect() {
                (app, FromSession::Welcome(w)) => (app, w),
                (_, other) => panic!("en vez de Welcome llegó {other:?}"),
            }
        }

        fn flag(&self, name: &str) -> PathBuf {
            self.dir.join(name)
        }

        /// Deja pasar al panel que espera ese paso (`awaits`).
        fn step(&self, name: &str) {
            std::fs::write(self.flag(&format!("paso.{name}")), "").unwrap();
        }

        /// Espera hasta que el estado del servidor cumpla `ok`.
        fn until(&self, mut ok: impl FnMut(&State) -> bool) {
            let end = Instant::now() + LIMIT;
            while !ok(&self.server.inner.lock()) {
                assert!(Instant::now() < end, "el servidor nunca llegó a ese estado");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// La app de las pruebas: escribe por el socket y lee en un hilo, que pasa cada mensaje a `rx`.
    struct App {
        stream: UnixStream,
        rx: Receiver<FromSession>,
        serving: Option<JoinHandle<io::Result<()>>>,
    }

    impl App {
        fn new(stream: UnixStream, serving: JoinHandle<io::Result<()>>) -> App {
            let (tx, rx) = mpsc::channel();
            let mut r = stream.try_clone().unwrap();
            std::thread::spawn(move || {
                while let Ok(m) = read_msg::<FromSession>(&mut r) {
                    if tx.send(m).is_err() {
                        return;
                    }
                }
            });
            App {
                stream,
                rx,
                serving: Some(serving),
            }
        }

        fn send(&self, m: ToSession) {
            write_msg(&mut &self.stream, &m).unwrap();
        }

        fn cmd(&self, pane: PaneN, cmd: Cmd) {
            self.send(ToSession::Cmd { pane, cmd });
        }

        fn spawn(&self, pane: PaneN, script: &str, flag: &Path) {
            self.spawn_with(pane, script, flag, Vec::new());
        }

        fn spawn_with(&self, pane: PaneN, script: &str, flag: &Path, env: Vec<(String, String)>) {
            let args = vec![
                "-c".into(),
                script.into(),
                "sh".into(),
                flag.display().to_string(),
            ];
            self.send(ToSession::Spawn(Spawn {
                pane,
                size: GridSize {
                    cols: 40,
                    rows: 6,
                    cell_w: 9,
                    cell_h: 18,
                },
                palette: HUESO,
                cwd: None,
                program: Some(("sh".into(), args)),
                env,
            }));
        }

        /// El primer mensaje que cumple `ok`, saltándose los demás.
        fn wait(&self, mut ok: impl FnMut(&FromSession) -> bool) -> FromSession {
            let end = Instant::now() + LIMIT;
            loop {
                let left = end.saturating_duration_since(Instant::now());
                match self.rx.recv_timeout(left) {
                    Ok(m) if ok(&m) => return m,
                    Ok(_) => {}
                    Err(e) => panic!("no llegó lo esperado: {e}"),
                }
            }
        }

        /// Espera un `Frame` de `pane` con una fila que cumpla `ok` y devuelve el texto de esa fila.
        fn row(&self, pane: PaneN, mut ok: impl FnMut(&str) -> bool) -> String {
            let mut found = None;
            self.wait(|m| match m {
                FromSession::Frame { pane: p, frame } if *p == pane => {
                    found = rows(frame).into_iter().find(|r| ok(r));
                    found.is_some()
                }
                _ => false,
            });
            found.unwrap()
        }

        /// Se va con `Detach` y espera a que el servidor termine de atenderla.
        fn detach(mut self) {
            self.send(ToSession::Detach);
            let serving = self.serving.take().unwrap();
            serving.join().unwrap().unwrap();
        }
    }

    /// Cerrar el socket termina el hilo que la atiende, y con él su copia del servidor: así ningún panel sobrevive a
    /// la prueba.
    impl Drop for App {
        fn drop(&mut self) {
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }

    fn rows(f: &Frame) -> Vec<String> {
        f.rows
            .iter()
            .map(|(_, cells)| cells.iter().map(|c| c.text.as_str()).collect::<String>())
            .map(|r| r.trim_end().to_string())
            .collect()
    }

    /// Espera a que el archivo `flag` exista.
    const AWAIT_FLAG: &str = r#"while [ ! -e "$1" ]; do sleep 0.02; done"#;

    #[test]
    fn a_pane_runs_and_draws() {
        let t = Fixture::new();
        let (app, w) = t.welcome();
        assert_eq!(w.version, SESSION_VERSION);
        assert_eq!(w.sesion_pid, std::process::id());
        assert!(w.panes.is_empty());
        app.spawn(1, "echo hola; exec cat", &t.flag("-"));
        app.cmd(1, Cmd::Activate);
        app.row(1, |r| r == "hola");
        app.cmd(1, Cmd::Input(b"x\n".to_vec()));
        app.row(1, |r| r == "x");
    }

    /// La tinta de la primera celda de la fila que dice `text`, en el siguiente `Frame` de `pane` que la trae.
    fn ink_of(app: &App, pane: PaneN, text: &str) -> [u8; 3] {
        let mut ink = None;
        app.wait(|m| match m {
            FromSession::Frame { pane: p, frame } if *p == pane => {
                let at = rows(frame).iter().position(|r| r == text);
                ink = at.map(|i| frame.rows[i].1[0].fg);
                ink.is_some()
            }
            _ => false,
        });
        ink.unwrap()
    }

    #[test]
    fn the_session_applies_set_palette() {
        let mut otra = HUESO;
        otra.ansi[1] = [0xd9, 0x57, 0x3b];
        let t = Fixture::new();
        let (app, _) = t.welcome();
        for pane in [1, 2] {
            app.spawn(pane, r"printf '\033[31mrojo'; exec cat", &t.flag("-"));
        }
        // El 1 se ve; el 2 está oculto.
        app.cmd(1, Cmd::Activate);
        assert_eq!(ink_of(&app, 1, "rojo"), HUESO.ansi[1]);
        t.until(|st| st.panes[&2].pane.output_bytes() > 0);
        app.send(ToSession::SetPalette { palette: otra });
        assert_eq!(ink_of(&app, 1, "rojo"), otra.ansi[1]);
        app.cmd(2, Cmd::Activate);
        assert_eq!(ink_of(&app, 2, "rojo"), otra.ansi[1]);
        // La app que vuelve la manda antes de ver sus paneles: la primera pantalla ya la trae.
        app.detach();
        let (app, _) = t.welcome();
        app.send(ToSession::SetPalette { palette: HUESO });
        app.cmd(1, Cmd::Activate);
        assert_eq!(ink_of(&app, 1, "rojo"), HUESO.ansi[1]);
    }

    #[test]
    fn detach_and_come_back() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let flag = t.flag("tarde");
        app.spawn(1, &format!("{AWAIT_FLAG}; echo tarde; exec cat"), &flag);
        app.cmd(1, Cmd::Activate);
        app.wait(|m| matches!(m, FromSession::Frame { .. }));
        app.detach();
        // Sin app: el panel escribe y el servidor lo nota sin activarlo.
        std::fs::write(&flag, "").unwrap();
        t.until(|st| st.panes[&1].pane.output_bytes() > st.panes[&1].seen);
        // Como si la app se hubiera ido hace minuto y medio.
        {
            let mut st = t.server.inner.lock();
            st.left = st
                .left
                .and_then(|at| at.checked_sub(Duration::from_secs(90)));
        }
        let (app, w) = t.welcome();
        assert!(w.away_secs >= 90, "away_secs = {}", w.away_secs);
        assert_eq!(w.panes.len(), 1);
        assert_eq!(w.panes[0].pane, 1);
        assert!(w.panes[0].news, "el panel escribió sin app");
        assert_eq!(w.panes[0].exited, None);
        app.cmd(1, Cmd::Activate);
        // `output_bytes` cuenta antes de que los bytes lleguen al hilo del panel: con la máquina cargada `Activate` les
        // gana, y el cuadro completo sale en blanco, con «tarde» en el siguiente.
        let mut primero_completo = None;
        app.wait(|m| match m {
            FromSession::Frame { pane: 1, frame } => {
                primero_completo.get_or_insert(frame.full);
                rows(frame).iter().any(|r| r == "tarde")
            }
            _ => false,
        });
        assert_eq!(primero_completo, Some(true));
        // Ya se vio: la siguiente vez no hay nada nuevo.
        app.detach();
        let (_app, w) = t.welcome();
        assert!(!w.panes[0].news);
    }

    #[test]
    fn status_while_away_is_kept() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let flag = t.flag("listo");
        // `cat` sin `exec`: Claude sigue en primer plano cuando el hilo del panel pregunta quién mandó el 7501.
        let script = as_claude(&format!(
            r"{AWAIT_FLAG}; printf '\033]2;cargo\007\033]9;terminó\007\033]7501;state=done:app=claude-code\007'; cat"
        ));
        app.spawn(1, &script, &flag);
        app.detach();
        std::fs::write(&flag, "").unwrap();
        t.until(|st| !st.panes[&1].status.is_empty());
        let (app, w) = t.welcome();
        let p = &w.panes[0];
        assert_eq!(p.title.as_deref(), Some("cargo"));
        assert_eq!(
            p.status,
            vec![Event::ProgramStatus {
                id: String::new(),
                app: "claude-code".into(),
                state: RunState::Done,
                kind: BlockedKind::None,
                progress: None,
                title: String::new(),
                message: String::new(),
            }]
        );
        // El aviso de mientras no estaba llega justo después del saludo.
        let next = app.rx.recv_timeout(LIMIT).unwrap();
        assert_eq!(
            next,
            FromSession::Events {
                pane: 1,
                events: vec![Event::Notify {
                    title: String::new(),
                    body: "terminó".into(),
                }],
            }
        );
    }

    #[test]
    fn exits_are_reported() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exit 3", &t.flag("-"));
        let exit = app.wait(|m| matches!(m, FromSession::Exited { .. }));
        assert_eq!(
            exit,
            FromSession::Exited {
                pane: 1,
                code: Some(3)
            }
        );
        // La app lo cierra al verlo salido.
        app.send(ToSession::Close { pane: 1 });
        // Sin app.
        let flag = t.flag("sal");
        app.spawn(2, &format!("{AWAIT_FLAG}; exit 4"), &flag);
        app.detach();
        std::fs::write(&flag, "").unwrap();
        t.until(|st| st.panes[&2].exited.is_some());
        let (app, w) = t.welcome();
        let panes: Vec<(PaneN, Option<i32>)> = w.panes.iter().map(|p| (p.pane, p.exited)).collect();
        assert_eq!(panes, vec![(2, Some(4))], "el 1 ya se cerró");
        // Hasta que la app lo cierra, se repite.
        app.detach();
        let (app, w) = t.welcome();
        assert_eq!(w.panes.len(), 1);
        assert_eq!(w.panes[0].exited, Some(4));
        app.send(ToSession::Close { pane: 2 });
        app.detach();
        let (_app, w) = t.welcome();
        assert!(w.panes.is_empty());
        assert!(!t.server.idle(), "hay una app conectada");
    }

    /// De punta a punta. No cuida el orden en que `State::drain` pregunta y recoge: con el de antes también pasa casi
    /// siempre.
    #[test]
    fn the_last_screen_goes_before_the_exit() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let flag = t.flag("sal");
        app.spawn(
            1,
            &format!("{AWAIT_FLAG}; echo uno; echo fin; exit 3"),
            &flag,
        );
        app.cmd(1, Cmd::Activate);
        app.wait(|m| matches!(m, FromSession::Frame { .. }));
        std::fs::write(&flag, "").unwrap();
        let mut last = false;
        app.wait(|m| {
            if let FromSession::Frame { frame, .. } = m {
                last |= rows(frame).iter().any(|r| r == "fin");
            }
            matches!(m, FromSession::Exited { .. })
        });
        assert!(last, "el `Exited` llegó sin la última pantalla");
    }

    #[test]
    fn an_exit_comes_back_until_the_app_closes_it() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exit 5", &t.flag("-"));
        app.wait(|m| matches!(m, FromSession::Exited { pane: 1, .. }));
        // Como si el `Exited` no hubiera llegado: la app se va sin cerrar el panel.
        app.detach();
        assert!(!t.server.idle(), "la app no lo ha cerrado");
        let (_app, w) = t.welcome();
        assert_eq!(w.panes.len(), 1);
        assert_eq!(w.panes[0].exited, Some(5));
    }

    #[test]
    fn a_welcome_that_does_not_arrive_loses_nothing() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let flag = t.flag("aviso");
        app.spawn(
            1,
            &format!(r"{AWAIT_FLAG}; printf '\033]9;listo\007'; exec cat"),
            &flag,
        );
        app.detach();
        std::fs::write(&flag, "").unwrap();
        t.until(|st| !st.panes[&1].missed.is_empty());
        // Una app que saluda pero a la que ya no se le puede escribir: el `Welcome` no sale. (Soltar su lado no
        // basta: otra prueba que lanza un proceso justo ahora se lleva una copia del socket hasta su `exec`.)
        let stream = UnixStream::connect(t.dir.join("s.sock")).unwrap();
        let (conn, _) = t.listener.accept().unwrap();
        write_msg(
            &mut &stream,
            &ToSession::Hello {
                version: SESSION_VERSION,
            },
        )
        .unwrap();
        conn.shutdown(Shutdown::Write).unwrap();
        assert!(t.server.serve(conn).is_err());
        // La siguiente recibe todo: lo nuevo y el aviso.
        let (app, w) = t.welcome();
        assert!(w.panes[0].news);
        let next = app.rx.recv_timeout(LIMIT).unwrap();
        assert_eq!(
            next,
            FromSession::Events {
                pane: 1,
                events: vec![Event::Notify {
                    title: String::new(),
                    body: "listo".into(),
                }],
            }
        );
    }

    #[test]
    fn a_silent_connection_is_closed() {
        let t = Fixture::new();
        let stream = UnixStream::connect(t.dir.join("s.sock")).unwrap();
        let (conn, _) = t.listener.accept().unwrap();
        let server = t.server.clone();
        let serving = std::thread::spawn(move || server.serve(conn));
        // Sin `Hello`: a los 5 s se cierra.
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        assert!(
            matches!(read_msg::<FromSession>(&mut &stream), Err(Bad::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof),
            "cierra"
        );
        assert!(serving.join().unwrap().is_err());
    }

    #[test]
    fn a_peek_without_hello_is_not_an_error() {
        // Lo que hace quien solo pregunta si hay alguien (otro `tsuba-sesion` al arrancar, o una app que busca otras
        // versiones): se conecta y cierra sin saludar.
        let t = Fixture::new();
        drop(UnixStream::connect(t.dir.join("s.sock")).unwrap());
        let (conn, _) = t.listener.accept().unwrap();
        let end = t.server.serve(conn);
        assert!(end.is_ok(), "{end:?}");
    }

    #[test]
    fn a_stuck_app_does_not_hold_up_the_end() {
        let t = Fixture::new();
        let (_app, _) = t.welcome();
        // Como si el hilo de los paneles se hubiera atorado escribiéndole a una app que no lee: con el candado de su
        // conexión tomado.
        let client = t.server.inner.lock().client.clone().unwrap();
        let held = client.lock();
        let server = t.server.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            server.shut_down(Duration::from_millis(50));
            let _ = tx.send(());
        });
        assert!(rx.recv_timeout(LIMIT).is_ok(), "shut_down esperó a la app");
        drop(held);
    }

    #[test]
    fn without_an_app_the_end_does_not_wait() {
        let t = Fixture::new();
        let at = Instant::now();
        t.server.shut_down(LIMIT);
        assert!(at.elapsed() < LIMIT / 2, "esperó {:?}", at.elapsed());
    }

    #[test]
    fn kill_all_hangs_up_everything() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let mut pids = Vec::new();
        for pane in [1, 2] {
            app.spawn(pane, "echo $$; exec sleep 30", &t.flag("-"));
            app.cmd(pane, Cmd::Activate);
            let row = app.row(pane, |r| r.parse::<i32>().is_ok());
            pids.push(row.parse::<i32>().unwrap());
        }
        app.send(ToSession::KillAll);
        let mut exited = Vec::new();
        while exited.len() < 2 {
            if let FromSession::Exited { pane, code } =
                app.wait(|m| matches!(m, FromSession::Exited { .. }))
            {
                exited.push((pane, code));
            }
        }
        exited.sort();
        assert_eq!(exited, vec![(1, None), (2, None)]);
        let end = Instant::now() + LIMIT;
        while !pids.iter().all(|&pid| gone(pid)) {
            assert!(Instant::now() < end, "siguen vivos: {pids:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Sin paneles y sin app no queda nada.
        assert!(!t.server.idle());
        app.detach();
        assert!(t.server.idle());
    }

    #[test]
    fn the_pane_env_has_the_session_id() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let env = vec![
            ("TSUBA_STATE_DIR".into(), "/tmp/estado".into()),
            // No se deja cambiar.
            ("TSUBA_PANE".into(), "otro".into()),
        ];
        app.spawn_with(
            7,
            r#"echo "$TSUBA_PANE $TSUBA_STATE_DIR"; exec cat"#,
            &t.flag("-"),
            env,
        );
        app.cmd(7, Cmd::Activate);
        let want = format!("{}-7 /tmp/estado", std::process::id());
        app.row(7, |r| r == want);
    }

    #[test]
    fn a_second_app_is_busy() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exec cat", &t.flag("-"));
        let (_other, busy) = t.connect();
        assert_eq!(
            busy,
            FromSession::Busy {
                reason: BUSY.into()
            }
        );
        // La primera sigue.
        app.cmd(1, Cmd::Activate);
        app.cmd(1, Cmd::Input(b"sigo\n".to_vec()));
        app.row(1, |r| r == "sigo");
    }

    #[test]
    fn another_version_gets_a_welcome_and_nothing_more() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exec cat", &t.flag("-"));
        app.detach();
        let stream = UnixStream::connect(t.dir.join("s.sock")).unwrap();
        let (conn, _) = t.listener.accept().unwrap();
        let server = t.server.clone();
        let serving = std::thread::spawn(move || server.serve(conn));
        write_msg(
            &mut &stream,
            &ToSession::Hello {
                version: SESSION_VERSION + 1,
            },
        )
        .unwrap();
        let w: FromSession = read_msg(&mut &stream).unwrap();
        assert!(
            matches!(&w, FromSession::Welcome(w) if w.panes.len() == 1),
            "{w:?}"
        );
        assert!(
            matches!(read_msg::<FromSession>(&mut &stream), Err(Bad::Io(_))),
            "cierra"
        );
        serving.join().unwrap().unwrap();
        assert!(!t.server.idle(), "el panel sigue");
    }

    /// Le manda `Hello` de otra versión y devuelve su `Welcome`, que es lo único que contesta.
    fn other_version(t: &Fixture) -> Welcome {
        let stream = UnixStream::connect(t.dir.join("s.sock")).unwrap();
        let (conn, _) = t.listener.accept().unwrap();
        let server = t.server.clone();
        let serving = std::thread::spawn(move || server.serve(conn));
        write_msg(
            &mut &stream,
            &ToSession::Hello {
                version: SESSION_VERSION + 1,
            },
        )
        .unwrap();
        let FromSession::Welcome(w) = read_msg(&mut &stream).unwrap() else {
            panic!("no contestó un Welcome");
        };
        serving.join().unwrap().unwrap();
        w
    }

    #[test]
    fn another_version_is_told_only_the_live_panes() {
        // Ruling R40.
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exit 3", &t.flag("-"));
        app.wait(|m| matches!(m, FromSession::Exited { pane: 1, .. }));
        app.spawn(2, "exec cat", &t.flag("-"));
        app.detach();
        let w = other_version(&t);
        let panes: Vec<PaneN> = w.panes.iter().map(|p| p.pane).collect();
        assert_eq!(panes, vec![2]);
        assert!(!t.server.close_if_idle(false), "le queda uno vivo");
        // Su versión los ve a los dos.
        let (_app, w) = t.welcome();
        assert_eq!(w.panes.len(), 2);
    }

    #[test]
    fn without_live_panes_another_version_ends_it() {
        // Ruling R40: el `Welcome` a otra versión y termina, aunque no haya pasado el plazo de la primera app.
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exit 3", &t.flag("-"));
        app.wait(|m| matches!(m, FromSession::Exited { pane: 1, .. }));
        app.detach();
        assert!(!t.server.close_if_idle(false), "el salido lo mantiene");
        assert!(other_version(&t).panes.is_empty());
        assert!(t.server.close_if_idle(false));
    }

    #[test]
    fn another_version_does_not_end_one_in_the_foreground() {
        // Con systemd (`--primer-plano`) no termina solo. (Con una app de su versión conectada, la otra recibe `Busy`.)
        let mut t = Fixture::new();
        t.server = Server::in_foreground();
        let (app, _) = t.welcome();
        app.detach();
        assert!(other_version(&t).panes.is_empty());
        assert!(!t.server.inner.lock().closing);
    }

    #[test]
    fn nor_does_it_end_one_still_waiting_for_its_first_app() {
        // Uno recién lanzado sin paneles espera a la app que lo lanzó: otra versión que se asoma no lo termina.
        let t = Fixture::new();
        other_version(&t);
        assert!(!t.server.inner.lock().closing);
    }

    #[test]
    fn pane_ids_are_never_handed_out_twice() {
        // Ruling R39: el `Welcome` dice desde dónde seguir, aunque el más alto ya se haya cerrado.
        let t = Fixture::new();
        let (app, w) = t.welcome();
        assert_eq!(w.next_pane, 0);
        app.spawn(5, "exec cat", &t.flag("-"));
        app.spawn(6, "exec cat", &t.flag("-"));
        app.send(ToSession::Close { pane: 6 });
        app.detach();
        let (_app, w) = t.welcome();
        assert_eq!(w.panes.len(), 1);
        assert_eq!(w.next_pane, 7);
    }

    #[test]
    fn panes_lose_focus_when_the_app_leaves() {
        // Un programa con el modo 1004 sabe que la app se fue.
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let out = t.flag("foco");
        let script =
            r#"stty -icanon -echo; printf '\033[?1004h'; exec dd bs=1 of="$1" 2>/dev/null"#;
        app.spawn(1, script, &out);
        let read = || std::fs::read(&out).unwrap_or_default();
        // Hasta que el modo 1004 está puesto, `Focus` no manda nada.
        let end = Instant::now() + LIMIT;
        while !read().ends_with(b"\x1b[I") {
            assert!(Instant::now() < end, "nunca se puso el modo 1004");
            app.cmd(1, Cmd::Focus(true));
            std::thread::sleep(Duration::from_millis(20));
        }
        app.detach();
        t.until(|_| read().ends_with(b"\x1b[O"));
    }

    #[test]
    fn a_message_too_big_is_left_out_and_the_rest_goes() {
        // Un `Events` que no cabe se parte; un evento que solo no cabe se tira. La conexión sigue.
        let (mut a, b) = UnixStream::pair().unwrap();
        let big = |c: char, mb: usize| Event::Copied(c.to_string().repeat(mb << 20));
        let reading = std::thread::spawn(move || {
            let mut got = Vec::new();
            while let Ok(m) = read_msg::<FromSession>(&mut &b) {
                got.push(m);
            }
            got
        });
        let msgs = [
            FromSession::Events {
                pane: 1,
                events: vec![big('a', 7), Event::Bell, big('b', 7), big('c', 7)],
            },
            FromSession::Events {
                pane: 2,
                events: vec![big('x', 17), Event::Bell],
            },
            FromSession::Exited {
                pane: 3,
                code: Some(0),
            },
        ];
        send_all(&mut a, &msgs).unwrap();
        drop(a);
        let got = reading.join().unwrap();
        let mut events: Vec<(PaneN, String)> = Vec::new();
        for m in &got {
            if let FromSession::Events { pane, events: es } = m {
                for e in es {
                    let what = match e {
                        Event::Copied(s) => format!("{}×{}", &s[..1], s.len() >> 20),
                        other => format!("{other:?}"),
                    };
                    events.push((*pane, what));
                }
            }
        }
        let want: Vec<(PaneN, String)> =
            [(1, "a×7"), (1, "Bell"), (1, "b×7"), (1, "c×7"), (2, "Bell")]
                .iter()
                .map(|(p, w)| (*p, (*w).to_string()))
                .collect();
        assert_eq!(events, want, "en orden, sin el que no cabe");
        assert_eq!(
            got.last(),
            Some(&FromSession::Exited {
                pane: 3,
                code: Some(0)
            })
        );
    }

    #[test]
    fn where_follows_the_foreground() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let flag = t.flag("-");
        let dir = std::fs::canonicalize(&t.dir).unwrap();
        app.spawn(1, &format!("cd '{}'; exec sh -i", dir.display()), &flag);
        app.cmd(1, Cmd::Input(b"sleep 30\n".to_vec()));
        app.wait(|m| {
            matches!(m, FromSession::Where { pane: 1, program: Some(p), cwd: Some(c), .. }
                if p == "sleep" && c.canonicalize().ok().as_ref() == Some(&dir))
        });
        app.cmd(1, Cmd::Input(b"\x03".to_vec()));
        app.wait(|m| {
            matches!(
                m,
                FromSession::Where {
                    pane: 1,
                    program: None,
                    ..
                }
            )
        });
    }

    #[test]
    fn where_carries_the_command() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exec sh -i", &t.flag("-"));
        app.cmd(1, Cmd::Input(b"sleep 30\n".to_vec()));
        let sleep_30 = Some(vec!["sleep".to_owned(), "30".to_owned()]);
        app.wait(|m| {
            matches!(m, FromSession::Where { pane: 1, program: Some(p), command, .. }
                if p == "sleep" && *command == sleep_30)
        });
        // Una app que llega después lo encuentra en el `Welcome`.
        app.detach();
        let (app, w) = t.welcome();
        assert_eq!(w.panes[0].command, sleep_30);
        // Con la shell en primer plano, no hay línea de comando.
        app.cmd(1, Cmd::Input(b"\x03".to_vec()));
        app.wait(|m| {
            matches!(
                m,
                FromSession::Where {
                    pane: 1,
                    program: None,
                    command: None,
                    ..
                }
            )
        });
    }

    /// Un OSC 7501 de Claude.
    fn says(state: &str) -> String {
        format!(r#"printf "\033]7501;state={state}:app=claude-code\007""#)
    }

    /// Espera a que exista el archivo de ese paso (`Fixture::step`).
    fn awaits(step: &str) -> String {
        format!(r#"while [ ! -e "$1.{step}" ]; do sleep 0.02; done"#)
    }

    /// `script` corre en un proceso `claude` de verdad (`como_agente`), con el mismo `$1` que el panel: así cuenta lo que
    /// avisa (un OSC 7501 solo vale si viene del agente en primer plano). Como acaba en `exec`, lo que siga no corre.
    fn as_claude(script: &str) -> String {
        let script = format!(r#"set -- "$TSUBA_PASO"; {script}"#);
        format!(
            "export TSUBA_PASO=\"$1\"\n{}",
            como_agente("claude", &script)
        )
    }

    /// Un comando que la shell del panel corre en primer plano, en una subshell. Solo él con control de trabajos: si no,
    /// cada `sleep` de `awaits` sería otro.
    fn in_front(script: &str) -> String {
        format!("set -m; (\n{script}\n); set +m")
    }

    /// Los estados del panel 1 que trae el saludo.
    fn states(w: &Welcome) -> Vec<RunState> {
        let status = w.panes[0].status.iter();
        status
            .filter_map(|e| match e {
                Event::ProgramStatus { state, .. } => Some(*state),
                _ => None,
            })
            .collect()
    }

    fn has_status(st: &State) -> bool {
        // Se pregunta también antes de que el panel se abra.
        st.panes.get(&1).is_some_and(|s| !s.status.is_empty())
    }

    fn at_the_shell(st: &State) -> bool {
        st.panes[&1].program.is_none()
    }

    type Seen = fn(&State) -> bool;

    /// Un agente que avisa `state` y en el paso `fin` muere sin limpiar, con cada señal de que un comando acabó por
    /// separado: la shell que vuelve al primer plano, y el OSC 133;D con el programa siempre en `None`. Con cada uno,
    /// cómo se sabe que ya corre y que el servidor ya vio su fin (el título va detrás del 133;D).
    fn endings(state: &str) -> [(String, Seen, Seen); 2] {
        let agent = format!("{}; {}", says(state), awaits("fin"));
        [
            (
                format!("{}; exec cat", in_front(&as_claude(&agent))),
                |st| has_status(st) && !at_the_shell(st),
                at_the_shell,
            ),
            (
                as_claude(&format!(
                    r"{agent}; printf '\033]133;D\007\033]2;fin\007'; exec cat"
                )),
                has_status,
                |st| st.panes[&1].title.as_deref() == Some("fin"),
            ),
        ]
    }

    #[test]
    fn a_done_of_a_command_that_ended_away_comes_back_once() {
        // `claude -p …` con la ventana cerrada: avisa que terminó y enseguida se acaba.
        for (script, runs, ended) in endings("done") {
            let t = Fixture::new();
            let (app, _) = t.welcome();
            app.spawn(1, &script, &t.flag("paso"));
            t.until(runs);
            app.detach();
            t.step("fin");
            t.until(ended);
            // Una app de otra versión solo se asoma: no se lo lleva.
            assert_eq!(states(&other_version(&t)), [RunState::Done], "{script}");
            let (app, w) = t.welcome();
            assert_eq!(states(&w), [RunState::Done], "{script}");
            app.detach();
            let (_app, w) = t.welcome();
            assert_eq!(states(&w), [], "ya lo recibió: {script}");
        }
    }

    #[test]
    fn a_command_that_ends_with_the_app_takes_its_status() {
        for state in ["working", "done"] {
            for (script, runs, ended) in endings(state) {
                let t = Fixture::new();
                let (app, _) = t.welcome();
                app.spawn(1, &script, &t.flag("paso"));
                t.until(runs);
                t.step("fin");
                t.until(ended);
                app.detach();
                let (_app, w) = t.welcome();
                assert_eq!(states(&w), [], "{state}: {script}");
            }
        }
    }

    #[test]
    fn one_that_dies_working_while_away_is_not_sent() {
        for (script, runs, ended) in endings("working") {
            let t = Fixture::new();
            let (app, _) = t.welcome();
            app.spawn(1, &script, &t.flag("paso"));
            t.until(runs);
            app.detach();
            t.step("fin");
            t.until(ended);
            let (_app, w) = t.welcome();
            assert_eq!(states(&w), [], "{script}");
        }
    }

    #[test]
    fn another_command_takes_a_done_nobody_saw() {
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let script = [
            in_front(&as_claude(&format!("{}; {}", says("done"), awaits("fin")))),
            awaits("otro"),
            in_front("exec sleep 30"),
        ]
        .join("; ");
        app.spawn(1, &script, &t.flag("paso"));
        t.until(|st| has_status(st) && !at_the_shell(st));
        app.detach();
        t.step("fin");
        t.until(at_the_shell);
        assert!(has_status(&t.server.inner.lock()), "se conserva");
        t.step("otro");
        t.until(|st| !at_the_shell(st));
        let (_app, w) = t.welcome();
        assert_eq!(states(&w), []);
    }

    #[test]
    fn a_done_that_comes_after_the_shell_is_kept() {
        // Como si el sondeo le ganara al hilo del panel: el «terminó» llega cuando ya se vio la shell.
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let script = [
            in_front(&as_claude(&format!(
                "{}; {}",
                says("working"),
                awaits("fin")
            ))),
            awaits("tarde"),
            // `cat` sin `exec`: Claude sigue en primer plano cuando el hilo del panel pregunta quién mandó el 7501.
            as_claude(&format!("{}; cat", says("done"))),
        ]
        .join("; ");
        app.spawn(1, &script, &t.flag("paso"));
        t.until(|st| has_status(st) && !at_the_shell(st));
        app.detach();
        t.step("fin");
        t.until(at_the_shell);
        assert!(
            !has_status(&t.server.inner.lock()),
            "el que trabajaba se fue"
        );
        t.step("tarde");
        t.until(has_status);
        let (_app, w) = t.welcome();
        assert_eq!(states(&w), [RunState::Done]);
    }

    #[test]
    fn a_live_agent_keeps_its_status() {
        // Espera un permiso, y luego abre un editor en primer plano: pasar de un programa a otro no es acabar.
        let t = Fixture::new();
        let (app, _) = t.welcome();
        let agent = format!(
            "{}; {}; set -m; sleep 30",
            says("blocked"),
            awaits("editor")
        );
        app.spawn(1, &in_front(&as_claude(&agent)), &t.flag("paso"));
        t.until(|st| has_status(st) && !at_the_shell(st));
        app.detach();
        for _ in 0..2 {
            let (app, w) = t.welcome();
            assert_eq!(states(&w), [RunState::Blocked]);
            app.detach();
        }
        t.step("editor");
        t.until(|st| st.panes[&1].program.as_deref() == Some("sleep"));
        let (_app, w) = t.welcome();
        assert_eq!(states(&w), [RunState::Blocked]);
    }

    /// Una app que saluda y no lee: con un título que no cabe en el búfer del socket, el servidor se queda a media
    /// escritura del `Welcome`.
    fn stuck_greeting(t: &Fixture) -> (UnixStream, JoinHandle<io::Result<()>>) {
        let title = Some("x".repeat(4 << 20));
        t.server.inner.lock().panes.get_mut(&1).unwrap().title = title;
        let stream = UnixStream::connect(t.dir.join("s.sock")).unwrap();
        let (conn, _) = t.listener.accept().unwrap();
        let server = t.server.clone();
        let serving = std::thread::spawn(move || server.serve(conn));
        let hello = ToSession::Hello {
            version: SESSION_VERSION,
        };
        write_msg(&mut &stream, &hello).unwrap();
        t.until(|st| st.client.is_some());
        (stream, serving)
    }

    #[test]
    fn a_done_is_not_lost_with_an_app_that_dies_greeting() {
        // El comando acaba mientras se escribe el `Welcome`, y la app se cae sin recibirlo.
        for (script, runs, ended) in endings("done") {
            let t = Fixture::new();
            let (app, _) = t.welcome();
            app.spawn(1, &script, &t.flag("paso"));
            t.until(runs);
            app.detach();
            let (stream, serving) = stuck_greeting(&t);
            t.step("fin");
            t.until(ended);
            drop(stream);
            assert!(serving.join().unwrap().is_err(), "no lo recibió");
            let (app, w) = t.welcome();
            assert_eq!(states(&w), [RunState::Done], "{script}");
            app.detach();
            let (_app, w) = t.welcome();
            assert_eq!(states(&w), [], "ya lo recibió: {script}");
        }
    }

    #[test]
    fn the_poll_and_the_events_may_cross() {
        use Step::{Poll, Says};
        use tsuba_term::RunState::{Blocked, Done, Working};

        enum Step {
            /// Una vuelta del sondeo que ve este programa.
            Poll(Option<&'static str>),
            /// Llega un estado por el hilo del panel.
            Says(RunState),
        }
        const SHELL: Step = Poll(None);
        const CLAUDE: Step = Poll(Some("claude"));
        let t = Fixture::new();
        let (app, _) = t.welcome();
        app.spawn(1, "exec cat", &t.flag("-"));
        t.until(|st| st.panes.contains_key(&1));
        // Con el estado tomado el sondeo de verdad no mueve nada.
        let mut st = t.server.inner.lock();
        let slot = st.panes.get_mut(&1).unwrap();
        // Si hay app, lo que pasa, lo que se guarda y lo que queda después de que una app lo recibe.
        for (n, (connected, steps, kept, after)) in [
            (
                false,
                vec![CLAUDE, Says(Done), SHELL, SHELL],
                vec![Done],
                vec![],
            ),
            // El «terminó» llega después de que el sondeo vio la shell.
            (
                false,
                vec![CLAUDE, Says(Working), SHELL, Says(Done), SHELL],
                vec![Done],
                vec![],
            ),
            (
                true,
                vec![CLAUDE, Says(Working), SHELL, Says(Done), SHELL],
                vec![],
                vec![],
            ),
            // Lo último que llega tarde no es un «terminó».
            (
                false,
                vec![CLAUDE, SHELL, Says(Working), SHELL],
                vec![],
                vec![],
            ),
            // Otro agente que avisa antes de que el sondeo lo vea: lo suyo no es del anterior.
            (
                false,
                vec![CLAUDE, Says(Done), SHELL, Says(Working), CLAUDE],
                vec![Working],
                vec![Working],
            ),
            (
                false,
                vec![CLAUDE, SHELL, Says(Done), CLAUDE, CLAUDE],
                vec![Done],
                vec![Done],
            ),
            // El programa del panel es el agente, o la shell lo corrió con `exec`: el sondeo no lo ve.
            (
                false,
                vec![SHELL, Says(Blocked), SHELL, SHELL],
                vec![Blocked],
                vec![Blocked],
            ),
            (
                false,
                vec![CLAUDE, SHELL, SHELL, Says(Blocked), SHELL],
                vec![Blocked],
                vec![Blocked],
            ),
        ]
        .into_iter()
        .enumerate()
        {
            slot.status.clear();
            slot.program = None;
            let mut w = Watched {
                fg: slot.pane.foreground().unwrap(),
                program: None,
                cwd: None,
                command: None,
                back: false,
            };
            for step in steps {
                match step {
                    Poll(program) => {
                        let ended = w.ended(program);
                        w.program = program.map(Into::into);
                        slot.moved(&w.program, &None, &None);
                        if ended {
                            slot.command_ended(connected);
                        }
                    }
                    Says(state) => slot.note(&status(state), connected),
                }
            }
            let has = |slot: &Slot| -> Vec<Event> {
                slot.status.iter().map(|s| s.event.clone()).collect()
            };
            let want =
                |states: Vec<RunState>| -> Vec<Event> { states.into_iter().map(status).collect() };
            assert_eq!(has(slot), want(kept), "caso {n}");
            slot.forget_ended();
            assert_eq!(has(slot), want(after), "caso {n}, ya recibido");
        }
    }

    fn status(state: RunState) -> Event {
        Event::ProgramStatus {
            id: String::new(),
            app: "claude-code".into(),
            state,
            kind: BlockedKind::None,
            progress: None,
            title: String::new(),
            message: String::new(),
        }
    }
}
