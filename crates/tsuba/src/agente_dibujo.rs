//! El dibujo de cada agente, quieto: el de Claude son las cajas del boceto; los demás llevan el ícono de una terminal.

use iced::widget::canvas::{self, Canvas, Path};
use iced::widget::container;
use iced::{Color, Element, Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::app::Message;
use crate::icons::{icon, logo};
use crate::look::{self, fade};
use crate::salir::es_version;

/// Un agente que Tsuba reconoce por su programa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agente {
    Claude,
    Codex,
    Antigravity,
    Gemini,
    OpenCode,
}

impl Agente {
    /// El del programa en primer plano `programa`. Claude también se llama como su versión («2.1.341»).
    pub fn de(programa: &str) -> Option<Agente> {
        match programa {
            "claude" => Some(Agente::Claude),
            "codex" => Some(Agente::Codex),
            "agy" | "antigravity" => Some(Agente::Antigravity),
            "gemini" => Some(Agente::Gemini),
            "opencode" => Some(Agente::OpenCode),
            p => es_version(p).then_some(Agente::Claude),
        }
    }
}

/// La marca de una ficha, de `lado` px: el logo de su agente o, sin agente, una terminal. Claude va en su color y los
/// demás en `color`.
pub fn marca<'a>(agente: Option<Agente>, lado: f32, color: Color) -> Element<'a, Message> {
    let (nombre, color) = match agente {
        None => return icon("terminal-window", lado, color),
        Some(Agente::Claude) => ("claude", CLAUDE),
        Some(Agente::Codex) => ("codex", color),
        Some(Agente::Antigravity) => ("antigravity", color),
        Some(Agente::Gemini) => ("gemini", color),
        Some(Agente::OpenCode) => ("opencode", color),
    };
    logo(nombre, lado, color)
}

/// Lo que ocupa un dibujo, en px (`.cl` del boceto).
pub const ANCHO: f32 = 22.0;
const ALTO: f32 = 14.0;
/// La cuadrícula de las cajas (el `viewBox` de `#clawd` en el boceto).
const CUADROS: Size = Size::new(14.0, 9.0);
/// El cuerpo, los brazos y las patas: x, y, ancho y alto, en cuadros.
const CUERPO: [(f32, f32, f32, f32); 7] = [
    (2.0, 0.0, 10.0, 6.0),
    (0.0, 3.0, 2.0, 2.0),
    (12.0, 3.0, 2.0, 2.0),
    (2.0, 6.0, 1.0, 3.0),
    (4.0, 6.0, 1.0, 3.0),
    (9.0, 6.0, 1.0, 3.0),
    (11.0, 6.0, 1.0, 3.0),
];
const OJOS: [(f32, f32, f32, f32); 2] = [(3.0, 1.0, 1.0, 2.0), (10.0, 1.0, 1.0, 2.0)];
/// El color de Claude: es suyo, no del tema.
const CLAUDE: Color = Color::from_rgb8(0xd9, 0x77, 0x57);

/// El dibujo de `agent`, el de `Field::Event`, fundido con `alpha`.
pub fn dibujo<'a>(agent: &str, alpha: f32) -> Element<'a, Message> {
    if agent == "claude" {
        return Canvas::new(Claude { alpha })
            .width(ANCHO)
            .height(ALTO)
            .into();
    }
    container(icon("terminal-window", ALTO, fade(look::apagado(), alpha)))
        .center_x(ANCHO)
        .into()
}

struct Claude {
    alpha: f32,
}

impl canvas::Program<Message> for Claude {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        // A escala y centrado, como un SVG en su caja.
        let k = (bounds.width / CUADROS.width).min(bounds.height / CUADROS.height);
        let x0 = (bounds.width - CUADROS.width * k) / 2.0;
        // Las cajas de un color van en un solo trazo: sueltas, se vería la raya entre dos vecinas.
        let cajas = |cajas: &[(f32, f32, f32, f32)]| {
            Path::new(|p| {
                for &(x, y, w, h) in cajas {
                    p.rectangle(Point::new(x0 + x * k, y * k), Size::new(w * k, h * k));
                }
            })
        };
        frame.fill(&cajas(&CUERPO), fade(CLAUDE, self.alpha));
        frame.fill(&cajas(&OJOS), fade(look::negro(), self.alpha));
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::header::tests::{inked, is, px, render};
    use crate::look::MUTED;

    #[test]
    fn claude_is_the_mock_and_the_rest_a_terminal() {
        let size = Size::new(ANCHO, ALTO);
        let pinta = |agent, alpha| render(dibujo(agent, alpha), size);
        let claude = pinta("claude", 1.0);
        // Cada cuadro, a su mitad: 1 el cuerpo, 0 los ojos y lo de afuera.
        let boceto = [
            "00111111111100",
            "00101111110100",
            "00101111110100",
            "11111111111111",
            "11111111111111",
            "00111111111100",
            "00101000010100",
            "00101000010100",
            "00101000010100",
        ];
        let k = ALTO / CUADROS.height;
        let x0 = (ANCHO - CUADROS.width * k) / 2.0;
        for (y, fila) in boceto.iter().enumerate() {
            for (x, caja) in fila.bytes().enumerate() {
                let (cx, cy) = (x0 + (x as f32 + 0.5) * k, (y as f32 + 0.5) * k);
                let p = px(&claude, ANCHO, cx, cy);
                // Un px puede caer entre dos cuadros: se ve de qué lado queda.
                assert_eq!(p[0] > 110, caja == b'1', "({x}, {y}): {p:?}");
            }
        }
        // El cuerpo, de una pieza y en su color.
        assert!(is(px(&claude, ANCHO, 11.0, 4.0), CLAUDE));
        // Fundido del todo no se ve.
        let todo = (0.0, 0.0, ANCHO, ALTO);
        assert!(!inked(&pinta("claude", 0.0), ANCHO, todo));
        // Cualquier otro, aunque se llame casi igual, el ícono.
        let codex = pinta("codex", 1.0);
        assert!(inked(&codex, ANCHO, todo));
        assert_eq!(codex, pinta("Claude", 1.0));
        let rojo = u16::from(MUTED.into_rgba8()[0]) + 3;
        assert!(codex.chunks(4).all(|p| u16::from(p[0]) <= rojo));
    }
}
