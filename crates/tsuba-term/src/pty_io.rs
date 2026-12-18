//! Los dos hilos que tocan el maestro del PTY: el lector, que le pasa al hilo del panel lo que escribe el programa, y
//! el escritor, que le escribe al programa lo que va hacia él (`ToPty`).
//!
//! Los dos esperan con `poll` al maestro, sin bloqueo, y a la parada: el extremo de lectura de un pipe cuyo extremo de
//! escritura tiene la `Pane`. Al soltarse la `Pane` el pipe se cuelga y el lector termina aunque el programa no escriba
//! nada; el escritor, si estaba esperando a que el programa lea, también. Sin el lector ni la `Pane` termina el hilo
//! del panel con su copia del maestro, y al cerrarse su canal, el escritor que no esperaba nada. Así un proceso que
//! se quedó con la terminal (`cmd & disown`, uno que ignora SIGHUP) no deja vivos hilos, descriptores ni el `Vt`, y
//! recibe el cuelgue como en cualquier terminal. (macOS ya lo hace solo al morir la shell: revoca la terminal. Linux
//! no.)

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};

use crate::worker::{ToPty, ToWorker};

/// Bytes que el lector puede adelantar al parser antes de esperar. Así un flujo sin fin no llena
/// la memoria: el proceso se bloquea al escribir, como en cualquier terminal. Las órdenes de la
/// app van en la misma cola, detrás de estos bytes: con 2 MiB un `Activate` espera unos 8 ms en
/// un panel con carga.
pub(crate) const QUEUE_CAP: usize = 2 * 1024 * 1024;

/// Cómo terminó el lector.
#[derive(Debug, PartialEq)]
pub(crate) enum ReadEnd {
    /// El programa cerró la terminal: hay que recogerlo y mandar `ToWorker::Eof`.
    Eof,
    /// Se fue la `Pane` o el hilo del panel: nadie espera nada.
    Stopped,
    /// Falló `poll`: no se puede seguir leyendo. El panel se da por salido con código desconocido, sin recogerlo.
    Failed,
}

