//! Un panel visto desde la app: el proceso en su PTY, el hilo que lo parsea y lo que ese hilo
//! manda.
//!
//! `Vt` es `!Send`, así que se crea dentro del hilo del panel (`worker.rs`) y nunca sale de ahí. La
//! app le habla con `send(Cmd)` y, cuando el `Waker` la despierta, recoge con `try_frame` y
//! `try_events` lo que el hilo dejó. Un panel oculto solo parsea.

use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, native_pty_system};
use tsuba_plugin::ZDOTDIR_ENV;

use crate::effects::Event;
use crate::msg::{Cmd, Frame, Waker};
use crate::palette::Palette;
use crate::proc;
use crate::pty_io::{ReadEnd, dup_cloexec, pty_reader, pty_writer, set_nonblocking};
use crate::vt::{GridSize, Vt, VtError};
use crate::worker::{Counters, Links, ToWorker, Worker, pty_size};

pub(crate) static OPENPTY: Mutex<()> = Mutex::new(());

/// Lo más que el lector espera, tras el final de la terminal, a que el proceso se pueda recoger.
const REAP_LIMIT: Duration = Duration::from_secs(2);
/// El código que reporta `exited()` si la terminal se cerró pero el proceso no se dejó recoger.
const EXIT_UNKNOWN: i32 = -1;

type SharedChild = Arc<Mutex<Box<dyn Child + Send + Sync>>>;

fn lock(child: &SharedChild) -> MutexGuard<'_, Box<dyn Child + Send + Sync>> {
    child.lock().unwrap_or_else(|e| e.into_inner())
}

/// Recoge al proceso y deja su código en `exit`. El lector puede ver el final de la terminal un
/// instante antes de que el proceso se pueda recoger, así que reintenta, con pausas que crecen,
/// hasta `REAP_LIMIT`; si no lo logra deja `EXIT_UNKNOWN`. Se consulta y se guarda con el candado
/// tomado, para que `Drop` nunca mate un pid ya recogido.
fn reap(child: &SharedChild, exit: &OnceLock<i32>) {
    let end = Instant::now() + REAP_LIMIT;
    let mut pause = Duration::from_millis(1);
    loop {
        {
            let mut child = lock(child);
            let code = match child.try_wait() {
                Ok(Some(status)) => Some(status.exit_code() as i32),
                Ok(None) if Instant::now() < end => None,
                Ok(None) | Err(_) => Some(EXIT_UNKNOWN),
            };
            if let Some(code) = code {
                let _ = exit.set(code);
                return;
            }
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}

/// La variable con el id del panel, en el entorno de su programa. Así un hook o una línea de estado saben de qué
/// panel vienen.
pub const PANE_ENV: &str = "TSUBA_PANE";

/// Las variables que pone el panel y que `PaneConfig::env` no puede cambiar.
const FIXED_ENV: [&str; 5] = [
    "TERM",
    "COLORTERM",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    PANE_ENV,
];

/// El entorno de un panel con lo del arranque de zsh de Tsuba revisado: si su `ZDOTDIR` ya no tiene `.zshenv` (se
/// borró o se movió `paneles/` con la app abierta), `ZDOTDIR` vuelve a lo que traía la app (`ZDOTDIR_ENV`) o se va, y
/// `ZDOTDIR_ENV` también. Devuelve lo que se pone y lo que se quita del entorno heredado.
fn arranque_de_zsh(
    env: &[(String, String)],
    existe: &dyn Fn(&Path) -> bool,
) -> (Vec<(String, String)>, Vec<&'static str>) {
    let valor = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let Some(nuestro) = valor("ZDOTDIR") else {
        return (env.to_vec(), Vec::new());
    };
    if existe(&Path::new(&nuestro).join(".zshenv")) {
        return (env.to_vec(), Vec::new());
    }
    let de_la_persona = valor(ZDOTDIR_ENV);
    let mut queda: Vec<(String, String)> = env
        .iter()
        .filter(|(k, _)| k != "ZDOTDIR" && k != ZDOTDIR_ENV)
        .cloned()
        .collect();
    match de_la_persona {
        Some(d) => {
            queda.push(("ZDOTDIR".to_owned(), d));
            (queda, vec![ZDOTDIR_ENV])
        }
        None => (queda, vec!["ZDOTDIR", ZDOTDIR_ENV]),
    }
}

pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
}

pub struct PaneConfig {
    pub size: GridSize,
    pub palette: Palette,
    pub cwd: Option<PathBuf>,
    /// `None` es la shell del usuario como login.
    pub command: Option<CommandSpec>,
    /// Va en `PANE_ENV`. Tiene que ser único entre arranques de la app, no solo dentro de uno.
    pub pane_id: String,
    /// Se suma al entorno del programa, salvo las variables que pone el panel (`TERM`, `PANE_ENV`…).
    pub env: Vec<(String, String)>,
}

#[derive(Debug)]
pub enum PaneError {
    Vt(VtError),
    Pty(String),
}

impl From<VtError> for PaneError {
    fn from(e: VtError) -> Self {
        PaneError::Vt(e)
    }
}

impl std::fmt::Display for PaneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PaneError::Vt(VtError(code)) => write!(f, "libghostty-vt devolvió {code}"),
            PaneError::Pty(msg) => write!(f, "pty: {msg}"),
        }
    }
}

impl std::error::Error for PaneError {}

fn pty_err(e: impl std::fmt::Display) -> PaneError {
    PaneError::Pty(e.to_string())
}

