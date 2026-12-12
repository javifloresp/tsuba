//! `tsuba-sesion`: el demonio dueño de las terminales de Tsuba. Atiende a la app por un socket Unix en la carpeta de
//! estado y termina solo cuando ya no le quedan paneles ni app. Su ciclo de vida lo explica `docs/sesiones.md`.
//!
//! Sin `--primer-plano` se desprende de quien lo lanzó: el proceso que se lanzó sale con 0 en cuanto el demonio ya
//! escucha (o si ya había uno), así quien lo lanza puede esperarlo y conectarse. Con `--primer-plano` no se desprende ni
//! termina solo, para un servicio de systemd (`contrib/tsuba-sesion.service`). Con `--estado <carpeta>` usa esa
//! carpeta de estado en lugar de calcularla: la app siempre lo lanza así.

use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, IntoRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

use tsuba_sesion::{Server, pid_path, socket_path, state_dir};

/// Lo que se espera a la primera app antes de poder terminar por falta de paneles (Ruling R5).
const FIRST_CLIENT_WITHIN: Duration = Duration::from_secs(10);
/// Cada cuánto se revisa si ya no queda nada.
const IDLE_EVERY: Duration = Duration::from_millis(250);
/// Lo que se espera a que los programas de los paneles terminen al recibir una señal.
const HANG_UP_WITHIN: Duration = Duration::from_secs(2);
/// Lo que el proceso que se lanzó espera a que el demonio escuche.
const READY_WITHIN: Duration = Duration::from_secs(10);

/// El extremo del self-pipe donde escriben los manejadores de `SIGTERM` y `SIGINT`.
static SIGNALS: AtomicI32 = AtomicI32::new(-1);

fn main() {
    let (foreground, given) = args();
    // La app dice su carpeta (Ruling R38): un `tsuba-sesion` de otra build que la app encontró en `PATH` usa la de la
    // app y no la suya. Sin `--estado` (systemd, a mano), la de su build.
    let state = given.unwrap_or_else(|| {
        state_dir(
            std::env::var_os("XDG_STATE_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
            cfg!(debug_assertions),
        )
    });
    // Sin `HOME` la carpeta sale relativa, y al desprenderse el demonio se va a «/».
    let state = std::path::absolute(&state).unwrap_or(state);
    if let Err(e) = make_dir(&state) {
        fail(&format!("no se pudo crear {}: {e}", state.display()));
    }
    let socket = socket_path(&state);
    let pid = pid_path(&state);
    // Ya hay uno escuchando.
    if UnixStream::connect(&socket).is_ok() {
        return;
    }
    // El candado del pid: dos `tsuba-sesion` lanzados a la vez no se pisan el socket.
    let mut lock = match lock(&pid) {
        Ok(Some(lock)) => lock,
        // Otro está arrancando (o terminando): quien lo lanzó vuelve a intentar conectarse.
        Ok(None) => return,
        Err(e) => fail(&format!("no se pudo tomar {}: {e}", pid.display())),
    };
    // Todavía sin hilos: `fork` es seguro aquí.
    let ready = if foreground {
        None
    } else {
        Some(detach(&state))
    };
    let signals = match catch_signals() {
        Ok(signals) => signals,
        Err(e) => fail(&format!("no se pudieron atrapar las señales: {e}")),
    };
    let listener = match listen(&socket) {
        Ok(listener) => listener,
        Err(e) => fail(&format!("no se pudo escuchar en {}: {e}", socket.display())),
    };
    if let Err(e) = write_pid(&mut lock) {
        let _ = std::fs::remove_file(&socket);
        fail(&format!("no se pudo escribir {}: {e}", pid.display()));
    }
    eprintln!(
        "tsuba-sesion {}: escucha en {}",
        std::process::id(),
        socket.display()
    );
    if let Some(mut ready) = ready {
        let _ = ready.write_all(&[1]);
    }

    let server = if foreground {
        Server::in_foreground()
    } else {
        Server::new()
    };
    let accepting = server.clone();
    std::thread::Builder::new()
        .name("tsuba-sesion-socket".into())
        .spawn(move || accept(&listener, &accepting))
        .unwrap_or_else(|e| fail(&format!("no se pudo arrancar el hilo del socket: {e}")));

    let started = Instant::now();
    let why = loop {
        let mut byte = [0];
        match (&signals).read(&mut byte) {
            Ok(1) => {
                server.shut_down(HANG_UP_WITHIN);
                break "una señal";
            }
            // Se acabó el plazo de lectura (o la interrumpió una señal, que ya está en el pipe).
            _ => {
                if !foreground && server.close_if_idle(started.elapsed() >= FIRST_CLIENT_WITHIN) {
                    break "ya no quedan paneles";
                }
            }
        }
    };
    // Primero el socket: quien llegue ahora ya no lo encuentra y lanza otro `tsuba-sesion`.
    let _ = std::fs::remove_file(&socket);
    let _ = std::fs::remove_file(&pid);
    eprintln!("tsuba-sesion {}: termina por {why}", std::process::id());
    // Al salir se suelta el candado.
    exit(0);
}

/// `--primer-plano` y `--estado <carpeta>`, en cualquier orden. Otra cosa sale con 2.
fn args() -> (bool, Option<PathBuf>) {
    let usage = "solo `--primer-plano` y `--estado <carpeta>`";
    let (mut foreground, mut state) = (false, None);
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--primer-plano") => foreground = true,
            Some("--estado") => match args.next() {
                Some(dir) if !dir.is_empty() => state = Some(PathBuf::from(dir)),
                _ => {
                    eprintln!("tsuba-sesion: `--estado` va con una carpeta");
                    exit(2);
                }
            },
            _ => {
                eprintln!("tsuba-sesion: no conozco «{}»; {usage}", arg.display());
                exit(2);
            }
        }
    }
    (foreground, state)
}

