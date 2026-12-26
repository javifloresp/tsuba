//! Los plugins: procesos aparte que hablan con la app por líneas JSON (el crate `tsuba-plugin`, `docs/plugins.md`).
//!
//! Por cada plugin corren tres hilos, ninguno el de la interfaz:
//! - el que lo vigila (`watch`): busca el comando, abre su registro, lo arranca con su saludo y lo reinicia si muere,
//!   hasta `RESTARTS` veces por `RESTART_WINDOW`; después, o si habla otra versión, lo apaga con un aviso;
//! - el que le escribe (`write_queue`): saca los mensajes de su cola y los escribe en su stdin;
//! - el que lo lee (`read_lines`), uno por arranque: cada línea, con tope, al canal de la subscription.
//!
//! El hilo de la interfaz solo deja mensajes en la cola, acotada a `QUEUE` (`send`, que nunca espera), y recibe los del
//! plugin por `subscription`. La única espera es al salir: `bye`, de a lo más `BYE_WAIT`.

#[cfg(test)]
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use std::sync::mpsc::{
    self as std_mpsc, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::futures::StreamExt;
use iced::futures::channel::mpsc;
use iced::futures::stream::{self, BoxStream};
use iced::{Subscription, Task};
use serde::Deserialize;
use tsuba_plugin::{
    Anchor, Bad, Field, FromPlugin, MAX_LINE, PaneRef, PlanAgent, TaishoCard, ToPlugin, VERSION,
    Vistazo, decode, encode,
};
use tsuba_term::{Event, Foreground};

use crate::acomodo::SAVE_WAIT;
use crate::app::{App, Message, Seccion};
use crate::backend::Terminals;
use crate::config::{Config, Escritor};
use crate::grid::PaneId;
use crate::layers::Layer;
use crate::sheet_spec::BOTTOM;

/// Cuántas veces se reinicia un plugin que muere dentro de `RESTART_WINDOW`; a la siguiente queda apagado.
pub const RESTARTS: usize = 3;
pub const RESTART_WINDOW: Duration = Duration::from_secs(60);
/// Los mensajes que esperan a un plugin. Si se llena porque no lee, los nuevos se descartan y se anota en su registro.
pub const QUEUE: usize = 1_024;
/// Lo que espera la app al salir a que sus plugins se vayan, tras mandarles `bye`.
pub const BYE_WAIT: Duration = Duration::from_millis(200);
/// Los plugins de fábrica: su nombre y su comando.
const DEFAULTS: [(&str, &str); 2] = [("agentes", "tsuba-agentes"), ("github", "tsuba-github")];
/// Cada cuánto el vigía del primer plano revisa los paneles, mientras haya un plugin encendido.
pub const FOREGROUND_EVERY: Duration = Duration::from_secs(1);

/// Los mensajes de todos los plugins que esperan a la interfaz. Si se llena, el lector de cada plugin espera.
const INBOX: usize = 256;
/// Cuánto espera el lector antes de volver a probar con el canal lleno.
const INBOX_FULL_WAIT: Duration = Duration::from_millis(5);
/// Cada cuánto el vigía anota en el registro los mensajes descartados y mira si el plugin sigue vivo, aunque su
/// stdout siga abierto (un nieto que lo heredó).
const WATCH_EVERY: Duration = Duration::from_secs(1);
/// Cuánto se ve en el pie el aviso de un plugin apagado.
const OFF_NOTICE: Duration = Duration::from_secs(10);

/// Un plugin de la lista: su nombre (el de su registro), el comando y sus argumentos.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginCfg {
    pub name: String,
    /// Un nombre sin `/` se busca junto al binario de la app y luego en `PATH`.
    pub command: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    /// Si no se encuentra, la app sigue sin él y sin aviso, con una línea en su log (Ruling R4). Solo los de fábrica.
    #[serde(skip)]
    pub optional: bool,
}

/// Los de fábrica: `tsuba-agentes` y `tsuba-github`, junto al binario de la app o en `PATH`.
pub fn default_plugins() -> Vec<PluginCfg> {
    DEFAULTS
        .iter()
        .map(|(name, command)| PluginCfg {
            name: (*name).into(),
            command: command.into(),
            args: Vec::new(),
            optional: true,
        })
        .collect()
}

/// Los plugins de la configuración, ya arrancando. En las pruebas, ninguno: una `App` de prueba nunca arranca el
/// plugin real (Ruling R4).
pub fn from_config(cfg: &Config) -> Plugins {
    if cfg!(test) {
        return Plugins::default();
    }
    Plugins::start(
        &cfg.plugins.to_start(),
        &crate::config::state_dir(),
        crate::idioma::del_sistema,
    )
}

/// El `TSUBA_PANE` del panel `id` con el pid `owner` delante (`App::pane_owner`).
pub fn pane_ref(owner: u32, id: PaneId) -> PaneRef {
    format!("{owner}-{id}")
}

/// Lo que se les dice a los plugins de un evento del panel `pane`; `None` si no les toca.
pub fn for_plugins(pane: PaneRef, ev: &Event) -> Option<ToPlugin> {
    Some(match ev {
        Event::ProgramStatus {
            id,
            app,
            state,
            kind,
            progress,
            title,
            message,
        } => ToPlugin::ProgramStatus {
            pane,
            id: id.clone(),
            app: app.clone(),
            state: *state,
            kind: *kind,
            progress: *progress,
            title: title.clone(),
            message: message.clone(),
        },
        Event::ProgramStatusClear { id } => ToPlugin::ProgramStatusClear {
            pane,
            id: id.clone(),
        },
        Event::Notify { title, body } => ToPlugin::Notify {
            pane,
            title: title.clone(),
            body: body.clone(),
        },
        Event::CommandEnd { exit } => ToPlugin::CommandEnd { pane, exit: *exit },
        _ => return None,
    })
}

/// Si una URL se abre: solo `http://` y `https://` (el esquema sin importar mayúsculas), sin espacios ni controles.
pub fn web_url(url: &str) -> bool {
    let scheme = url.split_once("://").map(|(s, _)| s);
    let web =
        scheme.is_some_and(|s| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https"));
    let host = url
        .split_once("://")
        .is_some_and(|(_, rest)| !rest.is_empty());
    web && host && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Abre `url` con el navegador del sistema (`abrir_con_el_sistema`). Quien la pide ya vio que es web (`web_url`).
pub fn system_open(url: &str) {
    abrir_con_el_sistema(url.into());
}

/// Abre `arg`, una URL o una carpeta, con lo que el sistema tenga para ella (`orden_para_abrir`), en un hilo aparte
/// (arrancar un proceso no es cosa del hilo de la interfaz).
pub fn abrir_con_el_sistema(arg: OsString) {
    let opened = std::thread::Builder::new()
        .name("tsuba abre con el sistema".into())
        .spawn(move || {
            let mut orden = orden_para_abrir(&arg);
            if let Err(err) = orden.status() {
                let programa = orden.get_program().to_string_lossy();
                eprintln!("tsuba: no pude abrir con {programa}: {err}");
            }
        });
    if let Err(err) = opened {
        eprintln!("tsuba: no pude abrir con el sistema: {err}");
    }
}

/// Lo que abre `arg` con el sistema: `open` en la Mac, `xdg-open` en Linux, con `arg` como su único argumento, sin
/// shell, sin entrada y sin salida.
pub(crate) fn orden_para_abrir(arg: &OsStr) -> Command {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut orden = Command::new(program);
    orden
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    orden
}

/// Los plugins de la app.
#[derive(Default)]
pub struct Plugins {
    each: Vec<Handle>,
    inbox: Inbox,
    /// Los atajos que atiende cada plugin, según su último `hello`, y cuántos `hello` lleva (uno por arranque).
    greeted: HashMap<String, (Vec<String>, usize)>,
    /// La app se va: un plugin que termina ya no se reinicia.
    quitting: Arc<AtomicBool>,
    /// Los paneles que revisa el vigía del primer plano (`watch_foregrounds`), si hay plugins.
    foregrounds: Option<Sender<Watched>>,
    /// Lo que se mandó, y a quién (`None`: a todos), para las pruebas.
    #[cfg(test)]
    pub(crate) sent: RefCell<Vec<(Option<String>, ToPlugin)>>,
}

/// Lo que le llega al vigía del primer plano.
enum Watched {
    Add(PaneId, Foreground),
    Remove(PaneId),
}

/// El vigía del primer plano (Ruling R16): cada `FOREGROUND_EVERY`, mientras haya un plugin encendido, pregunta el
/// programa en primer plano de cada panel en su propio hilo, y solo cuando cambió manda `ForegroundMoved`. Así Codex
/// se nota en un panel sin foco ni título nuevo sin despertar la interfaz cada segundo. Termina cuando `Plugins` se
/// suelta, cuando todos los plugins se apagaron o cuando la app ya no lee.
fn watch_foregrounds(
    panes: &Receiver<Watched>,
    mut inbox: mpsc::Sender<Message>,
    offs: &[Arc<AtomicBool>],
) {
    // Lo último visto de cada panel: al abrirse, la shell (`None`), como lo que la app ya le dijo a los plugins.
    let mut seen: HashMap<PaneId, (Foreground, Option<String>)> = HashMap::new();
    let mut next = Instant::now() + FOREGROUND_EVERY;
    loop {
        match panes.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(Watched::Add(id, fg)) => _ = seen.insert(id, (fg, None)),
            Ok(Watched::Remove(id)) => _ = seen.remove(&id),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                next = Instant::now() + FOREGROUND_EVERY;
                // Un plugin apagado no vuelve: sin ninguno, el vigía se va y suelta el canal.
                if offs.iter().all(|off| off.load(Ordering::Acquire)) {
                    return;
                }
                for (&id, (fg, last)) in &mut seen {
                    let now = fg.busy();
                    if now != *last {
                        if !deliver(&mut inbox, Message::ForegroundMoved(id)) {
                            return;
                        }
                        *last = now;
                    }
                }
            }
        }
    }
}

/// Un plugin visto desde la interfaz: su cola y cómo pararlo.
struct Handle {
    name: String,
    queue: SyncSender<ToPlugin>,
    /// Los mensajes que no cupieron en la cola desde la última vez que el vigía los anotó.
    dropped: Arc<AtomicUsize>,
    /// Quedó apagado: ya no se le manda nada.
    off: Arc<AtomicBool>,
    /// El pid del arranque vivo (también su grupo de procesos), o 0.
    pid: Arc<AtomicI32>,
    ctl: Sender<Ctl>,
    /// Se cierra cuando el vigía termina.
    done: Receiver<()>,
}

/// Lo que recibe el vigía de un plugin. `Ended` y `Wrong` llevan el arranque al que se refieren: uno viejo no cuenta.
enum Ctl {
    /// El lector llegó al final del stdout del plugin.
    Ended(u64),
    /// El `hello` del plugin trae otra versión.
    Wrong(u64, u32),
    Stop,
}

/// Cómo terminó un arranque.
enum End {
    Died(String),
    Wrong(u32),
    Stop,
}

/// El canal por el que llegan los mensajes de los plugins, hasta que la subscription se lo lleva.
#[derive(Clone, Default)]
struct Inbox(Arc<Mutex<Option<mpsc::Receiver<Message>>>>);

impl Hash for Inbox {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (Arc::as_ptr(&self.0) as usize).hash(state);
    }
}

impl Plugins {
    /// Arranca cada plugin de `list` en sus hilos. Aquí no se toca el disco ni se arranca ningún proceso: lo hace el
    /// vigía de cada uno. `lang` da el idioma del `hello`; puede correr un proceso (`idioma::del_sistema`), así que lo
    /// llama el vigía, no este hilo.
    pub fn start(list: &[PluginCfg], state_dir: &Path, lang: fn() -> &'static str) -> Plugins {
        let (tx, rx) = mpsc::channel(INBOX);
        let quitting = Arc::new(AtomicBool::new(false));
        let each: Vec<Handle> = list
            .iter()
            .filter_map(|cfg| Handle::start(cfg.clone(), state_dir, lang, &tx, &quitting))
            .collect();
        // Sin plugins no hay a quién contarle el primer plano.
        let foregrounds = (!each.is_empty())
            .then(|| {
                let (watch, panes) = std_mpsc::channel();
                let offs: Vec<_> = each.iter().map(|h| h.off.clone()).collect();
                std::thread::Builder::new()
                    .name("tsuba-primer-plano".into())
                    .spawn(move || watch_foregrounds(&panes, tx, &offs))
                    .ok()
                    .map(|_| watch)
            })
            .flatten();
        Plugins {
            each,
            inbox: Inbox(Arc::new(Mutex::new(Some(rx)))),
            greeted: HashMap::new(),
            quitting,
            foregrounds,
            #[cfg(test)]
            sent: RefCell::default(),
        }
    }

    /// El vigía del primer plano revisa ese panel desde ahora.
    pub fn watch_pane(&self, id: PaneId, fg: Foreground) {
        if let Some(w) = &self.foregrounds {
            let _ = w.send(Watched::Add(id, fg));
        }
    }

    /// El panel se cerró: el vigía lo suelta, con su copia del descriptor.
    pub fn unwatch_pane(&self, id: PaneId) {
        if let Some(w) = &self.foregrounds {
            let _ = w.send(Watched::Remove(id));
        }
    }

    /// Manda `msg` a todos. Nunca espera: si la cola de un plugin está llena, se descarta y se anota.
    pub fn send(&self, msg: &ToPlugin) {
        #[cfg(test)]
        self.sent.borrow_mut().push((None, msg.clone()));
        for h in &self.each {
            h.push(msg);
        }
    }

    /// Manda `msg` solo al plugin `name`, igual que `send`.
    pub fn send_to(&self, name: &str, msg: &ToPlugin) {
        #[cfg(test)]
        self.sent
            .borrow_mut()
            .push((Some(name.to_owned()), msg.clone()));
        for h in self.each.iter().filter(|h| h.name == name) {
            h.push(msg);
        }
    }