pub struct Pane {
    tx: Sender<ToWorker>,
    frames: Receiver<Frame>,
    events: Receiver<Event>,
    /// Los que hay en `frames`, para que el hilo no pase de su tope.
    unread: Arc<AtomicUsize>,
    /// Los que hay en `events`, por lo mismo.
    events_unread: Arc<AtomicUsize>,
    drained: Arc<AtomicBool>,
    /// Los bytes que el lector ha leído del programa.
    output: Arc<AtomicU64>,
    child: SharedChild,
    /// El código de salida; lo pone el lector antes de avisar el final.
    exit: Arc<OnceLock<i32>>,
    /// Copia propia del maestro para preguntar el grupo en primer plano; el original se va al
    /// hilo. `OwnedFd` la cierra al soltar la `Pane`.
    master_fd: Option<OwnedFd>,
    /// El extremo de escritura de la parada: al soltarse, el lector y el escritor terminan (`pty_io`).
    _stop: OwnedFd,
}

impl Pane {
    pub fn spawn(cfg: PaneConfig, waker: Waker) -> Result<Pane, PaneError> {
        let size = cfg.size;
        let pair = {
            // `openpty` de macOS no aguanta dos hilos a la vez (falla con -6); se abre de uno en
            // uno.
            let _one = OPENPTY.lock().unwrap_or_else(|e| e.into_inner());
            native_pty_system()
                .openpty(pty_size(size))
                .map_err(pty_err)?
        };
        // El lector y el escritor esperan con `poll` (`pty_io`): el maestro va sin bloqueo, y cada uno con su copia.
        // Con CLOEXEC para que ningún proceso que lance la app herede el maestro: mientras alguien lo tenga abierto,
        // el programa del panel no recibe SIGHUP al cerrarlo.
        let raw = pair
            .master
            .as_raw_fd()
            .ok_or_else(|| PaneError::Pty("el maestro no tiene descriptor".into()))?;
        set_nonblocking(raw).map_err(pty_err)?;
        let reader_fd = dup_cloexec(raw).map_err(pty_err)?;
        let writer_fd = dup_cloexec(raw).map_err(pty_err)?;
        let master_fd = dup_cloexec(raw).ok();
        // La parada: al soltarse la `Pane` se cierra `stop` y el lector y el escritor se van (`pty_io`). `pipe` ya la
        // abre con CLOEXEC: si el programa heredara el extremo de escritura, nunca se colgaría.
        let (stop_rx, stop) = std::io::pipe().map_err(pty_err)?;
        let (reader_stop, stop): (OwnedFd, OwnedFd) = (stop_rx.into(), stop.into());
        let writer_stop = reader_stop.try_clone().map_err(pty_err)?;

        let (tx, rx) = mpsc::channel();
        let (frame_tx, frames) = mpsc::channel();
        let (event_tx, events) = mpsc::channel();
        let counters = Counters::default();
        let links = Links {
            rx,
            frames: frame_tx,
            events: event_tx,
            waker,
            counters: counters.clone(),
        };

        // El `Vt` nace dentro del hilo; `spawn` espera a saber si se pudo crear antes de lanzar
        // el proceso. Si falla, el hilo se lleva el maestro y lo suelta.
        let (ready_tx, ready_rx) = mpsc::channel();
        let master = pair.master;
        let palette = cfg.palette;
        // El escritor termina cuando se va el hilo del panel (se cierra su canal), cuando falla una
        // escritura o, si espera a que el programa lea, cuando se suelta la `Pane` (`pty_io`).
        let (pty_tx, pty_rx) = mpsc::channel();
        let replies = counters.replies.clone();
        std::thread::spawn(move || pty_writer(pty_rx, writer_fd, writer_stop, replies));
        std::thread::spawn(move || match Vt::new(size, &palette) {
            Ok(vt) => {
                let _ = ready_tx.send(Ok(()));
                Worker::new(vt, size.rows, master, pty_tx, links).run();
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
            }
        });
        ready_rx.recv().unwrap_or(Err(VtError(-1)))?;

        let mut builder = match &cfg.command {
            None => CommandBuilder::new_default_prog(),
            Some(cmd) => {
                let mut builder = CommandBuilder::new(&cmd.program);
                builder.args(&cmd.args);
                builder
            }
        };
        if let Some(cwd) = &cfg.cwd {
            builder.cwd(cwd);
        }
        builder.env("TERM", "xterm-256color");
        builder.env("COLORTERM", "truecolor");
        builder.env("TERM_PROGRAM", "tsuba");
        builder.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        builder.env(PANE_ENV, &cfg.pane_id);
        // Aquí y no al calcular el entorno: la app lo calcula al abrirse, y `paneles/` pudo irse después. Una llamada al
        // sistema, fuera del hilo de la interfaz como el resto de `spawn`.
        let (env, quitar) = arranque_de_zsh(&cfg.env, &|p| p.is_file());
        for key in quitar {
            builder.env_remove(key);
        }
        for (key, value) in &env {
            if !FIXED_ENV.contains(&key.as_str()) {
                builder.env(key, value);
            }
        }
        // Si falla, `tx` se suelta al volver y con él termina el hilo.
        let child: SharedChild = Arc::new(Mutex::new(
            pair.slave.spawn_command(builder).map_err(pty_err)?,
        ));
        // Sin soltar nuestra copia del esclavo, el lector nunca vería el final cuando el proceso
        // termine.
        drop(pair.slave);

        let reader_tx = tx.clone();
        let queued = counters.queued;
        let output = Arc::new(AtomicU64::new(0));
        let read = output.clone();
        let exit = Arc::new(OnceLock::new());
        let (reader_child, reader_exit) = (child.clone(), exit.clone());
        std::thread::spawn(move || {
            match pty_reader(reader_fd, reader_stop, &reader_tx, queued, read) {
                ReadEnd::Stopped => return,
                ReadEnd::Eof => reap(&reader_child, &reader_exit),
                // Sin recogerlo: el programa puede seguir vivo, y `Drop` lo mata al ver el código
                // desconocido.
                ReadEnd::Failed => _ = reader_exit.set(EXIT_UNKNOWN),
            }
            // El hilo despierta a la app al recibir `Eof`: para entonces el código ya está, y la
            // app no tiene que volver a preguntar.
            let _ = reader_tx.send(ToWorker::Eof);
        });

        Ok(Pane {
            tx,
            frames,
            events,
            unread: counters.unread,
            events_unread: counters.events,
            drained: counters.drained,
            output,
            child,
            exit,
            master_fd,
            _stop: stop,
        })
    }

