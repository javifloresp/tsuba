//! Los sockets Unix de Tsuba donde un comando le habla a la app o a un plugin: uno por oficio, en la carpeta de estado, y
//! solo para su dueño.

use std::fs::{self, DirBuilder, Permissions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Instant;

/// Quita un socket viejo (de un arranque anterior) y escucha, solo para el dueño (0600). Si alguien contesta en él (el de
/// otra app abierta), no se toca: `AddrInUse`, y quien llama no escucha.
pub fn bind(sock: &Path) -> io::Result<UnixListener> {
    if let Some(dir) = sock.parent() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    match fs::symlink_metadata(sock) {
        Ok(m) if m.file_type().is_socket() => {
            if UnixStream::connect(sock).is_ok() {
                return Err(io::Error::new(
                    io::ErrorKind::AddrInUse,
                    "otro ya escucha ahí",
                ));
            }
            fs::remove_file(sock)?;
        }
        Ok(_) => return Err(io::Error::other("existe y no es un socket")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(sock)?;
    fs::set_permissions(sock, Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Una línea, sin el fin de línea, antes de `deadline`. Más de `max` bytes, el fin de la conexión o el tiempo: `None`.
pub fn read_line(stream: &mut UnixStream, max: usize, deadline: Instant) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())?;
        stream.set_read_timeout(Some(left)).ok()?;
        let n = match stream.read(&mut buf) {
            Ok(0) => return None,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        line.extend_from_slice(&buf[..n]);
        if let Some(end) = line.iter().position(|&b| b == b'\n') {
            line.truncate(end);
            return (end <= max).then_some(line);
        }
        if line.len() > max {
            return None;
        }
    }
}
