//! Celdas a quads, sin GPU: lo que la rejilla dibuja de cada fila y del cursor.
//!
//! Todo va en px físicos relativos a la esquina del panel. La fila `y` empieza en `y · cell_h` y la columna `x` en
//! `x · cell_w`; una fila trae exactamente `cols` celdas, así que la columna es el índice.

use iced::Color;
use iced::advanced::graphics::color;
use tsuba_term::{Attrs, Cell, Cursor, CursorStyle, Palette, Rgb, Width};

use crate::atlas::GlyphKey;
use crate::metrics::Metrics;

/// Un rectángulo de color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: [f32; 4],
}

/// Un glifo y la esquina de su caja; la caja mide `span · cell_w × cell_h`.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphAt {
    pub key: GlyphKey,
    pub x: f32,
    pub y: f32,
    pub color: [f32; 4],
}

/// Lo que se dibuja de una fila, en el orden en que se dibuja: los quads de abajo (fondos y cursor de bloque), los
/// glifos y los quads de arriba (decoraciones y los demás cursores).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowQuads {
    pub under: Vec<Quad>,
    pub glyphs: Vec<GlyphAt>,
    pub over: Vec<Quad>,
}

/// Un color de la paleta con alfa, en el espacio que espera la superficie de Iced.
pub fn rgba([r, g, b]: Rgb, alpha: f32) -> [f32; 4] {
    color::pack(Color::from_rgba8(r, g, b, alpha)).components()
}

/// Agrega a `out` la fila `y`. Los fondos de celda van al alfa `bg_alpha`, el de la placa, para fundirse con ella;
/// el texto, la selección y el cursor van opacos. Un glifo que hace de fondo (`is_surface`) va como los fondos.
pub fn build_row(
    y: u16,
    cells: &[Cell],
    m: &Metrics,
    pal: &Palette,
    bg_alpha: f32,
    out: &mut RowQuads,
) {
    let (cw, ch) = (m.cell_w as f32, m.cell_h as f32);
    let top = f32::from(y) * ch;

    // Fondos: las columnas seguidas del mismo color van en un solo quad; el fondo por omisión no se dibuja.
    let mut start = 0;
    let mut current = None;
    for i in 0..=cells.len() {
        let bg = if i < cells.len() {
            background(cells, i, pal, bg_alpha)
        } else {
            None
        };
        if bg != current {
            if let Some((color, alpha)) = current {
                out.under.push(Quad {
                    x: start as f32 * cw,
                    y: top,
                    w: (i - start) as f32 * cw,
                    h: ch,
                    color: rgba(color, alpha),
                });
            }
            start = i;
            current = bg;
        }
    }

    let t = line(m.scale);
    for (i, cell) in cells.iter().enumerate() {
        if cell.width == Width::Spacer {
            continue;
        }
        let span = span(cell);
        let (x, w) = (i as f32 * cw, f32::from(span) * cw);
        let (fg, _) = colors(cell, pal);
        let alpha = if cell.attrs.has(Attrs::FAINT) {
            0.5
        } else if is_surface(cell) && !cell.selected {
            bg_alpha
        } else {
            1.0
        };
        let color = rgba(fg, alpha);
        if has_ink(cell) {
            out.glyphs.push(GlyphAt {
                key: glyph_key(cell, span, m),
                x,
                y: top,
                color,
            });
        }

        // Decoraciones, de `t` px de grueso y dentro de la celda.
        let mut deco = |dy: f32| {
            out.over.push(Quad {
                x,
                y: top + dy.clamp(0.0, (ch - t).max(0.0)),
                w,
                h: t,
                color,
            });
        };
        if cell.attrs.has(Attrs::UNDERLINE) {
            deco((m.baseline + t).min(ch - t));
        }
        if cell.attrs.has(Attrs::DOUBLE_UNDERLINE) {
            let first = (m.baseline + t).min(ch - 3.0 * t);
            deco(first);
            deco(first + 2.0 * t);
        }
        if cell.attrs.has(Attrs::STRIKE) {
            deco((m.baseline - m.font_px * 0.3 - t / 2.0).round());
        }
    }
}