    pub fn send(&self, cmd: Cmd) {
        // Si el hilo ya no está, no hay a quién mandarle nada.
        let _ = self.tx.send(ToWorker::Cmd(cmd));
    }

    /// Todos los cuadros que esperan, juntos en uno; `None` si no hay.
    pub fn try_frame(&self) -> Option<Frame> {
        let mut merged: Option<Frame> = None;
        for frame in self.frames.try_iter() {
            self.unread.fetch_sub(1, Ordering::Relaxed);
            match &mut merged {
                Some(acc) => acc.merge(frame),
                None => merged = Some(frame),
            }
        }
        merged
    }

    /// Los eventos que llegaron desde la llamada anterior, en orden. Pasado el tope (`EVENTS_CAP` sin leer), de los
    /// del terminal solo llega el último estado (`effects::keep_last`), en cuanto haya lugar.
    pub fn try_events(&self) -> Vec<Event> {
        let events: Vec<Event> = self.events.try_iter().collect();
        self.events_unread
            .fetch_sub(events.len(), Ordering::Relaxed);
        events
    }

    /// Cuántos bytes ha escrito el programa desde que arrancó. Sirve para saber si escribió algo mientras nadie
    /// miraba, sin activar el panel.
    pub fn output_bytes(&self) -> u64 {
        self.output.load(Ordering::Relaxed)
    }

    /// Código de salida, una vez que el proceso terminó y todo lo que escribió ya se puede recoger con `try_frame` y
    /// `try_events`. Quien suelta el panel al verlo salido pregunta primero y recoge después; al revés, lo último puede
    /// llegar entre las dos cosas. Es `-1` si la terminal se cerró pero el proceso no se dejó recoger en 2 s, o si
    /// falló la espera del lector (`poll`) y ya no se puede leer. El `Waker` avisa cuando cambia.
    pub fn exited(&self) -> Option<i32> {
        if !self.drained.load(Ordering::Acquire) {
            return None;
        }
        self.exit.get().copied()
    }

    /// El nombre del programa en primer plano si no es la shell del panel (para avisar antes de
    /// cerrar).
    pub fn busy(&self) -> Option<String> {
        named_foreground(self.pid()?, self.master_fd.as_ref()?)
    }

    /// La línea de comando del programa en primer plano si no es la shell (`proc::process_args`).
    pub fn command(&self) -> Option<Vec<String>> {
        foreground_args(self.pid()?, self.master_fd.as_ref()?)
    }

    /// Lo que hace falta para preguntar `busy` desde otro hilo sin tocar la `Pane`: el pid de la shell y una copia
    /// del descriptor del PTY. `None` si el proceso ya terminó. Mientras viva, el maestro sigue abierto: aunque se
    /// suelte la `Pane`, quien conserve el esclavo no recibe el cuelgue.
    pub fn foreground(&self) -> Option<Foreground> {
        let shell = self.pid()?;
        let fd = self.master_fd.as_ref()?.try_clone().ok()?;
        Some(Foreground { shell, fd })
    }

    /// La carpeta de la shell según el sistema; sirve aunque la shell no mande OSC 7.
    pub fn process_cwd(&self) -> Option<PathBuf> {
        proc::process_cwd(self.pid()?)
    }

    /// El pid del proceso del panel mientras siga vivo.
    pub fn pid(&self) -> Option<i32> {
        let child = lock(&self.child);
        if self.exit.get().is_some() {
            return None;
        }
        child.process_id().map(|pid| pid as i32)
    }
}

/// El primer plano de un panel, para preguntarlo desde otro hilo (`Pane::foreground`). Al soltarse cierra su copia del
/// descriptor.
pub struct Foreground {
    shell: i32,
    fd: OwnedFd,
}

impl Foreground {
    /// Como `Pane::busy`.
    pub fn busy(&self) -> Option<String> {
        named_foreground(self.shell, &self.fd)
    }

    /// Como `Pane::process_cwd`.
    pub fn cwd(&self) -> Option<PathBuf> {
        proc::process_cwd(self.shell)
    }

    /// Como `Pane::command`.
    pub fn command(&self) -> Option<Vec<String>> {
        foreground_args(self.shell, &self.fd)
    }
}

/// El grupo en primer plano del PTY `fd`, si no es el de la shell.
fn foreground_pgrp(shell: i32, fd: &OwnedFd) -> Option<i32> {
    let pgrp = proc::foreground_pgrp(fd.as_raw_fd())?;
    (pgrp != shell).then_some(pgrp)
}

/// El programa en primer plano del PTY `fd`, si no es la shell.
fn named_foreground(shell: i32, fd: &OwnedFd) -> Option<String> {
    proc::process_name(foreground_pgrp(shell, fd)?)
}