fn fail(why: &str) -> ! {
    eprintln!("tsuba-sesion: {why}");
    exit(1);
}

/// La carpeta de estado, 0700 aunque ya existiera.
fn make_dir(state: &Path) -> io::Result<()> {
    std::fs::create_dir_all(state)?;
    std::fs::set_permissions(state, Permissions::from_mode(0o700))
}

/// Abre el archivo del pid y le pone un candado exclusivo que dura lo que dura el proceso. `None` si otro
/// `tsuba-sesion` lo tiene.
fn lock(path: &Path) -> io::Result<Option<File>> {
    loop {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let e = io::Error::last_os_error();
            if e.kind() == io::ErrorKind::WouldBlock {
                return Ok(None);
            }
            return Err(e);
        }
        // Quien lo tenía pudo borrarlo al terminar entre que se abrió y se tomó: ese ya no es el archivo del pid.
        let held = file.metadata()?;
        match std::fs::metadata(path) {
            Ok(now) if (now.dev(), now.ino()) == (held.dev(), held.ino()) => return Ok(Some(file)),
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
}

/// Se desprende de quien lo lanzó: `fork`, y el hijo sigue en una sesión propia (`setsid`) en «/», así no ocupa la
/// carpeta de quien lo lanzó, con stdin y stdout a `/dev/null` y stderr a `sesion.log`. El padre espera a que el hijo
/// escuche y sale con 0, o con 1 si el hijo no llegó a escuchar. Devuelve, en el hijo, por dónde avisar que ya
/// escucha.
fn detach(state: &Path) -> UnixStream {
    let (mut parent, child) =
        UnixStream::pair().unwrap_or_else(|e| fail(&format!("no se pudo crear el aviso: {e}")));
    match unsafe { libc::fork() } {
        -1 => fail(&format!("fork: {}", io::Error::last_os_error())),
        0 => {
            drop(parent);
            unsafe { libc::setsid() };
            if let Err(e) = redirect(&state.join("sesion.log")) {
                fail(&format!("no se pudo abrir el registro: {e}"));
            }
            // Un panel sin carpeta nace igual en la de inicio de la persona (la de `HOME`, la que usa el PTY).
            if unsafe { libc::chdir(c"/".as_ptr()) } != 0 {
                fail(&format!("chdir: {}", io::Error::last_os_error()));
            }
            child
        }
        _ => {
            drop(child);
            let _ = parent.set_read_timeout(Some(READY_WITHIN));
            let mut byte = [0];
            if parent.read(&mut byte).is_ok_and(|n| n == 1) {
                exit(0);
            }
            fail(&format!(
                "no arrancó; lo que pasó está en {}",
                state.join("sesion.log").display()
            ));
        }
    }
}

/// stdin y stdout a `/dev/null`; stderr, al final de `log`.
fn redirect(log: &Path) -> io::Result<()> {
    let null = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/null")?;
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(log)?;
    for (from, to) in [(&null, 0), (&null, 1), (&log, 2)] {
        if unsafe { libc::dup2(from.as_raw_fd(), to) } == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// `SIGTERM` y `SIGINT` escriben un byte en un self-pipe; el hilo principal lo lee con plazo, así también revisa cada
/// `IDLE_EVERY` si ya no queda nada.
fn catch_signals() -> io::Result<UnixStream> {
    let (read, write) = UnixStream::pair()?;
    write.set_nonblocking(true)?;
    read.set_read_timeout(Some(IDLE_EVERY))?;
    SIGNALS.store(write.into_raw_fd(), Ordering::SeqCst);
    for signal in [libc::SIGTERM, libc::SIGINT] {
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        if unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(read)
}

/// Solo `write`, que se puede llamar desde un manejador de señal. `write` puede cambiar `errno`, que el código
/// interrumpido quizá estaba por leer: se guarda y se repone.
extern "C" fn on_signal(_: libc::c_int) {
    let saved = unsafe { *errno() };
    let fd = SIGNALS.load(Ordering::SeqCst);
    let byte = 1u8;
    unsafe { libc::write(fd, (&raw const byte).cast(), 1) };
    unsafe { *errno() = saved };
}

/// El `errno` de este hilo.
#[cfg(target_os = "macos")]
fn errno() -> *mut libc::c_int {
    unsafe { libc::__error() }
}

#[cfg(not(target_os = "macos"))]
fn errno() -> *mut libc::c_int {
    unsafe { libc::__errno_location() }
}

/// Escucha en `socket`, 0600. Con el candado tomado, un socket que ya estaba no es de nadie: nadie contestó al
/// conectarse y ningún otro `tsuba-sesion` de esta versión corre.
fn listen(socket: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(socket) {
        Ok(()) => eprintln!("tsuba-sesion: se borró un socket sin nadie detrás"),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(socket)?;
    std::fs::set_permissions(socket, Permissions::from_mode(0o600))?;
    Ok(listener)
}

fn write_pid(lock: &mut File) -> io::Result<()> {
    lock.set_len(0)?;
    writeln!(lock, "{}", std::process::id())
}

/// Cada conexión, en su hilo: el servidor decide si es la app o recibe `Busy`.
fn accept(listener: &UnixListener, server: &Server) {
    for conn in listener.incoming() {
        let conn = match conn {
            Ok(conn) => conn,
            Err(e) => {
                eprintln!("tsuba-sesion: accept: {e}");
                continue;
            }
        };
        let server = server.clone();
        let spawned = std::thread::Builder::new()
            .name("tsuba-sesion-app".into())
            .spawn(move || {
                if let Err(e) = server.serve(conn) {
                    eprintln!("tsuba-sesion: una conexión terminó mal: {e}");
                }
            });
        if let Err(e) = spawned {
            eprintln!("tsuba-sesion: no se pudo atender una conexión: {e}");
        }
    }
}
