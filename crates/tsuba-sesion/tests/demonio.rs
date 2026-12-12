//! El demonio `tsuba-sesion` de verdad: el binario, con `XDG_STATE_HOME` en una carpeta propia de cada prueba.
//!
//! Esa carpeta va directo en `/tmp` con un nombre corto: la ruta de un socket Unix no puede pasar de ~104 bytes en
//! macOS, y la carpeta temporal de macOS (`/var/folders/…/T/`) ya se come la mitad.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use std::sync::Arc;

use tsuba_sesion::client::CONNECT_WITHIN;
use tsuba_sesion::{
    Bad, ConnectError, FromSession, PaneN, SESSION_VERSION, Session, Spawn, ToSession, Welcome,
    pid_path, read_msg, socket_path, state_dir, write_msg,
};
use tsuba_term::{GridSize, HUESO};

const BIN: &str = env!("CARGO_BIN_EXE_tsuba-sesion");
const LIMIT: Duration = Duration::from_secs(10);

/// Una carpeta de estado para una prueba. Al soltarse cuelga al demonio que haya quedado (por su pid) y borra la
/// carpeta, así una prueba que falla a la mitad no deja procesos.
struct Home {
    root: PathBuf,
    state: PathBuf,
    /// Los demonios que se vieron en el archivo del pid.
    daemons: Vec<i32>,
}

