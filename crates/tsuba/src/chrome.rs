//! Las franjas de la ventana: el encabezado, el pie, el riel y el cuerpo donde van los paneles. Es puro: una sola
//! función reparte la ventana y todo lo demás lee de ahí. Todo se mide en px lógicos de la ventana.

use iced::Size;

use crate::bindings::Os;
use crate::layout::Rect;

/// El eje de la esquina de arriba a la izquierda: a esta distancia de los dos bordes cae el centro del semáforo rojo en la
/// Mac (`input::lower_lights`). Es la línea media de la marca y de las fichas, y la del riel (Javier, 12-dic).
pub const AXIS: f32 = 26.0;
/// Alto del encabezado, el de Raccoon.
pub const BAR: f32 = 44.0;
/// Alto del pie: la barra de 32 px (`.foot` del boceto) y el marco de abajo.
pub const FOOT: f32 = 32.0 + PANEL_GAP;
/// Ancho del riel, a la izquierda.
pub const RAIL: f32 = 2.0 * AXIS;
/// Lo que se reserva en la Mac para los semáforos, a la izquierda del encabezado.
pub const LIGHTS: f32 = 102.0;
/// Margen entre el cuerpo y el riel o el borde derecho; arriba y abajo va la mitad.
pub const INSET: f32 = 22.0;

/// El marco que se ve a la derecha y abajo de la terminal, como en Raccoon.
pub const PANEL_GAP: f32 = 6.0;

/// La mitad del ancho del samurái de la marca: en Linux su centro cae en el eje del riel.
const SAMURAI_HALF: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chrome {
    pub header: Rect,
    pub footer: Rect,
    pub rail: Rect,
    /// El área de los paneles.
    pub body: Rect,
    /// Dónde empieza la marca en el encabezado.
    pub brand_x: f32,
}

impl Chrome {
    /// Reparte `window`. Una ventana más chica que las franjas juntas da un cuerpo de 0 × 0, nunca negativo: la
    /// rejilla le pone al menos una celda (`Metrics::grid`).
    pub fn new(window: Size, os: Os) -> Chrome {
        let (w, h) = (window.width, window.height);
        Chrome {
            header: Rect {
                x: 0.0,
                y: 0.0,
                w,
                h: BAR,
            },
            footer: Rect {
                x: 0.0,
                y: h - FOOT,
                w,
                h: FOOT,
            },
            rail: Rect {
                x: 0.0,
                y: BAR,
                w: RAIL,
                h: (h - BAR - FOOT).max(0.0),
            },
            body: Rect {
                x: RAIL + INSET,
                y: BAR + INSET / 2.0,
                w: (w - RAIL - 2.0 * INSET).max(0.0),
                h: (h - BAR - FOOT - INSET).max(0.0),
            },
            brand_x: match os {
                Os::Mac => LIGHTS,
                Os::Linux => RAIL / 2.0 - SAMURAI_HALF,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::dividers::snap;
    use crate::metrics::Metrics;

    const W: f32 = 800.0;
    const H: f32 = 600.0;

    fn chrome(w: f32, h: f32) -> Chrome {
        Chrome::new(Size::new(w, h), Os::Linux)
    }

    #[test]
    fn header_and_footer_span_the_window() {
        let c = chrome(W, H);
        assert_eq!(c.header.h, BAR);
        assert_eq!(c.footer.h, FOOT);
        for bar in [c.header, c.footer] {
            assert_eq!((bar.x, bar.w), (0.0, W));
        }
        assert_eq!(c.header.y, 0.0);
        assert_eq!(c.footer.y + c.footer.h, H);
        // El riel va entre los dos.
        assert_eq!((c.rail.y, c.rail.y + c.rail.h), (BAR, H - FOOT));
    }

    #[test]
    fn the_footer_is_38_px() {
        for os in [Os::Linux, Os::Mac] {
            let c = Chrome::new(Size::new(1200.0, 800.0), os);
            assert_eq!((c.footer.y, c.footer.h), (762.0, 38.0), "{os:?}");
        }
    }

    #[test]
    fn body_has_equal_side_insets() {
        let b = chrome(W, H).body;
        assert_eq!(b.x - RAIL, INSET);
        assert_eq!(W - (b.x + b.w), INSET);
        // Arriba y abajo, la mitad.
        assert_eq!(b.y - BAR, INSET / 2.0);
        assert_eq!((H - FOOT) - (b.y + b.h), INSET / 2.0);
    }

    #[test]
    fn mac_reserves_the_lights() {
        let size = Size::new(W, H);
        assert_eq!(Chrome::new(size, Os::Mac).brand_x, LIGHTS);
        assert_eq!(
            Chrome::new(size, Os::Linux).brand_x + SAMURAI_HALF,
            RAIL / 2.0
        );
    }

    #[test]
    fn the_bars_share_the_axis_of_the_lights() {
        // Javier, 12-dic, con Raccoon de referencia: el semáforo rojo, a la misma distancia de arriba que de la
        // izquierda, sobre el eje del riel, y en la línea media de la marca y de las fichas.
        assert_eq!((BAR, RAIL), (44.0, 52.0));
        assert_eq!(RAIL / 2.0, AXIS);
        assert_eq!(crate::header::PILL_Y + crate::header::PILL_H / 2.0, AXIS);
    }

    proptest! {
        #[test]
        fn chrome_never_below_one_cell(w in 0f32..4000., h in 0f32..3000.) {
            // La celda más chica: 9 × 18 px.
            let m = Metrics {
                font_px: 15.0,
                cell_w: 9,
                cell_h: 18,
                baseline: 14.0,
                scale: 1.0,
            };
            for os in [Os::Linux, Os::Mac] {
                let body = Chrome::new(Size::new(w, h), os).body;
                prop_assert!(body.w >= 0.0 && body.h >= 0.0, "{body:?}");
                // El mismo camino que la app: el cuerpo encajado al px y luego su rejilla.
                let r = snap(body, m.scale);
                let size = m.grid_size((r.w, r.h));
                prop_assert!(size.cols >= 1 && size.rows >= 1, "{body:?} -> {size:?}");
            }
        }
    }
}
