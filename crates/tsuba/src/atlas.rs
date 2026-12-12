//! Empaquetador del atlas de glifos, sin GPU: decide dónde va cada glifo y la rejilla sube los píxeles.
//!
//! El atlas es cuadrado y se llena por estantes: un glifo entra en el estante de menor alto donde quepa y, si
//! ninguno sirve, abre uno nuevo debajo. Cuando ya no cabe, el atlas crece al doble hasta el máximo, y solo al
//! máximo se vacía entero. Crecer no mueve lo que ya está y los estantes de antes ganan el ancho nuevo.

use smol_str::SmolStr;

/// Todo lo que cambia el dibujo de un glifo: el cluster completo, cuántas celdas ocupa, el estilo y el tamaño.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub text: SmolStr,
    pub span: u8,
    pub bold: bool,
    pub italic: bool,
    /// `f32::to_bits(font_px)`.
    pub px_bits: u32,
}

/// Dónde quedó un glifo, en texeles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    At {
        x: u32,
        y: u32,
    },
    /// El atlas creció a `size × size` para que cupiera: la textura se agranda conservando su contenido.
    Grew {
        size: u32,
        x: u32,
        y: u32,
    },
    /// Ya estaba al máximo: quedó vacío, `generation` subió y el glifo no se colocó. Lo guardado ya no sirve y
    /// hay que volver a llamar a `place`. `size` puede haber crecido justo antes de vaciarse.
    Reset,
}

#[derive(Clone, Copy, Debug)]
struct Shelf {
    y: u32,
    h: u32,
    /// Lo ocupado a lo ancho.
    used: u32,
}

#[derive(Debug)]
pub struct Packer {
    size: u32,
    max: u32,
    shelves: Vec<Shelf>,
    /// Dónde empieza el siguiente estante.
    bottom: u32,
    generation: u64,
}

impl Packer {
    /// `size` es el tamaño inicial y `max` el que no se pasa nunca; los dos se toman al menos de 1.
    pub fn new(size: u32, max: u32) -> Packer {
        let max = max.max(1);
        Packer {
            size: size.clamp(1, max),
            max,
            shelves: Vec::new(),
            bottom: 0,
            generation: 0,
        }
    }

    /// Un lugar de `w × h`. Lo que mide más que el máximo se trata como si midiera el máximo: con el atlas vacío
    /// cabe en el origen y el llamador recorta, en vez de vaciar sin fin.
    pub fn place(&mut self, w: u32, h: u32) -> Placed {
        let (w, h) = (w.min(self.max), h.min(self.max));
        if let Some((x, y)) = self.fit(w, h) {
            return Placed::At { x, y };
        }
        while self.size < self.max {
            self.size = self.size.saturating_mul(2).min(self.max);
            if let Some((x, y)) = self.fit(w, h) {
                return Placed::Grew {
                    size: self.size,
                    x,
                    y,
                };
            }
        }
        // Al máximo y sin lugar. Si llegó aquí creciendo, `size` ya es el máximo aunque se vacíe.
        self.shelves.clear();
        self.bottom = 0;
        self.generation += 1;
        Placed::Reset
    }

    /// El estante de menor alto donde cabe, o uno nuevo debajo; `None` si el tamaño de ahora no alcanza.
    fn fit(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let size = self.size;
        let shelf = self
            .shelves
            .iter_mut()
            .filter(|s| h <= s.h && w <= size - s.used)
            .min_by_key(|s| s.h);
        if let Some(shelf) = shelf {
            let x = shelf.used;
            shelf.used += w;
            return Some((x, shelf.y));
        }
        if w > size || h > size - self.bottom {
            return None;
        }
        let y = self.bottom;
        self.shelves.push(Shelf { y, h, used: w });
        self.bottom += h;
        Some((0, y))
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// Sube cada vez que el atlas se vacía.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "la rejilla lleva su propia generación del atlas; esta la usan las pruebas"
        )
    )]
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packer_grows_before_resetting() {
        let mut p = Packer::new(64, 128);
        let mut grew = 0;
        let mut placed = 0;
        loop {
            match p.place(16, 16) {
                Placed::At { .. } => placed += 1,
                Placed::Grew { size, .. } => {
                    assert_eq!(size, 128);
                    assert_eq!(placed, 16, "crece solo cuando 64×64 ya está lleno");
                    grew += 1;
                    placed += 1;
                }
                Placed::Reset => break,
            }
            assert!(placed <= 64, "en 128×128 caben 64 de 16×16");
        }
        assert_eq!(grew, 1);
        assert_eq!(placed, 64, "crecer no desperdicia los estantes de antes");
        assert_eq!(p.size(), 128);
        assert_eq!(p.generation(), 1);
    }

    #[test]
    fn packer_after_reset_starts_at_origin() {
        let mut p = Packer::new(16, 16);
        assert_eq!(p.generation(), 0);
        assert_eq!(p.place(16, 16), Placed::At { x: 0, y: 0 });
        assert_eq!(p.place(8, 8), Placed::Reset);
        assert_eq!(p.generation(), 1);
        assert_eq!(p.place(8, 8), Placed::At { x: 0, y: 0 });
    }

    #[test]
    fn packer_never_exceeds_max() {
        // El tamaño inicial no pasa del máximo, y un glifo mayor que el máximo no deja al llamador en un ciclo de
        // vaciados: se le da el origen y la rejilla recorta.
        let mut p = Packer::new(1024, 256);
        assert_eq!(p.size(), 256);
        assert_eq!(p.place(300, 300), Placed::At { x: 0, y: 0 });
        assert_eq!(p.place(300, 300), Placed::Reset);
        assert_eq!(p.place(300, 300), Placed::At { x: 0, y: 0 });
    }

    #[test]
    fn key_distinguishes_width_style_and_size() {
        let key = |span, bold, italic, px: f32| GlyphKey {
            text: "界".into(),
            span,
            bold,
            italic,
            px_bits: px.to_bits(),
        };
        assert_eq!(key(1, false, false, 27.0), key(1, false, false, 27.0));
        assert_ne!(key(1, false, false, 27.0), key(2, false, false, 27.0));
        assert_ne!(key(1, true, false, 27.0), key(1, false, true, 27.0));
        assert_ne!(key(1, false, false, 27.0), key(1, false, false, 26.0));
    }
}
