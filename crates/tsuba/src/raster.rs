//! Rasterizar un glifo a un bitmap del tamaño de su caja, listo para el atlas.

use std::sync::PoisonError;

use cosmic_text::{Attrs, Buffer, FamilyOwned, Shaping, Style, SwashContent, Weight};

use crate::atlas::GlyphKey;
use crate::font::{FONTS, Fonts};
use crate::metrics::Metrics;

/// Un glifo rasterizado: `w × h` píxeles RGBA8 sin premultiplicar, fila por fila.
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    pub colored: bool,
}

/// El cluster de `key` en una caja de `span·cell_w × cell_h`, con su origen sobre la línea base de `m`; lo que se
/// sale de la caja se recorta. El tamaño de la fuente sale de la llave, para que la llave decida todo el dibujo.
/// Si la familia no tiene el glifo, cosmic-text busca otra fuente que sí. `None` si no queda tinta (un espacio). Los
/// bloques no salen de la fuente (`bloque`).
pub fn rasterize(key: &GlyphKey, m: &Metrics, family: &FamilyOwned) -> Option<Bitmap> {
    let w = m.cell_w * u32::from(key.span.max(1));
    let h = m.cell_h;
    if let Some(rgba) = bloque(&key.text, w, h) {
        return Some(Bitmap {
            w,
            h,
            rgba,
            colored: false,
        });
    }
    let px = f32::from_bits(key.px_bits);
    let mut attrs = Attrs::new().family(family.as_family());
    if key.bold {
        attrs = attrs.weight(Weight::BOLD);
    }
    if key.italic {
        attrs = attrs.style(Style::Italic);
    }

    // Un pánico en otro hilo no deja inservibles las fuentes: el FontSystem no queda a medias por eso.
    let mut guard = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    let Fonts { system, swash } = &mut *guard;
    let mut buffer = Buffer::new(system, cosmic_text::Metrics::new(px, h as f32));
    buffer.set_text(system, &key.text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(system, false);
    let glyphs: Vec<_> = buffer
        .layout_runs()
        .flat_map(|run| {
            run.glyphs
                .iter()
                .map(|g| g.physical((0.0, m.baseline), 1.0))
        })
        .collect();

    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let mut colored = false;
    for glyph in glyphs {
        // Sin la caché de swash, que no suelta nada: con cada tamaño que se prueba crecería. Lo dibujado ya lo guarda
        // el atlas.
        let Some(img) = swash.get_image_uncached(system, glyph.cache_key) else {
            continue;
        };
        let p = img.placement;
        let (ox, oy) = (glyph.x + p.left, glyph.y - p.top);
        for iy in 0..p.height {
            for ix in 0..p.width {
                let (x, y) = (ox + ix as i32, oy + iy as i32);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let src = (iy * p.width + ix) as usize;
                let dst = ((y as u32 * w + x as u32) * 4) as usize;
                let texel = match img.content {
                    SwashContent::Mask => [255, 255, 255, img.data[src]],
                    SwashContent::SubpixelMask => {
                        let s = &img.data[src * 4..src * 4 + 3];
                        [255, 255, 255, s[0].max(s[1]).max(s[2])]
                    }
                    SwashContent::Color => {
                        colored = true;
                        let s = &img.data[src * 4..src * 4 + 4];
                        [s[0], s[1], s[2], s[3]]
                    }
                };
                // Donde dos glifos del cluster se pisan gana el más opaco.
                if texel[3] >= rgba[dst + 3] {
                    rgba[dst..dst + 4].copy_from_slice(&texel);
                }
            }
        }
    }
    drop(guard);

    rgba.chunks_exact(4).any(|t| t[3] > 0).then_some(Bitmap {
        w,
        h,
        rgba,
        colored,
    })
}

/// Los bloques (U+2580 a U+259F), dibujados a la medida de la celda: el glifo de una fuente mide lo que su diseño dice,
/// no lo que mide la celda, y entre dos renglones quedaba una raya (Javier, 11-dic, en el logo de Claude Code). `None`
/// si `text` no es uno.
fn bloque(text: &str, w: u32, h: u32) -> Option<Vec<u8>> {
    let mut chars = text.chars();
    let (c, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    // `n` octavos de `total`, en px enteros: las dos mitades de una celda se tocan sin pisarse.
    let octavos = |n: u32, total: u32| (total * n + 4) / 8;
    let (mw, mh) = (octavos(4, w), octavos(4, h));
    // Los cuartos que cubre cada uno de U+2596 a U+259F: arriba a la izquierda 1, a la derecha 2; abajo 4 y 8.
    const CUARTOS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
    let n = u32::from(c);
    let alfa: Box<dyn Fn(u32, u32) -> u8> = match n {
        0x2580 => Box::new(move |_, y| if y < mh { 255 } else { 0 }),
        0x2581..=0x2588 => {
            let top = octavos(0x2588 - n, h);
            Box::new(move |_, y| if y >= top { 255 } else { 0 })
        }
        0x2589..=0x258f => {
            let right = octavos(0x2590 - n, w);
            Box::new(move |x, _| if x < right { 255 } else { 0 })
        }
        0x2590 => Box::new(move |x, _| if x >= mw { 255 } else { 0 }),
        // Las tres sombras: 25, 50 y 75 %.
        0x2591..=0x2593 => Box::new(move |_, _| (64 * (n - 0x2590)) as u8),
        0x2594 => {
            let bottom = octavos(1, h);
            Box::new(move |_, y| if y < bottom { 255 } else { 0 })
        }
        0x2595 => {
            let left = octavos(7, w);
            Box::new(move |x, _| if x >= left { 255 } else { 0 })
        }
        0x2596..=0x259f => {
            let cubre = CUARTOS[(n - 0x2596) as usize];
            Box::new(move |x, y| {
                let cuarto = u8::from(x >= mw) + 2 * u8::from(y >= mh);
                if cubre & (1 << cuarto) != 0 { 255 } else { 0 }
            })
        }
        _ => return None,
    };
    Some(
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .flat_map(|(x, y)| [255, 255, 255, alfa(x, y)])
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics::new(&FamilyOwned::Monospace, 13.5, 2.0)
    }

    fn key(text: &str, span: u8, m: &Metrics) -> GlyphKey {
        GlyphKey {
            text: text.into(),
            span,
            bold: false,
            italic: false,
            px_bits: m.font_px.to_bits(),
        }
    }

    fn alpha(b: &Bitmap, x: u32, y: u32) -> u8 {
        b.rgba[((y * b.w + x) * 4 + 3) as usize]
    }

    /// Si hay tinta en alguna columna de `cols`.
    fn inked(b: &Bitmap, cols: std::ops::Range<u32>) -> bool {
        cols.into_iter()
            .any(|x| (0..b.h).any(|y| alpha(b, x, y) > 0))
    }

    #[test]
    fn blocks_fill_the_cell() {
        // Celdas de varias medidas, también impares, y fuentes cuyos bloques no llenan la celda (Menlo deja 4 px).
        for (name, size) in [("Menlo", 13.5), ("Space Mono", 13.0), ("Menlo", 11.25)] {
            let family = FamilyOwned::Name(name.into());
            let m = Metrics::new(&family, size, 2.0);
            let dibuja = |c: char| {
                rasterize(&key(&c.to_string(), 1, &m), &m, &family).expect("el bloque tiene tinta")
            };
            let cubre = |c: char, x: u32, y: u32| alpha(&dibuja(c), x, y) == 255;
            let (w, h) = (m.cell_w, m.cell_h);
            // `█` llena la celda entera: dos renglones seguidos se tocan.
            let lleno = dibuja('█');
            assert!((0..h).all(|y| (0..w).all(|x| alpha(&lleno, x, y) == 255)));
            // Cada par se reparte la celda: ni un px de los dos, ni uno de ninguno.
            for (a, b) in [
                ('▀', '▄'),
                ('▌', '▐'),
                ('▘', '▟'),
                ('▝', '▙'),
                ('▖', '▜'),
                ('▗', '▛'),
                ('▚', '▞'),
            ] {
                let (pa, pb) = (dibuja(a), dibuja(b));
                for y in 0..h {
                    for x in 0..w {
                        assert_eq!(
                            (alpha(&pa, x, y) == 255) as u8 + (alpha(&pb, x, y) == 255) as u8,
                            1,
                            "{name}: {a} y {b} en ({x}, {y})"
                        );
                    }
                }
            }
            // Cada uno de su lado.
            assert!(cubre('▀', 0, 0) && cubre('▄', 0, h - 1));
            assert!(cubre('▌', 0, 0) && cubre('▐', w - 1, 0));
            assert!(cubre('▘', 0, 0) && cubre('▝', w - 1, 0));
            assert!(cubre('▖', 0, h - 1) && cubre('▗', w - 1, h - 1));
            assert!(cubre('▔', 0, 0) && cubre('▕', w - 1, 0));
            // Los octavos crecen uno a uno hasta la celda llena.
            let alto = |c: char| (0..h).filter(|&y| cubre(c, 0, y)).count();
            let ancho = |c: char| (0..w).filter(|&x| cubre(c, x, 0)).count();
            assert!("▁▂▃▄▅▆▇█".chars().map(alto).is_sorted_by(|a, b| a < b));
            assert!("▏▎▍▌▋▊▉█".chars().map(ancho).is_sorted_by(|a, b| a < b));
            // Las sombras son parejas.
            for (c, esperado) in [('░', 64), ('▒', 128), ('▓', 192)] {
                let b = dibuja(c);
                assert!((0..h).all(|y| (0..w).all(|x| alpha(&b, x, y) == esperado)));
            }
        }
    }

    #[test]
    fn rasterizes_ascii() {
        let m = metrics();
        let b = rasterize(&key("M", 1, &m), &m, &FamilyOwned::Monospace).expect("la M tiene tinta");
        assert_eq!((b.w, b.h), (m.cell_w, m.cell_h));
        assert_eq!(b.rgba.len(), (b.w * b.h * 4) as usize);
        assert!(inked(&b, 0..b.w));
        assert!(!b.colored);
    }

    #[test]
    fn rasterizes_cjk_at_two_cells() {
        let m = metrics();
        // La monoespaciada no trae «界»: cosmic-text busca otra fuente que sí.
        let b =
            rasterize(&key("界", 2, &m), &m, &FamilyOwned::Monospace).expect("el CJK tiene tinta");
        assert_eq!((b.w, b.h), (2 * m.cell_w, m.cell_h));
        assert!(inked(&b, 0..m.cell_w), "tinta en la primera celda");
        assert!(inked(&b, m.cell_w..b.w), "tinta en la segunda celda");
    }

    #[test]
    fn bold_and_italic_change_the_ink() {
        let m = metrics();
        let plain = rasterize(&key("M", 1, &m), &m, &FamilyOwned::Monospace).unwrap();
        for (bold, italic) in [(true, false), (false, true)] {
            let k = GlyphKey {
                bold,
                italic,
                ..key("M", 1, &m)
            };
            let styled = rasterize(&k, &m, &FamilyOwned::Monospace).unwrap();
            assert_ne!(plain.rgba, styled.rgba, "bold {bold}, italic {italic}");
        }
    }

    #[test]
    fn glyphs_do_not_pile_up_in_the_font_cache() {
        // Un tamaño que no usa ninguna otra prueba: la caché es de todas.
        let m = Metrics::new(&FamilyOwned::Monospace, 17.375, 1.0);
        let k = key("M", 1, &m);
        assert!(rasterize(&k, &m, &FamilyOwned::Monospace).is_some());
        let fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        let de_este = |c: &&cosmic_text::CacheKey| c.font_size_bits == k.px_bits;
        assert_eq!(fonts.swash.image_cache.keys().filter(de_este).count(), 0);
    }

    #[test]
    fn blank_has_no_bitmap() {
        let m = metrics();
        assert!(rasterize(&key(" ", 1, &m), &m, &FamilyOwned::Monospace).is_none());
    }

    #[test]
    fn emoji_is_colored() {
        let m = metrics();
        match rasterize(&key("😀", 2, &m), &m, &FamilyOwned::Monospace) {
            Some(b) => {
                assert_eq!((b.w, b.h), (2 * m.cell_w, m.cell_h));
                assert!(b.colored, "el emoji sale en color");
            }
            None => eprintln!(
                "aviso: el sistema no tiene fuente de emoji; emoji_is_colored no comprobó nada"
            ),
        }
    }
}