    /// Un atajo de la app (`"agent-panel"`, `"usage"`): a los plugins que lo pidieron en su `hello`.
    pub fn shortcut(&self, shortcut: &str) {
        let msg = ToPlugin::Shortcut {
            name: shortcut.to_owned(),
        };
        for (name, (asked, _)) in &self.greeted {
            if asked.iter().any(|a| a == shortcut) {
                self.send_to(name, &msg);
            }
        }
    }

    /// Si algún plugin atiende el atajo `shortcut`.
    pub fn atiende(&self, shortcut: &str) -> bool {
        self.greeted
            .values()
            .any(|(asked, _)| asked.iter().any(|a| a == shortcut))
    }

    /// Anota el `hello` de `name` con los atajos que atiende. Si no es el primero, el plugin se reinició: `true`.
    pub fn greeted(&mut self, name: &str, shortcuts: Vec<String>) -> bool {
        let (asked, hellos) = self.greeted.entry(name.to_owned()).or_default();
        *asked = shortcuts;
        *hellos += 1;
        *hellos > 1
    }

    /// `name` quedó apagado: ya no atiende atajos.
    pub fn forget(&mut self, name: &str) {
        self.greeted.remove(name);
    }

    /// Lo que mandan los plugins, como `Message::Plugin` y `Message::PluginOff`.
    pub fn subscription(&self) -> Subscription<Message> {
        Subscription::run_with(self.inbox.clone(), inbox_stream)
    }

    /// Al salir: les manda `bye` y espera a lo más `BYE_WAIT` a que se vayan; los que no, se terminan. Solo la
    /// primera vez: una segunda salida en camino no vuelve a esperar.
    pub fn bye(&mut self) {
        if self.quitting.swap(true, Ordering::AcqRel) {
            return;
        }
        self.send(&ToPlugin::Bye);
        let deadline = Instant::now() + BYE_WAIT;
        for h in &self.each {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = h.done.recv_timeout(left);
        }
        for h in &self.each {
            h.stop();
        }
    }

    /// El pid del arranque vivo de `name`, o 0.
    #[cfg(test)]
    fn pid(&self, name: &str) -> i32 {
        self.each
            .iter()
            .find(|h| h.name == name)
            .map_or(0, |h| h.pid.load(Ordering::Acquire))
    }

    /// El canal de los mensajes, para leerlo sin iced.
    #[cfg(test)]
    fn take_inbox(&self) -> mpsc::Receiver<Message> {
        let taken = self
            .inbox
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        taken.expect("el canal de los plugins ya se lo llevó alguien")
    }
}

impl Drop for Plugins {
    /// Los procesos de los plugins no sobreviven a la app.
    fn drop(&mut self) {
        self.quitting.store(true, Ordering::Release);
        for h in &self.each {
            h.stop();
        }
    }
}

impl Handle {
    /// Los hilos de un plugin: el vigía y el que le escribe. `None` si no se pudieron crear.
    fn start(
        cfg: PluginCfg,
        state_dir: &Path,
        lang: fn() -> &'static str,
        inbox: &mpsc::Sender<Message>,
        quitting: &Arc<AtomicBool>,
    ) -> Option<Handle> {
        let (queue, queued) = std_mpsc::sync_channel(QUEUE);
        let (stdin_tx, stdins) = std_mpsc::channel();
        let (ctl, ctl_rx) = std_mpsc::channel();
        let (done_tx, done) = std_mpsc::channel();
        let handle = Handle {
            name: cfg.name.clone(),
            queue,
            dropped: Arc::default(),
            off: Arc::default(),
            pid: Arc::default(),
            ctl: ctl.clone(),
            done,
        };
        let watch = Watch {
            state_dir: state_dir.to_owned(),
            lang,
            inbox: inbox.clone(),
            stdins: stdin_tx,
            ctl: ctl_rx,
            ctl_tx: ctl,
            _done: done_tx,
            dropped: handle.dropped.clone(),
            off: handle.off.clone(),
            pid: handle.pid.clone(),
            quitting: quitting.clone(),
        };
        let name = cfg.name.clone();
        let threads = std::thread::Builder::new()
            .name(format!("plugin {name}: escribe"))
            .spawn(move || write_queue(queued, stdins))
            .and_then(|_| {
                std::thread::Builder::new()
                    .name(format!("plugin {name}: vigía"))
                    .spawn(move || watch.run(cfg))
            });
        match threads {
            Ok(_) => Some(handle),
            Err(err) => {
                eprintln!("tsuba: no pude arrancar el plugin {name}: {err}");
                None
            }
        }
    }

    fn push(&self, msg: &ToPlugin) {
        if self.off.load(Ordering::Acquire) {
            return;
        }
        if let Err(TrySendError::Full(_)) = self.queue.try_send(msg.clone()) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Termina su proceso, con todo su grupo, y le dice al vigía que no lo reinicie. No espera.
    fn stop(&self) {
        kill_group(self.pid.load(Ordering::Acquire));
        let _ = self.ctl.send(Ctl::Stop);
    }
}

/// Termina el grupo de procesos `pid` (cada plugin arranca en el suyo): también los procesos que abrió.
fn kill_group(pid: i32) {
    if pid > 0 {
        // SAFETY: `kill` solo manda una señal; `-pid` es el grupo que creó `process_group(0)` al arrancar el plugin.
        unsafe {
            libc::kill(-pid, libc::SIGKILL);
        }
    }
}

/// Lo que necesita el vigía de un plugin.
struct Watch {
    state_dir: PathBuf,
    /// El idioma del `hello` (`Plugins::start`).
    lang: fn() -> &'static str,
    inbox: mpsc::Sender<Message>,
    /// El stdin de cada arranque, para el que le escribe.
    stdins: Sender<ChildStdin>,
    ctl: Receiver<Ctl>,
    /// Para los lectores.
    ctl_tx: Sender<Ctl>,
    /// Se suelta al terminar el vigía: es lo que espera `bye`.
    _done: Sender<()>,
    dropped: Arc<AtomicUsize>,
    off: Arc<AtomicBool>,
    pid: Arc<AtomicI32>,
    quitting: Arc<AtomicBool>,
}

impl Watch {
    fn run(mut self, cfg: PluginCfg) {
        let name = cfg.name.clone();
        let Some(program) = find(&cfg.command) else {
            let what = format!("{} ({})", name, cfg.command.display());
            if cfg.optional {
                eprintln!(
                    "tsuba: no encontré el plugin {what} junto a la app ni en PATH; sigo sin él"
                );
                self.off.store(true, Ordering::Release);
            } else {
                self.turn_off(
                    &name,
                    format!("no encontré el plugin «{name}» ({})", cfg.command.display()),
                );
            }
            return;
        };
        let log = open_log(&self.state_dir, &name);
        let mut restarts: VecDeque<Instant> = VecDeque::new();
        for run in 0u64.. {
            match self.run_once(&cfg, &program, run, &log) {
                End::Stop => return,
                End::Wrong(version) => {
                    note(
                        &log,
                        &format!(
                            "habla la versión {version} del protocolo, no la {VERSION}: lo apago"
                        ),
                    );
                    self.turn_off(
                        &name,
                        format!("el plugin «{name}» habla la versión {version} del protocolo, no la {VERSION} · queda apagado"),
                    );
                    return;
                }
                End::Died(why) => {
                    note(&log, &format!("terminó: {why}"));
                    if self.quitting.load(Ordering::Acquire) {
                        return;
                    }
                    let now = Instant::now();
                    while restarts
                        .front()
                        .is_some_and(|t| now.duration_since(*t) >= RESTART_WINDOW)
                    {
                        restarts.pop_front();
                    }
                    if restarts.len() >= RESTARTS {
                        note(&log, "se cayó demasiadas veces seguidas: lo apago");
                        self.turn_off(
                            &name,
                            format!(
                                "el plugin «{name}» se cayó {} veces en un minuto · queda apagado",
                                RESTARTS + 1
                            ),
                        );
                        return;
                    }
                    restarts.push_back(now);
                }
            }
        }
    }

    /// Un arranque: hasta que el plugin muere, habla otra versión o se le pide parar.
    fn run_once(
        &mut self,
        cfg: &PluginCfg,
        program: &Path,
        run: u64,
        log: &Option<Arc<File>>,
    ) -> End {
        let stderr = log
            .as_ref()
            .and_then(|f| f.try_clone().ok())
            .map_or_else(Stdio::null, Stdio::from);
        let spawned = Command::new(program)
            .args(&cfg.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr)
            // Su propio grupo: al apagarlo se terminan también los procesos que abrió, y Ctrl+C en la terminal que
            // lanzó la app no le llega.
            .process_group(0)
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(err) => return End::Died(format!("no arrancó: {err}")),
        };
        self.pid.store(child.id() as i32, Ordering::Release);
        // El saludo va antes que cualquier mensaje de la cola: el que escribe recibe el stdin ya saludado.
        if let Some(mut stdin) = child.stdin.take() {
            let hello = ToPlugin::Hello {
                version: VERSION,
                state_dir: self.state_dir.clone(),
                lang: (self.lang)().into(),
            };
            let _ = stdin.write_all(encode(&hello).as_bytes());
            let _ = self.stdins.send(stdin);
        }
        if let Some(stdout) = child.stdout.take() {
            let reader = Reader {
                name: cfg.name.clone(),
                run,
                inbox: self.inbox.clone(),
                ctl: self.ctl_tx.clone(),
                log: log.clone(),
            };
            let started = std::thread::Builder::new()
                .name(format!("plugin {}: lee", cfg.name))
                .spawn(move || reader.read_lines(stdout));
            if let Err(err) = started {
                note(log, &format!("no pude leerlo: {err}"));
                let _ = self.ctl_tx.send(Ctl::Ended(run));
            }
        }
        let end = loop {
            match self.ctl.recv_timeout(WATCH_EVERY) {
                Ok(Ctl::Ended(r)) if r == run => break End::Died(String::new()),
                Ok(Ctl::Wrong(r, version)) if r == run => break End::Wrong(version),
                Ok(Ctl::Ended(_) | Ctl::Wrong(..)) => {}
                Ok(Ctl::Stop) | Err(RecvTimeoutError::Disconnected) => break End::Stop,
                Err(RecvTimeoutError::Timeout) => {
                    note_dropped(log, &self.dropped);
                    if let Ok(Some(status)) = child.try_wait() {
                        break End::Died(status.to_string());
                    }
                }
            }
        };
        note_dropped(log, &self.dropped);
        let status = reap(&mut child, &self.pid);
        match end {
            End::Died(_) => End::Died(status),
            other => other,
        }
    }

    /// Queda apagado: ya no se le manda nada, y la interfaz lo avisa en el pie.
    fn turn_off(&mut self, name: &str, why: String) {
        self.off.store(true, Ordering::Release);
        let _ = deliver(&mut self.inbox, Message::PluginOff(name.to_owned(), why));
    }
}

/// Termina el grupo del plugin y recoge su proceso. Devuelve cómo terminó.
fn reap(child: &mut Child, pid: &AtomicI32) -> String {
    // Primero la señal, luego el `wait`: hasta que se recoge, el pid (y el grupo) no se puede reusar.
    kill_group(child.id() as i32);
    pid.store(0, Ordering::Release);
    match child.wait() {
        Ok(status) => status.to_string(),
        Err(err) => err.to_string(),
    }
}

/// El que escribe: saca cada mensaje de la cola y lo escribe en el stdin del arranque más nuevo. Sin arranque vivo,
/// espera el siguiente; si el plugin quedó apagado, descarta. Termina cuando se suelta `Plugins`.
fn write_queue(queued: Receiver<ToPlugin>, stdins: Receiver<ChildStdin>) {
    let mut to: Option<ChildStdin> = None;
    for msg in queued {
        while let Ok(stdin) = stdins.try_recv() {
            to = Some(stdin);
        }
        if to.is_none() {
            to = stdins.recv().ok();
        }
        if let Some(stdin) = &mut to
            && stdin.write_all(encode(&msg).as_bytes()).is_err()
        {
            to = None;
        }
    }
}

/// El que lee un arranque.
struct Reader {
    name: String,
    run: u64,
    inbox: mpsc::Sender<Message>,
    ctl: Sender<Ctl>,
    log: Option<Arc<File>>,
}

impl Reader {
    /// Cada línea del stdout del plugin: la que no se entiende se anota en su registro y se sigue; `log` también va al
    /// registro; un `hello` de otra versión se lo dice al vigía; lo demás va a la interfaz. Al final, `Ended`.
    fn read_lines(mut self, stdout: ChildStdout) {
        let mut r = BufReader::new(stdout);
        let mut buf = Vec::new();
        loop {
            match next_line(&mut r, &mut buf) {
                Ok(Line::End) | Err(_) => break,
                Ok(Line::TooLong) => note(&self.log, "descarté una línea de más de 1 MiB"),
                Ok(Line::Got) => {
                    let line =
                        std::str::from_utf8(&buf).map_err(|_| Bad::Json("no es UTF-8".into()));
                    match line.and_then(decode::<FromPlugin>) {
                        Err(Bad::TooLong) => note(&self.log, "descarté una línea de más de 1 MiB"),
                        Err(Bad::Json(err)) => {
                            note(
                                &self.log,
                                &format!("descarté una línea que no se entiende: {err}"),
                            );
                        }
                        Ok(FromPlugin::Hello { version, .. }) if version != VERSION => {
                            let _ = self.ctl.send(Ctl::Wrong(self.run, version));
                            return;
                        }
                        Ok(FromPlugin::Log { text }) => note(&self.log, &text),
                        Ok(msg) => {
                            if !deliver(&mut self.inbox, Message::Plugin(self.name.clone(), msg)) {
                                break;
                            }
                        }
                    }
                }
            }
        }
        let _ = self.ctl.send(Ctl::Ended(self.run));
    }
}

/// Lo que dejó `next_line` en su búfer.
#[derive(Debug)]
enum Line {
    /// Una línea entera, con su `\n` si lo tenía.
    Got,
    /// Una de más de `MAX_LINE`: se descartó entera sin guardarla.
    TooLong,
    End,
}

