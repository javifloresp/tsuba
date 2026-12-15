//! El haz de brillo de la pestaña cuyo agente trabaja, dibujado a mano en canvas: un tramo que avanza a lo largo de un
//! camino. En la activa el camino es el borde de su ficha en la placa (`frame::camino_de_la_ficha`); en las demás, una
//! pastilla alrededor de la ficha (`pastilla`).
//!
//! El perfil del boceto (un cónico: nada de 0° a 240°, el color a 330°, nada a 360°) se pone sobre el largo del camino,
//! no alrededor de un centro. El camino se aplana y se parte en trozos de hasta `PASO` px; cada trozo lleva la luz de su
//! punto medio en escalones de 1/`ESCALONES`, y los trozos seguidos del mismo escalón van en un solo trazo.

use iced::widget::canvas::path::lyon_path::PathEvent;
use iced::widget::canvas::path::lyon_path::iterator::PathIterator;
use iced::widget::canvas::{self, LineCap, Path, Stroke};
use iced::{Point, Rectangle, Renderer, Theme, mouse};

use crate::app::Message;
use crate::look::{self, fade};

/// El alfa del camino entero, quieto, con «reducir».
pub(crate) const QUIETO: f32 = 0.6;
/// Largo máximo de un trozo, en px.
pub(crate) const PASO: f32 = 2.0;
/// El alfa va en pasos de 1/`ESCALONES`.
pub(crate) const ESCALONES: f32 = 32.0;
/// La tolerancia con que se aplanan las curvas del camino, en px (la de `caras`).
const TOLERANCIA: f32 = 0.1;
/// Radio del aro de la pastilla: el de la ficha más el medio px que va por fuera.
const RADIO_DEL_ARO: f32 = 6.5;

/// El haz de una pestaña en un instante: dónde va su cabeza y cuánto se ve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Haz {
    /// Cuánto ha girado, en grados: una vuelta es recorrer el camino una vez. `None`: quieto, con «reducir».
    pub(crate) giro: Option<f32>,
    /// Cuánto se ve, de 0 a 1: aparece y se va fundiéndose.
    pub(crate) alfa: f32,
}

/// El cónico del boceto, de 0 a 1: nada de 0° a 240°, sube hasta 330° y se apaga a 360°.
pub(crate) fn perfil(grados: f32) -> f32 {
    let g = grados.rem_euclid(360.0);
    let a = if g < 240.0 {
        0.0
    } else if g < 330.0 {
        (g - 240.0) / 90.0
    } else {
        (360.0 - g) / 30.0
    };
    a.clamp(0.0, 1.0)
}

/// La luz del punto que está a `fraccion` (0..=1) del largo del camino, con el haz en `giro`. Con `giro` creciente la
/// cabeza avanza hacia el final del camino; lo que pasa de él entra por el principio (`luz(0, g) == luz(1, g)`).
pub(crate) fn luz(fraccion: f32, giro: f32) -> f32 {
    perfil((fraccion * 360.0 - giro).rem_euclid(360.0))
}

/// Las líneas de `camino` aplanado, sin las de largo 0, y si se cierra. El cierre de un camino cerrado cuenta como una
/// línea más.
fn lineas(camino: &Path) -> (Vec<(Point, Point)>, bool) {
    let punto = |p: iced::widget::canvas::path::lyon_path::math::Point| Point::new(p.x, p.y);
    let mut lineas = Vec::new();
    let mut cerrado = false;
    for event in camino.raw().iter().flattened(TOLERANCIA) {
        match event {
            PathEvent::Line { from, to } => lineas.push((punto(from), punto(to))),
            PathEvent::End { last, first, close } => {
                cerrado |= close;
                if close {
                    lineas.push((punto(last), punto(first)));
                }
            }
            _ => {}
        }
    }
    lineas.retain(|(a, b)| a != b);
    (lineas, cerrado)
}

