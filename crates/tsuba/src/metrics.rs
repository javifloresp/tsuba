//! Tamaño de la celda en píxeles físicos enteros y cuántas columnas y filas caben.

use std::sync::PoisonError;

use cosmic_text::{Attrs, Buffer, FamilyOwned, Shaping};
use tsuba_term::GridSize;

use crate::font::FONTS;

/// Alto de la línea, en múltiplos del tamaño de la fuente, si la fuente no dice el suyo.
const LINE_HEIGHT: f32 = 1.2;

/// Entre qué múltiplos de la fuente se acepta el alto que ella misma dice: una fuente con medidas rotas no deja
/// renglones aplastados ni a medio metro.
const LINE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=2.0;

/// La única fuente de verdad del tamaño de la celda: la rejilla recibe estos valores y no los vuelve a calcular.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub font_px: f32,
    pub cell_w: u32,
    pub cell_h: u32,
    pub baseline: f32,
    pub scale: f32,
}

impl Metrics {
    /// `size` en puntos y `scale` el factor de la pantalla. El ancho de la celda es el avance de la `M` y el alto
    /// el renglón que dice la fuente (ascenso, descenso y espacio entre líneas), como en Alacritty y Ghostty; 1.2
    /// veces la fuente si no lo dice. Los dos se redondean a px físicos enteros para que los glifos no tiemblen
    /// contra los fondos. Con el alto de la fuente las líneas de caja (│) llegan justo de una fila a la otra.
    pub fn new(family: &FamilyOwned, size: f32, scale: f32) -> Metrics {
        let font_px = size * scale;
        // Un pánico en otro hilo no deja inservibles las fuentes: el FontSystem no queda a medias por eso.
        let mut guard = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        let fonts = &mut guard.system;
        let mut buffer = Buffer::new(
            fonts,
            cosmic_text::Metrics::new(font_px, font_px * LINE_HEIGHT),
        );
        buffer.set_text(
            fonts,
            "M",
            &Attrs::new().family(family.as_family()),
            Shaping::Advanced,
            None,
        );
        buffer.shape_until_scroll(fonts, false);
        let glyph = buffer
            .layout_runs()
            .next()
            .and_then(|run| run.glyphs.first())
            .map(|g| (g.w, g.font_id, g.font_weight));
        let advance = glyph.map_or(font_px * 0.6, |(w, _, _)| w);
        // El ascenso y el descenso se redondean hacia arriba cada uno, como FreeType en Alacritty: ninguna letra
        // queda recortada y el renglón sale igual de alto que allá.
        let line = glyph
            .and_then(|(_, id, weight)| fonts.get_font(id, weight))
            .map(|font| {
                let m = font.metrics();
                let px = font_px / f32::from(m.units_per_em);
                (m.ascent * px).ceil() + (-m.descent * px).ceil() + (m.leading * px).round()
            })
            .filter(|line| LINE_RANGE.contains(&(line / font_px)))
            .unwrap_or((font_px * LINE_HEIGHT).round());
        // Con el alto ya sabido, la línea base: cosmic-text centra el glifo en el renglón.
        buffer.set_metrics(fonts, cosmic_text::Metrics::new(font_px, line));
        buffer.shape_until_scroll(fonts, false);
        let run = buffer.layout_runs().next();
        // La línea base, medida desde arriba de la celda.
        let baseline = run.map_or(font_px, |run| run.line_y - run.line_top).round();
        Metrics {
            font_px,
            cell_w: (advance.round() as u32).max(1),
            cell_h: (line as u32).max(1),
            baseline,
            scale,
        }
    }

    /// Cuántas columnas y filas caben en un área de px lógicos. Nunca menos de 1×1.
    pub fn grid(&self, logical: (f32, f32)) -> (u16, u16) {
        // El margen absorbe el error de punto flotante cuando el área es un múltiplo exacto de la celda. `max` y no
        // `clamp` porque `max` convierte un NaN en 1.
        let fit = |px: f32, cell: u32| {
            (px * self.scale / cell as f32 + 1e-3)
                .floor()
                .max(1.0)
                .min(u16::MAX as f32)
        };
        (
            fit(logical.0, self.cell_w) as u16,
            fit(logical.1, self.cell_h) as u16,
        )
    }

    pub fn grid_size(&self, logical: (f32, f32)) -> GridSize {
        let (cols, rows) = self.grid(logical);
        GridSize {
            cols,
            rows,
            cell_w: self.cell_w,
            cell_h: self.cell_h,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mono(size: f32, scale: f32) -> Metrics {
        Metrics::new(&FamilyOwned::Monospace, size, scale)
    }

    #[test]
    fn cells_are_whole_device_pixels() {
        let m = mono(13.5, 2.0);
        assert_eq!(m.font_px, 27.0);
        // El renglón es el de la fuente, dentro de lo razonable.
        let ratio = m.cell_h as f32 / m.font_px;
        assert!(LINE_RANGE.contains(&ratio), "{m:?}");
        assert!(m.cell_w > 0);
        assert_eq!(m.baseline, m.baseline.round());
        assert!(m.baseline > 0.0 && m.baseline <= m.cell_h as f32);
    }

    #[test]
    fn metrics_follow_scale_factor() {
        let a = mono(13.5, 1.0);
        let b = mono(13.5, 2.0);
        assert!(b.cell_w.abs_diff(a.cell_w * 2) <= 1, "{a:?} {b:?}");
        assert!(b.cell_h.abs_diff(a.cell_h * 2) <= 1, "{a:?} {b:?}");
    }

    #[test]
    fn grid_never_below_one() {
        let m = mono(13.5, 2.0);
        assert_eq!(m.grid((0.0, 0.0)), (1, 1));
        assert_eq!(m.grid((-5.0, f32::NAN)), (1, 1));
    }

    #[test]
    fn grid_divides_physical_pixels() {
        let m = mono(13.5, 2.0);
        // 80×24 celdas exactas, en px lógicos.
        let logical = (m.cell_w as f32 * 80.0 / 2.0, m.cell_h as f32 * 24.0 / 2.0);
        assert_eq!(m.grid(logical), (80, 24));
        assert_eq!(
            m.grid_size(logical),
            GridSize {
                cols: 80,
                rows: 24,
                cell_w: m.cell_w,
                cell_h: m.cell_h
            }
        );
    }
}