/// Agrega a `out` el cursor `c`. `row` es la fila donde está. Sin foco el cursor es un contorno, sea cual sea su
/// estilo; con `visible` en falso (el parpadeo apagado) no se dibuja nada.
pub fn build_cursor(
    c: &Cursor,
    focused: bool,
    visible: bool,
    m: &Metrics,
    pal: &Palette,
    out: &mut RowQuads,
    row: &[Cell],
) {
    if !visible {
        return;
    }
    // Sobre la segunda columna de un carácter ancho, el cursor tapa el carácter entero.
    let col = usize::from(c.x) - usize::from(c.wide && c.x > 0);
    let Some(cell) = row.get(col) else {
        return;
    };
    let span = span(cell);
    let (cw, ch) = (m.cell_w as f32, m.cell_h as f32);
    let (x, y, w) = (col as f32 * cw, f32::from(c.y) * ch, f32::from(span) * cw);
    let color = rgba(pal.cursor, 1.0);
    let quad = |x, y, w, h| Quad { x, y, w, h, color };
    // La barra y el subrayado miden 2 px lógicos; el contorno, 1.
    let thick = (2.0 * m.scale).round().max(1.0);
    let style = if focused {
        c.style
    } else {
        CursorStyle::Hollow
    };
    match style {
        CursorStyle::Block => {
            out.under.push(quad(x, y, w, ch));
            if has_ink(cell) {
                out.glyphs.push(GlyphAt {
                    key: glyph_key(cell, span, m),
                    x,
                    y,
                    color: rgba(pal.cursor_text, 1.0),
                });
            }
        }
        CursorStyle::Bar => out.over.push(quad(x, y, thick.min(w), ch)),
        CursorStyle::Underline => out.over.push(quad(x, y + ch - thick, w, thick)),
        CursorStyle::Hollow => {
            let t = line(m.scale);
            let side = (ch - 2.0 * t).max(0.0);
            out.over.extend([
                quad(x, y, w, t),
                quad(x, y + ch - t, w, t),
                quad(x, y + t, t, side),
                quad(x + w - t, y + t, t, side),
            ]);
        }
    }
}

/// Grueso de una línea: 1 px lógico, nunca menos de 1 px físico.
fn line(scale: f32) -> f32 {
    scale.round().max(1.0)
}

fn span(cell: &Cell) -> u8 {
    if cell.width == Width::Wide { 2 } else { 1 }
}

/// La tinta y el fondo de la celda; la selección manda sobre los dos.
fn colors(cell: &Cell, pal: &Palette) -> (Rgb, Option<Rgb>) {
    if cell.selected {
        (pal.selection_fg, Some(pal.selection_bg))
    } else {
        (cell.fg, cell.bg)
    }
}

/// El fondo de la columna `i` y su alfa: `bg_alpha` el de la celda, opaco el de la selección. El de un espaciador es
/// el del carácter ancho que lo precede, diga lo que diga el espaciador.
fn background(cells: &[Cell], i: usize, pal: &Palette, bg_alpha: f32) -> Option<(Rgb, f32)> {
    let owner = match i.checked_sub(1).map(|prev| &cells[prev]) {
        Some(prev) if cells[i].width == Width::Spacer && prev.width == Width::Wide => prev,
        _ => &cells[i],
    };
    let alpha = if owner.selected { 1.0 } else { bg_alpha };
    colors(owner, pal).1.map(|bg| (bg, alpha))
}

/// Si el carácter es un pedazo de fondo y no una letra: los bloques (U+2580 a U+259F) y los remates de Powerline,
/// los clásicos y los extra de Nerd Font (U+E0B0 a U+E0D7: flamas, pixeles, hielo, panal…). Van pegados a celdas
/// con fondo del mismo color, y opacos se notaba dónde empezaba cada uno.
fn is_surface(cell: &Cell) -> bool {
    cell.text
        .chars()
        .next()
        .is_some_and(|c| matches!(c, '\u{2580}'..='\u{259f}' | '\u{e0b0}'..='\u{e0d7}'))
}

/// Si la celda tiene algo que dibujar: lo vacío y los espacios no van al atlas.
fn has_ink(cell: &Cell) -> bool {
    !cell.text.chars().all(char::is_whitespace)
}