/// Los trazos del haz en `giro` sobre `camino`: cada uno, sus puntos y su alfa (de 1/`ESCALONES` a 1, en escalones).
/// Los trozos sin luz no van. Dos tramos seguidos comparten la punta; en un camino cerrado, el último y el primero van
/// juntos si tienen el mismo escalón.
pub(crate) fn tramos(camino: &Path, giro: f32) -> Vec<(Vec<Point>, f32)> {
    let (lineas, cerrado) = lineas(camino);
    let total: f32 = lineas.iter().map(|(a, b)| a.distance(*b)).sum();
    let mut tramos: Vec<(Vec<Point>, f32)> = Vec::new();
    if total <= 0.0 {
        return tramos;
    }
    let mut andado = 0.0;
    for (a, b) in lineas {
        let largo = a.distance(b);
        let n = (largo / PASO).ceil().max(1.0) as usize;
        let mut desde = a;
        for k in 1..=n {
            let hasta = if k == n {
                b
            } else {
                let t = k as f32 / n as f32;
                Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
            };
            let medio = andado + largo * (k as f32 - 0.5) / n as f32;
            let alfa = (luz(medio / total, giro) * ESCALONES).round() / ESCALONES;
            match tramos.last_mut() {
                _ if alfa <= 0.0 => {}
                Some((puntos, escalon)) if *escalon == alfa && puntos.last() == Some(&desde) => {
                    puntos.push(hasta);
                }
                _ => tramos.push((vec![desde, hasta], alfa)),
            }
            desde = hasta;
        }
        andado += largo;
    }
    if cerrado
        && tramos.len() > 1
        && let (Some(primero), Some(ultimo)) = (tramos.first(), tramos.last())
        && primero.1 == ultimo.1
        && ultimo.0.last() == primero.0.first()
        && let Some((mut puntos, _)) = tramos.pop()
    {
        let primero = &mut tramos[0].0;
        puntos.extend_from_slice(&primero[1..]);
        *primero = puntos;
    }
    tramos
}

/// Pinta `haz` sobre `camino` con trazos de 1 px en hueso: un trazo por tramo o, quieto, el camino entero al `QUIETO`.
/// Con alfa 0 no pinta nada.
pub(crate) fn pintar(frame: &mut canvas::Frame, camino: &Path, haz: Haz) {
    if haz.alfa <= 0.0 {
        return;
    }
    let trazo = |a: f32| {
        Stroke::default()
            .with_color(fade(look::tinta(), a * haz.alfa))
            .with_width(1.0)
            .with_line_cap(LineCap::Butt)
    };
    let Some(giro) = haz.giro else {
        frame.stroke(camino, trazo(QUIETO));
        return;
    };
    for (puntos, a) in tramos(camino, giro) {
        let polilinea = Path::new(|b| {
            if let Some((primero, resto)) = puntos.split_first() {
                b.move_to(*primero);
                for p in resto {
                    b.line_to(*p);
                }
            }
        });
        frame.stroke(&polilinea, trazo(a));
    }
}

/// El aro alrededor de la ficha `r`: medio px fuera de ella, de radio `RADIO_DEL_ARO`, cerrado. Empieza arriba al centro
/// y va en el sentido del reloj.
pub(crate) fn pastilla(r: Rectangle) -> Path {
    let (x0, y0) = (r.x - 0.5, r.y - 0.5);
    let (x1, y1) = (r.x + r.width + 0.5, r.y + r.height + 0.5);
    let radio = RADIO_DEL_ARO.min((x1 - x0) / 2.0).min((y1 - y0) / 2.0);
    let p = Point::new;
    let inicio = p((x0 + x1) / 2.0, y0);
    Path::new(|b| {
        b.move_to(inicio);
        b.line_to(p(x1 - radio, y0));
        b.arc_to(p(x1, y0), p(x1, y0 + radio), radio);
        b.line_to(p(x1, y1 - radio));
        b.arc_to(p(x1, y1), p(x1 - radio, y1), radio);
        b.line_to(p(x0 + radio, y1));
        b.arc_to(p(x0, y1), p(x0, y1 - radio), radio);
        b.line_to(p(x0, y0 + radio));
        b.arc_to(p(x0, y0), p(x0 + radio, y0), radio);
        b.line_to(inicio);
        b.close();
    })
}

/// Los haces de las fichas que no van en la placa: una pastilla por ficha (su rect, en px del lienzo) con su haz.
pub(crate) struct Anillos(pub(crate) Vec<(Rectangle, Haz)>);

impl canvas::Program<Message> for Anillos {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        for &(r, haz) in &self.0 {
            pintar(&mut frame, &pastilla(r), haz);
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::canvas;
    use iced::{Fill, Size};

