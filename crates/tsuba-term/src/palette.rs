//! Colores de la terminal y la paleta de fábrica.

use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    pub fg: Rgb,
    pub bg: Rgb,
    pub cursor: Rgb,
    pub cursor_text: Rgb,
    pub selection_bg: Rgb,
    pub selection_fg: Rgb,
    pub ansi: [Rgb; 16],
}

/// Paleta de fábrica: hueso (spec 5).
pub const HUESO: Palette = Palette {
    fg: [0xcd, 0xc4, 0xba],
    bg: [0x00, 0x00, 0x00],
    cursor: [0xce, 0x5e, 0x32],
    cursor_text: [0x00, 0x00, 0x00],
    selection_bg: [0x1f, 0x1d, 0x1b],
    selection_fg: [0xcd, 0xc4, 0xba],
    ansi: [
        // Normales (0–7)
        [0x1a, 0x19, 0x17],
        [0xc4, 0x55, 0x3a],
        [0x8c, 0x9a, 0x6e],
        [0xc9, 0xa4, 0x5c],
        [0x7d, 0x93, 0xa8],
        [0xa8, 0x83, 0x8f],
        [0x84, 0xa3, 0x9c],
        [0xcd, 0xc4, 0xba],
        // Brillantes (8–15)
        [0x80, 0x7a, 0x73],
        [0xce, 0x5e, 0x32],
        [0xa3, 0xb0, 0x83],
        [0xd9, 0xb8, 0x72],
        [0x96, 0xaa, 0xbd],
        [0xbd, 0x9a, 0xa5],
        [0x9b, 0xb8, 0xb1],
        [0xe8, 0xe1, 0xd8],
    ],
};

/// Los 16 colores de la paleta seguidos de los 240 de xterm: el cubo 6×6×6 (16–231) y los grises
/// `8 + 10·i` (232–255).
pub fn palette256(ansi: &[Rgb; 16]) -> [Rgb; 256] {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let mut p = [[0; 3]; 256];
    p[..16].copy_from_slice(ansi);
    for i in 0..216 {
        p[16 + i] = [LEVELS[i / 36], LEVELS[i / 6 % 6], LEVELS[i % 6]];
    }
    for i in 0..24 {
        let v = 8 + 10 * i as u8;
        p[232 + i] = [v, v, v];
    }
    p
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Otro tema: lo que cambia de hueso a aztlan en los colores que miran las pruebas.
    pub(crate) fn aztlan() -> Palette {
        let mut p = Palette {
            fg: [0xed, 0xe0, 0xc8],
            bg: [0x1b, 0x16, 0x12],
            ..HUESO
        };
        p.ansi[1] = [0xd9, 0x57, 0x3b];
        p
    }

    #[test]
    fn palette256_follows_xterm() {
        let p = palette256(&HUESO.ansi);
        assert_eq!(p[1], [0xc4, 0x55, 0x3a]);
        assert_eq!(p[16], [0, 0, 0]);
        assert_eq!(p[196], [255, 0, 0]);
        assert_eq!(p[232], [8, 8, 8]);
        assert_eq!(p[255], [238, 238, 238]);
    }
}
