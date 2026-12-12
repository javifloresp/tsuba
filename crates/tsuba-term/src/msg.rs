//! Lo que viaja entre la app y el hilo del panel. Todo se puede serializar: en el plan 2 el panel
//! vive en otro proceso y estos mensajes cruzan un socket.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::cell::{Cell, Cursor, Scrollbar};
use crate::input::{KeyInput, MouseInput, WheelInput};
use crate::palette::Palette;
use crate::vt::GridSize;

/// Lo que la app le pide al panel. Cada tarea agrega sus variantes junto con el código que las
/// atiende en el hilo, así que no hay variantes sin manejar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cmd {
    /// Bytes tal cual para el programa.
    Input(Vec<u8>),
    Resize(GridSize),
    /// El panel se ve: manda un cuadro completo y luego lo que cambie.
    Activate,
    /// El panel no se ve: solo parsea.
    Deactivate,
    /// Una tecla; el hilo la codifica con el estado del terminal.
    Key(KeyInput),
    /// Texto para pegar. Con `force` se pega aunque pueda inyectar órdenes (la persona ya
    /// confirmó); sin él, un rechazo vuelve como `Event::PasteRejected`.
    Paste {
        text: String,
        force: bool,
    },
    /// El panel ganó (`true`) o perdió el foco.
    Focus(bool),
    /// Un evento del ratón: al programa si lo pidió (y sin Shift), o para seleccionar.
    Mouse(MouseInput),
    /// La rueda: al programa, como flechas en la pantalla alterna, o para mover el historial.
    Wheel(WheelInput),
    /// Mover la vista por el historial.
    Scroll(Scroll),
    /// Copiar la selección; vuelve como `Event::Copied` si había texto.
    Copy,
    SelectAll,
    ClearSelection,
    /// Borra el historial y deja la fila del cursor arriba (Cmd+K). No hace nada en la pantalla
    /// alterna.
    ClearHistory,
    /// Los colores por omisión, también para lo ya escrito: cambió el tema.
    SetPalette(Palette),
}

/// Cuánto mover la vista en el historial.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Scroll {
    Lines(i32),
    Pages(i32),
    Top,
    Bottom,
}

/// Las filas que cambiaron desde el cuadro anterior, cada una con exactamente `cols` celdas. Con
/// `full` van todas, en orden, y la app tira lo que tenía.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub rows: Vec<(u16, Arc<[Cell]>)>,
    pub cursor: Option<Cursor>,
    pub scrollbar: Scrollbar,
    pub full: bool,
}

impl Frame {
    /// Junta `newer` encima: un cuadro completo reemplaza todo; si no, cada fila nueva pisa la
    /// anterior, y el cursor y la barra son los de `newer`.
    pub fn merge(&mut self, newer: Frame) {
        if newer.full {
            *self = newer;
            return;
        }
        for (y, cells) in newer.rows {
            match self.rows.iter_mut().find(|(row, _)| *row == y) {
                Some(slot) => slot.1 = cells,
                None => self.rows.push((y, cells)),
            }
        }
        self.cursor = newer.cursor;
        self.scrollbar = newer.scrollbar;
    }
}

/// Despierta a la app: el hilo del panel lo llama cuando deja un cuadro o un evento.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::{Attrs, CursorStyle, Width};

    fn row(text: &str) -> Arc<[Cell]> {
        text.chars()
            .map(|c| Cell {
                text: c.to_string().into(),
                fg: [1, 2, 3],
                bg: None,
                attrs: Attrs::default(),
                width: Width::Narrow,
                selected: false,
            })
            .collect()
    }

    fn cursor(x: u16, y: u16) -> Option<Cursor> {
        Some(Cursor {
            x,
            y,
            style: CursorStyle::Block,
            blinking: false,
            wide: false,
        })
    }

    fn frame(rows: Vec<(u16, Arc<[Cell]>)>, cursor: Option<Cursor>, full: bool) -> Frame {
        Frame {
            rows,
            cursor,
            scrollbar: Scrollbar::default(),
            full,
        }
    }

    #[test]
    fn frame_merge_keeps_newest_rows_and_full_wins() {
        let mut f = frame(vec![(0, row("a")), (1, row("b"))], cursor(0, 0), false);
        let mut newer = frame(vec![(1, row("B")), (2, row("c"))], cursor(1, 2), false);
        newer.scrollbar = Scrollbar {
            total: 30,
            offset: 6,
            len: 24,
        };
        f.merge(newer);
        let texts: Vec<(u16, &str)> = f
            .rows
            .iter()
            .map(|(y, r)| (*y, r[0].text.as_str()))
            .collect();
        assert_eq!(texts, vec![(0, "a"), (1, "B"), (2, "c")]);
        assert_eq!(f.cursor, cursor(1, 2));
        assert_eq!(f.scrollbar.total, 30);
        f.merge(frame(vec![(0, row("x"))], None, true));
        assert!(f.full);
        assert_eq!(f.rows.len(), 1);

        // Lo parcial sobre un completo sigue siendo completo.
        f.merge(frame(vec![(0, row("y"))], None, false));
        assert!(f.full);
    }

    #[test]
    fn msgs_roundtrip_serde() {
        let size = GridSize {
            cols: 80,
            rows: 24,
            cell_w: 9,
            cell_h: 18,
        };
        let key = KeyInput {
            key: crate::input::Key::ArrowUp,
            mods: crate::input::Mods(crate::input::Mods::SHIFT),
            action: crate::input::KeyAction::Repeat,
            text: None,
            unshifted: None,
        };
        for cmd in [
            Cmd::Resize(size),
            Cmd::Input(b"\x1b[200~hola".to_vec()),
            Cmd::Key(key),
            Cmd::Paste {
                text: "a\nb".into(),
                force: true,
            },
            Cmd::Focus(false),
            Cmd::Mouse(crate::input::MouseInput {
                action: crate::input::MouseAction::Motion,
                button: Some(crate::input::MouseButton::Left),
                cell: (3, 4),
                px: (28.5, 72.0),
                mods: crate::input::Mods(crate::input::Mods::SHIFT),
                clicks: 2,
            }),
            Cmd::Wheel(crate::input::WheelInput {
                lines: -3,
                cell: (0, 1),
                px: (1.0, 17.0),
                mods: crate::input::Mods::default(),
            }),
            Cmd::Scroll(Scroll::Pages(-2)),
            Cmd::Copy,
            Cmd::SelectAll,
            Cmd::ClearSelection,
            Cmd::ClearHistory,
            Cmd::SetPalette(crate::palette::HUESO),
        ] {
            let json = serde_json::to_string(&cmd).unwrap();
            let back: Cmd = serde_json::from_str(&json).unwrap();
            assert_eq!(back, cmd);
        }
        let f = Frame {
            rows: vec![(0, row("hola")), (3, row("ñ字"))],
            cursor: cursor(4, 0),
            scrollbar: Scrollbar {
                total: 100,
                offset: 76,
                len: 24,
            },
            full: false,
        };
        let back: Frame = serde_json::from_str(&serde_json::to_string(&f).unwrap()).unwrap();
        assert_eq!(back, f);
    }
}