/// La línea de comando del programa en primer plano del PTY `fd`, si no es la shell.
fn foreground_args(shell: i32, fd: &OwnedFd) -> Option<Vec<String>> {
    proc::process_args(foreground_pgrp(shell, fd)?)
}

/// Lo que hace `Drop` si el sistema no le da un hilo: SIGHUP al proceso, sin esperar ni recogerlo. Puede quedar un
/// zombi hasta que salga la app; es mejor que tumbarla con un pánico en `Drop`.
fn hang_up(child: &SharedChild, exit: &OnceLock<i32>) {
    // El candado evita que el lector lo recoja entre la consulta y la señal (el pid podría ser ya de otro).
    let child = lock(child);
    if exit.get().is_some_and(|&code| code != EXIT_UNKNOWN) {
        return;
    }
    if let Some(pid) = child.process_id() {
        unsafe { libc::kill(pid as i32, libc::SIGHUP) };
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        // Al soltar `_stop` (después de esto) el lector termina, y el escritor si esperaba a que el
        // programa leyera. Sin el lector ni esta `Pane` termina el hilo del panel, y al cerrarse su
        // canal, el escritor que no esperaba nada: se cierran sus copias del maestro aunque otro
        // proceso conserve el esclavo (`pty_io`). Un `Foreground` que siga vivo retiene la suya.
        // `kill` manda SIGHUP, espera hasta ~250 ms y luego SIGKILL; el `wait` recoge al proceso
        // para no dejar un zombi.
        // `Drop` corre en el hilo de la interfaz, así que esa espera va en un hilo aparte. Si la
        // app sale antes de que termine, no importa: al cerrarse el maestro el proceso recibe
        // SIGHUP de todos modos.
        // `std::thread::spawn` entra en pánico si el sistema no da el hilo; aquí eso tumbaría la app.
        let (child, exit) = (self.child.clone(), self.exit.clone());
        let spawned = std::thread::Builder::new().spawn(move || {
            // El candado evita que el lector lo recoja entre la consulta y el `kill`.
            let mut child = lock(&child);
            let reaped = matches!(exit.get(), Some(&code) if code != EXIT_UNKNOWN);
            if !reaped && child.kill().is_ok() {
                let _ = child.wait();
            }
        });
        if spawned.is_err() {
            hang_up(&self.child, &self.exit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::HUESO;
    use crate::pruebas::como_agente;
    use crate::pty_io::QUEUE_CAP;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};
    use tsuba_plugin::RunState;

    fn size(cols: u16, rows: u16) -> GridSize {
        GridSize {
            cols,
            rows,
            cell_w: 9,
            cell_h: 18,
        }
    }

    fn config(program: &str, args: &[&str], cols: u16, rows: u16) -> PaneConfig {
        PaneConfig {
            size: size(cols, rows),
            palette: HUESO,
            cwd: None,
            command: Some(CommandSpec {
                program: program.into(),
                args: args.iter().map(|a| a.to_string()).collect(),
            }),
            pane_id: "0-0".into(),
            env: Vec::new(),
        }
    }

    #[test]
    fn a_lost_zsh_start_gives_back_the_person_zdotdir() {
        let par = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let nuestro = "/Applications/Tsuba.app/Contents/Resources/paneles/zsh";
        let existe = |p: &Path| p == Path::new(nuestro).join(".zshenv");
        let ninguno = |_: &Path| false;
        let sin: Vec<&str> = Vec::new();
        // Sin `ZDOTDIR` de Tsuba, nada cambia.
        let env = vec![par("TSUBA_BIN", "/x")];
        assert_eq!(arranque_de_zsh(&env, &ninguno), (env.clone(), sin.clone()));
        // Con su `.zshenv` en su sitio, tampoco.
        let env = vec![
            par("TSUBA_BIN", "/x"),
            par("ZDOTDIR", nuestro),
            par("TSUBA_ZDOTDIR", "/Users/ana/.config/zsh"),
        ];
        assert_eq!(arranque_de_zsh(&env, &existe), (env.clone(), sin.clone()));
        // Sin él, `ZDOTDIR` vuelve al de la persona y `TSUBA_ZDOTDIR` se va, también el heredado.
        assert_eq!(
            arranque_de_zsh(&env, &ninguno),
            (
                vec![
                    par("TSUBA_BIN", "/x"),
                    par("ZDOTDIR", "/Users/ana/.config/zsh")
                ],
                vec!["TSUBA_ZDOTDIR"]
            )
        );
        // Si la persona no tenía, se quitan los dos, también los heredados del entorno de la app.
        let env = vec![par("ZDOTDIR", nuestro), par("TSUBA_BIN", "/x")];
        assert_eq!(
            arranque_de_zsh(&env, &ninguno),
            (
                vec![par("TSUBA_BIN", "/x")],
                vec!["ZDOTDIR", "TSUBA_ZDOTDIR"]
            )
        );
    }

    fn spawn(program: &str, args: &[&str], cols: u16, rows: u16) -> Pane {
        Pane::spawn(config(program, args, cols, rows), Arc::new(|| {})).unwrap()
    }

    /// Reintenta `f` hasta que dé `true` o pase `limit`.
    fn eventually(limit: Duration, mut f: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + limit;
        loop {
            if f() {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Reintenta `try_frame` durante 2 s y devuelve el primer `Frame` (ya juntado) que cumpla `ok`.
    fn wait_frame(p: &Pane, ok: impl Fn(&Frame) -> bool) -> Option<Frame> {
        let mut found = None;
        eventually(Duration::from_secs(2), || {
            found = p.try_frame().filter(&ok);
            found.is_some()
        });
        found
    }

    fn wait_exit(p: &Pane) -> Option<i32> {
        let mut code = None;
        eventually(Duration::from_secs(2), || {
            code = p.exited();
            code.is_some()
        });
        code
    }

    fn row_text(f: &Frame, y: u16) -> String {
        f.rows
            .iter()
            .filter(|(row, _)| *row == y)
            .flat_map(|(_, cells)| cells.iter().map(|c| c.text.as_str()))
            .collect()
    }

    fn has_text(f: &Frame, text: &str) -> bool {
        f.rows.iter().any(|(y, _)| row_text(f, *y).contains(text))
    }

    fn pid(p: &Pane) -> i32 {
        lock(&p.child).process_id().unwrap() as i32
    }

    #[test]
    fn the_pane_knows_its_id() {
        // `sh` y no `env`: `env` lo imprime todo y la línea buscada podría salirse de la pantalla.
        let mut cfg = config("sh", &["-c", "echo \"$TSUBA_PANE $TERM_PROGRAM\""], 20, 4);
        cfg.pane_id = "7-3".into();
        let p = Pane::spawn(cfg, Arc::new(|| {})).unwrap();
        p.send(Cmd::Activate);
        assert!(wait_frame(&p, |f| row_text(f, 0).starts_with("7-3 tsuba")).is_some());
    }

    #[test]
    fn worker_parses_without_ui() {
        // La app no bombea nada: el hilo parsea solo.
        let p = spawn("printf", &["hola"], 20, 4);
        p.send(Cmd::Activate);
        assert!(wait_frame(&p, |f| row_text(f, 0).starts_with("hola")).is_some());
    }

    #[test]
    fn activation_sends_full_frame() {
        let p = spawn("printf", &["a\r\nb"], 20, 4);
        std::thread::sleep(Duration::from_millis(300)); // oculto: parsea sin mandar nada
        assert!(p.try_frame().is_none());
        p.send(Cmd::Activate);
        let f = wait_frame(&p, |f| f.full).unwrap();
        assert_eq!(f.rows.len(), 4);
        assert!(f.rows.iter().all(|(_, cells)| cells.len() == 20));
    }

    #[test]
    fn hidden_pane_syncs_on_activation() {
        let p = spawn("printf", &["hola"], 20, 4);
        assert_eq!(
            wait_exit(&p),
            Some(0),
            "el hilo parsea todo aunque nadie lo mire"
        );
        assert!(p.try_frame().is_none(), "oculto no manda nada");
        p.send(Cmd::Activate);
        let f = wait_frame(&p, |f| f.full).unwrap();
        assert!(
            row_text(&f, 0).starts_with("hola"),
            "fila 0: {:?}",
            row_text(&f, 0)
        );
    }

    #[test]
    fn hidden_cycle_resyncs() {
        let p = spawn("cat", &[], 20, 4);
        p.send(Cmd::Activate);
        wait_frame(&p, |f| f.full).unwrap();
        p.send(Cmd::Deactivate);
        p.send(Cmd::Input(b"hola\r".to_vec()));
        std::thread::sleep(Duration::from_millis(200));
        assert!(p.try_frame().is_none(), "oculto no manda nada");
        p.send(Cmd::Activate);
        let f = wait_frame(&p, |f| f.full).unwrap();
        assert!(
            row_text(&f, 0).starts_with("hola"),
            "fila 0: {:?}",
            row_text(&f, 0)
        );
    }

    #[test]
    fn resize_marks_all_rows_dirty() {
        let p = spawn("cat", &[], 20, 4);
        p.send(Cmd::Activate);
        wait_frame(&p, |f| f.full).unwrap();
        p.send(Cmd::Resize(size(30, 6)));
        let f = wait_frame(&p, |f| f.full).expect("el cambio de tamaño manda la pantalla completa");
        let ys: Vec<u16> = f.rows.iter().map(|(y, _)| *y).collect();
        assert_eq!(ys, (0..6).collect::<Vec<_>>());
        assert!(f.rows.iter().all(|(_, cells)| cells.len() == 30));
    }

    #[test]
    fn resize_to_one_by_one() {
        let p = spawn("cat", &[], 20, 4);
        p.send(Cmd::Activate);
        wait_frame(&p, |f| f.full).unwrap();
        p.send(Cmd::Resize(size(1, 1)));
        let f = wait_frame(&p, |f| f.full).unwrap();
        assert_eq!(f.rows.len(), 1);
        assert_eq!(f.rows[0].1.len(), 1);
    }

    #[test]
    fn pane_reports_exit() {
        let p = spawn("sh", &["-c", "exit 3"], 20, 4);
        assert_eq!(wait_exit(&p), Some(3));
    }

    #[test]
    fn exit_wakes_the_app_without_polling() {
        // Como la app: solo pregunta `exited()` cuando el `Waker` la despierta, y se rinde si
        // pasan 3 s sin que la despierten.
        let (tx, rx) = mpsc::channel();
        let waker: Waker = Arc::new(move || {
            let _ = tx.send(());
        });
        let p = Pane::spawn(config("sh", &["-c", "exit 3"], 20, 4), waker).unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        let mut code = None;
        while code.is_none()
            && rx
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .is_ok()
        {
            code = p.exited();
        }
        assert_eq!(code, Some(3));
    }

    #[test]
    fn pane_writes_input() {
        let p = spawn("cat", &[], 20, 4);
        p.send(Cmd::Activate);
        p.send(Cmd::Input(b"hola\r".to_vec()));
        assert!(wait_frame(&p, |f| row_text(f, 0).starts_with("hola")).is_some());
    }

    #[test]
    fn frames_coalesce_while_ui_does_not_draw() {
        // Más que QUEUE_CAP: si el hilo dejara de parsear con el canal lleno, el lector se
        // detendría, `cat` se quedaría bloqueado al escribir y el proceso nunca terminaría. El
        // `cat` final escribe en bloques; `head` hacia una terminal escribe línea por línea.
        let p = spawn("sh", &["-c", "yes | head -c 5000000 | cat"], 80, 24);
        p.send(Cmd::Activate);
        let mut code = None;
        assert!(
            eventually(Duration::from_secs(10), || {
                code = p.exited();
                code.is_some()
            }),
            "con el canal lleno el hilo sigue parseando"
        );
        assert_eq!(code, Some(0));
        // Lo que no cupo en el canal quedó junto en el hilo y llega al vaciarlo. (Contar lo que
        // hay en el canal no sirve: mientras se vacía, el hilo lo vuelve a llenar.)
        assert!(
            wait_frame(&p, |f| has_text(f, "y")).is_some(),
            "al vaciar el canal llega lo que se juntó"
        );
    }

    #[test]
    fn waker_fires_on_frame_and_event() {
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let waker: Waker = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let cfg = config("sh", &["-c", "printf '\\033]2;t\\007'; sleep 5"], 20, 4);
        let p = Pane::spawn(cfg, waker).unwrap();
        // Oculto no manda cuadros: lo que despierte aquí es el evento.
        let mut events = Vec::new();
        assert!(eventually(Duration::from_secs(2), || {
            events.extend(p.try_events());
            !events.is_empty()
        }));
        assert_eq!(events, vec![Event::Title("t".into())]);
        assert!(
            count.load(Ordering::SeqCst) > 0,
            "el evento despierta a la app"
        );

        count.store(0, Ordering::SeqCst);
        p.send(Cmd::Activate);
        assert!(wait_frame(&p, |f| f.full).is_some());
        assert!(
            count.load(Ordering::SeqCst) > 0,
            "el cuadro despierta a la app"
        );
    }

    #[test]
    fn pty_replies_reach_the_program() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let out = std::env::temp_dir().join(format!("tsuba-dsr-{}-{nanos}", std::process::id()));
        // `read -d` es de bash; en Debian `sh` es dash.
        let script = format!(
            r#"printf "\033[6n"; IFS= read -r -d R r; printf "%s" "${{r#*[}}" > '{}'"#,
            out.display()
        );
        let p = spawn("bash", &["-c", &script], 20, 4);
        let ok = eventually(Duration::from_secs(2), || {
            std::fs::read_to_string(&out).is_ok_and(|s| s == "1;1")
        });
        let got = std::fs::read_to_string(&out);
        let _ = std::fs::remove_file(&out);
        assert!(ok, "el programa leyó {got:?}");
        drop(p);
    }

    /// Junta los eventos hasta tener `n` (o 2 s) y luego un poco más, por si sobra alguno.
    fn collect_events(p: &Pane, n: usize) -> Vec<Event> {
        let mut events = Vec::new();
        eventually(Duration::from_secs(2), || {
            events.extend(p.try_events());
            events.len() >= n
        });
        std::thread::sleep(Duration::from_millis(50));
        events.extend(p.try_events());
        events
    }

    #[test]
    fn events_arrive_in_order() {
        // Los dos títulos en una sola escritura.
        let p = spawn("sh", &["-c", r"printf '\033]2;a\007\033]2;b\007'"], 20, 4);
        assert_eq!(
            collect_events(&p, 2),
            vec![Event::Title("a".into()), Event::Title("b".into())]
        );
    }

    #[test]
    fn events_from_separate_writes_keep_order() {
        let script =
            r"printf '\033]2;a\007'; sleep 0.1; printf '\007'; sleep 0.1; printf '\033]2;b\007'";
        let p = spawn("sh", &["-c", script], 20, 4);
        assert_eq!(
            collect_events(&p, 3),
            vec![
                Event::Title("a".into()),
                Event::Bell,
                Event::Title("b".into())
            ]
        );
    }

    /// Lo que manda Claude Code cuando espera un permiso, y detrás un título que llega siempre.
    const BLOCKED_THEN_TITLE: &str =
        r"printf '\033]7501;state=blocked:app=claude-code\007\033]2;fin\007'";

    /// Junta los eventos hasta el título `fin` (o 5 s: la copia de `como_agente` tarda en firmarse).
    fn events_until_the_title(p: &Pane) -> Vec<Event> {
        let mut events = Vec::new();
        eventually(Duration::from_secs(5), || {
            events.extend(p.try_events());
            events.contains(&Event::Title("fin".into()))
        });
        events
    }

    #[test]
    fn a_real_agent_in_front_tells_its_state() {
        let script = como_agente("claude", &format!("{BLOCKED_THEN_TITLE}; sleep 1"));
        let p = spawn("sh", &["-c", &script], 20, 4);
        let events = events_until_the_title(&p);
        assert!(
            matches!(
                &events[..],
                [
                    Event::ProgramStatus {
                        state: RunState::Blocked,
                        ..
                    },
                    Event::Title(_)
                ]
            ),
            "{events:?}"
        );
    }

    #[test]
    fn a_cat_cannot_pretend_to_be_claude() {
        let p = spawn(
            "sh",
            &["-c", &format!("{BLOCKED_THEN_TITLE}; sleep 1")],
            20,
            4,
        );
        assert_eq!(events_until_the_title(&p), vec![Event::Title("fin".into())]);
    }

    #[test]
    fn a_background_job_cannot_pretend_either() {
        // El trabajo de fondo sale de Claude, pero cuando escribe, en primer plano ya está `sleep`.
        let script = como_agente(
            "claude",
            &format!("(sleep 0.2; {BLOCKED_THEN_TITLE}) & exec sleep 2"),
        );
        let p = spawn("sh", &["-c", &script], 20, 4);
        assert_eq!(events_until_the_title(&p), vec![Event::Title("fin".into())]);
    }

    /// Cuánto tardó, desde `start`, el primer cuadro con `text`; `None` si no llegó antes de `limit`.
    fn first_frame_with(p: &Pane, text: &str, start: Instant, limit: Duration) -> Option<Duration> {
        let mut at = None;
        eventually(limit, || {
            if p.try_frame().is_some_and(|f| has_text(&f, text)) {
                at = Some(start.elapsed());
            }
            at.is_some()
        });
        at
    }

    #[test]
    fn render_hold_delays_frames() {
        let start = Instant::now();
        let p = spawn(
            "sh",
            &[
                "-c",
                r"printf '\033[?2026hX'; sleep 0.3; printf '\033[?2026l'",
            ],
            20,
            4,
        );
        p.send(Cmd::Activate);
        let at = first_frame_with(&p, "X", start, Duration::from_millis(600));
        let at = at.expect("el cuadro llega al soltar la salida sincronizada");
        assert!(
            at >= Duration::from_millis(250),
            "llegó a los {at:?}, retenido"
        );
    }

    #[test]
    fn render_hold_times_out() {
        let start = Instant::now();
        let p = spawn("sh", &["-c", r"printf '\033[?2026hX'; sleep 3"], 20, 4);
        p.send(Cmd::Activate);
        let at = first_frame_with(&p, "X", start, Duration::from_millis(1500));
        let at = at.expect("pasado 1 s se suelta aunque el programa no lo haga");
        assert!(
            at >= Duration::from_millis(900),
            "llegó a los {at:?}, antes del límite"
        );
    }

    #[test]
    fn drop_while_flooding_reaps_child() {
        // El hilo del panel guarda una copia del `Waker`: cuando la suelta, ya terminó, y él
        // solo termina después del lector.
        let waker: Waker = Arc::new(|| {});
        let p = Pane::spawn(config("yes", &[], 80, 24), waker.clone()).unwrap();
        p.send(Cmd::Activate);
        let pid = pid(&p);
        std::thread::sleep(Duration::from_millis(100));
        drop(p);
        let gone = eventually(Duration::from_secs(2), || {
            let r = unsafe { libc::kill(pid, 0) };
            r == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        });
        assert!(gone, "el proceso {pid} sigue vivo o es un zombi");
        assert!(
            eventually(Duration::from_secs(2), || Arc::strong_count(&waker) == 1),
            "el hilo del panel o el lector siguen vivos"
        );
    }

    #[test]
    fn drop_of_idle_shell_does_not_block() {
        // `Drop` corre en el hilo de la interfaz: cerrar una pestaña con su shell esperando
        // entrada no debe frenarla. Recoger al proceso queda para después, pero sí ocurre.
        let p = spawn("sh", &[], 80, 24);
        let pid = pid(&p);
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        drop(p);
        let took = start.elapsed();
        assert!(took < Duration::from_millis(20), "drop tardó {took:?}");
        let gone = eventually(Duration::from_secs(2), || {
            let r = unsafe { libc::kill(pid, 0) };
            r == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        });
        assert!(gone, "el proceso {pid} sigue vivo o es un zombi");
    }

    #[test]
    fn closing_a_hidden_pane_frees_it_even_if_a_child_keeps_the_terminal() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let file =
            std::env::temp_dir().join(format!("tsuba-huerfano-{}-{nanos}", std::process::id()));
        // El hijo ignora SIGHUP y lee la terminal (por el 3: sin control de trabajos, `&` le pone /dev/null en la
        // entrada); la shell se va con el `kill` de `Drop`. Solo un cuelgue del maestro lo despierta.
        let script = format!(
            r#"exec 3<&0; (trap '' HUP; exec cat <&3 >/dev/null 2>&1) & echo $! > '{}'; exec sleep 30"#,
            file.display()
        );
        let waker: Waker = Arc::new(|| {});
        let p = Pane::spawn(config("sh", &["-c", &script], 20, 4), waker.clone()).unwrap();
        let mut orphan = None;
        eventually(Duration::from_secs(2), || {
            orphan = std::fs::read_to_string(&file)
                .ok()
                .and_then(|s| s.trim().parse::<i32>().ok());
            orphan.is_some()
        });
        let _ = std::fs::remove_file(&file);
        let orphan = orphan.expect("el hijo no dijo su pid");
        drop(p);
        let freed = eventually(Duration::from_secs(2), || Arc::strong_count(&waker) == 1);
        let hung_up = eventually(Duration::from_secs(2), || {
            let r = unsafe { libc::kill(orphan, 0) };
            r == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        });
        if !hung_up {
            unsafe { libc::kill(orphan, libc::SIGKILL) };
        }
        assert!(freed, "el hilo del panel o el lector siguen vivos");
        assert!(
            hung_up,
            "el maestro sigue abierto: el hijo {orphan} no vio el cuelgue"
        );
    }

    #[test]
    fn hang_up_signals_without_waiting() {
        let p = spawn("sleep", &["30"], 20, 4);
        let start = Instant::now();
        hang_up(&p.child, &p.exit);
        let took = start.elapsed();
        assert!(took < Duration::from_millis(20), "hang_up tardó {took:?}");
        assert!(wait_exit(&p).is_some(), "el proceso no recibió SIGHUP");
    }

    #[test]
    fn paste_large_keeps_frames_flowing() {
        // `cat` en crudo y sin eco devuelve justo lo que recibe. (En modo canónico la disciplina
        // de línea tira lo que pasa de ~1 KiB sin salto de línea, con una campana por byte.) La
        // «R» dice que `stty` ya corrió.
        let p = spawn("sh", &["-c", "stty raw -echo; printf R; exec cat"], 80, 24);
        p.send(Cmd::Activate);
        wait_frame(&p, |f| has_text(f, "R")).expect("cat no arrancó");

        // Más que QUEUE_CAP: si el hilo escribiera al PTY él mismo, se quedaría bloqueado
        // escribiendo, `cat` al devolver, y el lector con la cola llena sin que nadie la vacíe.
        let start = Instant::now();
        p.send(Cmd::Paste {
            text: "a".repeat(2 * QUEUE_CAP),
            force: true,
        });
        // Llega detrás de todo lo pegado: cuando se ve, `cat` ya devolvió el texto completo.
        p.send(Cmd::Input(b"Z".to_vec()));

        let mut last = start;
        let mut worst = Duration::ZERO;
        let mut done = false;
        while start.elapsed() < Duration::from_secs(2) && !done {
            if let Some(f) = p.try_frame() {
                last = Instant::now();
                done = has_text(&f, "Z");
            }
            worst = worst.max(last.elapsed());
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            worst <= Duration::from_millis(100),
            "pasaron {worst:?} sin cuadros mientras cat devolvía el texto"
        );
        assert!(done, "cat no devolvió todo el texto en 2 s");
    }

    #[test]
    fn drop_during_paste_reaps_child() {
        // `sleep` no lee: el escritor se queda esperando con la entrada llena. Al soltar la
        // `Pane` la parada se cuelga y el escritor termina (`pty_io`); el proceso muere.
        let p = spawn("sleep", &["5"], 80, 24);
        let pid = pid(&p);
        p.send(Cmd::Paste {
            text: "a".repeat(2 * QUEUE_CAP),
            force: true,
        });
        std::thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        drop(p);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "drop tardó {:?}",
            start.elapsed()
        );
        let gone = eventually(Duration::from_secs(2), || {
            let r = unsafe { libc::kill(pid, 0) };
            r == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
        });
        assert!(gone, "el proceso {pid} sigue vivo o es un zombi");
    }

    #[test]
    fn paste_rejected_becomes_event() {
        let p = spawn("cat", &[], 20, 4);
        p.send(Cmd::Paste {
            text: "ls\n".into(),
            force: false,
        });
        assert_eq!(
            collect_events(&p, 1),
            vec![Event::PasteRejected("ls\n".into())]
        );
    }

    #[test]
    fn keys_reach_the_program_in_order() {
        use crate::input::{Key, KeyAction, KeyInput, Mods};
        let key = |key, text: Option<&str>| {
            Cmd::Key(KeyInput {
                key,
                mods: Mods::default(),
                action: KeyAction::Press,
                text: text.map(Into::into),
                unshifted: None,
            })
        };
        let p = spawn("cat", &[], 20, 4);
        p.send(Cmd::Activate);
        p.send(key(Key::H, Some("h")));
        p.send(Cmd::Input(b"o".to_vec()));
        p.send(Cmd::Paste {
            text: "la".into(),
            force: false,
        });
        p.send(Cmd::Focus(true)); // sin 1004 no manda nada
        p.send(key(Key::Enter, None));
        assert!(wait_frame(&p, |f| row_text(f, 0).starts_with("hola")).is_some());
    }

    #[test]
    fn busy_names_the_foreground_program() {
        let p = spawn("sh", &["-i"], 80, 24);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            p.busy(),
            None,
            "con la shell sola no hay nada en primer plano"
        );
        let fg = p.foreground().expect("la shell vive");
        p.send(Cmd::Input(b"sleep 5\r".to_vec()));
        assert!(
            eventually(Duration::from_secs(2), || p.busy().as_deref()
                == Some("sleep")),
            "busy() = {:?}",
            p.busy()
        );
        let sleep_5 = Some(vec!["sleep".to_owned(), "5".to_owned()]);
        assert_eq!(p.command(), sleep_5);
        // Lo mismo desde otro hilo, sin la `Pane`.
        let there = std::thread::spawn(move || (fg.busy(), fg.command()))
            .join()
            .unwrap();
        assert_eq!(there, (Some("sleep".to_owned()), sleep_5));
        // Ctrl+C: vuelve la shell.
        p.send(Cmd::Input(b"\x03".to_vec()));
        assert!(eventually(Duration::from_secs(2), || p.busy().is_none()));
        assert_eq!(p.command(), None);
    }

    #[test]
    fn process_cwd_follows_cd() {
        let mut cfg = config("sh", &["-i"], 80, 24);
        cfg.cwd = Some("/tmp".into());
        let p = Pane::spawn(cfg, Arc::new(|| {})).unwrap();
        let is = |dir: &str| {
            let want = std::fs::canonicalize(dir).unwrap();
            move |p: &Pane| {
                p.process_cwd().and_then(|d| d.canonicalize().ok()) == Some(want.clone())
            }
        };
        let tmp = is("/tmp");
        assert!(
            eventually(Duration::from_secs(2), || tmp(&p)),
            "{:?}",
            p.process_cwd()
        );
        p.send(Cmd::Input(b"cd /usr\r".to_vec()));
        let usr = is("/usr");
        assert!(
            eventually(Duration::from_secs(2), || usr(&p)),
            "{:?}",
            p.process_cwd()
        );
    }
}