    use super::*;
    use crate::bindings::Os;
    use crate::chrome::{BAR, Chrome, RAIL};
    use crate::frame::{self, Lado, Plate, TAB_FLARE, paneles};
    use crate::header::tests::{is, px, render};
    use crate::look::{INK, NEGRO, sobre};

    /// Los extremos de cada línea del camino aplanado, en orden.
    fn aplanado(camino: &Path) -> Vec<Point> {
        let mut puntos = Vec::new();
        for event in camino.raw().iter().flattened(TOLERANCIA) {
            if let PathEvent::Line { from, to } = event {
                if puntos.is_empty() {
                    puntos.push(Point::new(from.x, from.y));
                }
                puntos.push(Point::new(to.x, to.y));
            }
        }
        puntos
    }

    fn largo(puntos: &[Point]) -> f32 {
        puntos.windows(2).map(|p| p[0].distance(p[1])).sum()
    }

    /// El alfa del tramo que pasa por `p`.
    fn alfa_en(tramos: &[(Vec<Point>, f32)], p: Point) -> Option<f32> {
        let sobre_el_trozo =
            |a: Point, b: Point| (a.distance(p) + p.distance(b) - a.distance(b)).abs() < 1e-3;
        tramos
            .iter()
            .find(|(puntos, _)| puntos.windows(2).any(|t| sobre_el_trozo(t[0], t[1])))
            .map(|(_, a)| *a)
    }

    /// Una ficha de 100 × 26 en (10, 10), en un lienzo de 120 × 46.
    const FICHA: Rectangle = Rectangle {
        x: 10.0,
        y: 10.0,
        width: 100.0,
        height: 26.0,
    };

    fn anillo(haz: Haz) -> Vec<u8> {
        render(
            canvas(Anillos(vec![(FICHA, haz)]))
                .width(Fill)
                .height(Fill)
                .into(),
            Size::new(120.0, 46.0),
        )
    }

    fn placa(haz: Option<Haz>) -> Vec<u8> {
        let plate = Plate {
            opacity: 1.0,
            tab: Some((300.0, 120.0)),
            pagina: None,
            haz,
            chrome: Chrome::new(Size::ZERO, Os::Mac),
            controls: Vec::new(),
            os: Os::Mac,
        };
        render(
            canvas(plate).width(Fill).height(Fill).into(),
            Size::new(1078.0, 811.0),
        )
    }

    #[test]
    fn the_beam_follows_the_profile_of_the_mock() {
        for (g, a) in [
            (0.0, 0.0),
            (120.0, 0.0),
            (239.9, 0.0),
            (285.0, 0.5),
            (330.0, 1.0),
            (345.0, 0.5),
            (359.99, 0.0),
        ] {
            assert!((perfil(g) - a).abs() < 1e-3, "{g}° → {}", perfil(g));
        }
        // La cabeza a 330/360 del largo con giro 0; avanza con el giro.
        assert!((luz(330.0 / 360.0, 0.0) - 1.0).abs() < 1e-3);
        assert!((luz(0.5, 0.0)).abs() < 1e-3);
        assert!((luz(0.5, 210.0) - 1.0).abs() < 1e-3); // (180 − 210) mod 360 = 330
    }

    #[test]
    fn the_beam_crosses_the_ends_without_a_jump() {
        for g in (0..360).step_by(7) {
            let g = g as f32;
            assert!((luz(0.0, g) - luz(1.0, g)).abs() < 1e-4, "{g}");
        }
    }

