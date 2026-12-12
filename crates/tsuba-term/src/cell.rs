//! Lo que el renderer necesita de cada celda, del cursor y de la barra de desplazamiento.

use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

use crate::palette::Rgb;

/// Banderas de estilo de una celda.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Attrs(pub u8);

impl Attrs {
    pub const BOLD: u8 = 1;
    pub const ITALIC: u8 = 2;
    pub const FAINT: u8 = 4;
    /// Sencillo, ondulado, punteado o de guiones.
    pub const UNDERLINE: u8 = 8;
    pub const DOUBLE_UNDERLINE: u8 = 16;
    pub const STRIKE: u8 = 32;

    pub fn has(self, f: u8) -> bool {
        self.0 & f != 0
    }
}

/// Cuántas columnas ocupa la celda. Un carácter ancho ocupa la suya (`Wide`) y la siguiente
/// (`Spacer`, sin texto).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Width {
    Narrow,
    Wide,
    Spacer,
}

/// Una columna de la rejilla, con los colores ya resueltos (inverso incluido).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// El cluster completo; vacío en celdas sin texto, espaciadores e invisibles.
    pub text: SmolStr,
    pub fg: Rgb,
    /// `None` es el fondo por omisión.
    pub bg: Option<Rgb>,
    pub attrs: Attrs,
    pub width: Width,
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorStyle {
    Bar,
    Block,
    Underline,
    Hollow,
}

/// Cursor visible dentro de la vista, en celdas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub style: CursorStyle,
    pub blinking: bool,
    /// Está sobre la segunda columna de un carácter ancho.
    pub wide: bool,
}

/// Tamaños en filas: todo el historial, dónde empieza la vista y cuánto mide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Scrollbar {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}