/// La siguiente línea de `r` en `buf`, sin guardar nunca más de `MAX_LINE` y su fin de línea: una más larga se lee
/// hasta su `\n` (o el final) y se descarta de a pedazos del búfer de `r`.
fn next_line<R: BufRead>(r: &mut R, buf: &mut Vec<u8>) -> io::Result<Line> {
    buf.clear();
    let cap = MAX_LINE + 2;
    let n = Read::take(&mut *r, cap as u64).read_until(b'\n', buf)?;
    if n == 0 {
        return Ok(Line::End);
    }
    if buf.ends_with(b"\n") || n < cap {
        return Ok(Line::Got);
    }
    buf.clear();
    buf.shrink_to(cap);
    loop {
        let chunk = r.fill_buf()?;
        if chunk.is_empty() {
            return Ok(Line::TooLong);
        }
        match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => {
                r.consume(i + 1);
                return Ok(Line::TooLong);
            }
            None => {
                let all = chunk.len();
                r.consume(all);
            }
        }
    }
}

/// Manda `msg` a la interfaz. Con el canal lleno espera, en este hilo: el plugin espera con él. `false` si la
/// interfaz ya no escucha.
fn deliver(inbox: &mut mpsc::Sender<Message>, mut msg: Message) -> bool {
    loop {
        match inbox.try_send(msg) {
            Ok(()) => return true,
            Err(err) if err.is_full() => {
                msg = err.into_inner();
                std::thread::sleep(INBOX_FULL_WAIT);
            }
            Err(_) => return false,
        }
    }
}

/// Un comando con `/` es una ruta; uno sin `/` se busca junto al binario de la app y luego en `PATH`. Solo un
/// archivo que se puede ejecutar.
pub(crate) fn find(command: &Path) -> Option<PathBuf> {
    if command.components().count() > 1 {
        return runnable(command).then(|| command.to_owned());
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(command)));
    let path = std::env::var_os("PATH").unwrap_or_default();
    beside
        .into_iter()
        .chain(std::env::split_paths(&path).map(|dir| dir.join(command)))
        .find(|p| runnable(p))
}

pub(crate) fn runnable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// El registro del plugin, `<state_dir>/plugins/<nombre>.log`, vacío en cada arranque de la app: su stderr y lo que
/// la app anota de él. `None` si no se pudo abrir (se dice en el log de la app).
fn open_log(state_dir: &Path, name: &str) -> Option<Arc<File>> {
    let dir = state_dir.join("plugins");
    let path = dir.join(format!("{name}.log"));
    match std::fs::create_dir_all(&dir).and_then(|()| File::create(&path)) {
        Ok(file) => Some(Arc::new(file)),
        Err(err) => {
            eprintln!(
                "tsuba: no pude abrir el registro del plugin {name} ({}): {err}",
                path.display()
            );
            None
        }
    }
}

/// Una línea de la app en el registro del plugin.
fn note(log: &Option<Arc<File>>, text: &str) {
    if let Some(file) = log {
        let mut file: &File = file;
        let _ = writeln!(file, "[tsuba] {}", text.replace(['\n', '\r'], " "));
    }
}

fn note_dropped(log: &Option<Arc<File>>, dropped: &AtomicUsize) {
    let n = dropped.swap(0, Ordering::Relaxed);
    if n > 0 {
        note(
            log,
            &format!("descarté {n} mensajes: su cola de {QUEUE} estaba llena porque no lee"),
        );
    }
}

/// Los campos del pie de un panel: los que mandó cada plugin y todos juntos, como se dibujan. Juntos van primero los
/// que no son eventos y al final los eventos, que el pie pone a la derecha; entre plugins, por su nombre, para que el
/// orden no dependa de quién habló primero. Si un plugin manda el evento de un agente, el pie es suyo: juntos van solo
/// sus campos. `origen` dice, para cada uno de `juntos`, de qué plugin es y su índice en la lista de ese plugin: así un
/// vistazo, que nombra los campos por ese índice, sigue a su campo tras el reordenamiento.
#[derive(Default)]
pub struct Campos {
    de: BTreeMap<String, Vec<Field>>,
    pub juntos: Vec<Field>,
    origen: Vec<(String, usize)>,
    /// Los vistazos de cada plugin, sin ids repetidos.
    vistazos: BTreeMap<String, Vec<Vistazo>>,
}

impl Campos {
    /// Los campos de `plugin`; una lista vacía quita los suyos.
    fn poner(&mut self, plugin: String, fields: Vec<Field>) {
        if fields.is_empty() {
            self.de.remove(&plugin);
        } else {
            self.de.insert(plugin, fields);
        }
        let evento = |f: &Field| matches!(f, Field::Event { .. });
        let se_ven = self.se_ven();
        let todos = || {
            se_ven.iter().flat_map(|(plugin, fields)| {
                fields.iter().enumerate().map(move |(k, f)| (*plugin, k, f))
            })
        };
        (self.juntos, self.origen) = todos()
            .filter(|(_, _, f)| !evento(f))
            .chain(todos().filter(|(_, _, f)| evento(f)))
            .map(|(plugin, k, f)| (f.clone(), (plugin.clone(), k)))
            .unzip();
    }

    /// Los vistazos de `plugin`; una lista vacía quita los suyos. De dos con el mismo id, gana el primero.
    fn poner_vistazos(&mut self, plugin: String, mut vistazos: Vec<Vistazo>) {
        let mut vistos = HashSet::new();
        vistazos.retain(|v| vistos.insert(v.id.clone()));
        if vistazos.is_empty() {
            self.vistazos.remove(&plugin);
        } else {
            self.vistazos.insert(plugin, vistazos);
        }
    }

    /// Sin campos ni vistazos: el panel ya no necesita los suyos.
    fn vacio(&self) -> bool {
        self.juntos.is_empty() && self.vistazos.is_empty()
    }

    /// El vistazo que abre el campo `i` de `juntos`, con el nombre de su plugin.
    fn vistazo_del_campo(&self, i: usize) -> Option<(&str, &Vistazo)> {
        let (plugin, k) = self.origen.get(i)?;
        let k = u8::try_from(*k).ok()?;
        let vistazo = self
            .vistazos
            .get(plugin)?
            .iter()
            .find(|v| v.campos.contains(&k))?;
        Some((plugin, vistazo))
    }

    /// El vistazo `id` de `plugin`.
    fn vistazo_de(&self, plugin: &str, id: &str) -> Option<&Vistazo> {
        self.vistazos.get(plugin)?.iter().find(|v| v.id == id)
    }

    /// Los plugins cuyos campos se ven, con los suyos.
    fn se_ven(&self) -> Vec<(&String, &Vec<Field>)> {
        let agente = |f: &Field| matches!(f, Field::Event { agent, .. } if !agent.is_empty());
        match self.de.iter().find(|(_, fields)| fields.iter().any(agente)) {
            Some(suyo) => vec![suyo],
            None => self.de.iter().collect(),
        }
    }
}

fn inbox_stream(inbox: &Inbox) -> BoxStream<'static, Message> {
    match inbox
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        Some(rx) => rx.boxed(),
        None => stream::empty().boxed(),
    }
}

impl App {
    /// Lo que manda un plugin, ya en el hilo de la interfaz.
    pub(crate) fn on_plugin(&mut self, name: String, msg: FromPlugin) -> Task<Message> {
        match msg {
            // La versión ya la revisó su lector: uno de otra versión no llega aquí.
            FromPlugin::Hello { shortcuts, .. } => {
                if self.plugins.greeted(&name, shortcuts) {
                    self.drop_marks(&name);
                    self.replay(&name);
                }
            }
            FromPlugin::Badge { pane, state } => {
                if let Some(id) = self.our_pane(&pane) {
                    match state {
                        Some(state) => _ = self.badges.insert(id, (name, state)),
                        None => _ = self.badges.remove(&id),
                    }
                    // Terminó a la vista de la persona: el plugin sabe así que ya lo vio.
                    if state == Some(tsuba_plugin::RunState::Done)
                        && self.window_focused
                        && self.focused == Some(id)
                    {
                        self.focus_moved(id);
                    }
                }
            }
            FromPlugin::Status { pane, fields } => {
                if let Some(id) = self.our_pane(&pane) {
                    let campos = self.fields.entry(id).or_default();
                    campos.poner(name, fields);
                    if campos.vacio() {
                        self.fields.remove(&id);
                    }
                }
            }
            // Se guardan junto a los campos del panel, aunque lleguen antes que ellos.
            FromPlugin::Vistazos { pane, vistazos } => {
                if let Some(id) = self.our_pane(&pane) {
                    let campos = self.fields.entry(id).or_default();
                    campos.poner_vistazos(name, vistazos);
                    if campos.vacio() {
                        self.fields.remove(&id);
                    }
                }
            }
            FromPlugin::Layer {
                id,
                anchor,
                mut sheet,
            } => {
                // Las que ya terminaron de irse se sueltan; la de este id se abre o, si ya está arriba, se reemplaza.
                let visible = self.layers.visible(self.now);
                self.sheets
                    .retain(|(n, i), _| visible.contains(&Layer::Plugin(n.clone(), i.clone())));
                let layer = Layer::Plugin(name.clone(), id.clone());
                let key = (name, id);
                // Ruling R32: una capa al pie se abre al fondo, y mientras siga ahí, lo sigue cuando llegan renglones.
                // Si la persona subió, se queda donde la dejó.
                let footer = anchor == Anchor::Footer;
                if footer && self.layers.top() != Some(&layer) {
                    self.sheet_scroll.insert(key.clone(), BOTTOM);
                }
                // Una capa partida se compara con la que se veía: otra pestaña es un cambio de hoja.
                self.llega_partida(&key, &mut sheet, visible.contains(&layer));
                self.registro_llega(&key, &sheet);
                self.sheets.insert(key.clone(), (anchor, sheet));
                self.soltar_partidas();
                self.layers.open(layer, self.now);
                if footer && self.sheet_scroll.get(&key) == Some(&BOTTOM) {
                    return self.scroll_sheet(&key.0, &key.1);
                }
            }
            FromPlugin::CloseLayer { id } => {
                if self.layers.top() == Some(&Layer::Plugin(name, id)) {
                    self.layers.close(self.now);
                }
            }
            FromPlugin::Preview { path, line } => return self.preview_file(path, line),
            FromPlugin::OpenUrl { url } => {
                if web_url(&url) {
                    (self.opener)(&url);
                }
            }
            // La carpeta se ubica en un hilo y la pestaña nace en su proyecto; sin carpeta, en la casa. El texto solo se
            // escribe en ella, sin Enter.
            FromPlugin::OpenTab { cwd, text } => {
                let abre = match cwd.or_else(|| self.home.clone()) {
                    Some(dir) => self.abrir_en(dir, text),
                    None => self.new_tab_in(None, text),
                };
                // Con los ajustes al frente no se vería: la principal pasa al frente. Con el campo del token abierto,
                // no: el resto de lo que se escribe caería en la shell.
                let al_frente = self.ajustes.enfocada && self.ajustes.token.is_none();
                return match self.window_id.filter(|_| al_frente) {
                    Some(principal) => Task::batch([abre, iced::window::gain_focus(principal)]),
                    None => abre,
                };
            }
            // Su lector ya la escribió en el registro del plugin.
            FromPlugin::Log { .. } => {}
            // De una raíz que no es un proyecto conocido se guarda igual: es barato, y el panel solo lee la suya.
            FromPlugin::ProjectSection {
                root,
                id,
                slot,
                title,
                summary,
                rows,
                action,
            } => {
                let nueva = Seccion {
                    plugin: name,
                    id,
                    slot,
                    title,
                    summary,
                    rows,
                    action,
                };
                let lista = self.secciones.entry(root).or_default();
                match lista
                    .iter_mut()
                    .find(|s| s.plugin == nueva.plugin && s.id == nueva.id)
                {
                    Some(vieja) => *vieja = nueva,
                    None => lista.push(nueva),
                }
            }
            FromPlugin::Copy { text } => return iced::clipboard::write(text),
            // La ventana de ajustes la dibuja si está abierta, y la guarda para cuando se abra.
            FromPlugin::SettingsSection {
                id,
                ghost,
                kanji,
                title,
                dossier,
            } => self.llega_seccion(name, id, ghost, kanji, title, *dossier),
            // Otras de la misma raíz reemplazan a las de antes.
            FromPlugin::WorktreeBadges { root, badges } => {
                self.insignias.insert(root, (name, badges));
            }
            FromPlugin::PlanCard { pane, card } => {
                if let Some(id) = self.our_pane(&pane) {
                    match card {
                        Some(card) => {
                            let antes = self.planes.get(&id).into_iter();
                            let antes: Vec<_> = antes.flat_map(|(_, c)| &c.agents).collect();
                            let ahora: Vec<_> = card.agents.iter().collect();
                            let cambiaron = crate::agentes_vista::cambiaron(&antes, &ahora);
                            self.planes.insert(id, (name, *card));
                            self.notar_cambios(cambiaron);
                        }
                        None => _ = self.planes.remove(&id),
                    }
                    self.revisar_agentes();
                }
            }
            FromPlugin::TaishoCard { pane, card } => {
                if let Some(id) = self.our_pane(&pane) {
                    match card {
                        Some(card) => {
                            let antes = self.taishos.get(&id).map(|(_, c)| agentes(c));
                            let cambiaron = crate::agentes_vista::cambiaron(
                                &antes.unwrap_or_default(),
                                &agentes(&card),
                            );
                            self.taishos.insert(id, (name, *card));
                            self.notar_cambios(cambiaron);
                        }
                        None => _ = self.taishos.remove(&id),
                    }
                    self.revisar_relevos();
                    self.revisar_agentes();
                }
            }
            FromPlugin::Relaunch { pane, command } => {
                if let Some(id) = self.our_pane(&pane) {
                    match command {
                        Some(command) => {
                            self.relanzar.insert(id, command);
                            self.relanzar_de.insert(id, name);
                        }
                        None => {
                            self.relanzar.remove(&id);
                            self.relanzar_de.remove(&id);
                        }
                    }
                }
            }
            FromPlugin::Avisos { avisos } => {
                self.avisos.poner(avisos, Instant::now());
                self.avisos_de = Some(name);
            }
        }
        Task::none()
    }