    #[test]
    fn the_beam_runs_only_along_the_tab() {
        let size = Size::new(1078.0, 811.0);
        let (x, w) = (300.0, 120.0);
        let camino = frame::camino_de_la_ficha(size, Some((x, w)), None).unwrap();
        let puntos = aplanado(&camino);
        // Empieza y termina en la orilla de arriba del panel (y = BAR), en los pies de las dos curvas.
        let cerca = |a: Point, b: Point| a.distance(b) < 1e-3;
        assert!(
            cerca(puntos[0], Point::new(x - TAB_FLARE, BAR)),
            "{:?}",
            puntos[0]
        );
        assert!(cerca(
            *puntos.last().unwrap(),
            Point::new(x + w + TAB_FLARE, BAR)
        ));
        // Nunca baja de la orilla de arriba del panel ni sale de la ficha y sus curvas.
        assert!(puntos.iter().all(|p| p.y <= BAR + 1e-3
            && p.x >= x - TAB_FLARE - 1e-3
            && p.x <= x + w + TAB_FLARE + 1e-3));
        // Sin ficha, de ancho 0, o donde la placa no la dibuja (pegada al riel), no hay camino.
        assert!(frame::camino_de_la_ficha(size, None, None).is_none());
        assert!(frame::camino_de_la_ficha(size, Some((x, 0.0)), None).is_none());
        assert!(frame::camino_de_la_ficha(size, Some((RAIL, w)), None).is_none());
        // Con página y la ficha sobre ella, el camino sale del borde de la página (y = BAR, x dentro de la página).
        let ancho = 400.0;
        let pagina = paneles(size, Some(ancho)).1.unwrap();
        let lado = Lado {
            ancho,
            hueco: false,
        };
        let sobre_la_pagina = (pagina.x + 100.0, w);
        let camino = frame::camino_de_la_ficha(size, Some(sobre_la_pagina), Some(lado)).unwrap();
        let puntos = aplanado(&camino);
        for p in [puntos[0], *puntos.last().unwrap()] {
            assert!((p.y - BAR).abs() < 1e-3, "{p:?}");
            assert!(pagina.x <= p.x && p.x <= pagina.x + pagina.w, "{p:?}");
        }
    }

    #[test]
    fn the_runs_are_few_and_quantized() {
        let camino =
            frame::camino_de_la_ficha(Size::new(1078.0, 811.0), Some((300.0, 120.0)), None)
                .unwrap();
        for camino in [camino, pastilla(FICHA)] {
            for g in [0.0, 90.0, 200.0, 333.0] {
                let t = tramos(&camino, g);
                assert!(t.len() <= 2 * ESCALONES as usize + 2, "{g}: {}", t.len());
                for (puntos, a) in &t {
                    assert!(puntos.len() >= 2 && *a > 0.0 && *a <= 1.0);
                    assert!(
                        ((a * ESCALONES).round() - a * ESCALONES).abs() < 1e-4,
                        "{a}"
                    );
                }
                // Dos tramos que se tocan nunca llevan el mismo escalón: irían en uno solo.
                assert!(
                    t.windows(2)
                        .filter(|p| p[0].0.last() == p[1].0.first())
                        .all(|p| p[0].1 != p[1].1),
                    "{g}: dos vecinos con el mismo escalón"
                );
            }
        }
    }

    #[test]
    fn the_beam_has_no_seams() {
        // Lo que se pide, no los px de tiny-skia: los tramos que se siguen comparten la punta exacta, sin huecos entre
        // ellos ni encimados, y juntos miden lo que mide la parte encendida del camino.
        let abierto =
            frame::camino_de_la_ficha(Size::new(1078.0, 811.0), Some((300.0, 120.0)), None)
                .unwrap();
        for (camino, cerrado) in [(abierto, false), (pastilla(FICHA), true)] {
            let total = largo(&aplanado(&camino));
            for g in (0..360).step_by(15) {
                let t = tramos(&camino, g as f32);
                // La parte encendida es un solo intervalo de la vuelta. En el camino abierto se corta una vez si la luz
                // pasa por donde termina y vuelve a empezar, y si no, ninguna. En la pastilla, cerrada, se cuenta
                // también del último tramo al primero: el único corte es la parte apagada.
                let se_corta =
                    |a: &(Vec<Point>, f32), b: &(Vec<Point>, f32)| a.0.last() != b.0.first();
                let mut cortes = t.windows(2).filter(|p| se_corta(&p[0], &p[1])).count();
                let esperados = if cerrado {
                    cortes += usize::from(se_corta(t.last().unwrap(), &t[0]));
                    1
                } else {
                    usize::from(luz(0.0, g as f32) > 1.0 / 64.0)
                };
                assert_eq!(cortes, esperados, "{g}: {cortes} cortes");
                // La luz redondeada pasa de 0 en 1/64: de 240° + 90/64 a 360° − 30/64. Cada orilla se corre a lo más
                // medio trozo.
                let encendido = (120.0 - 90.0 / 64.0 - 30.0 / 64.0) / 360.0 * total;
                let medido: f32 = t.iter().map(|(puntos, _)| largo(puntos)).sum();
                assert!(
                    (medido - encendido).abs() <= PASO,
                    "{g}: {medido} de {encendido}"
                );
            }
        }
    }