fn glyph_key(cell: &Cell, span: u8, m: &Metrics) -> GlyphKey {
    GlyphKey {
        text: cell.text.clone(),
        span,
        bold: cell.attrs.has(Attrs::BOLD),
        italic: cell.attrs.has(Attrs::ITALIC),
        px_bits: m.font_px.to_bits(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsuba_term::HUESO;

    const RED: Rgb = [0xc4, 0x55, 0x3a];

    /// Medidas fijas para no depender de las fuentes del sistema.
    fn metrics() -> Metrics {
        Metrics {
            font_px: 27.0,
            cell_w: 16,
            cell_h: 32,
            baseline: 25.0,
            scale: 2.0,
        }
    }

    fn cell(text: &str) -> Cell {
        Cell {
            text: text.into(),
            fg: HUESO.fg,
            bg: None,
            attrs: Attrs::default(),
            width: Width::Narrow,
            selected: false,
        }
    }

    fn wide(text: &str) -> [Cell; 2] {
        [
            Cell {
                width: Width::Wide,
                ..cell(text)
            },
            Cell {
                width: Width::Spacer,
                ..cell("")
            },
        ]
    }

    fn row(cells: &[Cell]) -> RowQuads {
        row_at(cells, 1.0)
    }

    /// La fila con los fondos de celda al alfa `bg_alpha`, el de la placa.
    fn row_at(cells: &[Cell], bg_alpha: f32) -> RowQuads {
        let mut out = RowQuads::default();
        build_row(0, cells, &metrics(), &HUESO, bg_alpha, &mut out);
        out
    }

    fn cursor(x: u16, style: CursorStyle) -> Cursor {
        Cursor {
            x,
            y: 0,
            style,
            blinking: false,
            wide: false,
        }
    }

    fn cursor_quads(c: &Cursor, focused: bool, cells: &[Cell]) -> RowQuads {
        let mut out = RowQuads::default();
        build_cursor(c, focused, true, &metrics(), &HUESO, &mut out, cells);
        out
    }

    fn glyphs(q: &RowQuads) -> Vec<(&str, f32, u8)> {
        q.glyphs
            .iter()
            .map(|g| (g.key.text.as_str(), g.x, g.key.span))
            .collect()
    }

    #[test]
    fn wide_glyph_spans_two_cells() {
        let mut cells = vec![cell("a")];
        cells.extend(wide("界"));
        cells.push(cell("x"));
        let q = row(&cells);
        assert_eq!(
            glyphs(&q),
            vec![("a", 0.0, 1), ("界", 16.0, 2), ("x", 48.0, 1)]
        );
        let m = metrics();
        assert!(q.glyphs.iter().all(|g| g.y == 0.0
            && g.key.px_bits == m.font_px.to_bits()
            && g.color == rgba(HUESO.fg, 1.0)));
    }

    #[test]
    fn grapheme_keeps_its_column() {
        let mut cells = wide("👨‍👩‍👧").to_vec();
        cells.push(cell("x"));
        let q = row(&cells);
        assert_eq!(glyphs(&q), vec![("👨‍👩‍👧", 0.0, 2), ("x", 32.0, 1)]);
    }

    #[test]
    fn default_bg_draws_nothing() {
        let q = row(&[cell("a"), cell(""), cell(" ")]);
        assert!(q.under.is_empty());
        assert!(q.over.is_empty());
        assert_eq!(glyphs(&q), vec![("a", 0.0, 1)], "lo vacío no lleva glifo");
    }

    #[test]
    fn adjacent_bgs_merge() {
        let red = |t: &str| Cell {
            bg: Some(RED),
            ..cell(t)
        };
        let q = row(&[cell("a"), red("b"), red(""), red("c"), cell("d")]);
        assert_eq!(
            q.under,
            vec![Quad {
                x: 16.0,
                y: 0.0,
                w: 48.0,
                h: 32.0,
                color: rgba(RED, 1.0)
            }]
        );
    }

    #[test]
    fn wide_bg_covers_its_spacer() {
        // El espaciador puede venir sin fondo: el del carácter ancho cubre las dos columnas.
        let [w, s] = wide("界");
        let q = row(&[Cell { bg: Some(RED), ..w }, Cell { bg: None, ..s }]);
        assert_eq!(q.under.len(), 1);
        assert_eq!((q.under[0].x, q.under[0].w), (0.0, 32.0));
    }

    #[test]
    fn selection_overrides_colors() {
        let q = row(&[Cell {
            bg: Some(RED),
            selected: true,
            ..cell("a")
        }]);
        assert_eq!(q.under.len(), 1);
        assert_eq!(q.under[0].color, rgba(HUESO.selection_bg, 1.0));
        assert_eq!(q.glyphs[0].color, rgba(HUESO.selection_fg, 1.0));
    }

    #[test]
    fn cell_backgrounds_take_the_plate_alpha() {
        let q = row_at(
            &[Cell {
                bg: Some(RED),
                ..cell("a")
            }],
            0.55,
        );
        assert_eq!(q.under.len(), 1);
        assert_eq!(q.under[0].color, rgba(RED, 0.55));
    }

    #[test]
    fn text_stays_opaque() {
        let red = |attrs: u8| Cell {
            bg: Some(RED),
            attrs: Attrs(attrs),
            ..cell("a")
        };
        let q = row_at(&[red(0)], 0.55);
        assert_eq!(q.glyphs[0].color, rgba(HUESO.fg, 1.0));
        let q = row_at(&[red(Attrs::FAINT)], 0.55);
        assert_eq!(q.glyphs[0].color[3], 0.5, "lo tenue sigue a la mitad");
    }

    #[test]
    fn blocks_and_powerline_go_like_backgrounds() {
        // «█» junto a un espacio con fondo, o el remate de una píldora junto a su cuerpo: un solo tono.
        for c in [
            "█", "▀", "▟", "\u{e0b4}", "\u{e0b6}", "\u{e0c0}", "\u{e0c2}", "\u{e0d4}",
        ] {
            let q = row_at(&[cell(c)], 0.55);
            assert_eq!(q.glyphs[0].color, rgba(HUESO.fg, 0.55), "{c}");
        }
        // Las líneas de las cajas son letra, y el ícono de rama de Powerline también.
        for c in ["│", "─", "╭", "\u{e0a0}"] {
            let q = row_at(&[cell(c)], 0.55);
            assert_eq!(q.glyphs[0].color, rgba(HUESO.fg, 1.0), "{c}");
        }
    }

    #[test]
    fn selection_keeps_its_alpha() {
        // La selección es una marca de la app, no un fondo del programa: no se funde con la placa.
        let q = row_at(
            &[
                Cell {
                    bg: Some(RED),
                    selected: true,
                    ..cell("a")
                },
                Cell {
                    selected: true,
                    ..cell("b")
                },
            ],
            0.55,
        );
        assert_eq!(q.under.len(), 1);
        assert_eq!(q.under[0].color, rgba(HUESO.selection_bg, 1.0));
    }

    #[test]
    fn faint_halves_alpha() {
        let q = row(&[Cell {
            attrs: Attrs(Attrs::FAINT | Attrs::UNDERLINE),
            ..cell("a")
        }]);
        assert_eq!(q.glyphs[0].color[3], 0.5);
        assert_eq!(q.over[0].color[3], 0.5, "la decoración va con su glifo");
    }

    #[test]
    fn bold_and_italic_go_in_the_key() {
        let q = row(&[Cell {
            attrs: Attrs(Attrs::BOLD | Attrs::ITALIC),
            ..cell("a")
        }]);
        assert!(q.glyphs[0].key.bold && q.glyphs[0].key.italic);
    }

    #[test]
    fn underline_and_strike_go_over() {
        let with = |attrs: u8| {
            row(&[Cell {
                attrs: Attrs(attrs),
                ..cell("a")
            }])
        };
        let m = metrics();
        for (attrs, n) in [
            (Attrs::UNDERLINE, 1),
            (Attrs::DOUBLE_UNDERLINE, 2),
            (Attrs::STRIKE, 1),
        ] {
            let q = with(attrs);
            assert_eq!(q.over.len(), n, "attrs {attrs}");
            assert!(q.under.is_empty());
            for d in &q.over {
                assert_eq!((d.x, d.w), (0.0, 16.0));
                assert!(
                    d.h >= 1.0 && d.y >= 0.0 && d.y + d.h <= m.cell_h as f32,
                    "{d:?}"
                );
                assert_eq!(d.color, rgba(HUESO.fg, 1.0));
            }
        }
        // Las dos líneas del doble no se pisan, y el tachado va arriba de la línea base y el subrayado abajo.
        let double = with(Attrs::DOUBLE_UNDERLINE).over;
        assert!(double[0].y + double[0].h < double[1].y);
        assert!(with(Attrs::STRIKE).over[0].y < m.baseline);
        assert!(with(Attrs::UNDERLINE).over[0].y >= m.baseline);

        // En un carácter ancho la línea cubre sus dos columnas.
        let mut cells = wide("界").to_vec();
        cells[0].attrs = Attrs(Attrs::UNDERLINE);
        let q = row(&cells);
        assert_eq!(q.over.len(), 1);
        assert_eq!(q.over[0].w, 32.0);
    }

    #[test]
    fn rows_go_down_by_cell_height() {
        let mut out = RowQuads::default();
        let red = Cell {
            bg: Some(RED),
            ..cell("a")
        };
        build_row(3, &[red], &metrics(), &HUESO, 1.0, &mut out);
        assert_eq!(out.under[0].y, 96.0);
        assert_eq!(out.glyphs[0].y, 96.0);
    }

    #[test]
    fn block_cursor_inverts_its_glyph() {
        let cells = [cell("a"), cell("b")];
        let q = cursor_quads(&cursor(1, CursorStyle::Block), true, &cells);
        assert_eq!(
            q.under,
            vec![Quad {
                x: 16.0,
                y: 0.0,
                w: 16.0,
                h: 32.0,
                color: rgba(HUESO.cursor, 1.0)
            }]
        );
        assert_eq!(glyphs(&q), vec![("b", 16.0, 1)]);
        assert_eq!(q.glyphs[0].color, rgba(HUESO.cursor_text, 1.0));
        assert!(q.over.is_empty());

        // Sobre una celda vacía solo va el bloque.
        let q = cursor_quads(&cursor(0, CursorStyle::Block), true, &[cell("")]);
        assert_eq!((q.under.len(), q.glyphs.len()), (1, 0));
    }

    #[test]
    fn unfocused_cursor_is_hollow() {
        for style in [
            CursorStyle::Block,
            CursorStyle::Bar,
            CursorStyle::Underline,
            CursorStyle::Hollow,
        ] {
            let q = cursor_quads(&cursor(1, style), false, &[cell("a"), cell("b")]);
            assert_eq!(q.over.len(), 4, "{style:?}");
            assert!(q.under.is_empty() && q.glyphs.is_empty(), "{style:?}");
            // El contorno queda dentro de la celda.
            for e in &q.over {
                assert!(e.x >= 16.0 && e.x + e.w <= 32.0 && e.y >= 0.0 && e.y + e.h <= 32.0);
                assert_eq!(e.color, rgba(HUESO.cursor, 1.0));
            }
        }
        // Enfocado, el estilo hueco también es un contorno.
        let q = cursor_quads(&cursor(0, CursorStyle::Hollow), true, &[cell("a")]);
        assert_eq!(q.over.len(), 4);
    }

    #[test]
    fn bar_cursor_over_text() {
        let q = cursor_quads(&cursor(1, CursorStyle::Bar), true, &[cell("a"), cell("b")]);
        assert_eq!(
            q.over,
            vec![Quad {
                x: 16.0,
                y: 0.0,
                w: 4.0,
                h: 32.0,
                color: rgba(HUESO.cursor, 1.0)
            }]
        );
        assert!(q.under.is_empty() && q.glyphs.is_empty());

        // A escala 1 mide 2 px, y nunca menos de 1.
        let mut out = RowQuads::default();
        let m1 = Metrics {
            scale: 1.0,
            ..metrics()
        };
        build_cursor(
            &cursor(0, CursorStyle::Bar),
            true,
            true,
            &m1,
            &HUESO,
            &mut out,
            &[cell("a")],
        );
        assert_eq!(out.over[0].w, 2.0);
        let mut out = RowQuads::default();
        let tiny = Metrics {
            scale: 0.2,
            ..metrics()
        };
        build_cursor(
            &cursor(0, CursorStyle::Bar),
            true,
            true,
            &tiny,
            &HUESO,
            &mut out,
            &[cell("a")],
        );
        assert_eq!(out.over[0].w, 1.0);
    }

    #[test]
    fn underline_cursor_sits_at_the_bottom() {
        let q = cursor_quads(&cursor(0, CursorStyle::Underline), true, &[cell("a")]);
        assert_eq!(q.over.len(), 1);
        let u = q.over[0];
        assert_eq!((u.x, u.w, u.y + u.h), (0.0, 16.0, 32.0));
    }

    #[test]
    fn wide_cursor_covers_two_cells() {
        let mut cells = vec![cell("a")];
        cells.extend(wide("界"));
        // Sobre la primera columna del ancho, y sobre la segunda (`wide`): las dos tapan las dos columnas.
        for c in [
            cursor(1, CursorStyle::Block),
            Cursor {
                wide: true,
                ..cursor(2, CursorStyle::Block)
            },
        ] {
            let q = cursor_quads(&c, true, &cells);
            assert_eq!((q.under[0].x, q.under[0].w), (16.0, 32.0), "{c:?}");
            assert_eq!(glyphs(&q), vec![("界", 16.0, 2)], "{c:?}");
        }
        let q = cursor_quads(&cursor(1, CursorStyle::Underline), true, &cells);
        assert_eq!(q.over[0].w, 32.0);
    }

    #[test]
    fn hidden_or_outside_cursor_draws_nothing() {
        let mut out = RowQuads::default();
        let c = cursor(0, CursorStyle::Block);
        build_cursor(&c, true, false, &metrics(), &HUESO, &mut out, &[cell("a")]);
        assert_eq!(out, RowQuads::default(), "parpadeo apagado");
        build_cursor(
            &cursor(5, CursorStyle::Block),
            true,
            true,
            &metrics(),
            &HUESO,
            &mut out,
            &[cell("a")],
        );
        assert_eq!(out, RowQuads::default(), "fuera de la fila");
    }
}