    /// Un plugin quedó apagado: se dice en el pie, sus atajos ya no van a nadie y lo que mostraba se quita.
    pub(crate) fn plugin_off(&mut self, name: &str, text: String) {
        self.plugins.forget(name);
        self.drop_marks(name);
        self.inform(text, OFF_NOTICE);
    }

    /// Lo que puso `name`, que se apagó o se reinició, se quita: sus marcas en las fichas, sus planes, sus tableros,
    /// sus campos del pie y sus vistazos, su capa abierta, que se va fundiéndose, sus secciones del panel del proyecto,
    /// sus insignias de worktree, cómo relanzar sus paneles y sus avisos. Si no, un panel marcado `blocked` se quedaría
    /// en ámbar para siempre. El arranque nuevo vuelve a mandar sus marcas tras `replay`. Las hojas que ya no se ven se
    /// sueltan.
    fn drop_marks(&mut self, name: &str) {
        self.badges.retain(|_, (by, _)| by != name);
        self.planes.retain(|_, (by, _)| by != name);
        self.taishos.retain(|_, (by, _)| by != name);
        self.revisar_relevos();
        self.revisar_agentes();
        if self.avisos_de.as_deref() == Some(name) {
            self.avisos.poner(Vec::new(), self.now);
            self.avisos_de = None;
        }
        for campos in self.fields.values_mut() {
            campos.poner(name.to_owned(), Vec::new());
            campos.poner_vistazos(name.to_owned(), Vec::new());
        }
        self.fields.retain(|_, campos| !campos.vacio());
        self.insignias.retain(|_, (by, _)| by != name);
        for lista in self.secciones.values_mut() {
            lista.retain(|s| s.plugin != name);
        }
        self.secciones.retain(|_, lista| !lista.is_empty());
        self.ajustes.dossiers.retain(|_, h| h.plugin != name);
        let relanzar = &mut self.relanzar;
        self.relanzar_de.retain(|id, by| {
            let suyo = by == name;
            if suyo {
                relanzar.remove(id);
            }
            !suyo
        });
        if matches!(self.layers.top(), Some(Layer::Plugin(by, _)) if by == name) {
            self.layers.close(self.now);
        }
        let visible = self.layers.visible(self.now);
        self.sheets
            .retain(|(n, i), _| visible.contains(&Layer::Plugin(n.clone(), i.clone())));
        self.soltar_partidas();
    }

    /// El `TSUBA_PANE` del panel `id`: `<pid>-<id>`, con el pid de `tsuba-sesion` o el de la app (`pane_owner`), así
    /// no se repite entre arranques. Es el mismo texto en el entorno del panel y en cada mensaje del protocolo.
    pub fn pane_ref(&self, id: PaneId) -> PaneRef {
        pane_ref(self.pane_owner, id)
    }

    /// El panel de un `PaneRef`, si lleva el pid de los paneles de esta app.
    pub fn pane_of(&self, pane: &str) -> Option<PaneId> {
        let (pid, id) = pane.split_once('-')?;
        if pid != self.pane_owner.to_string() {
            return None;
        }
        id.parse().ok()
    }

    /// El panel de un `PaneRef`, si es de esta app y sigue abierto.
    pub(crate) fn our_pane(&self, pane: &str) -> Option<PaneId> {
        self.pane_of(pane)
            .filter(|id| self.tabs.iter().any(|t| t.root.leaves().contains(id)))
    }

    /// A un plugin que se reinició: los paneles abiertos, el programa en primer plano de los que tienen uno y el del
    /// foco, que no sabe.
    fn replay(&self, name: &str) {
        for tab in &self.tabs {
            for id in tab.root.leaves() {
                let cwd = self
                    .panes
                    .get(&id)
                    .and_then(|s| s.pwd.clone().or_else(|| s.proc_cwd.clone()));
                self.plugins.send_to(
                    name,
                    &ToPlugin::PaneOpened {
                        pane: self.pane_ref(id),
                        cwd,
                    },
                );
                // `tell_where` ya no lo volvería a mandar: para él no cambió.
                if let Some(program) = self.told.get(&id).and_then(|t| t.1.clone()) {
                    self.plugins.send_to(
                        name,
                        &ToPlugin::Foreground {
                            pane: self.pane_ref(id),
                            program: Some(program),
                        },
                    );
                }
            }
        }
        if let Some(id) = self.focused {
            self.plugins.send_to(
                name,
                &ToPlugin::Focus {
                    pane: self.pane_ref(id),
                },
            );
        }
        self.decir_seccion_a(name);
    }

    pub(crate) fn pane_opened(&mut self, id: PaneId, cwd: Option<PathBuf>) {
        self.told.insert(id, (cwd.clone(), None));
        self.plugins.send(&ToPlugin::PaneOpened {
            pane: self.pane_ref(id),
            cwd,
        });
    }

    /// Lo que el plugin mostraba del panel se borra con él.
    pub(crate) fn pane_closed(&mut self, id: PaneId) {
        self.plugins.unwatch_pane(id);
        self.badges.remove(&id);
        self.planes.remove(&id);
        self.taishos.remove(&id);
        self.revisar_relevos();
        self.revisar_agentes();
        self.fields.remove(&id);
        self.told.remove(&id);
        self.al_volver.remove(&id);
        self.relanzar.remove(&id);
        self.relanzar_de.remove(&id);
        self.plugins.send(&ToPlugin::PaneClosed {
            pane: self.pane_ref(id),
        });
    }

    pub(crate) fn focus_moved(&self, id: PaneId) {
        self.plugins.send(&ToPlugin::Focus {
            pane: self.pane_ref(id),
        });
    }

    /// Si cambió la carpeta o el programa en primer plano del panel `id`, se lo dice a los plugins. Pregunta al
    /// sistema por el primer plano (`busy`): se llama solo cuando el panel avisó algo (un título, un OSC 7, un OSC
    /// 7501, 9 o 777, el fin de un comando) o con `Refresh`, nunca por cuadro.
    pub(crate) fn tell_where(&mut self, id: PaneId) {
        let Some(slot) = self.panes.get(&id) else {
            return;
        };
        let cwd = slot.pwd.clone().or_else(|| slot.proc_cwd.clone());
        let program = slot.pane.busy();
        let pane = self.pane_ref(id);
        let told = self.told.entry(id).or_default();
        if cwd != told.0 {
            if let Some(dir) = &cwd {
                self.plugins.send(&ToPlugin::Cwd {
                    pane: pane.clone(),
                    cwd: dir.clone(),
                });
            }
            told.0 = cwd;
        }
        if program != told.1 {
            self.plugins.send(&ToPlugin::Foreground {
                pane,
                program: program.clone(),
            });
            // Volvió la shell o empezó Codex, que no avisa sus estados por OSC 7501: el plugin olvida a su agente.
            if matches!(program.as_deref(), None | Some("codex")) {
                self.al_volver.remove(&id);
            }
            told.1 = program;
        }
    }

    /// ⌘J y ⌘⇧U: van a los plugins que los atienden.
    pub(crate) fn plugin_shortcut(&self, name: &str) {
        self.plugins.shortcut(name);
    }

    /// Los campos del pie: los del panel con foco (`Campos::juntos`).
    pub fn footer_fields(&self) -> &[Field] {
        self.focused
            .and_then(|id| self.fields.get(&id))
            .map_or(&[], |campos| campos.juntos.as_slice())
    }

    /// El vistazo que abre el campo `i` de `footer_fields()`, con el nombre de su plugin.
    pub fn vistazo_del_campo(&self, i: usize) -> Option<(&str, &Vistazo)> {
        self.focused
            .and_then(|id| self.fields.get(&id))?
            .vistazo_del_campo(i)
    }

    /// El vistazo `id` del plugin `plugin`, si sigue.
    pub fn vistazo_de(&self, plugin: &str, id: &str) -> Option<&Vistazo> {
        self.focused
            .and_then(|pane| self.fields.get(&pane))?
            .vistazo_de(plugin, id)
    }

    /// Un clic en el campo `event` del pie con este botón: va al plugin que mandó ese evento, como
    /// `clicked` con `layer: "footer"` (Ruling R3). `false` si el pie no tiene ese botón.
    pub fn footer_click(&mut self, button: &str) -> bool {
        let Some(campos) = self.focused.and_then(|id| self.fields.get(&id)) else {
            return false;
        };
        let Some(name) = campos.se_ven().into_iter().find_map(|(name, fields)| {
            fields
                .iter()
                .any(|f| matches!(f, Field::Event { button: b, .. } if b == button))
                .then_some(name)
        }) else {
            return false;
        };
        self.plugins.send_to(
            name,
            &ToPlugin::Clicked {
                layer: "footer".into(),
                button: button.to_owned(),
            },
        );
        true
    }

    /// Salir: la Mesa de cada proyecto abierto se guarda en la lista (`mesa::guardar_al_salir`, si «Cerrarlas todas»
    /// no lo hizo ya), el último acomodo, la última lista de proyectos y lo elegido en Ajustes van a guardarse,
    /// `tsuba-sesion` sabe que la app se va y deja las terminales corriendo (`detach`), y los plugins reciben `bye`. La
    /// app espera a lo más `BYE_WAIT` a los plugins y, a la par, `SAVE_WAIT` a que todo quede escrito (dentro del mismo
    /// plazo): nunca más de lo que espera el más largo.
    pub(crate) fn quit(&mut self) -> Task<Message> {
        crate::mesa::guardar_al_salir(self);
        // El tema, la opacidad o la fuente que esperaban: a las terminales y a `tsuba.toml`.
        let _ = self.asentar_aspecto();
        let until = Instant::now() + SAVE_WAIT;
        let saved = [
            self.finish_saving(),
            self.finish_proyectos(),
            self.escritor.take().map(Escritor::terminar),
        ];
        if let Terminals::Remote(session) = &self.terminals {
            session.detach();
        }
        self.plugins.bye();
        crate::avisos::escritorio::quitar_todas();
        // La única excepción aceptada a «el hilo de la interfaz no toca el disco» (Ruling R41): al salir, este hilo
        // espera hasta `SAVE_WAIT` a que los hilos del acomodo, de la lista de proyectos y de `tsuba.toml` escriban lo
        // último. Lo escriben aquellos hilos, no este, pero se espera al disco porque la ventana ya se va: sin esperar,
        // al volver se rehará el acomodo de antes del último cambio (docs/sesiones.md, «El acomodo de la ventana»).
        for saved in saved.into_iter().flatten() {
            let _ = saved.recv_timeout(until.saturating_duration_since(Instant::now()));
        }
        iced::exit()
    }
}

/// Los agentes de todos los planes de un tablero.
fn agentes(card: &TaishoCard) -> Vec<&PlanAgent> {
    card.plans.iter().flat_map(|p| &p.agents).collect()
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::time::Instant;

    use tsuba_plugin::{Anchor, Aviso, BlockedKind, Clase, RunState, Sheet, Tone, VERSION};

    use super::*;
    use crate::avisos::Mirando;
    use crate::bindings::Action;
    use crate::layers::Layer;
    use crate::tab_life::tests::with_tabs;

    /// Lo que se espera a un plugin de prueba: holgado, pero ninguna prueba lo espera si todo va bien.
    const WITHIN: Duration = Duration::from_secs(20);

    /// Una carpeta propia y vacía: las pruebas corren en paralelo.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-plugins-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Un plugin que es un script de `sh` con `body`, en `dir`, con estos argumentos.
    fn sh(name: &str, dir: &Path, body: &str, args: &[&str]) -> PluginCfg {
        let script = dir.join(format!("{name}.sh"));
        std::fs::write(&script, body).unwrap();
        PluginCfg {
            name: name.into(),
            command: "/bin/sh".into(),
            args: std::iter::once(script.display().to_string())
                .chain(args.iter().map(|a| (*a).to_owned()))
                .collect(),
            optional: false,
        }
    }

    /// Devuelve como un `status` del panel «eco» cada línea que lee, y contesta el `hello` con la versión `$1`. Sale
    /// con `bye`. Con `$2`, anota cada arranque en ese archivo.
    const ECO: &str = r#"
[ -n "$2" ] && echo x >> "$2"
echo "eco arranca" >&2
while IFS= read -r line; do
  esc=$(printf '%s' "$line" | sed 's/\\/\\\\/g; s/"/\\"/g')
  printf '{"t":"status","pane":"eco","fields":[{"t":"text","text":"%s","tone":"ink"}]}\n' "$esc"
  case "$line" in
    *'"t":"hello"'*) printf '{"t":"hello","version":%s,"name":"eco","shortcuts":["agent-panel"]}\n' "$1" ;;
    *'"t":"bye"'*) exit 0 ;;
  esac
done
"#;

    /// Anota su arranque en `$1`, manda una línea rota, una buena, 2 MiB sin fin de línea y muere. Nunca lee.
    const BROKEN: &str = r#"