    #[test]
    fn the_ring_lights_where_the_beam_is() {
        // El aro va 0.5 px fuera de la ficha: el px de arriba al centro es la fila 9, donde empieza el camino.
        let (x, y) = (FICHA.x + FICHA.width / 2.0, FICHA.y - 1.0);
        let en_el_camino = Point::new(x + 0.5, FICHA.y - 0.5);
        let camino = pastilla(FICHA);
        let a = alfa_en(&tramos(&camino, 30.0), en_el_camino).unwrap();
        // `luz(0, 30)` = perfil(330): casi entera, salvo el escalón del punto medio del trozo.
        assert!(a > 0.9, "{a}");
        let encendido = |giro, alfa| px(&anillo(Haz { giro, alfa }), 120.0, x, y);
        let p = encendido(Some(30.0), 1.0);
        assert!(is(p, sobre(INK, a, NEGRO)), "{p:?}");
        let p = encendido(Some(30.0), 0.5);
        assert!(is(p, sobre(INK, a * 0.5, NEGRO)), "{p:?}");
        // A 180°, ahí no hay nada.
        assert!(alfa_en(&tramos(&camino, 180.0), en_el_camino).is_none());
        assert!(is(encendido(Some(180.0), 1.0), NEGRO));
        // Con alfa 0 no se traza nada.
        let apagado = anillo(Haz {
            giro: Some(30.0),
            alfa: 0.0,
        });
        assert!(apagado.chunks(4).all(|p| p[..3] == [0, 0, 0]));
        // Quieto, con «reducir»: todo el aro, arriba, abajo y a los lados.
        let quieto = anillo(Haz {
            giro: None,
            alfa: 1.0,
        });
        let (x0, x1) = (FICHA.x - 1.0, FICHA.x + FICHA.width);
        let (y0, y1) = (FICHA.y - 1.0, FICHA.y + FICHA.height);
        let medio = FICHA.y + FICHA.height / 2.0;
        for (x, y) in [(x, y0), (x, y1), (x0, medio), (x1, medio)] {
            let p = px(&quieto, 120.0, x, y);
            assert!(is(p, sobre(INK, QUIETO, NEGRO)), "({x}, {y}): {p:?}");
        }
    }

    #[test]
    fn the_plate_lights_the_tab_and_never_the_terminal() {
        let (x, w) = (300.0, 120.0);
        let sin = placa(None);
        // Lo de la placa lejos de la ficha y sus curvas: la orilla de arriba del panel, sus lados y su orilla de abajo.
        let lejos = |a: &[u8], b: &[u8]| {
            let (ancho, alto) = (1078usize, 811usize);
            (0..alto).all(|fila| {
                (0..ancho).all(|col| {
                    let cerca = (col as f32) >= x - TAB_FLARE - 2.0
                        && (col as f32) <= x + w + TAB_FLARE + 2.0
                        && (fila as f32) <= BAR + 2.0;
                    let at = (fila * ancho + col) * 4;
                    cerca || a[at..at + 4] == b[at..at + 4]
                })
            })
        };
        // giro 210: la cabeza a la mitad del camino, arriba al centro de la ficha.
        assert!((luz(0.5, 210.0) - 1.0).abs() < 1e-3);
        let luz_de = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        let arriba = |pixels: &[u8]| px(pixels, 1078.0, x + w / 2.0, 8.0);
        for giro in [Some(210.0), None] {
            let con = placa(Some(Haz { giro, alfa: 1.0 }));
            assert!(
                luz_de(arriba(&con)) > luz_de(arriba(&sin)),
                "{giro:?}: {:?} y {:?}",
                arriba(&con),
                arriba(&sin)
            );
        }
        for giro in [Some(0.0), Some(90.0), Some(210.0), Some(300.0), None] {
            let con = placa(Some(Haz { giro, alfa: 1.0 }));
            assert!(lejos(&con, &sin), "{giro:?}: pintó fuera de la ficha");
        }
    }
}
