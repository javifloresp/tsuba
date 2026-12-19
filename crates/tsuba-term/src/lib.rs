//! Núcleo de terminal de Tsuba: libghostty-vt por FFI, sin depender de Iced.

mod cell;
mod effects;
mod ffi;
mod imagenes;
mod input;
mod msg;
mod palette;
mod pane;
pub mod proc;
/// Ayudas para las pruebas, aquí y en otros crates (feature `pruebas`).
#[cfg(any(test, feature = "pruebas"))]
pub mod pruebas;
mod pty_io;
mod vt;
mod worker;

pub use cell::{Attrs, Cell, Cursor, CursorStyle, Scrollbar, Width};
pub use effects::Event;
pub use imagenes::{Colocacion, Imagen};
pub use input::{
    Key, KeyAction, KeyInput, Mods, MouseAction, MouseButton, MouseInput, PasteRejected, WheelInput,
};
pub use msg::{Cmd, Frame, Scroll, Waker};
pub use palette::{HUESO, Palette, Rgb, palette256};
pub use pane::{CommandSpec, Foreground, PANE_ENV, Pane, PaneConfig, PaneError};
pub use tsuba_plugin::{BlockedKind, RunState};
pub use vt::{GridSize, Vt, VtError};

/// Solo con la feature `medir`: lo que tarda el hilo del panel, para la medición de cuadros.
#[cfg(feature = "medir")]
pub use worker::timers;
