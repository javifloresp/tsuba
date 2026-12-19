//! Rasterizar un glifo a un bitmap del tamaño de su caja, listo para el atlas.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use cosmic_text::{
    Attrs, Buffer, Family, FamilyOwned, Shaping, Style, SwashContent, Weight, fontdb,
};
use ttf_parser::Tag;
use unicode_width::UnicodeWidthChar;

use crate::atlas::GlyphKey;
use crate::font::{FONTS, Fonts, nombre};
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
/// Si la familia no tiene el glifo, cosmic-text busca otra fuente que sí; si la que encuentra lo trae en color y el
/// carácter es de texto (`de_texto`), se dibuja con una sin color que lo tenga (`monocroma`), si deja tinta. `None` si
/// no queda tinta (un espacio). Los bloques no salen de la fuente (`bloque`).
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
    let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
    let (mut rgba, mut colored) = dibujar(&mut fonts, &key.text, &attrs, px, w, m);
    // Si la familia no trae un carácter de texto como «⏺», cosmic-text lo puede tomar de la fuente de emoji, que lo
    // trae en color (Javier, 14-dic, en los pasos de Claude Code con MesloLGS Nerd Font Mono).
    if colored && de_texto(&key.text) {
        let mut guardadas = MONOCROMAS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(name) = monocroma(fonts.system.db(), &mut guardadas, &key.text) {
            let attrs = attrs.clone().family(Family::Name(&name));
            let (mono, sigue_color) = dibujar(&mut fonts, &key.text, &attrs, px, w, m);
            // Si la monocroma no deja tinta, mejor el de color que la celda en blanco.
            if con_tinta(&mono) {
                (rgba, colored) = (mono, sigue_color);
            }
        }
    }
    drop(fonts);

    con_tinta(&rgba).then_some(Bitmap {
        w,
        h,
        rgba,
        colored,
    })
}

/// Si alguno de los píxeles RGBA de `rgba` tiene tinta.
fn con_tinta(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4).any(|t| t[3] > 0)
}

/// Si `text` se dibuja como texto: su primer carácter no es de presentación emoji, y no trae un VS16 (U+FE0F) ni un
/// tono de piel (U+1F3FB a U+1F3FF), que piden el emoji. Unicode les da ancho 2 a todos los de presentación emoji
/// (UAX #11), menos a las letras de las banderas, que miden una celda cada una. Al revés no siempre: 〰 〽 ㊗ ㊙ 🈂 🈷
/// son de texto y miden 2, así que si caen en la fuente de emoji siguen en color.
fn de_texto(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| c.width() == Some(1) && !('\u{1F1E6}'..='\u{1F1FF}').contains(&c))
        && !text
            .chars()
            .any(|c| c == '\u{FE0F}' || ('\u{1F3FB}'..='\u{1F3FF}').contains(&c))
}

/// Lo que ya encontró `monocroma` para cada cluster, también si no encontró nada: recorrer las caras tarda decenas de
/// ms, y cada tamaño, negrita o cursiva vuelve a dibujar el mismo cluster.
static MONOCROMAS: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Mutex::default);

/// Las de terminal van antes que el resto, que va en el orden de la base: así «●» sale de Menlo y no de una con
/// serifas.
const PRIMERO: [&str; 2] = ["Menlo", "Arial Unicode MS"];

/// La familia de la primera fuente sin color que trae todos los caracteres de `text`, primero las de `PRIMERO`; lo
/// guarda en `guardadas` y, si ya estaba ahí, no la busca. «.LastResort» los trae todos, como cajitas.
fn monocroma(
    db: &fontdb::Database,
    guardadas: &mut HashMap<String, Option<String>>,
    text: &str,
) -> Option<String> {
    if let Some(name) = guardadas.get(text) {
        return name.clone();
    }
    let de = |face: &fontdb::FaceInfo, name: &str| nombre(face).as_deref() == Some(name);
    let preferidas = PRIMERO
        .iter()
        .flat_map(|&name| db.faces().filter(move |face| de(face, name)));
    let name = preferidas
        .chain(db.faces())
        .filter(|face| !de(face, ".LastResort"))
        .find(|face| {
            db.with_face_data(face.id, |data, index| sin_color(data, index, text)) == Some(true)
        })
        .and_then(nombre);
    guardadas.insert(text.to_owned(), name.clone());
    name
}

