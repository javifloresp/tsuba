//! Las sesiones de Tsuba: `tsuba-sesion` es dueño de los PTY y la app es su cliente por un socket Unix. Lo explica
//! `docs/sesiones.md`.

pub mod client;
pub mod proto;
pub mod server;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub use client::{ConnectError, OtraVersion, RemotePane, Session, otras_versiones};
pub use server::Server;

pub use proto::{
    Bad, FRAME_COLS_MAX, FRAME_ROWS_MAX, FromSession, MAX_MSG, PaneInfo, PaneN, SESSION_VERSION,
    Spawn, ToSession, Welcome, Wire, read_msg, write_msg,
};

/// La carpeta de estado de Tsuba: `$XDG_STATE_HOME/tsuba`, o `~/.local/state/tsuba` si la variable no está o no es una
/// ruta absoluta. En las builds de desarrollo (`debug`) es `tsuba-dev`, así una build de prueba no toca las terminales
/// de la Tsuba de diario. Solo la calcula: no la crea.
pub fn state_dir(xdg: Option<&OsStr>, home: Option<&OsStr>, debug: bool) -> PathBuf {
    xdg.map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(".local/state"))
        .join(if debug { "tsuba-dev" } else { "tsuba" })
}

/// El socket de `tsuba-sesion`, con la versión del protocolo en el nombre.
pub fn socket_path(state: &Path) -> PathBuf {
    socket_of(state, SESSION_VERSION)
}

/// El pid de `tsuba-sesion`.
pub fn pid_path(state: &Path) -> PathBuf {
    pid_of(state, SESSION_VERSION)
}

/// El socket del `tsuba-sesion` de la versión `version` del protocolo.
pub(crate) fn socket_of(state: &Path, version: u32) -> PathBuf {
    state.join(format!("sesion-v{version}.sock"))
}

/// El pid del `tsuba-sesion` de la versión `version` del protocolo.
pub(crate) fn pid_of(state: &Path, version: u32) -> PathBuf {
    state.join(format!("sesion-v{version}.pid"))
}