impl Home {
    fn new() -> Home {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let root = PathBuf::from(format!("/tmp/tsd-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // El binario de las pruebas se compila con el mismo perfil que ellas.
        let state = state_dir(Some(root.as_os_str()), None, cfg!(debug_assertions));
        Home {
            root,
            state,
            daemons: Vec::new(),
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(BIN);
        cmd.env("XDG_STATE_HOME", &self.root);
        cmd
    }

    /// Lanza `tsuba-sesion` y espera a que el que se lanzó salga (el demonio se queda).
    fn launch(&mut self) -> ExitStatus {
        let status = self.command().status().unwrap();
        if let Some(pid) = self.daemon() {
            self.daemons.push(pid);
        }
        status
    }

    fn socket(&self) -> PathBuf {
        socket_path(&self.state)
    }

    fn pid_file(&self) -> PathBuf {
        pid_path(&self.state)
    }

    /// El pid que dice el archivo.
    fn daemon(&self) -> Option<i32> {
        std::fs::read_to_string(self.pid_file())
            .ok()?
            .trim()
            .parse()
            .ok()
    }

    fn connect(&self) -> (App, FromSession) {
        let stream = UnixStream::connect(self.socket()).unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        let app = App { stream };
        app.send(ToSession::Hello {
            version: SESSION_VERSION,
        });
        let first = app.recv();
        (app, first)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for &pid in &self.daemons {
            if gone(pid) {
                continue;
            }
            unsafe { libc::kill(pid, libc::SIGTERM) };
            let end = Instant::now() + LIMIT;
            while !gone(pid) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            if !gone(pid) {
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Una app de prueba: escribe y lee el socket en el mismo hilo, con plazo.
struct App {
    stream: UnixStream,
}

impl App {
    fn send(&self, m: ToSession) {
        write_msg(&mut &self.stream, &m).unwrap();
    }

    fn recv(&self) -> FromSession {
        read_msg(&mut &self.stream).unwrap_or_else(|e| panic!("no llegó nada: {e:?}"))
    }

    /// El primer mensaje que cumple `ok`, saltándose los demás.
    fn wait(&self, mut ok: impl FnMut(&FromSession) -> bool) -> FromSession {
        loop {
            let m = self.recv();
            if ok(&m) {
                return m;
            }
        }
    }

    /// Un panel con `sh -c script`.
    fn spawn(&self, pane: PaneN, script: &str) {
        self.spawn_in(pane, None, script);
    }

    /// Un panel con `sh -c script` en la carpeta `cwd`.
    fn spawn_in(&self, pane: PaneN, cwd: Option<PathBuf>, script: &str) {
        self.send(ToSession::Spawn(Spawn {
            pane,
            size: GridSize {
                cols: 40,
                rows: 6,
                cell_w: 9,
                cell_h: 18,
            },
            palette: HUESO,
            cwd,
            program: Some(("sh".into(), vec!["-c".into(), script.into()])),
            env: Vec::new(),
        }));
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

fn gone(pid: i32) -> bool {
    let r = unsafe { libc::kill(pid, 0) };
    r == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// Espera hasta que `ok` se cumpla, con un plazo.
fn until(what: &str, limit: Duration, mut ok: impl FnMut() -> bool) {
    let end = Instant::now() + limit;
    while !ok() {
        assert!(Instant::now() < end, "nunca pasó: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn it_starts_once() {
    let mut h = Home::new();
    assert!(h.launch().success());
    let pid = h.daemon().expect("escribió su pid");
    assert!(!gone(pid));
    assert_eq!(mode(&h.state), 0o700);
    assert_eq!(mode(&h.socket()), 0o600);
    // El segundo ve que ya hay uno y sale sin tocar nada.
    assert!(h.launch().success(), "el segundo sale 0");
    assert_eq!(
        std::fs::read_to_string(h.pid_file()).unwrap(),
        format!("{pid}\n")
    );
    let (_app, first) = h.connect();
    assert!(
        matches!(&first, FromSession::Welcome(w) if w.sesion_pid == pid as u32),
        "{first:?}"
    );
}

#[test]
fn a_second_client_is_refused() {
    let mut h = Home::new();
    assert!(h.launch().success());
    let (a, first) = h.connect();
    assert!(matches!(first, FromSession::Welcome(_)), "{first:?}");
    let (b, busy) = h.connect();
    assert_eq!(
        busy,
        FromSession::Busy {
            reason: "Tsuba ya está abierta".into()
        }
    );
    match read_msg::<FromSession>(&mut &b.stream) {
        Err(Bad::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {}
        other => panic!("tenía que cerrar: {other:?}"),
    }
    // A sigue.
    a.spawn(1, "exit 7");
    let exit = a.wait(|m| matches!(m, FromSession::Exited { .. }));
    assert_eq!(
        exit,
        FromSession::Exited {
            pane: 1,
            code: Some(7)
        }
    );
}

#[test]
fn it_ends_when_nothing_is_left() {
    let mut h = Home::new();
    let start = Instant::now();
    assert!(h.launch().success());
    let pid = h.daemon().unwrap();
    let (app, _) = h.connect();
    app.spawn(1, "true");
    app.wait(|m| matches!(m, FromSession::Exited { pane: 1, .. }));
    // La app cierra el panel que salió y se va.
    app.send(ToSession::Close { pane: 1 });
    app.send(ToSession::Detach);
    until("el demonio terminó", LIMIT, || gone(pid));
    // Terminó porque la app vino y se fue, no por los 10 s que espera a la primera.
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "tardó {:?}",
        start.elapsed()
    );
    assert!(!h.socket().exists(), "borró el socket");
    assert!(!h.pid_file().exists(), "borró el pid");
}

#[test]
fn two_launched_at_once_make_one() {
    let mut h = Home::new();
    let mut first = h.command().spawn().unwrap();
    let mut second = h.command().spawn().unwrap();
    assert!(first.wait().unwrap().success(), "el primero sale 0");
    assert!(second.wait().unwrap().success(), "el segundo sale 0");
    let pid = h.daemon().expect("escribió su pid");
    h.daemons.push(pid);
    // Cada demonio que llega a escuchar lo anota antes de que su lanzador salga.
    let log = std::fs::read_to_string(h.state.join("sesion.log")).unwrap();
    assert_eq!(log.matches("escucha en").count(), 1, "{log}");
    let (_app, first) = h.connect();
    assert!(
        matches!(&first, FromSession::Welcome(w) if w.sesion_pid == pid as u32),
        "{first:?}"
    );
}

#[test]
fn nobody_comes_and_it_ends() {
    let mut h = Home::new();
    let start = Instant::now();
    assert!(h.launch().success());
    let pid = h.daemon().unwrap();
    // Un vistazo sin saludar (lo que hace un segundo `tsuba-sesion`) no cuenta como app.
    drop(UnixStream::connect(h.socket()).unwrap());
    until("el demonio terminó", LIMIT * 2, || gone(pid));
    assert!(
        start.elapsed() >= Duration::from_secs(10),
        "esperó a la primera app"
    );
    assert!(!h.socket().exists());
    assert!(!h.pid_file().exists());
}

#[test]
fn sigterm_closes_everything() {
    let mut h = Home::new();
    assert!(h.launch().success());
    let pid = h.daemon().unwrap();
    let (app, _) = h.connect();
    let mut children = Vec::new();
    for pane in [1, 2] {
        let file = h.file(&format!("p{pane}"));
        app.spawn(
            pane,
            &format!(
                r#"echo $$ > "{}.tmp"; mv "{0}.tmp" "{0}"; exec sleep 30"#,
                file.display()
            ),
        );
        until("el panel dijo su pid", LIMIT, || file.exists());
        children.push(
            std::fs::read_to_string(&file)
                .unwrap()
                .trim()
                .parse::<i32>()
                .unwrap(),
        );
    }
    assert!(children.iter().all(|&c| !gone(c)));
    unsafe { libc::kill(pid, libc::SIGTERM) };
    until("el demonio terminó", LIMIT, || gone(pid));
    until("los paneles terminaron", LIMIT, || {
        children.iter().all(|&c| gone(c))
    });
    assert!(!h.socket().exists());
    assert!(!h.pid_file().exists());
}

#[test]
fn a_stale_socket_is_replaced() {
    let mut h = Home::new();
    std::fs::create_dir_all(&h.state).unwrap();
    // Un socket sin nadie detrás y un pid viejo. Otra prueba que lanza un proceso justo ahora se lleva una copia del
    // socket hasta su `exec`; mientras, alguien contesta.
    drop(UnixListener::bind(h.socket()).unwrap());
    until("nadie contesta", LIMIT, || {
        UnixStream::connect(h.socket()).is_err()
    });
    std::fs::File::create(h.pid_file())
        .unwrap()
        .write_all(b"1\n")
        .unwrap();
    assert!(h.launch().success());
    let pid = h.daemon().unwrap();
    assert_ne!(pid, 1);
    let (_app, first) = h.connect();
    assert!(
        matches!(&first, FromSession::Welcome(w) if w.sesion_pid == pid as u32),
        "{first:?}"
    );
}

#[test]
fn it_leaves_the_folder_it_was_launched_from() {
    let mut h = Home::new();
    let (launched, home) = (h.file("lanzado"), h.file("casa"));
    std::fs::create_dir_all(&launched).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let status = h
        .command()
        .current_dir(&launched)
        .env("HOME", &home)
        .status()
        .unwrap();
    assert!(status.success());
    h.daemons.push(h.daemon().unwrap());
    let (app, _) = h.connect();
    // Dice su carpeta en un archivo, entero o nada.
    let pwd = |name: &str| {
        let file = h.file(name);
        format!(
            r#"pwd > "{0}.tmp"; mv "{0}.tmp" "{0}"; exec cat"#,
            file.display()
        )
    };
    let read = |name: &str| {
        let file = h.file(name);
        until("el panel dijo su carpeta", LIMIT, || file.exists());
        let said = std::fs::read_to_string(&file).unwrap();
        std::fs::canonicalize(said.trim()).unwrap()
    };
    // Sin carpeta, un panel nace en la de inicio de la persona.
    app.spawn_in(1, None, &pwd("sin"));
    assert_eq!(read("sin"), std::fs::canonicalize(&home).unwrap());
    // Una carpeta relativa es relativa a la del demonio, que ya no es la de quien lo lanzó.
    app.spawn_in(2, Some(".".into()), &pwd("punto"));
    assert_eq!(read("punto"), PathBuf::from("/"));
}

#[test]
fn in_the_foreground_it_does_not_fork() {
    let mut h = Home::new();
    let mut child = h
        .command()
        .arg("--primer-plano")
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id() as i32;
    h.daemons.push(pid);
    until("escribió su pid", LIMIT, || h.daemon() == Some(pid));
    let (app, first) = h.connect();
    assert!(matches!(first, FromSession::Welcome(_)), "{first:?}");
    drop(app);
    unsafe { libc::kill(pid, libc::SIGINT) };
    let end = Instant::now() + LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= end {
            let _ = child.kill();
            panic!("no terminó con SIGINT");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success());
    assert!(!h.socket().exists());
    assert!(!h.pid_file().exists());
}

#[test]
fn it_uses_the_folder_it_is_given() {
    // Ruling R38: con `--estado`, esa carpeta y no la que calcularía su build (aquí `<XDG>/tsuba-dev`).
    let mut h = Home::new();
    let default = h.state.clone();
    h.state = h.file("otra");
    let status = h.command().arg("--estado").arg(&h.state).status().unwrap();
    assert!(status.success());
    let pid = h
        .daemon()
        .expect("escribió su pid en la carpeta que se le dio");
    h.daemons.push(pid);
    assert_eq!(mode(&h.state), 0o700);
    assert_eq!(mode(&h.socket()), 0o600);
    assert!(h.state.join("sesion.log").exists());
    assert!(!default.exists(), "no tocó la carpeta de su build");
    let (_app, first) = h.connect();
    assert!(
        matches!(&first, FromSession::Welcome(w) if w.sesion_pid == pid as u32),
        "{first:?}"
    );
}

#[test]
fn in_the_foreground_it_also_takes_a_folder() {
    let mut h = Home::new();
    let default = h.state.clone();
    h.state = h.file("otra");
    let mut child = h
        .command()
        .arg("--estado")
        .arg(&h.state)
        .arg("--primer-plano")
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id() as i32;
    h.daemons.push(pid);
    until("escribió su pid", LIMIT, || h.daemon() == Some(pid));
    assert!(h.socket().exists());
    assert!(!default.exists(), "no tocó la carpeta de su build");
    unsafe { libc::kill(pid, libc::SIGTERM) };
    let end = Instant::now() + LIMIT;
    while child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end, "no terminó con SIGTERM");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!h.socket().exists());
}

#[test]
fn an_unknown_argument_is_refused() {
    let h = Home::new();
    for args in [&["--otro"][..], &["--estado"][..]] {
        let status = h
            .command()
            .args(args)
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(2), "{args:?}");
    }
    assert!(!h.state.exists(), "no arrancó");
}

#[test]
fn debug_builds_use_their_own_dir() {
    let xdg = Some(OsStr::new("/x/estado"));
    let home = Some(OsStr::new("/home/ana"));
    assert_eq!(
        state_dir(xdg, home, true),
        PathBuf::from("/x/estado/tsuba-dev")
    );
    assert_eq!(
        state_dir(xdg, home, false),
        PathBuf::from("/x/estado/tsuba")
    );
    // Un XDG relativo se ignora.
    assert_eq!(
        state_dir(Some(OsStr::new("estado")), home, false),
        PathBuf::from("/home/ana/.local/state/tsuba")
    );
    assert_eq!(
        state_dir(None, home, true),
        PathBuf::from("/home/ana/.local/state/tsuba-dev")
    );
    let state = Path::new("/e");
    assert_eq!(socket_path(state), PathBuf::from("/e/sesion-v2.sock"));
    assert_eq!(pid_path(state), PathBuf::from("/e/sesion-v2.pid"));
}

/// Un `tsuba-sesion` que la app puede lanzar: un guion que corre el de verdad con el `XDG_STATE_HOME` de la prueba.
fn launcher(h: &Home) -> PathBuf {
    let script = h.file("lanzar");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nXDG_STATE_HOME='{}' exec '{BIN}' \"$@\"\n",
            h.root.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[test]
fn the_app_launches_it_and_connects() {
    let mut h = Home::new();
    let bin = launcher(&h);
    // Nadie escucha: `connect` lo lanza y se conecta al que arrancó, dentro de su plazo.
    let at = Instant::now();
    let (session, welcome) = Session::connect(&h.state, &bin, Arc::new(|| {}))
        .unwrap_or_else(|e| panic!("no se conectó: {e}"));
    assert!(at.elapsed() < CONNECT_WITHIN);
    let pid = h.daemon().expect("escribió su pid");
    h.daemons.push(pid);
    assert_eq!(welcome.sesion_pid, pid as u32);
    assert!(welcome.panes.is_empty());
    // Ya hay uno: otra app recibe `Busy` sin lanzar otro.
    let busy = Session::connect(&h.state, &bin, Arc::new(|| {}));
    assert!(
        matches!(&busy, Err(ConnectError::Busy(r)) if r == "Tsuba ya está abierta"),
        "{:?}",
        busy.err()
    );
    assert_eq!(h.daemon(), Some(pid));
    // Un panel corre en el demonio.
    let pane = session.spawn(Spawn {
        pane: 1,
        size: GridSize {
            cols: 40,
            rows: 6,
            cell_w: 9,
            cell_h: 18,
        },
        palette: HUESO,
        cwd: None,
        program: Some(("sh".into(), vec!["-c".into(), "exit 4".into()])),
        env: Vec::new(),
    });
    until("el panel salió", LIMIT, || pane.exited().is_some());
    assert_eq!(pane.exited(), Some(4));
    // La app lo cierra y se va: el demonio, sin paneles ni app, termina.
    pane.close();
    session.detach();
    until("el demonio terminó", LIMIT, || gone(pid));
}

#[test]
fn the_app_tells_it_which_folder() {
    // Ruling R38: un `tsuba-sesion` de otra build (aquí, el lanzador calcula `<XDG>/tsuba-dev`) usa la carpeta de la
    // app que lo lanza, no la suya.
    let mut h = Home::new();
    let bin = launcher(&h);
    let default = h.state.clone();
    h.state = h.file("de-la-app");
    let result = Session::connect(&h.state, &bin, Arc::new(|| {}));
    // Si se fue a la suya, que no quede corriendo.
    for file in [h.pid_file(), pid_path(&default)] {
        if let Some(pid) = std::fs::read_to_string(file)
            .ok()
            .and_then(|s| s.trim().parse().ok())
        {
            h.daemons.push(pid);
        }
    }
    let (_session, welcome) = result.unwrap_or_else(|e| panic!("no se conectó: {e}"));
    assert_eq!(h.daemon(), Some(welcome.sesion_pid as i32));
    assert!(!default.exists(), "no tocó la carpeta de su build");
}

/// Saluda con la versión `version` hasta que contesta un `Welcome`: una app que se fue con `Detach` se suelta en el
/// hilo de su conexión, y hasta entonces el demonio contesta `Busy`.
fn welcome_for(h: &Home, version: u32) -> Welcome {
    let mut got = None;
    until("contestó un Welcome", LIMIT, || {
        let stream = UnixStream::connect(h.socket()).unwrap();
        stream.set_read_timeout(Some(LIMIT)).unwrap();
        write_msg(&mut &stream, &ToSession::Hello { version }).unwrap();
        if let Ok(FromSession::Welcome(w)) = read_msg::<FromSession>(&mut &stream) {
            got = Some(w);
        }
        got.is_some()
    });
    got.unwrap()
}

/// Un demonio con un panel que salió y la app no cerró, y quizá otro vivo; la app ya se fue.
fn left_with_an_exit(h: &mut Home, live: bool) -> i32 {
    assert!(h.launch().success());
    let pid = h.daemon().unwrap();
    let (app, _) = h.connect();
    app.spawn(1, "exit 3");
    app.wait(|m| matches!(m, FromSession::Exited { pane: 1, .. }));
    if live {
        app.spawn(2, "exec cat");
    }
    app.send(ToSession::Detach);
    pid
}

#[test]
fn another_version_is_told_only_the_live_terminals() {
    // Ruling R40: a una app de otra versión, solo los paneles vivos.
    let mut h = Home::new();
    let pid = left_with_an_exit(&mut h, true);
    let panes: Vec<PaneN> = welcome_for(&h, SESSION_VERSION + 1)
        .panes
        .iter()
        .map(|p| p.pane)
        .collect();
    assert_eq!(panes, vec![2], "el que salió no cuenta");
    // Con uno vivo sigue, y a su versión le dice los dos.
    assert_eq!(welcome_for(&h, SESSION_VERSION).panes.len(), 2);
    assert!(!gone(pid));
}

#[test]
fn without_live_terminals_another_version_ends_it() {
    // Ruling R40: sin paneles vivos ni app, el `Welcome` a otra versión es lo último que hace.
    let mut h = Home::new();
    let pid = left_with_an_exit(&mut h, false);
    assert!(welcome_for(&h, SESSION_VERSION + 1).panes.is_empty());
    until("el demonio terminó", LIMIT, || gone(pid));
    assert!(!h.socket().exists());
    assert!(!h.pid_file().exists());
}