/// Si la cara no tiene imágenes de color (`sbix`, `CBDT`, `COLR`) y trae los caracteres de `text`, menos el VS15
/// (U+FE0E), que solo pide la presentación de texto.
fn sin_color(data: &[u8], index: u32, text: &str) -> bool {
    let Ok(face) = ttf_parser::Face::parse(data, index) else {
        return false;
    };
    let color = [b"sbix", b"CBDT", b"COLR"]
        .into_iter()
        .any(|tag| face.raw_face().table(Tag::from_bytes(tag)).is_some());
    !color
        && text
            .chars()
            .filter(|&c| c != '\u{FE0E}')
            .all(|c| face.glyph_index(c).is_some())
}

/// `text` en `attrs` a `px`, en una caja de `w × cell_h` con el origen sobre la línea base de `m`: los píxeles RGBA y si
/// alguno salió en color.
fn dibujar(
    fonts: &mut Fonts,
    text: &str,
    attrs: &Attrs,
    px: f32,
    w: u32,
    m: &Metrics,
) -> (Vec<u8>, bool) {
    let Fonts { system, swash } = fonts;
    let h = m.cell_h;
    let mut buffer = Buffer::new(system, cosmic_text::Metrics::new(px, h as f32));
    buffer.set_text(system, text, attrs, Shaping::Advanced, None);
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
    (rgba, colored)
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
    use std::collections::HashMap;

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

    /// Si el sistema dibuja los emoji en color; en un Linux sin fuente de emoji, no.
    fn hay_emoji() -> bool {
        let m = metrics();
        let emoji = rasterize(&key("😀", 2, &m), &m, &FamilyOwned::Monospace);
        let hay = emoji.is_some_and(|b| b.colored);
        if !hay {
            eprintln!(
                "aviso: el sistema no tiene fuente de emoji en color; la prueba no comprobó nada"
            );
        }
        hay
    }

    #[test]
    fn text_presentation_is_not_colored() {
        if !hay_emoji() {
            return;
        }
        // Space Mono no trae «⏺» (U+23FA), con el que Claude Code marca cada paso. Es de presentación de texto: sin
        // VS16 sale de una fuente sin color y se tiñe como el resto; con VS16 sale en color.
        let family = FamilyOwned::Name(crate::look::UI_FONT_NAME.into());
        let m = Metrics::new(&family, 13.5, 2.0);
        let texto = rasterize(&key("⏺", 1, &m), &m, &family).expect("«⏺» tiene tinta");
        assert!(!texto.colored, "«⏺» sale como texto");
        let emoji = rasterize(&key("⏺\u{FE0F}", 2, &m), &m, &family).expect("«⏺️» tiene tinta");
        assert!(emoji.colored, "«⏺️» sale en color");
        // Las letras de una bandera son de presentación emoji, aunque una sola mida una celda.
        let bandera = rasterize(&key("🇲🇽", 2, &m), &m, &family).expect("la bandera tiene tinta");
        assert!(bandera.colored, "la bandera sale en color");
    }

    #[test]
    fn text_without_a_monochrome_font_stays_colored() {
        if !hay_emoji() {
            return;
        }
        // Con una fuente de símbolos que lo traiga (Noto Sans Symbols 2, Font Awesome), sale como texto, y está bien.
        let fonts = crate::font::FONTS.lock().unwrap();
        let db = fonts.system.db();
        let en_texto = db.faces().any(|face| {
            !face.post_script_name.contains("Emoji")
                && db
                    .with_face_data(face.id, |data, i| {
                        ttf_parser::Face::parse(data, i).is_ok_and(|f| f.glyph_index('🖥').is_some())
                    })
                    .unwrap_or(false)
        });
        drop(fonts);
        if en_texto {
            eprintln!("aviso: una fuente de texto trae «🖥»; la prueba no comprobó nada");
            return;
        }
        // «🖥» (U+1F5A5) es de presentación de texto, pero solo la fuente de emoji lo trae: mejor en color que nada.
        let family = FamilyOwned::Name(crate::look::UI_FONT_NAME.into());
        let m = Metrics::new(&family, 13.5, 2.0);
        let b = rasterize(&key("🖥", 1, &m), &m, &family).expect("«🖥» tiene tinta");
        assert!(b.colored, "«🖥» sale en color");
    }

    #[test]
    fn skin_tones_are_emoji() {
        assert!(de_texto("⏺") && de_texto("⏺\u{FE0E}"));
        assert!(!de_texto("⏺\u{FE0F}") && !de_texto("🇲🇽") && !de_texto("😀"));
        // «☝» es de texto, pero con un tono de piel (U+1F3FB a U+1F3FF) es la mano en color.
        for tono in '\u{1F3FB}'..='\u{1F3FF}' {
            assert!(
                !de_texto(&format!("☝{tono}")),
                "☝ con U+{:X}",
                u32::from(tono)
            );
        }
    }

    #[test]
    fn the_monochrome_search_runs_once_per_cluster() {
        let fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        let db = fonts.system.db();
        let mut guardadas = HashMap::new();
        // Se guarda también lo que no encontró.
        let primera = monocroma(db, &mut guardadas, "🖥");
        assert_eq!(guardadas.get("🖥"), Some(&primera));
        // Con lo guardado ya no busca: devuelve lo que haya, aunque no sea una fuente.
        guardadas.insert("🖥".into(), Some("No Existe".into()));
        assert_eq!(
            monocroma(db, &mut guardadas, "🖥").as_deref(),
            Some("No Existe")
        );
    }

    #[test]
    fn terminal_fonts_go_first() {
        let fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        let db = fonts.system.db();
        let tiene = |name: &str| db.faces().any(|face| nombre(face).as_deref() == Some(name));
        if !tiene("Menlo") {
            eprintln!("aviso: el sistema no tiene Menlo; terminal_fonts_go_first no comprobó nada");
            return;
        }
        // Otras fuentes de la base también traen «●», pero Menlo va primero.
        let mut guardadas = HashMap::new();
        assert_eq!(monocroma(db, &mut guardadas, "●").as_deref(), Some("Menlo"));
    }

    /// Unos renglones de terminal (texto, negrita y líneas de caja) armados celda por celda con `rasterize`, como los
    /// pone el atlas: a la izquierda con el renglón de 1.2, a la derecha con el que dice la fuente.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_terminal_rows() {
        let path = std::env::var("TSUBA_RENGLONES_PNG").expect("TSUBA_RENGLONES_PNG");
        let name = std::env::var("TSUBA_RENGLONES_FAMILIA")
            .unwrap_or_else(|_| "JetBrainsMono Nerd Font Mono".into());
        let family = FamilyOwned::Name(name.as_str().into());
        let nuevo = Metrics::new(&family, 11.5, 2.0);
        let alto_viejo = (nuevo.font_px * 1.2).round() as u32;
        let viejo = Metrics {
            cell_h: alto_viejo,
            baseline: (nuevo.baseline - (nuevo.cell_h as f32 - alto_viejo as f32) / 2.0).round(),
            ..nuevo
        };
        let lineas = [
            "╭──────────────────────────────╮",
            "│ Updated: 94 features, 445    │",
            "│ code.claude.com/docs/en/chan │",
            "├──────────────────────────────┤",
            "│ OS: Arch Linux x86_64        │",
            "│ Kernel: Linux 7.3.9-arch1-1  │",
            "│ {}[]()<>=>!= ~/Sites $ ls -la│",
            "╰──────────────────────────────╯",
        ];
        let cols = 32u32;
        let pinta = |m: &Metrics| {
            let (w, h) = (m.cell_w * cols, m.cell_h * lineas.len() as u32);
            let mut img = vec![[31u8, 31, 40, 255]; (w * h) as usize];
            for (fila, linea) in lineas.iter().enumerate() {
                for (col, c) in linea.chars().enumerate() {
                    let mut k = key(&c.to_string(), 1, m);
                    k.bold = fila == 1;
                    let Some(b) = rasterize(&k, m, &family) else {
                        continue;
                    };
                    for y in 0..b.h.min(m.cell_h) {
                        for x in 0..b.w.min(m.cell_w) {
                            let a = u32::from(alpha(&b, x, y));
                            let (px, py) = (col as u32 * m.cell_w + x, fila as u32 * m.cell_h + y);
                            let p = &mut img[(py * w + px) as usize];
                            for (ch, fg) in p.iter_mut().zip([220u32, 215, 186]) {
                                *ch = ((fg * a + u32::from(*ch) * (255 - a)) / 255) as u8;
                            }
                        }
                    }
                }
            }
            (w, h, img)
        };
        let (a, b) = (pinta(&viejo), pinta(&nuevo));
        let sep = 40;
        let (w, h) = (a.0 + sep + b.0, a.1.max(b.1));
        let mut out = vec![0u8; (w * h * 4) as usize];
        for (dx, (iw, ih, img)) in [(0, &a), (a.0 + sep, &b)] {
            for y in 0..*ih {
                for x in 0..*iw {
                    let o = (((y * w) + dx + x) * 4) as usize;
                    out[o..o + 4].copy_from_slice(&img[(y * iw + x) as usize]);
                }
            }
        }
        eprintln!("1.2: {viejo:?}\nfuente: {nuevo:?}");
        ::image::save_buffer(&path, &out, w, h, ::image::ExtendedColorType::Rgba8).expect("el PNG");
    }
}
