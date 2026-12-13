//! Los divisores entre paneles: el lienzo que los dibuja y se queda con el clic, la zona donde se toman y el
//! encajado de un rect al px físico.

use iced::widget::canvas;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::app::{App, Message};
use crate::frame::contains;
use crate::layout::{Dir, Divider, Rect};
use crate::look;

/// A cuántos px lógicos del centro de un divisor se puede tomar.
const DIVIDER_GRAB: f32 = 4.0;

impl App {
    pub fn dividers(&self) -> Vec<Divider> {
        match self.tabs.get(self.active) {
            Some(tab) if !tab.zoom => tab.root.dividers(self.cuerpo()),
            _ => Vec::new(),
        }
    }
}

/// Lleva los bordes del rect a px físicos enteros: con un origen fraccional el atlas, que se muestrea sin
/// filtrado, puede titilar.
pub fn snap(r: Rect, scale: f32) -> Rect {
    let px = |v: f32| (v * scale).round() / scale;
    let (x, y) = (px(r.x), px(r.y));
    Rect {
        x,
        y,
        w: px(r.x + r.w) - x,
        h: px(r.y + r.h) - y,
    }
}

/// Si `p` cae a `DIVIDER_GRAB` px o menos del centro del divisor, a lo largo de él.
pub fn grabs(d: &Divider, p: Point) -> bool {
    let r = d.rect;
    match d.dir {
        Dir::Right => {
            (p.x - (r.x + r.w / 2.0)).abs() <= DIVIDER_GRAB && p.y >= r.y && p.y <= r.y + r.h
        }
        Dir::Down => {
            (p.y - (r.y + r.h / 2.0)).abs() <= DIVIDER_GRAB && p.x >= r.x && p.x <= r.x + r.w
        }
    }
}

/// Las líneas entre paneles, en la tinta al 13 %. También pone el cursor de cambiar tamaño sobre un divisor y se
/// queda con el clic, para que no empiece una selección en el panel de al lado.
pub struct Dividers {
    pub dividers: Vec<Divider>,
    pub dragging: Option<Dir>,
    /// El marco entre la terminal y la página (`App::divisor_de_la_pagina`): se toma como un divisor, y no lleva línea.
    pub pagina: Option<Rect>,
    pub scale: f32,
}

impl Dividers {
    fn at(&self, p: Point) -> Option<&Divider> {
        self.dividers.iter().find(|d| grabs(d, p))
    }

    fn en_la_pagina(&self, p: Point) -> bool {
        self.pagina.is_some_and(|r| contains(&r, p))
    }
}

impl canvas::Program<Message> for Dividers {
    type State = ();

    fn update(
        &self,
        _state: &mut (),
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        match event {
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let toma = self.at(p).is_some() || self.en_la_pagina(p);
                toma.then(canvas::Action::capture)
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        // A propósito del color de la rejilla y no `look::linea_suave`: el divisor sigue a la paleta de los paneles.
        let [r, g, b] = look::tema().rejilla.fg;
        let line = Color::from_rgba8(r, g, b, 0.13);
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        for d in &self.dividers {
            let r = snap(d.rect, self.scale);
            frame.fill_rectangle(Point::new(r.x, r.y), Size::new(r.w, r.h), line);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        _state: &(),
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let dir = self.dragging.or_else(|| {
            let p = cursor.position_in(bounds)?;
            let de_la_pagina = self.en_la_pagina(p).then_some(Dir::Right);
            self.at(p).map(|d| d.dir).or(de_la_pagina)
        });
        match dir {
            Some(Dir::Right) => mouse::Interaction::ResizingHorizontally,
            Some(Dir::Down) => mouse::Interaction::ResizingVertically,
            None => mouse::Interaction::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::GAP;

    #[test]
    fn snap_lands_on_physical_pixels() {
        let r = Rect {
            x: 400.3,
            y: 10.0,
            w: 399.4,
            h: 20.2,
        };
        for scale in [1.0, 1.5, 2.0] {
            let s = snap(r, scale);
            for v in [s.x, s.y, s.x + s.w, s.y + s.h] {
                assert!(
                    ((v * scale).round() - v * scale).abs() < 1e-3,
                    "{v} a {scale}"
                );
            }
            // No se corre más de medio px físico por borde.
            assert!((s.x - r.x).abs() <= 0.5 / scale + 1e-4);
            assert!((s.x + s.w - (r.x + r.w)).abs() <= 0.5 / scale + 1e-4);
        }
    }

    #[test]
    fn divider_grab_zone() {
        let d = Divider {
            path: vec![],
            dir: Dir::Right,
            rect: Rect {
                x: 400.0,
                y: 0.0,
                w: GAP,
                h: 600.0,
            },
        };
        assert!(grabs(&d, Point::new(400.5, 300.0)));
        assert!(grabs(&d, Point::new(404.5, 300.0)));
        assert!(grabs(&d, Point::new(396.5, 0.0)));
        assert!(!grabs(&d, Point::new(405.0, 300.0)));
        assert!(!grabs(&d, Point::new(400.5, 601.0)));
        let d = Divider {
            dir: Dir::Down,
            rect: Rect {
                x: 0.0,
                y: 100.0,
                w: 300.0,
                h: GAP,
            },
            ..d
        };
        assert!(grabs(&d, Point::new(10.0, 103.0)));
        assert!(!grabs(&d, Point::new(10.0, 106.0)));
    }
}