/// Una copia de `fd` con CLOEXEC, para que ningún proceso que lance la app la herede.
pub(crate) fn dup_cloexec(fd: RawFd) -> io::Result<OwnedFd> {
    let dup = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    if dup < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fcntl` acaba de abrirlo y nadie más lo tiene.
    Ok(unsafe { OwnedFd::from_raw_fd(dup) })
}

/// Pone `fd` sin bloqueo. Vale para todas sus copias: comparten la descripción.
pub(crate) fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Lee de `fd` (el maestro, sin bloqueo) y se lo pasa al hilo del panel por `tx` hasta que el programa cierra la
/// terminal o la parada se cuelga. Con `QUEUE_CAP` bytes sin parsear, espera.
pub(crate) fn pty_reader(
    fd: OwnedFd,
    stop: OwnedFd,
    tx: &Sender<ToWorker>,
    queued: Arc<AtomicUsize>,
    output: Arc<AtomicU64>,
) -> ReadEnd {
    let mut file = File::from(fd);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        // Si el parser va atrás, espera. Si la `Pane` y el hilo ya no están, nadie va a vaciar la cola.
        while queued.load(Ordering::Relaxed) >= QUEUE_CAP {
            if Arc::strong_count(&queued) == 1 {
                return ReadEnd::Stopped;
            }
            match wait(None, 0, &stop, 1) {
                Ok(Woke::Stop) => return ReadEnd::Stopped,
                Ok(_) => {}
                Err(_) => return ReadEnd::Failed,
            }
        }
        match wait(Some(&file), libc::POLLIN, &stop, -1) {
            Ok(Woke::Stop) => return ReadEnd::Stopped,
            Ok(_) => {}
            Err(_) => return ReadEnd::Failed,
        }
        match file.read(&mut buf) {
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) => {}
            Ok(0) | Err(_) => return ReadEnd::Eof,
            Ok(n) => {
                queued.fetch_add(n, Ordering::Relaxed);
                output.fetch_add(n as u64, Ordering::Relaxed);
                if tx.send(ToWorker::Bytes(buf[..n].to_vec())).is_err() {
                    return ReadEnd::Stopped;
                }
            }
        }
    }
}

/// Escribe en `fd` (el maestro, sin bloqueo), en orden, lo que llega por `rx`. Termina cuando se cierra el canal (se
/// fue el hilo del panel), falla una escritura (el proceso cerró la terminal) o la parada se cuelga, aunque el
/// programa no lea.
pub(crate) fn pty_writer(
    rx: Receiver<ToPty>,
    fd: OwnedFd,
    stop: OwnedFd,
    replies: Arc<AtomicUsize>,
) {
    let mut file = File::from(fd);
    for out in rx {
        let (bytes, reply) = match out {
            ToPty::Input(bytes) => (bytes, false),
            ToPty::Reply(bytes) => (bytes, true),
        };
        if !write_all(&mut file, &bytes, &stop) {
            return;
        }
        if reply {
            replies.fetch_sub(bytes.len(), Ordering::Relaxed);
        }
    }
}

/// Escribe todo `bytes`; si el programa no lee, espera a que haya lugar o a que la parada se cuelgue. Devuelve si
/// lo escribió.
fn write_all(file: &mut File, mut bytes: &[u8], stop: &OwnedFd) -> bool {
    while !bytes.is_empty() {
        match file.write(bytes) {
            Ok(0) => return false,
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                if !matches!(wait(Some(file), libc::POLLOUT, stop, -1), Ok(Woke::Ready)) {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
    true
}

enum Woke {
    Ready,
    Stop,
    Timeout,
}

/// Espera a que `fd` esté listo para `events` (o a nada, con `None`) o a que se cuelgue la parada, hasta `timeout`
/// ms (-1 sin límite). La parada gana si pasan las dos. Un cuelgue o un error en `fd` cuenta como listo: la lectura
/// o la escritura dirá qué pasó.
fn wait(
    fd: Option<&File>,
    events: libc::c_short,
    stop: &OwnedFd,
    timeout: libc::c_int,
) -> io::Result<Woke> {
    let mut fds = [
        libc::pollfd {
            fd: stop.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            // `poll` ignora un descriptor negativo.
            fd: fd.map_or(-1, |f| f.as_raw_fd()),
            events,
            revents: 0,
        },
    ];
    loop {
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) };
        if n >= 0 {
            break;
        }
        let e = io::Error::last_os_error();
        if e.kind() != ErrorKind::Interrupted {
            return Err(e);
        }
    }
    Ok(if fds[0].revents != 0 {
        Woke::Stop
    } else if fds[1].revents != 0 {
        Woke::Ready
    } else {
        Woke::Timeout
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Un pipe sin bloqueo en el extremo `nonblocking` (0 lectura, 1 escritura), como el maestro.
    fn pipe(nonblocking: usize) -> (OwnedFd, OwnedFd) {
        let (r, w) = std::io::pipe().unwrap();
        let (r, w): (OwnedFd, OwnedFd) = (r.into(), w.into());
        set_nonblocking([r.as_raw_fd(), w.as_raw_fd()][nonblocking]).unwrap();
        (r, w)
    }

    fn stop() -> (OwnedFd, OwnedFd) {
        let (r, w) = std::io::pipe().unwrap();
        (r.into(), w.into())
    }

    /// Corre el lector en otro hilo; su resultado llega por el canal que devuelve.
    fn reader(fd: OwnedFd, stop: OwnedFd) -> (Receiver<ReadEnd>, Receiver<ToWorker>) {
        let (end_tx, end) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let end = pty_reader(fd, stop, &tx, Arc::default(), Arc::default());
            let _ = end_tx.send(end);
        });
        (end, rx)
    }

    #[test]
    fn the_reader_stops_with_its_pane() {
        let (r, _w) = pipe(0);
        let (stop_r, stop_w) = stop();
        let (end, _rx) = reader(r, stop_r);
        assert!(
            end.recv_timeout(Duration::from_millis(100)).is_err(),
            "sin nada que leer, espera"
        );
        drop(stop_w);
        assert_eq!(
            end.recv_timeout(Duration::from_secs(2)),
            Ok(ReadEnd::Stopped)
        );
    }

    #[test]
    fn the_reader_reports_the_end() {
        let (r, w) = pipe(0);
        let (stop_r, _stop_w) = stop();
        File::from(w).write_all(b"hola").unwrap();
        let (end, rx) = reader(r, stop_r);
        assert_eq!(end.recv_timeout(Duration::from_secs(2)), Ok(ReadEnd::Eof));
        let read: Vec<u8> = rx
            .try_iter()
            .flat_map(|msg| match msg {
                ToWorker::Bytes(bytes) => bytes,
                _ => panic!("solo bytes"),
            })
            .collect();
        assert_eq!(read, b"hola");
    }

    #[test]
    fn a_blocked_writer_stops_with_its_pane() {
        // Nadie lee `_r`: con el pipe lleno, el escritor espera.
        let (_r, w) = pipe(1);
        let (stop_r, stop_w) = stop();
        let (tx, rx) = mpsc::channel();
        tx.send(ToPty::Input(vec![0; 1024 * 1024])).unwrap();
        let (done_tx, done) = mpsc::channel();
        std::thread::spawn(move || {
            pty_writer(rx, w, stop_r, Arc::default());
            let _ = done_tx.send(());
        });
        assert!(
            done.recv_timeout(Duration::from_millis(100)).is_err(),
            "con el pipe lleno, espera"
        );
        drop(stop_w);
        assert!(
            done.recv_timeout(Duration::from_secs(2)).is_ok(),
            "el escritor no se enteró de que la `Pane` se fue"
        );
        drop(tx);
    }
}