echo x >> "$1"
printf '{\n'
printf '{"t":"badge","pane":"x","state":"working"}\n'
head -c 2097152 /dev/zero | tr '\0' x
exit 3
"#;

    /// El siguiente mensaje del canal; `None` solo si se cerró (ya no queda ningún hilo del plugin que mande). Si en
    /// `WITHIN` no llega nada y sigue abierto, la prueba falla.
    fn next(rx: &mut mpsc::Receiver<Message>) -> Option<Message> {
        let end = Instant::now() + WITHIN;
        loop {
            #[allow(deprecated)]
            match rx.try_next() {
                Ok(got) => return got,
                Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(2)),
                Err(_) => panic!("en {WITHIN:?} no llegó nada y el canal sigue abierto"),
            }
        }
    }

    /// Los mensajes hasta el primero que cumple `what`, ese incluido; si no llega, los que llegaron.
    fn until(rx: &mut mpsc::Receiver<Message>, what: impl Fn(&Message) -> bool) -> Vec<Message> {
        let mut seen = Vec::new();
        while let Some(m) = next(rx) {
            let done = what(&m);
            seen.push(m);
            if done {
                break;
            }
        }
        seen
    }

    /// Lo que devolvió el plugin «eco»: la línea que leyó, leída como mensaje de la app.
    fn echoed(m: &Message) -> Option<ToPlugin> {
        match m {
            Message::Plugin(_, FromPlugin::Status { pane, fields }) if pane == "eco" => {
                match fields.first() {
                    Some(Field::Text { text, .. }) => tsuba_plugin::decode(text).ok(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// El siguiente mensaje que leyó el plugin «eco» y cumple `what`.
    fn next_echo(
        rx: &mut mpsc::Receiver<Message>,
        what: impl Fn(&ToPlugin) -> bool,
    ) -> Option<ToPlugin> {
        until(rx, |m| echoed(m).is_some_and(|e| what(&e)))
            .last()
            .and_then(echoed)
            .filter(|e| what(e))
    }

    /// Reintenta `f` hasta que dé `true` o pase `WITHIN`.
    fn eventually(mut f: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + WITHIN;
        while Instant::now() < end {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn read(path: &Path) -> String {
        let mut text = String::new();
        if let Ok(mut f) = std::fs::File::open(path) {
            let _ = f.read_to_string(&mut text);
        }
        text
    }

    fn lines(path: &Path) -> usize {
        read(path).lines().count()
    }

    /// El idioma de las pruebas que no lo miran.
    fn es() -> &'static str {
        "es"
    }

    #[test]
    fn a_plugin_says_hello_and_gets_events() {
        let dir = scratch("hola");
        let state = dir.join("estado");
        // El idioma es el que le dan: en la app, el del sistema (`idioma::del_sistema`).
        let plugins = Plugins::start(&[sh("eco", &dir, ECO, &["1"])], &state, || "en");
        let mut rx = plugins.take_inbox();

        // Lo primero que lee es el saludo de la app, con la versión, la carpeta de estado y el idioma; luego contesta
        // el suyo.
        let first = until(&mut rx, |m| echoed(m).is_some());
        assert_eq!(
            first.last().and_then(echoed),
            Some(ToPlugin::Hello {
                version: VERSION,
                state_dir: state.clone(),
                lang: "en".into(),
            })
        );
        let hello = until(&mut rx, |m| {
            matches!(m, Message::Plugin(_, FromPlugin::Hello { .. }))
        });
        assert!(
            matches!(
                hello.last(),
                Some(Message::Plugin(name, FromPlugin::Hello { version: VERSION, .. })) if name == "eco"
            ),
            "{hello:?}"
        );

        // Un estado del panel 3 llega con el TSUBA_PANE de ese panel.
        let pane = format!("{}-3", std::process::id());
        let status = Event::ProgramStatus {
            id: "s1".into(),
            app: "claude-code".into(),
            state: RunState::Blocked,
            kind: BlockedKind::Permission,
            progress: Some(40),
            title: "Bash".into(),
            message: "cargo test".into(),
        };
        plugins.send(&for_plugins(pane.clone(), &status).expect("el estado es para los plugins"));
        assert_eq!(
            next_echo(&mut rx, |e| matches!(e, ToPlugin::ProgramStatus { .. })),
            Some(ToPlugin::ProgramStatus {
                pane: pane.clone(),
                id: "s1".into(),
                app: "claude-code".into(),
                state: RunState::Blocked,
                kind: BlockedKind::Permission,
                progress: Some(40),
                title: "Bash".into(),
                message: "cargo test".into(),
            })
        );
        // Los otros tres, igual; el título no es de los plugins.
        assert_eq!(
            for_plugins(pane.clone(), &Event::ProgramStatusClear { id: "s1".into() }),
            Some(ToPlugin::ProgramStatusClear {
                pane: pane.clone(),
                id: "s1".into()
            })
        );
        assert_eq!(
            for_plugins(
                pane.clone(),
                &Event::Notify {
                    title: "Claude Code".into(),
                    body: "Listo".into()
                }
            ),
            Some(ToPlugin::Notify {
                pane: pane.clone(),
                title: "Claude Code".into(),
                body: "Listo".into()
            })
        );
        assert_eq!(
            for_plugins(pane.clone(), &Event::CommandEnd { exit: Some(2) }),
            Some(ToPlugin::CommandEnd {
                pane: pane.clone(),
                exit: Some(2)
            })
        );
        assert_eq!(for_plugins(pane.clone(), &Event::Title("zsh".into())), None);
        // El TSUBA_PANE de una app sin sesión lleva su pid, y vuelve a su panel; el de otra app no.
        let app = with_tabs(&["a"], 0);
        assert_eq!(app.pane_ref(3), pane);
        assert_eq!(app.pane_of(&pane), Some(3));
        assert_eq!(app.pane_of(&format!("{}-3", std::process::id() + 1)), None);
        assert_eq!(app.pane_of("3"), None);

        // El stderr va a su registro, en la carpeta de estado.
        let log = state.join("plugins/eco.log");
        assert!(
            eventually(|| read(&log).contains("eco arranca")),
            "{}",
            read(&log)
        );
    }

    #[test]
    fn a_broken_plugin_never_stops_the_app() {
        let dir = scratch("roto");
        let starts = dir.join("arranques");
        let state = dir.join("estado");
        let cfg = sh("roto", &dir, BROKEN, &[&starts.display().to_string()]);
        let plugins = Plugins::start(&[cfg], &state, es);
        let mut rx = plugins.take_inbox();
        let seen = until(&mut rx, |m| matches!(m, Message::PluginOff(..)));
        // Tras la línea rota, la conversación sigue.
        assert!(
            seen.iter()
                .any(|m| matches!(m, Message::Plugin(_, FromPlugin::Badge { .. }))),
            "{seen:?}"
        );
        // Se reinició `RESTARTS` veces y quedó apagado, con aviso.
        match seen.last() {
            Some(Message::PluginOff(name, text)) => {
                assert_eq!(name, "roto");
                assert!(text.contains("roto"), "{text}");
            }
            other => panic!("sin aviso: {other:?}"),
        }
        assert_eq!(lines(&starts), RESTARTS + 1);
        // Ya no arranca, y no manda nada más.
        assert_eq!(next(&mut rx).map(|m| format!("{m:?}")), None);
        assert_eq!(lines(&starts), RESTARTS + 1);
        // Lo que descartó está en su registro.
        let log = read(&state.join("plugins/roto.log"));
        assert!(log.contains("no se entiende"), "{log}");
        assert!(log.contains("1 MiB"), "{log}");
    }

    /// Manda una capa partida y luego una normal, y espera el `bye`.
    const SPLIT: &str = r#"
printf '%s\n' '{"t":"layer","id":"github","anchor":"center","sheet":{"label":"GITHUB","title":"ana/tsuba","max_h":560,"split":{"face":null,"owner":"ana","name":"tsuba","conn":{"text":"pidiendo PR…","tone":"dim","hollow":true},"tabs":[],"list":{"state":"loading","top":null},"detail":{"state":"loading","top":null},"art":{"kanji":null,"ring":false,"image":null}}}}'
printf '%s\n' '{"t":"layer","id":"aviso","anchor":"center","sheet":{"label":"AGENTE","title":"Sin sesión","max_h":120}}'
while IFS= read -r line; do
  case "$line" in *'"t":"bye"'*) exit 0 ;; esac
done
"#;

    #[test]
    fn a_split_layer_reaches_the_app() {
        // La capa partida llega a la interfaz como cualquier otra, en su orden, y no se anota en el registro.
        let dir = scratch("partida");
        let state = dir.join("estado");
        let plugins = Plugins::start(&[sh("partida", &dir, SPLIT, &[])], &state, es);
        let mut rx = plugins.take_inbox();
        let seen = until(
            &mut rx,
            |m| matches!(m, Message::Plugin(_, FromPlugin::Layer { id, .. }) if id == "aviso"),
        );
        let layers: Vec<(&str, bool)> = seen
            .iter()
            .filter_map(|m| match m {
                Message::Plugin(_, FromPlugin::Layer { id, sheet, .. }) => {
                    Some((id.as_str(), sheet.split.is_some()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(layers, [("github", true), ("aviso", false)], "{seen:?}");
        let log = read(&state.join("plugins/partida.log"));
        assert!(!log.contains("es partida"), "{log}");
    }

    #[test]
    fn a_plugin_that_stops_reading_never_blocks_send() {
        let dir = scratch("sordo");
        let state = dir.join("estado");
        // Vivo todo el tiempo y nunca lee: su tubo se llena, luego su cola, y lo demás se descarta.
        let plugins = Plugins::start(&[sh("sordo", &dir, "exec sleep 30\n", &[])], &state, es);
        assert!(eventually(|| plugins.pid("sordo") > 0));
        let pid = plugins.pid("sordo");
        // Mucho más que la cola (1 024) y que lo que cabe en el tubo (64 KiB son ~2 000 de estos).
        let n = 20 * QUEUE;
        let t0 = Instant::now();
        for id in 0..n {
            plugins.send(&ToPlugin::Focus {
                pane: pane_ref(std::process::id(), id as PaneId),
            });
        }
        let took = t0.elapsed();
        assert!(took < Duration::from_millis(100), "{n} envíos en {took:?}");
        // Sigue vivo (no fue que murió y vació la cola), y lo descartado queda en su registro.
        assert_eq!(plugins.pid("sordo"), pid);
        let log = state.join("plugins/sordo.log");
        let dropped = || {
            read(&log)
                .lines()
                .filter_map(|l| l.strip_prefix("[tsuba] descarté "))
                .filter_map(|l| l.split(' ').next()?.parse::<usize>().ok())
                .sum::<usize>()
        };
        // Llegaron al tubo y a la cola a lo más los que caben; los demás se descartaron. El vigía los anota cada
        // `WATCH_EVERY`.
        let at_least = n - QUEUE - 64 * 1024 / 20;
        assert!(eventually(|| dropped() >= at_least), "{}", read(&log));
    }

    #[test]
    fn a_long_line_never_grows_the_buffer() {
        // 3 MiB sin fin de línea y luego una línea buena: la larga se descarta sin guardarla entera.
        let mut input = vec![b'x'; 3 << 20];
        input.extend_from_slice(b"\n{\"t\":\"bye\"}\n");
        let mut r = std::io::BufReader::new(&input[..]);
        let mut buf = Vec::new();
        assert!(matches!(next_line(&mut r, &mut buf), Ok(Line::TooLong)));
        assert!(
            buf.capacity() <= tsuba_plugin::MAX_LINE + 64 * 1024,
            "{}",
            buf.capacity()
        );
        assert!(matches!(next_line(&mut r, &mut buf), Ok(Line::Got)));
        assert_eq!(buf, b"{\"t\":\"bye\"}\n");
        assert!(matches!(next_line(&mut r, &mut buf), Ok(Line::End)));
        // Justo en el tope, con su `\r\n`, no es demasiado larga.
        let mut input = vec![b'x'; tsuba_plugin::MAX_LINE];
        input.extend_from_slice(b"\r\n");
        let mut r = std::io::BufReader::new(&input[..]);
        assert!(matches!(next_line(&mut r, &mut buf), Ok(Line::Got)));
        // La última línea, sin fin de línea, también se lee.
        let mut r = std::io::BufReader::new(&b"{\"t\":\"bye\"}"[..]);
        assert!(matches!(next_line(&mut r, &mut buf), Ok(Line::Got)));
    }

    #[test]
    fn a_wrong_version_is_turned_off() {
        let dir = scratch("version");
        let starts = dir.join("arranques");
        let cfg = sh("eco", &dir, ECO, &["99", &starts.display().to_string()]);
        let plugins = Plugins::start(&[cfg], &dir.join("estado"), es);
        let mut rx = plugins.take_inbox();
        let seen = until(&mut rx, |m| matches!(m, Message::PluginOff(..)));
        match seen.last() {
            Some(Message::PluginOff(name, text)) => {
                assert_eq!(name, "eco");
                assert!(text.contains("99"), "{text}");
            }
            other => panic!("sin aviso: {other:?}"),
        }
        // Su `hello` no llega a la app, y no se reinicia.
        assert!(
            !seen
                .iter()
                .any(|m| matches!(m, Message::Plugin(_, FromPlugin::Hello { .. }))),
            "{seen:?}"
        );
        assert_eq!(next(&mut rx).map(|m| format!("{m:?}")), None);
        assert_eq!(lines(&starts), 1);
    }

    #[test]
    fn the_factory_plugins_are_agentes_and_github() {
        // Los dos, y los dos opcionales: si una instalación no trae alguno, la app sigue sin aviso (Ruling R4).
        let list = default_plugins();
        let names: Vec<(&str, &Path)> = list
            .iter()
            .map(|p| (p.name.as_str(), p.command.as_path()))
            .collect();
        assert_eq!(
            names,
            [
                ("agentes", Path::new("tsuba-agentes")),
                ("github", Path::new("tsuba-github")),
            ]
        );
        assert!(list.iter().all(|p| p.optional && p.args.is_empty()));
    }

    #[test]
    fn a_missing_plugin_is_off() {
        let dir = scratch("falta");
        let missing = |optional| PluginCfg {
            name: "falta".into(),
            command: "tsuba-plugin-que-no-existe".into(),
            args: Vec::new(),
            optional,
        };
        // El de fábrica que no está: sin aviso (Ruling R4); el canal solo se cierra.
        let plugins = Plugins::start(&[missing(true)], &dir, es);
        let mut rx = plugins.take_inbox();
        assert_eq!(next(&mut rx).map(|m| format!("{m:?}")), None);
        // Uno que pidió la persona: con aviso.
        let plugins = Plugins::start(&[missing(false)], &dir, es);
        let mut rx = plugins.take_inbox();
        assert!(matches!(next(&mut rx), Some(Message::PluginOff(..))));
        assert_eq!(next(&mut rx).map(|m| format!("{m:?}")), None);
    }

    #[test]
    fn bye_waits_at_most_a_moment() {
        let dir = scratch("adios");
        // Uno sale con `bye`; el otro no lee nada y no sale nunca.
        let eco = sh("eco", &dir, ECO, &["1"]);
        let deaf = sh("sordo", &dir, "exec sleep 30\n", &[]);
        let mut plugins = Plugins::start(&[eco, deaf], &dir.join("estado"), es);
        let mut rx = plugins.take_inbox();
        let hello = until(&mut rx, |m| {
            matches!(m, Message::Plugin(_, FromPlugin::Hello { .. }))
        });
        assert!(!hello.is_empty());
        let pid = plugins.pid("sordo");
        assert!(pid > 0);
        let t0 = Instant::now();
        plugins.bye();
        let waited = t0.elapsed();
        assert!(
            waited >= BYE_WAIT && waited < BYE_WAIT + Duration::from_millis(300),
            "{waited:?}"
        );
        // El que no salió se termina.
        // SAFETY: `kill` con la señal 0 solo pregunta si el proceso existe.
        assert!(eventually(|| unsafe { libc::kill(pid, 0) } != 0));
    }

    /// Lo que ve la persona llega como `focus`, aunque el foco no se mueva: así el plugin sabe qué ya se vio.
    #[test]
    fn what_the_person_sees_is_told_as_focus() {
        let mut app = with_tabs(&["a", "b"], 0);
        let focos = |app: &App| -> Vec<PaneRef> {
            let sent = app.plugins.sent.borrow();
            let foco = |m: &ToPlugin| match m {
                ToPlugin::Focus { pane } => Some(pane.clone()),
                _ => None,
            };
            sent.iter().filter_map(|(_, m)| foco(m)).collect()
        };
        let termina = |app: &mut App, id: PaneId| {
            let m = FromPlugin::Badge {
                pane: app.pane_ref(id),
                state: Some(RunState::Done),
            };
            let _ = app.update(Message::Plugin("agentes".into(), m));
        };
        let _ = app.update(Message::Window(iced::window::Event::Unfocused));
        let antes = focos(&app).len();
        // Sin la ventana al frente, terminar no es verlo; volver a ella, sí.
        termina(&mut app, 100);
        assert_eq!(focos(&app).len(), antes);
        let _ = app.update(Message::Window(iced::window::Event::Focused));
        assert_eq!(focos(&app)[antes..], [app.pane_ref(100)]);
        // Al frente, terminar en el panel con foco es verlo; en otra pestaña, no.
        termina(&mut app, 101);
        assert_eq!(focos(&app).len(), antes + 1);
        termina(&mut app, 100);
        assert_eq!(focos(&app)[antes + 1..], [app.pane_ref(100)]);
    }

    #[test]
    fn badges_and_fields_follow_their_pane() {
        // Los paneles 100 (con foco) y 101, cada uno en su pestaña.
        let mut app = with_tabs(&["a", "b"], 0);
        let plug = |m| Message::Plugin("agentes".into(), m);
        let _ = app.update(plug(FromPlugin::Badge {
            pane: app.pane_ref(101),
            state: Some(RunState::Working),
        }));
        assert_eq!(
            app.badges.get(&101),
            Some(&("agentes".to_owned(), RunState::Working))
        );
        assert_eq!(app.badges.get(&100), None);
        // Un panel que no es de esta app, o que ya no está, no cambia nada.
        let _ = app.update(plug(FromPlugin::Badge {
            pane: "otra-100".into(),
            state: Some(RunState::Error),
        }));
        let _ = app.update(plug(FromPlugin::Badge {
            pane: app.pane_ref(999),
            state: Some(RunState::Error),
        }));
        assert_eq!(app.badges.len(), 1);

        // Los campos del 101 llegan al pie solo con el 101 en foco.
        let fields = vec![Field::Text {
            text: "Opus".into(),
            tone: Tone::Dim,
            pill: false,
            icon: None,
            keep: 0,
        }];
        let _ = app.update(plug(FromPlugin::Status {
            pane: app.pane_ref(101),
            fields: fields.clone(),
        }));
        assert!(app.footer_fields().is_empty());
        let _ = app.update(Message::SelectTab(1));
        assert_eq!(app.footer_fields(), &fields[..]);
        assert!(app.plugins.sent.borrow().contains(&(
            None,
            ToPlugin::Focus {
                pane: app.pane_ref(101)
            }
        )));
        let _ = app.update(Message::SelectTab(0));
        assert!(app.footer_fields().is_empty());

        // Al cerrar el panel se van los dos, y los plugins lo saben.
        app.close(101);
        assert!(app.badges.is_empty(), "{:?}", app.badges);
        assert!(app.fields.is_empty());
        assert!(app.plugins.sent.borrow().contains(&(
            None,
            ToPlugin::PaneClosed {
                pane: app.pane_ref(101)
            }
        )));

        // Sin estado, la ranura queda vacía; sin campos, el pie también.
        let _ = app.update(plug(FromPlugin::Badge {
            pane: app.pane_ref(100),
            state: Some(RunState::Done),
        }));
        let _ = app.update(plug(FromPlugin::Status {
            pane: app.pane_ref(100),
            fields: fields.clone(),
        }));
        assert_eq!(app.footer_fields(), &fields[..]);
        let _ = app.update(plug(FromPlugin::Badge {
            pane: app.pane_ref(100),
            state: None,
        }));
        let _ = app.update(plug(FromPlugin::Status {
            pane: app.pane_ref(100),
            fields: Vec::new(),
        }));
        assert!(app.badges.is_empty() && app.fields.is_empty());
    }

    #[test]
    fn footer_fields_of_two_plugins_add_up() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.pane_ref(100);
        let event = |text: &str, button: &str| Field::Event {
            state: Some(RunState::Blocked),
            text: text.into(),
            time: "08:31".into(),
            button: button.into(),
            agent: String::new(),
            since: None,
            kind: tsuba_plugin::BlockedKind::None,
        };
        let text = |t: &str| Field::Text {
            text: t.into(),
            tone: Tone::Dim,
            pill: false,
            icon: None,
            keep: 0,
        };
        let status = |app: &mut App, name: &str, fields: Vec<Field>| {
            let _ = app.update(Message::Plugin(
                name.into(),
                FromPlugin::Status {
                    pane: app.pane_ref(100),
                    fields,
                },
            ));
        };
        // Llegan primero los de GitHub y luego los del agente: cada uno se queda con los suyos.
        status(
            &mut app,
            "github",
            vec![
                text("CI falla · lint"),
                event("PR #318 espera tu revisión", "github-prs"),
            ],
        );
        status(
            &mut app,
            "agentes",
            vec![text("Opus"), event("Pide permiso", "ev-1")],
        );
        // Los textos van antes que los eventos, que van al final, a la derecha; entre plugins, por su nombre.
        assert_eq!(
            app.footer_fields(),
            [
                text("Opus"),
                text("CI falla · lint"),
                event("Pide permiso", "ev-1"),
                event("PR #318 espera tu revisión", "github-prs"),
            ]
        );
        // El clic en cada evento va a quien lo mandó.
        assert!(app.footer_click("github-prs"));
        assert_eq!(
            app.plugins.sent.borrow().last(),
            Some(&(
                Some("github".into()),
                ToPlugin::Clicked {
                    layer: "footer".into(),
                    button: "github-prs".into()
                }
            ))
        );
        assert!(app.footer_click("ev-1"));
        assert_eq!(
            app.plugins.sent.borrow().last().map(|(to, _)| to.clone()),
            Some(Some("agentes".into()))
        );
        // Una lista vacía quita solo los de ese plugin; un plugin que se apaga, también.
        status(&mut app, "agentes", Vec::new());
        assert_eq!(
            app.footer_fields(),
            [
                text("CI falla · lint"),
                event("PR #318 espera tu revisión", "github-prs")
            ]
        );
        status(&mut app, "agentes", vec![text("Opus")]);
        app.plugin_off("github", "github se apagó".into());
        assert_eq!(app.footer_fields(), [text("Opus")]);
        assert_eq!(app.pane_ref(100), pane);
    }

    /// Un vistazo de prueba: con ese id, ese rótulo y los campos que abren.
    fn vistazo(id: &str, rotulo: &str, campos: &[u8]) -> Vistazo {
        Vistazo {
            id: id.into(),
            campos: campos.to_vec(),
            rotulo: rotulo.into(),
            titulo: "47 % usado".into(),
            sub: String::new(),
            medidor: None,
            cifras: Vec::new(),
            renglones: Vec::new(),
            pista: String::new(),
            avance: false,
        }
    }

    /// Lo que manda `name` para el panel 100: sus campos del pie o sus vistazos.
    fn manda(app: &mut App, name: &str, msg: impl FnOnce(PaneRef) -> FromPlugin) {
        let msg = msg(app.pane_ref(100));
        let _ = app.update(Message::Plugin(name.into(), msg));
    }

    /// Los campos del pie de un agente: el contexto, el modelo y su evento.
    fn del_agente() -> Vec<Field> {
        vec![
            Field::Meter {
                label: "CTX".into(),
                ratio: 0.47,
                text: "47 %".into(),
                bar: true,
                tip: String::new(),
                keep: 6,
            },
            Field::Text {
                text: "Opus 5.5".into(),
                tone: Tone::Ink,
                pill: true,
                icon: None,
                keep: 4,
            },
            Field::Event {
                state: Some(RunState::Working),
                text: "Trabajando".into(),
                time: "14:02".into(),
                button: "agent-panel".into(),
                agent: String::new(),
                since: None,
                kind: BlockedKind::None,
            },
        ]
    }

    #[test]
    fn a_field_finds_its_glance() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        manda(&mut app, "agentes", |pane| FromPlugin::Status {
            pane,
            fields: del_agente(),
        });
        manda(&mut app, "agentes", |pane| FromPlugin::Vistazos {
            pane,
            vistazos: vec![
                vistazo("ctx", "Contexto", &[0]),
                vistazo("modelo", "Modelo", &[1]),
            ],
        });
        let abre = |app: &App, i: usize| {
            app.vistazo_del_campo(i)
                .map(|(p, v)| (p.to_owned(), v.id.clone()))
        };
        let de = |p: &str, id: &str| Some((p.to_owned(), id.to_owned()));
        assert_eq!(abre(&app, 0), de("agentes", "ctx"));
        assert_eq!(abre(&app, 1), de("agentes", "modelo"));
        assert_eq!(abre(&app, 2), None, "el evento no abre nada");
        assert_eq!(
            app.vistazo_de("agentes", "modelo")
                .map(|v| v.rotulo.as_str()),
            Some("Modelo")
        );
        assert!(app.vistazo_de("github", "modelo").is_none());

        // Otro plugin, cuyo nombre va antes: su texto queda primero en el pie y su evento, al final. Los índices de
        // cada vistazo son de la lista de su plugin, y siguen apuntando bien.
        manda(&mut app, "a-ci", |pane| FromPlugin::Status {
            pane,
            fields: vec![
                Field::Event {
                    state: Some(RunState::Blocked),
                    text: "PR #318 espera tu revisión".into(),
                    time: "17:00".into(),
                    button: "github-prs".into(),
                    agent: String::new(),
                    since: None,
                    kind: BlockedKind::None,
                },
                Field::Text {
                    text: "CI pasa".into(),
                    tone: Tone::Green,
                    pill: false,
                    icon: None,
                    keep: 4,
                },
            ],
        });
        manda(&mut app, "a-ci", |pane| FromPlugin::Vistazos {
            pane,
            vistazos: vec![vistazo("ci", "CI", &[1])],
        });
        assert!(matches!(&app.footer_fields()[0], Field::Text { text, .. } if text == "CI pasa"));
        assert_eq!(abre(&app, 0), de("a-ci", "ci"));
        assert_eq!(abre(&app, 1), de("agentes", "ctx"));
        assert_eq!(abre(&app, 2), de("agentes", "modelo"));
        assert!(
            matches!(&app.footer_fields()[3], Field::Event { button, .. } if button == "github-prs")
        );
        assert_eq!(
            abre(&app, 3),
            None,
            "el evento de a-ci es su campo 0, que no abre nada"
        );
        assert_eq!(abre(&app, 4), None, "el evento de agentes tampoco");
        assert_eq!(abre(&app, 5), None);

        // Una lista vacía quita los de ese plugin para ese panel; los del otro se quedan.
        manda(&mut app, "a-ci", |pane| FromPlugin::Vistazos {
            pane,
            vistazos: Vec::new(),
        });
        assert_eq!(abre(&app, 0), None);
        assert_eq!(abre(&app, 1), de("agentes", "ctx"));
    }

    #[test]
    fn campos_out_of_range_are_ignored() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        let dos = del_agente()[..2].to_vec();
        manda(&mut app, "agentes", |pane| FromPlugin::Status {
            pane,
            fields: dos,
        });
        manda(&mut app, "agentes", |pane| FromPlugin::Vistazos {
            pane,
            vistazos: vec![
                vistazo("lejos", "Lejos", &[9, 255]),
                vistazo("ctx", "uno", &[0]),
                vistazo("ctx", "dos", &[1]),
            ],
        });
        assert_eq!(
            app.vistazo_del_campo(0).map(|(_, v)| v.rotulo.as_str()),
            Some("uno")
        );
        // El segundo «ctx» no cuenta: gana el primero, también para el campo que solo él abría.
        assert!(app.vistazo_del_campo(1).is_none());
        assert!(app.vistazo_del_campo(9).is_none());
        assert!(app.vistazo_del_campo(255).is_none());
        assert!(app.vistazo_del_campo(usize::MAX).is_none());
        assert_eq!(
            app.vistazo_de("agentes", "ctx").map(|v| v.rotulo.as_str()),
            Some("uno")
        );
        assert!(
            app.vistazo_de("agentes", "lejos").is_some(),
            "sigue, aunque no lo abra ningún campo"
        );
    }

    #[test]
    fn a_plugin_that_quits_takes_its_glances() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        // Los vistazos que llegan antes que sus campos se guardan igual.
        manda(&mut app, "agentes", |pane| FromPlugin::Vistazos {
            pane,
            vistazos: vec![vistazo("ctx", "Contexto", &[0])],
        });
        assert!(app.vistazo_de("agentes", "ctx").is_some());
        manda(&mut app, "agentes", |pane| FromPlugin::Status {
            pane,
            fields: del_agente(),
        });
        assert!(app.vistazo_del_campo(0).is_some());

        // Se apaga: sus campos y sus vistazos se van.
        app.plugin_off("agentes", "agentes se apagó".into());
        assert!(app.vistazo_de("agentes", "ctx").is_none());
        assert!(app.vistazo_del_campo(0).is_none());
        assert!(app.fields.is_empty());

        // Se reinicia (un segundo `hello`): lo mismo.
        let hello = || {
            Message::Plugin(
                "agentes".into(),
                FromPlugin::Hello {
                    version: VERSION,
                    name: "agentes".into(),
                    shortcuts: Vec::new(),
                },
            )
        };
        let _ = app.update(hello());
        manda(&mut app, "agentes", |pane| FromPlugin::Vistazos {
            pane,
            vistazos: vec![vistazo("ctx", "Contexto", &[0])],
        });
        assert!(app.vistazo_de("agentes", "ctx").is_some());
        let _ = app.update(hello());
        assert!(app.vistazo_de("agentes", "ctx").is_none());

        // Al cerrar su panel, también.
        manda(&mut app, "agentes", |pane| FromPlugin::Vistazos {
            pane,
            vistazos: vec![vistazo("ctx", "Contexto", &[0])],
        });
        app.close(100);
        assert!(app.fields.is_empty());
    }

    #[test]
    fn a_click_goes_to_the_plugin_that_shows() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.pane_ref(100);
        // Dos plugins con el mismo botón: solo se ven los campos del que tiene un agente.
        for (name, agent) in [("a-otro", ""), ("agentes", "claude")] {
            let event = Field::Event {
                state: Some(RunState::Blocked),
                text: "Pide permiso".into(),
                time: String::new(),
                button: "abrir".into(),
                agent: agent.into(),
                since: None,
                kind: tsuba_plugin::BlockedKind::None,
            };
            let _ = app.update(Message::Plugin(
                name.into(),
                FromPlugin::Status {
                    pane: pane.clone(),
                    fields: vec![event],
                },
            ));
        }
        assert!(app.footer_click("abrir"));
        let sent = app.plugins.sent.borrow();
        assert_eq!(
            sent.last().and_then(|(to, _)| to.as_deref()),
            Some("agentes")
        );
    }

    #[test]
    fn a_footer_event_goes_to_the_plugin_that_sent_it() {
        let mut app = with_tabs(&["a"], 0);
        let event = Field::Event {
            state: Some(RunState::Blocked),
            text: "Pide permiso".into(),
            time: "14:02".into(),
            button: "ev-1".into(),
            agent: String::new(),
            since: None,
            kind: tsuba_plugin::BlockedKind::None,
        };
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Status {
                pane: app.pane_ref(100),
                fields: vec![event],
            },
        ));
        assert!(app.footer_click("ev-1"));
        assert_eq!(
            app.plugins.sent.borrow().last(),
            Some(&(
                Some("uno".into()),
                ToPlugin::Clicked {
                    layer: "footer".into(),
                    button: "ev-1".into()
                }
            ))
        );
        // Un botón que no está en el pie no va a nadie.
        let before = app.plugins.sent.borrow().len();
        assert!(!app.footer_click("otro"));
        assert_eq!(app.plugins.sent.borrow().len(), before);
    }

    thread_local! {
        static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn record(url: &str) {
        OPENED.with(|o| o.borrow_mut().push(url.to_owned()));
    }

    #[test]
    fn open_url_only_web() {
        let mut app = with_tabs(&["a"], 0);
        app.opener = record;
        let open = |app: &mut App, url: &str| {
            let _ = app.update(Message::Plugin(
                "agentes".into(),
                FromPlugin::OpenUrl { url: url.into() },
            ));
        };
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "/Applications/Calculator.app",
            "ftp://x",
            "https:x",
            "https://x\n--args",
            "",
        ] {
            open(&mut app, url);
        }
        assert!(
            OPENED.with(|o| o.borrow().is_empty()),
            "{:?}",
            OPENED.with(|o| o.borrow().clone())
        );
        open(&mut app, "https://x");
        open(&mut app, "HTTP://docs.rs/iced");
        assert_eq!(
            OPENED.with(|o| o.borrow().clone()),
            ["https://x", "HTTP://docs.rs/iced"]
        );
    }

    #[test]
    fn the_system_opens_a_folder_as_one_argument() {
        // Una carpeta con espacios: va entera, como un solo argumento, sin shell.
        let dir = std::ffi::OsString::from("/Users/ana/kiosko api");
        let orden = orden_para_abrir(&dir);
        let programa = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        assert_eq!(orden.get_program(), programa);
        let args: Vec<_> = orden.get_args().collect();
        assert_eq!(args, [dir.as_os_str()]);
        // La URL, por el mismo camino.
        let url = orden_para_abrir("https://x".as_ref());
        assert_eq!(url.get_program(), programa);
        assert_eq!(url.get_args().collect::<Vec<_>>(), ["https://x"]);
    }

    #[test]
    fn plugin_layers_go_on_the_stack() {
        let mut app = with_tabs(&["a"], 0);
        let sheet = |title: &str| Sheet {
            label: "AGENTE".into(),
            title: title.into(),
            max_h: 390.0,
            ..Sheet::default()
        };
        let layer = |id: &str| FromPlugin::Layer {
            id: id.into(),
            anchor: Anchor::Footer,
            sheet: sheet(id),
        };
        let agent = Layer::Plugin("uno".into(), "agente".into());
        let _ = app.update(Message::Plugin("uno".into(), layer("agente")));
        assert_eq!(app.layers.top(), Some(&agent));
        let key = ("uno".to_owned(), "agente".to_owned());
        assert_eq!(
            app.sheets.get(&key).map(|(_, s)| s.title.as_str()),
            Some("agente")
        );
        // Otra con el mismo id la reemplaza, sin volver a abrirla.
        let mut again = sheet("otra");
        again.rows = vec![tsuba_plugin::Row::Note {
            text: "nada".into(),
            tone: Tone::Dim,
        }];
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Layer {
                id: "agente".into(),
                anchor: Anchor::Footer,
                sheet: again.clone(),
            },
        ));
        assert_eq!(app.layers.top(), Some(&agent));
        assert_eq!(app.sheets.get(&key).map(|(_, s)| s), Some(&again));
        assert!(!app.layers.moving(app.now + crate::look::LENTO));
        // La de otro plugin con el mismo id no la cierra.
        let close = |id: &str| FromPlugin::CloseLayer { id: id.into() };
        let _ = app.update(Message::Plugin("dos".into(), close("agente")));
        assert_eq!(app.layers.top(), Some(&agent));
        // Se dibuja con la pila (Task 4 pone su contenido).
        let _ = app.view();
        let _ = app.update(Message::Plugin("uno".into(), close("agente")));
        assert_eq!(app.layers.top(), None);
        // Con una capa de plugin abierta las teclas siguen yendo al panel, como con la vista previa.
        assert!(!agent.keeps_keys());
    }

    #[test]
    fn shortcuts_reach_the_plugins_that_asked() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Hello {
                version: VERSION,
                name: "agentes".into(),
                shortcuts: vec!["agent-panel".into()],
            },
        ));
        let _ = app.action(Action::AgentPanel);
        let _ = app.action(Action::Usage);
        let shortcuts: Vec<_> = app
            .plugins
            .sent
            .borrow()
            .iter()
            .filter(|(_, m)| matches!(m, ToPlugin::Shortcut { .. }))
            .cloned()
            .collect();
        assert_eq!(
            shortcuts,
            [(
                Some("uno".into()),
                ToPlugin::Shortcut {
                    name: "agent-panel".into()
                }
            )]
        );
    }

    #[test]
    fn a_restarted_plugin_hears_the_panes_again() {
        let mut app = with_tabs(&["a", "b"], 1);
        let hello = || {
            Message::Plugin(
                "uno".into(),
                FromPlugin::Hello {
                    version: VERSION,
                    name: "uno".into(),
                    shortcuts: Vec::new(),
                },
            )
        };
        // El primer `hello`: lo que pasó antes ya estaba en su cola.
        let _ = app.update(hello());
        let before = app.plugins.sent.borrow().len();
        let _ = app.update(hello());
        let sent = app.plugins.sent.borrow()[before..].to_vec();
        let to = |m| (Some("uno".to_owned()), m);
        assert_eq!(
            sent,
            [
                to(ToPlugin::PaneOpened {
                    pane: app.pane_ref(100),
                    cwd: None
                }),
                to(ToPlugin::PaneOpened {
                    pane: app.pane_ref(101),
                    cwd: None
                }),
                to(ToPlugin::Focus {
                    pane: app.pane_ref(101)
                }),
            ]
        );
    }

    /// Una app de dos pestañas con un plugin encendido; el panel 101, en la pestaña sin foco, es un proceso de verdad:
    /// `sh -c script` con control de trabajos (`set -m`), así lo que corre queda en primer plano. Su carpeta llegó como
    /// si fuera por OSC 7: ningún `Refresh` le pregunta por su primer plano.
    fn with_job(name: &str, script: &str) -> App {
        let dir = scratch(name);
        let mut app = with_tabs(&["a", "b"], 0);
        app.plugins = Plugins::start(&[sh("eco", &dir, ECO, &["1"])], &dir, es);
        let (tx, _rx) = mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
        let job = tsuba_term::CommandSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), format!("set -m; {script}")],
        };
        app.spawn(
            101,
            app.grid_size(app.body()),
            Some(dir.clone()),
            Some(job),
            None,
        )
        .expect("el panel");
        app.panes.get_mut(&101).expect("el panel").pwd = Some(dir);
        app
    }

    /// Se le dijo a los plugins que `sleep` está en primer plano del panel 101.
    fn told_sleep(app: &App) -> bool {
        app.plugins.sent.borrow().iter().any(|(_, m)| {
            matches!(m, ToPlugin::Foreground { pane, program: Some(p) }
                if *pane == app.pane_ref(101) && p == "sleep")
        })
    }

    #[test]
    fn a_watcher_tells_every_foreground_off_the_ui_thread() {
        // Ruling R16: Codex en un panel sin foco y sin cambio de título también se nota, sin `Refresh`: el vigía
        // revisa en su hilo y solo avisa cuando cambia.
        let mut app = with_job("fg-watch", "sleep 30");
        let mut rx = app.plugins.take_inbox();
        let mut moved = 0;
        assert!(eventually(|| {
            while let Ok(m) = rx.try_recv() {
                if matches!(m, Message::ForegroundMoved(101)) {
                    moved += 1;
                    let _ = app.update(m);
                }
            }
            told_sleep(&app)
        }));
        // Sin cambios, nada más llega.
        std::thread::sleep(FOREGROUND_EVERY * 5 / 2);
        while let Ok(m) = rx.try_recv() {
            moved += usize::from(matches!(m, Message::ForegroundMoved(_)));
        }
        assert_eq!(moved, 1);
    }

    #[test]
    fn what_a_pane_says_tells_the_foreground() {
        // Un aviso (OSC 9) o el fin de un comando (OSC 133;D) de un trabajo de fondo mientras `sleep` está en primer
        // plano: sin `Refresh` ni vigía, solo `Wake`. Un estado (OSC 7501) de un trabajo de fondo ya no llega: no lo
        // manda el agente en primer plano (`a_background_job_cannot_pretend_either`, en tsuba-term).
        for (name, osc) in [
            ("fg-notify", r"\033]9;hola\007"),
            ("fg-end", r"\033]133;D;0\007"),
        ] {
            let mut app = with_job(name, &format!("(sleep 1; printf '{osc}') & sleep 30"));
            assert!(
                eventually(|| {
                    let _ = app.update(Message::Wake);
                    told_sleep(&app)
                }),
                "{name}"
            );
        }
    }

    #[test]
    fn a_restarted_plugin_hears_the_foregrounds_again() {
        let mut app = with_job("fg-replay", "sleep 30");
        assert!(eventually(|| {
            app.tell_where(101);
            told_sleep(&app)
        }));
        let hello = || {
            Message::Plugin(
                "eco".into(),
                FromPlugin::Hello {
                    version: VERSION,
                    name: "eco".into(),
                    shortcuts: Vec::new(),
                },
            )
        };
        let _ = app.update(hello());
        let before = app.plugins.sent.borrow().len();
        let _ = app.update(hello());
        let fg = (
            Some("eco".to_owned()),
            ToPlugin::Foreground {
                pane: app.pane_ref(101),
                program: Some("sleep".into()),
            },
        );
        assert!(
            app.plugins.sent.borrow()[before..].contains(&fg),
            "{:?}",
            &app.plugins.sent.borrow()[before..]
        );
    }

    /// Cuántos `bye` se mandaron.
    fn byes(app: &App) -> usize {
        app.plugins
            .sent
            .borrow()
            .iter()
            .filter(|(_, m)| *m == ToPlugin::Bye)
            .count()
    }

    #[test]
    fn every_way_out_says_bye_once() {
        // El botón rojo de la Mac: llega como pedido de cierre, aunque llegue dos veces.
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::CloseRequested);
        let _ = app.update(Message::CloseRequested);
        assert_eq!(byes(&app), 1);
        // ⌘Q sin programas corriendo.
        let mut app = with_tabs(&["a"], 0);
        let _ = app.action(Action::Quit);
        assert_eq!(byes(&app), 1);
        // Cerrar el último panel, o la última pestaña con su ×.
        let mut app = with_tabs(&["a"], 0);
        let _ = app.action(Action::ClosePane);
        assert_eq!(byes(&app), 1);
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(byes(&app), 1);
        // Con más pestañas, cerrar una no es salir.
        let mut app = with_tabs(&["a", "b"], 0);
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(byes(&app), 0);
    }

    #[test]
    fn a_plugin_that_goes_away_takes_its_marks() {
        let hello = |name: &str| {
            Message::Plugin(
                name.into(),
                FromPlugin::Hello {
                    version: VERSION,
                    name: name.into(),
                    shortcuts: Vec::new(),
                },
            )
        };
        // Los plugins `uno` y `dos` marcan los paneles 100 y 101; `uno` manda los campos del 100 y abre su capa.
        let marked = || {
            let mut app = with_tabs(&["a", "b"], 0);
            for name in ["uno", "dos"] {
                let _ = app.update(hello(name));
            }
            for (name, pane) in [("uno", 100), ("dos", 101)] {
                let _ = app.update(Message::Plugin(
                    name.into(),
                    FromPlugin::Badge {
                        pane: app.pane_ref(pane),
                        state: Some(RunState::Blocked),
                    },
                ));
            }
            let _ = app.update(Message::Plugin(
                "uno".into(),
                FromPlugin::Status {
                    pane: app.pane_ref(100),
                    fields: vec![Field::Text {
                        text: "Opus".into(),
                        tone: Tone::Dim,
                        pill: false,
                        icon: None,
                        keep: 0,
                    }],
                },
            ));
            let _ = app.update(Message::Plugin(
                "uno".into(),
                FromPlugin::Layer {
                    id: "agente".into(),
                    anchor: Anchor::Footer,
                    sheet: Sheet::default(),
                },
            ));
            app
        };
        let agent = Layer::Plugin("uno".into(), "agente".into());
        let closed = |app: &App| {
            app.plugins
                .sent
                .borrow()
                .iter()
                .any(|(_, m)| matches!(m, ToPlugin::LayerClosed { .. }))
        };

        // Se apaga: sus marcas, sus campos y su capa se van; las de `dos` se quedan.
        let mut app = marked();
        assert_eq!(app.layers.top(), Some(&agent));
        let _ = app.update(Message::PluginOff("uno".into(), "se apagó".into()));
        assert_eq!(
            app.badges.keys().copied().collect::<Vec<_>>(),
            [101],
            "{:?}",
            app.badges
        );
        assert!(app.fields.is_empty());
        assert_eq!(app.layers.top(), None);
        assert!(!closed(&app), "a uno apagado no se le dice nada");

        // Se reinicia (un segundo `hello`): lo mismo, y el plugin vuelve a mandar lo suyo.
        let mut app = marked();
        let _ = app.update(hello("uno"));
        assert_eq!(app.badges.keys().copied().collect::<Vec<_>>(), [101]);
        assert!(app.fields.is_empty());
        assert_eq!(app.layers.top(), None);
        assert!(!closed(&app), "el arranque nuevo no conoce esa capa");
        assert!(
            app.sheets
                .contains_key(&("uno".to_owned(), "agente".to_owned())),
            "mientras se funde, su hoja sigue"
        );
        // Su hoja se suelta cuando termina de irse.
        let _ = app.update(Message::Frame(app.now + crate::look::LENTO));
        let _ = app.update(hello("dos"));
        assert!(app.sheets.is_empty(), "{:?}", app.sheets.keys());
        assert!(app.badges.is_empty());
    }

    /// Una sección de `plugin` en `root`, con ese `id` y ese título.
    fn section(app: &mut App, plugin: &str, root: &str, id: &str, title: &str) {
        let _ = app.update(Message::Plugin(
            plugin.into(),
            FromPlugin::ProjectSection {
                root: root.into(),
                id: id.into(),
                slot: tsuba_plugin::Slot::Bottom,
                title: title.into(),
                summary: None,
                rows: Vec::new(),
                action: None,
            },
        ));
    }

    /// Lo que guarda la app de una raíz: `(plugin, id, title)` de cada sección, en orden.
    fn sections(app: &App, root: &str) -> Vec<(String, String, String)> {
        app.secciones
            .get(Path::new(root))
            .map(|l| {
                l.iter()
                    .map(|s| (s.plugin.clone(), s.id.clone(), s.title.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn relaunch(app: &mut App, plugin: &str, pane: PaneRef, command: Option<&str>) {
        let _ = app.update(Message::Plugin(
            plugin.into(),
            FromPlugin::Relaunch {
                pane,
                command: command.map(Into::into),
            },
        ));
    }

    fn plan(id: &str) -> tsuba_plugin::PlanCard {
        let linea = format!(r#"{{"id":"{id}","name":"Uno","branch":"","updated":1,"total":2}}"#);
        serde_json::from_str(&linea).unwrap()
    }

    #[test]
    fn a_plan_lives_as_long_as_its_pane_and_its_plugin() {
        let mut app = with_tabs(&["a", "b"], 0);
        let [a, b] = [app.tabs[0].focus, app.tabs[1].focus];
        let manda = |app: &mut App, de: &str, pane: PaneRef, id: Option<&str>| {
            let card = id.map(|id| Box::new(plan(id)));
            let _ = app.update(Message::Plugin(
                de.into(),
                FromPlugin::PlanCard { pane, card },
            ));
        };
        let ids = |app: &App| {
            let mut ids: Vec<_> = app
                .planes
                .iter()
                .map(|(p, (_, c))| (*p, c.id.clone()))
                .collect();
            ids.sort();
            ids
        };
        let (ra, rb) = (app.pane_ref(a), app.pane_ref(b));
        manda(&mut app, "agentes", ra.clone(), Some("x"));
        manda(&mut app, "agentes", rb.clone(), Some("x"));
        // El de otra app y el de un panel que no existe, no.
        manda(&mut app, "agentes", "1-1".into(), Some("x"));
        assert_eq!(ids(&app), [(a, "x".into()), (b, "x".into())]);
        manda(&mut app, "agentes", ra.clone(), Some("y"));
        manda(&mut app, "agentes", rb.clone(), None);
        assert_eq!(ids(&app), [(a, "y".to_owned())]);
        manda(&mut app, "otro", rb, Some("z"));
        app.plugin_off("agentes", "agentes se apagó".into());
        assert_eq!(ids(&app), [(b, "z".to_owned())]);
        app.pane_closed(b);
        assert_eq!(ids(&app), []);
    }

    #[test]
    fn a_plugin_that_goes_away_takes_its_avisos() {
        let mut app = with_tabs(&["a"], 0);
        let aviso = |pane: PaneRef| Aviso {
            id: format!("{pane}:permiso:1797001380:7"),
            pane,
            clase: Clase::Permiso,
            titulo: "Editar un archivo".into(),
            detalle: vec!["/Users/ana/Sites/kiosko-api/src/caja.rs".into()],
            cambio: Some((14, 3)),
            nota: None,
            agente: "claude".into(),
            desde: 1797001380,
            botones: Vec::new(),
            soltar: None,
            vence: None,
        };
        let avisos = vec![aviso(app.pane_ref(100))];
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Avisos { avisos },
        ));
        assert_eq!(app.avisos.esperan(), (1, Some(Clase::Permiso)));
        // Otro plugin que se apaga no se lleva los avisos de `agentes`.
        app.plugin_off("otro", "otro se apagó".into());
        assert_eq!(app.avisos.esperan(), (1, Some(Clase::Permiso)));
        app.plugin_off("agentes", "agentes se apagó".into());
        assert_eq!(app.avisos.esperan(), (0, None));
        assert!(
            app.avisos
                .filas(
                    &Mirando::default(),
                    |_| crate::avisos::Cabe::TODO,
                    Instant::now()
                )
                .is_empty()
        );
    }

    #[test]
    fn sections_are_kept_per_root_and_replaced() {
        let mut app = with_tabs(&["a"], 0);
        let own = |p: &str, i: &str, t: &str| (p.to_owned(), i.to_owned(), t.to_owned());
        // La raíz no es un proyecto conocido: se guarda igual.
        section(&mut app, "agentes", "/r", "hoy", "Hoy");
        section(&mut app, "agentes", "/r", "hoy", "Uso");
        assert_eq!(sections(&app, "/r"), [own("agentes", "hoy", "Uso")]);
        // Otro id, u otro plugin con el mismo id, es otra sección; otra raíz va aparte.
        section(&mut app, "agentes", "/r", "github", "GitHub");
        section(&mut app, "otro", "/r", "hoy", "Lo suyo");
        section(&mut app, "agentes", "/s", "hoy", "Hoy");
        assert_eq!(
            sections(&app, "/r"),
            [
                own("agentes", "hoy", "Uso"),
                own("agentes", "github", "GitHub"),
                own("otro", "hoy", "Lo suyo"),
            ]
        );
        assert_eq!(sections(&app, "/s"), [own("agentes", "hoy", "Hoy")]);
        // Lo que manda llega entero.
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::ProjectSection {
                root: "/r".into(),
                id: "hoy".into(),
                slot: tsuba_plugin::Slot::Middle,
                title: "Hoy".into(),
                summary: Some(tsuba_plugin::Summary {
                    text: "3 sesiones".into(),
                    note: "hoy".into(),
                    tone: Tone::Green,
                }),
                rows: vec![tsuba_plugin::Row::Metric {
                    value: "12".into(),
                    label: "commits".into(),
                    tone: Tone::Ink,
                    button: None,
                }],
                action: None,
            },
        ));
        let hoy = &app.secciones[Path::new("/r")][0];
        assert_eq!(hoy.slot, tsuba_plugin::Slot::Middle);
        assert_eq!(
            hoy.summary.as_ref().map(|s| s.text.as_str()),
            Some("3 sesiones")
        );
        assert_eq!(hoy.rows.len(), 1);
    }

    #[test]
    fn a_dead_plugin_takes_its_sections() {
        let hello = |name: &str| {
            Message::Plugin(
                name.into(),
                FromPlugin::Hello {
                    version: VERSION,
                    name: name.into(),
                    shortcuts: Vec::new(),
                },
            )
        };
        // `uno` y `dos` llenan secciones de `/r`; `uno` dice cómo relanzar el 100 y `dos` el 101.
        let filled = || {
            let mut app = with_tabs(&["a", "b"], 0);
            for name in ["uno", "dos"] {
                let _ = app.update(hello(name));
                section(&mut app, name, "/r", "hoy", "Hoy");
            }
            section(&mut app, "uno", "/s", "hoy", "Hoy");
            let (p100, p101) = (app.pane_ref(100), app.pane_ref(101));
            relaunch(&mut app, "uno", p100, Some("claude --resume s-1"));
            relaunch(&mut app, "dos", p101, Some("claude --resume s-2"));
            app
        };
        let left = |app: &App| {
            (
                sections(app, "/r")
                    .into_iter()
                    .map(|(p, _, _)| p)
                    .collect::<Vec<_>>(),
                app.secciones.contains_key(Path::new("/s")),
                app.relanzar.keys().copied().collect::<Vec<_>>(),
            )
        };

        // Se apaga: lo suyo se va, lo de `dos` se queda; la raíz que solo tenía lo suyo no queda vacía.
        let mut app = filled();
        let _ = app.update(Message::PluginOff("uno".into(), "se apagó".into()));
        assert_eq!(left(&app), (vec!["dos".to_owned()], false, vec![101]));

        // Se reinicia (un segundo `hello`): lo mismo.
        let mut app = filled();
        let _ = app.update(hello("uno"));
        assert_eq!(left(&app), (vec!["dos".to_owned()], false, vec![101]));
        assert_eq!(
            app.relanzar.get(&101).map(String::as_str),
            Some("claude --resume s-2")
        );
    }

    #[test]
    fn relaunch_follows_its_pane() {
        let mut app = with_tabs(&["a", "b"], 0);
        let (p100, p101) = (app.pane_ref(100), app.pane_ref(101));
        relaunch(
            &mut app,
            "agentes",
            p101.clone(),
            Some("claude --resume s-1"),
        );
        assert_eq!(
            app.relanzar.get(&101).map(String::as_str),
            Some("claude --resume s-1")
        );
        // Otro lo reemplaza; `None` lo borra.
        relaunch(&mut app, "agentes", p100.clone(), Some("claude"));
        relaunch(
            &mut app,
            "agentes",
            p100.clone(),
            Some("claude --resume s-2"),
        );
        assert_eq!(
            app.relanzar.get(&100).map(String::as_str),
            Some("claude --resume s-2")
        );
        relaunch(&mut app, "agentes", p100, None);
        assert_eq!(app.relanzar.keys().copied().collect::<Vec<_>>(), [101]);
        assert_eq!(
            app.relanzar_de.keys().copied().collect::<Vec<_>>(),
            [101],
            "`relanzar_de` sigue a `relanzar`"
        );

        // Un panel que no es de esta app, o que no está abierto, no cambia nada.
        let p999 = app.pane_ref(999);
        relaunch(&mut app, "agentes", "otra-100".into(), Some("x"));
        relaunch(&mut app, "agentes", p999, Some("x"));
        assert_eq!(app.relanzar.keys().copied().collect::<Vec<_>>(), [101]);

        // Al cerrar el panel se borra.
        app.close(101);
        assert!(app.relanzar.is_empty(), "{:?}", app.relanzar);
        assert!(app.relanzar_de.is_empty(), "{:?}", app.relanzar_de);
        relaunch(&mut app, "agentes", p101, Some("claude"));
        assert!(app.relanzar.is_empty(), "un panel cerrado no vuelve");
        assert!(app.relanzar_de.is_empty());
    }

    #[test]
    fn a_plugin_off_says_so_in_the_footer() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Plugin(
            "eco".into(),
            FromPlugin::Hello {
                version: VERSION,
                name: "eco".into(),
                shortcuts: vec!["usage".into()],
            },
        ));
        let _ = app.update(Message::PluginOff(
            "eco".into(),
            "el plugin «eco» se apagó".into(),
        ));
        assert_eq!(
            app.info.as_ref().map(|i| i.text.as_str()),
            Some("el plugin «eco» se apagó")
        );
        // Y su atajo ya no va a nadie.
        let _ = app.action(Action::Usage);
        assert!(
            !app.plugins
                .sent
                .borrow()
                .iter()
                .any(|(_, m)| matches!(m, ToPlugin::Shortcut { .. }))
        );
    }
}
