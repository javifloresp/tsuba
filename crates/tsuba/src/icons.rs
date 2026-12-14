//! Los íconos de Phosphor (regular, MIT: `assets/icons/LICENSE`), vendorizados en `assets/icons/<nombre>.svg`. Solo los
//! que se usan. Salen de los bocetos, menos `x-circle`, `globe`, `caret-down` y `caret-up`, que no están en ninguno:
//! son de github.com/phosphor-icons/core, `assets/regular`, en el commit `0c99124b394356fc8180d3ec020d89625b484a2e`,
//! cuyo `package.json` dice 2.1.1 (esa versión no tiene etiqueta).
//!
//! No pasan por un lector de SVG (la feature `svg` de iced trae resvg y otra versión de png, gif, kurbo y zune;
//! Ruling R31): de cada archivo se toma el `d` de su único `<path>`, se lee aquí (`parse`) y se rellena en un
//! `canvas` con la regla «nonzero», sin trazo, como dibuja el navegador un ícono «regular» de Phosphor, que es un
//! contorno relleno. Los arcos se vuelven curvas cúbicas con lyon, el que ya trae iced para sus `Path`.

use std::sync::LazyLock;

use iced::widget::canvas::path::lyon_path::geom::{
    Angle, ArcFlags, SvgArc, euclid::default::Vector2D, point,
};
use iced::widget::canvas::{self, Fill, Path, fill};
use iced::widget::space;
use iced::{Color, Element, Point, Rectangle, Renderer, Theme, mouse};

use crate::app::Message;

/// El lado del `viewBox` de Phosphor: `0 0 256 256`.
const VIEW: f32 = 256.0;

/// Un tramo de un `d`, en absolutas, con los arcos ya hechos cúbicas.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seg {
    Move(Point),
    Line(Point),
    Cubic(Point, Point, Point),
    Quad(Point, Point),
    Close,
}

/// Un ícono por nombre: sus tramos, o `None` si no se pudo leer, y entonces se ve como la caja vacía.
type Icon = (&'static str, Option<Vec<Seg>>);

/// Cada ícono se lee una vez.
static ICONS: LazyLock<Vec<Icon>> = LazyLock::new(|| {
    [
        ("x", include_str!("../assets/icons/x.svg")),
        ("sign-out", include_str!("../assets/icons/sign-out.svg")),
        ("pulse", include_str!("../assets/icons/pulse.svg")),
        (
            "git-pull-request",
            include_str!("../assets/icons/git-pull-request.svg"),
        ),
        ("record", include_str!("../assets/icons/record.svg")),
        ("git-merge", include_str!("../assets/icons/git-merge.svg")),
        ("check", include_str!("../assets/icons/check.svg")),
        ("git-branch", include_str!("../assets/icons/git-branch.svg")),
        (
            "terminal-window",
            include_str!("../assets/icons/terminal-window.svg"),
        ),
        (
            "arrow-square-out",
            include_str!("../assets/icons/arrow-square-out.svg"),
        ),
        ("folder", include_str!("../assets/icons/folder.svg")),
        ("play", include_str!("../assets/icons/play.svg")),
        (
            "check-circle",
            include_str!("../assets/icons/check-circle.svg"),
        ),
        ("x-circle", include_str!("../assets/icons/x-circle.svg")),
        ("copy", include_str!("../assets/icons/copy.svg")),
        ("plus", include_str!("../assets/icons/plus.svg")),
        ("globe", include_str!("../assets/icons/globe.svg")),
        ("caret-down", include_str!("../assets/icons/caret-down.svg")),
        ("caret-up", include_str!("../assets/icons/caret-up.svg")),
        ("arrow-left", include_str!("../assets/icons/arrow-left.svg")),
        (
            "arrow-right",
            include_str!("../assets/icons/arrow-right.svg"),
        ),
        (
            "arrow-clockwise",
            include_str!("../assets/icons/arrow-clockwise.svg"),
        ),
    ]
    .into_iter()
    .map(|(name, svg)| (name, path_data(svg).and_then(|d| parse(d).ok())))
    .collect()
});

/// El lado del `viewBox` de los logos de los agentes: `0 0 24 24`.
const VIEW_AGENTES: f32 = 24.0;

/// Los logos de los agentes (Lobe Icons, MIT: `assets/icons/agentes/LICENSE`). Cada uno se lee una vez.
static AGENTES: LazyLock<Vec<Icon>> = LazyLock::new(|| {
    [
        ("claude", include_str!("../assets/icons/agentes/claude.svg")),
        ("codex", include_str!("../assets/icons/agentes/codex.svg")),
        (
            "antigravity",
            include_str!("../assets/icons/agentes/antigravity.svg"),
        ),
        ("gemini", include_str!("../assets/icons/agentes/gemini.svg")),
        (
            "opencode",
            include_str!("../assets/icons/agentes/opencode.svg"),
        ),
    ]
    .into_iter()
    .map(|(name, svg)| (name, path_data(svg).and_then(|d| parse(d).ok())))
    .collect()
});

/// El `d` del primer `<path>` de un SVG.
fn path_data(svg: &str) -> Option<&str> {
    let start = svg.find(" d=\"")? + 4;
    let len = svg[start..].find('"')?;
    Some(&svg[start..start + len])
}

/// El ícono `name` en una caja de `size` px de lado, relleno de `color`. Un nombre que no está (como uno que manda un
/// plugin y la app no trae), o uno que no se pudo leer, da la caja vacía.
pub fn icon<'a>(name: &str, size: f32, color: Color) -> Element<'a, Message> {
    girado(name, size, color, 0.0)
}

/// Como `icon`, girado `giro` radianes sobre su centro, en el sentido del reloj (`rotate` de CSS): la flecha de lo que
/// se abre gira mientras se abre.
pub fn girado<'a>(name: &str, size: f32, color: Color, giro: f32) -> Element<'a, Message> {
    de(&ICONS, name, size, color, VIEW, fill::Rule::NonZero, giro)
}

/// El logo del agente `name`, como `icon`.
pub fn logo<'a>(name: &str, size: f32, color: Color) -> Element<'a, Message> {
    // Sus huecos (los ojos de Claude) van en el mismo trazo, sin importar hacia dónde giran.
    de(
        &AGENTES,
        name,
        size,
        color,
        VIEW_AGENTES,
        fill::Rule::EvenOdd,
        0.0,
    )
}

fn de<'a>(
    de: &'static [Icon],
    name: &str,
    size: f32,
    color: Color,
    view: f32,
    rule: fill::Rule,
    giro: f32,
) -> Element<'a, Message> {
    match de.iter().find(|(n, _)| *n == name) {
        Some((_, Some(segs))) => canvas::Canvas::new(Shape {
            segs,
            color,
            view,
            rule,
            giro,
        })
        .width(size)
        .height(size)
        .into(),
        _ => space().width(size).height(size).into(),
    }
}

/// Un ícono leído, del color que se pidió, girado `giro` radianes sobre su centro.
struct Shape {
    segs: &'static [Seg],
    color: Color,
    view: f32,
    rule: fill::Rule,
    giro: f32,
}

impl canvas::Program<Message> for Shape {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let k = bounds.width.min(bounds.height) / self.view;
        let (seno, coseno) = self.giro.sin_cos();
        let c = self.view / 2.0;
        let path = build(self.segs, |p| {
            // En la pantalla y crece hacia abajo: un giro positivo va con el reloj.
            let (x, y) = (p.x - c, p.y - c);
            let (x, y) = (x * coseno - y * seno + c, x * seno + y * coseno + c);
            Point::new(x * k, y * k)
        });
        frame.fill(
            &path,
            Fill {
                style: canvas::Style::Solid(self.color),
                rule: self.rule,
            },
        );
        vec![frame.into_geometry()]
    }
}

/// Los tramos como un `Path` de iced, cada punto pasado por `at`.
fn build(segs: &[Seg], at: impl Fn(Point) -> Point) -> Path {
    Path::new(|b| {
        for seg in segs {
            match *seg {
                Seg::Move(p) => b.move_to(at(p)),
                Seg::Line(p) => b.line_to(at(p)),
                Seg::Cubic(c1, c2, p) => b.bezier_curve_to(at(c1), at(c2), at(p)),
                Seg::Quad(c, p) => b.quadratic_curve_to(at(c), at(p)),
                Seg::Close => b.close(),
            }
        }
    })
}

/// El `d` completo de un `<path>` de SVG como un `Path` de iced, en las coordenadas del propio `d`. `None` si no se
/// pudo leer (`parse`). Lo usan las caras de los proyectos (`caras.rs`) para los SVG de los repos.
pub fn trazo(d: &str) -> Option<Path> {
    parse(d).ok().map(|segs| build(&segs, |p| p))
}

/// Lee el `d` de un `<path>` de SVG: M L H V C S Q T A Z, en absolutas y relativas, con sus repeticiones implícitas.
/// Lo que no entiende (otra letra, un número cortado, una bandera que no es 0 ni 1, un `d` vacío o que no empieza con
/// M) es un error; nunca entra en pánico.
fn parse(d: &str) -> Result<Vec<Seg>, String> {
    let mut r = Reader {
        s: d.as_bytes(),
        i: 0,
    };
    let mut segs = Vec::new();
    let mut cur = Point::ORIGIN;
    let mut start = Point::ORIGIN;
    // El segundo control de la última cúbica y el control de la última cuadrática, para S y T.
    let mut last_cubic: Option<Point> = None;
    let mut last_quad: Option<Point> = None;
    let mut prev: Option<u8> = None;
    loop {
        r.skip();
        let Some(&next) = r.s.get(r.i) else { break };
        let c = if next.is_ascii_alphabetic() {
            r.i += 1;
            next
        } else {
            match prev {
                Some(b'M') => b'L',
                Some(b'm') => b'l',
                Some(b'Z' | b'z') | None => {
                    return Err(format!("un número sin comando en {}", r.i));
                }
                Some(c) => c,
            }
        };
        if prev.is_none() && !matches!(c, b'M' | b'm') {
            return Err("el trazo no empieza con M".into());
        }
        let base = if c.is_ascii_lowercase() {
            cur
        } else {
            Point::ORIGIN
        };
        let pt = |r: &mut Reader<'_>| -> Result<Point, String> {
            Ok(Point::new(base.x + r.number()?, base.y + r.number()?))
        };
        let (mut cubic, mut quad) = (None, None);
        match c.to_ascii_uppercase() {
            b'M' => {
                cur = pt(&mut r)?;
                start = cur;
                segs.push(Seg::Move(cur));
            }
            b'L' => {
                cur = pt(&mut r)?;
                segs.push(Seg::Line(cur));
            }
            b'H' => {
                cur = Point::new(base.x + r.number()?, cur.y);
                segs.push(Seg::Line(cur));
            }
            b'V' => {
                cur = Point::new(cur.x, base.y + r.number()?);
                segs.push(Seg::Line(cur));
            }
            b'C' | b'S' => {
                let c1 = if c.eq_ignore_ascii_case(&b'C') {
                    pt(&mut r)?
                } else {
                    last_cubic.map_or(cur, |c2| mirror(c2, cur))
                };
                let c2 = pt(&mut r)?;
                cur = pt(&mut r)?;
                segs.push(Seg::Cubic(c1, c2, cur));
                cubic = Some(c2);
            }
            b'Q' | b'T' => {
                let c1 = if c.eq_ignore_ascii_case(&b'Q') {
                    pt(&mut r)?
                } else {
                    last_quad.map_or(cur, |q| mirror(q, cur))
                };
                cur = pt(&mut r)?;
                segs.push(Seg::Quad(c1, cur));
                quad = Some(c1);
            }
            b'A' => {
                let (rx, ry, rotation) = (r.number()?, r.number()?, r.number()?);
                let flags = ArcFlags {
                    large_arc: r.flag()?,
                    sweep: r.flag()?,
                };
                let to = pt(&mut r)?;
                let arc = SvgArc {
                    from: point(cur.x, cur.y),
                    to: point(to.x, to.y),
                    radii: Vector2D::new(rx.abs(), ry.abs()),
                    x_rotation: Angle::degrees(rotation),
                    flags,
                };
                arc.for_each_cubic_bezier(&mut |b| {
                    segs.push(Seg::Cubic(
                        Point::new(b.ctrl1.x, b.ctrl1.y),
                        Point::new(b.ctrl2.x, b.ctrl2.y),
                        Point::new(b.to.x, b.to.y),
                    ));
                });
                cur = to;
            }
            b'Z' => {
                segs.push(Seg::Close);
                cur = start;
            }
            _ => return Err(format!("el comando «{}» no existe", char::from(c))),
        }
        last_cubic = cubic;
        last_quad = quad;
        prev = Some(c);
    }
    if segs.is_empty() {
        return Err("el trazo está vacío".into());
    }
    Ok(segs)
}

/// `p` reflejado en `about`: el primer control de S y T.
fn mirror(p: Point, about: Point) -> Point {
    Point::new(2.0 * about.x - p.x, 2.0 * about.y - p.y)
}

/// Lo que falta por leer de un `d`.
struct Reader<'a> {
    s: &'a [u8],
    i: usize,
}

impl Reader<'_> {
    /// Salta espacios y comas.
    fn skip(&mut self) {
        while self
            .s
            .get(self.i)
            .is_some_and(|b| b.is_ascii_whitespace() || *b == b',')
        {
            self.i += 1;
        }
    }

    fn digits(&mut self) -> usize {
        let from = self.i;
        while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
            self.i += 1;
        }
        self.i - from
    }

    /// Un número: signo, enteros, decimales y exponente. «8-8» son dos números y «.5.5» también.
    fn number(&mut self) -> Result<f32, String> {
        self.skip();
        let from = self.i;
        if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
            self.i += 1;
        }
        let mut digits = self.digits();
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            digits += self.digits();
        }
        if digits == 0 {
            return Err(format!("falta un número en {from}"));
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            let mark = self.i;
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'-' | b'+')) {
                self.i += 1;
            }
            if self.digits() == 0 {
                self.i = mark;
                return Err(format!("un exponente sin cifras en {mark}"));
            }
        }
        std::str::from_utf8(&self.s[from..self.i])
            .ok()
            .and_then(|n| n.parse::<f32>().ok())
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("un número que no se lee en {from}"))
    }

    /// Una bandera de un arco: un solo 0 o 1, aunque venga pegada a lo que sigue.
    fn flag(&mut self) -> Result<bool, String> {
        self.skip();
        let flag = match self.s.get(self.i) {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err(format!("una bandera que no es 0 ni 1 en {}", self.i)),
        };
        self.i += 1;
        Ok(flag)
    }
}

#[cfg(test)]
mod tests {
    use iced::Size;
    use iced::widget::row;

    use super::*;
    use crate::header::tests::render;
    use crate::look::INK;

    /// Los doce íconos del boceto `proyectos-github-sesiones.html` y los cinco nuevos de `barra-panel-markdown.html`
    /// (sus `<symbol>`), tal cual, y `x-circle`.
    const MOCK: [(&str, &str); 24] = [
        // Los de la página de una pestaña, de la misma colección (Phosphor).
        (
            "globe",
            "M128,24h0A104,104,0,1,0,232,128,104.12,104.12,0,0,0,128,24Zm88,104a87.61,87.61,0,0,1-3.33,24H174.16a157.44,157.44,0,0,0,0-48h38.51A87.61,87.61,0,0,1,216,128ZM102,168H154a115.11,115.11,0,0,1-26,45A115.27,115.27,0,0,1,102,168Zm-3.9-16a140.84,140.84,0,0,1,0-48h59.88a140.84,140.84,0,0,1,0,48ZM40,128a87.61,87.61,0,0,1,3.33-24H81.84a157.44,157.44,0,0,0,0,48H43.33A87.61,87.61,0,0,1,40,128ZM154,88H102a115.11,115.11,0,0,1,26-45A115.27,115.27,0,0,1,154,88Zm52.33,0H170.71a135.28,135.28,0,0,0-22.3-45.6A88.29,88.29,0,0,1,206.37,88ZM107.59,42.4A135.28,135.28,0,0,0,85.29,88H49.63A88.29,88.29,0,0,1,107.59,42.4ZM49.63,168H85.29a135.28,135.28,0,0,0,22.3,45.6A88.29,88.29,0,0,1,49.63,168Zm98.78,45.6a135.28,135.28,0,0,0,22.3-45.6h35.66A88.29,88.29,0,0,1,148.41,213.6Z",
        ),
        (
            "arrow-left",
            "M224,128a8,8,0,0,1-8,8H59.31l58.35,58.34a8,8,0,0,1-11.32,11.32l-72-72a8,8,0,0,1,0-11.32l72-72a8,8,0,0,1,11.32,11.32L59.31,120H216A8,8,0,0,1,224,128Z",
        ),
        (
            "arrow-right",
            "M221.66,133.66l-72,72a8,8,0,0,1-11.32-11.32L196.69,136H40a8,8,0,0,1,0-16H196.69L138.34,61.66a8,8,0,0,1,11.32-11.32l72,72A8,8,0,0,1,221.66,133.66Z",
        ),
        (
            "arrow-clockwise",
            "M240,56v48a8,8,0,0,1-8,8H184a8,8,0,0,1,0-16H211.4L184.81,71.64l-.25-.24a80,80,0,1,0-1.67,114.78,8,8,0,0,1,11,11.63A95.44,95.44,0,0,1,128,224h-1.32A96,96,0,1,1,195.75,60L224,85.8V56a8,8,0,1,1,16,0Z",
        ),
        (
            "magnifying-glass",
            "M229.66,218.34l-50.07-50.06a88.11,88.11,0,1,0-11.31,11.31l50.06,50.07a8,8,0,0,0,11.32-11.32ZM40,112a72,72,0,1,1,72,72A72.08,72.08,0,0,1,40,112Z",
        ),
        (
            "git-pull-request",
            "M104,64A32,32,0,1,0,64,95v66a32,32,0,1,0,16,0V95A32.06,32.06,0,0,0,104,64ZM56,64A16,16,0,1,1,72,80,16,16,0,0,1,56,64ZM88,192a16,16,0,1,1-16-16A16,16,0,0,1,88,192Zm120-31V110.63a23.85,23.85,0,0,0-7-17L163.31,56H192a8,8,0,0,0,0-16H144a8,8,0,0,0-8,8V96a8,8,0,0,0,16,0V67.31L189.66,105a8,8,0,0,1,2.34,5.66V161a32,32,0,1,0,16,0Zm-8,47a16,16,0,1,1,16-16A16,16,0,0,1,200,208Z",
        ),
        (
            "bell",
            "M221.8,175.94C216.25,166.38,208,139.33,208,104a80,80,0,1,0-160,0c0,35.34-8.26,62.38-13.81,71.94A16,16,0,0,0,48,200H88.81a40,40,0,0,0,78.38,0H208a16,16,0,0,0,13.8-24.06ZM128,216a24,24,0,0,1-22.62-16h45.24A24,24,0,0,1,128,216ZM48,184c7.7-13.24,16-43.92,16-80a64,64,0,1,1,128,0c0,36.05,8.28,66.73,16,80Z",
        ),
        (
            "record",
            "M128,24A104,104,0,1,0,232,128,104.11,104.11,0,0,0,128,24Zm0,192a88,88,0,1,1,88-88A88.1,88.1,0,0,1,128,216Zm0-160a72,72,0,1,0,72,72A72.08,72.08,0,0,0,128,56Zm0,128a56,56,0,1,1,56-56A56.06,56.06,0,0,1,128,184Z",
        ),
        (
            "git-merge",
            "M208,112a32.05,32.05,0,0,0-30.69,23l-42.21-6a8,8,0,0,1-4.95-2.71L94.43,84.55A32,32,0,1,0,72,87v82a32,32,0,1,0,16,0V101.63l30,35a24,24,0,0,0,14.83,8.14l44,6.28A32,32,0,1,0,208,112ZM64,56A16,16,0,1,1,80,72,16,16,0,0,1,64,56ZM96,200a16,16,0,1,1-16-16A16,16,0,0,1,96,200Zm112-40a16,16,0,1,1,16-16A16,16,0,0,1,208,160Z",
        ),
        (
            "check",
            "M229.66,77.66l-128,128a8,8,0,0,1-11.32,0l-56-56a8,8,0,0,1,11.32-11.32L96,188.69,218.34,66.34a8,8,0,0,1,11.32,11.32Z",
        ),
        (
            "git-branch",
            "M232,64a32,32,0,1,0-40,31v17a8,8,0,0,1-8,8H96a23.84,23.84,0,0,0-8,1.38V95a32,32,0,1,0-16,0v66a32,32,0,1,0,16,0V144a8,8,0,0,1,8-8h88a24,24,0,0,0,24-24V95A32.06,32.06,0,0,0,232,64ZM64,64A16,16,0,1,1,80,80,16,16,0,0,1,64,64ZM96,192a16,16,0,1,1-16-16A16,16,0,0,1,96,192ZM200,80a16,16,0,1,1,16-16A16,16,0,0,1,200,80Z",
        ),
        (
            "terminal-window",
            "M128,128a8,8,0,0,1-3,6.25l-40,32a8,8,0,1,1-10-12.5L107.19,128,75,102.25a8,8,0,1,1,10-12.5l40,32A8,8,0,0,1,128,128Zm48,24H136a8,8,0,0,0,0,16h40a8,8,0,0,0,0-16Zm56-96V200a16,16,0,0,1-16,16H40a16,16,0,0,1-16-16V56A16,16,0,0,1,40,40H216A16,16,0,0,1,232,56ZM216,200V56H40V200H216Z",
        ),
        (
            "arrow-square-out",
            "M224,104a8,8,0,0,1-16,0V59.32l-66.33,66.34a8,8,0,0,1-11.32-11.32L196.68,48H152a8,8,0,0,1,0-16h64a8,8,0,0,1,8,8Zm-40,24a8,8,0,0,0-8,8v72H48V80h72a8,8,0,0,0,0-16H48A16,16,0,0,0,32,80V208a16,16,0,0,0,16,16H176a16,16,0,0,0,16-16V136A8,8,0,0,0,184,128Z",
        ),
        (
            "x",
            "M205.66,194.34a8,8,0,0,1-11.32,11.32L128,139.31,61.66,205.66a8,8,0,0,1-11.32-11.32L116.69,128,50.34,61.66A8,8,0,0,1,61.66,50.34L128,116.69l66.34-66.35a8,8,0,0,1,11.32,11.32L139.31,128Z",
        ),
        (
            "sign-out",
            "M120,216a8,8,0,0,1-8,8H48a8,8,0,0,1-8-8V40a8,8,0,0,1,8-8h64a8,8,0,0,1,0,16H56V208h56A8,8,0,0,1,120,216Zm109.66-93.66-40-40a8,8,0,0,0-11.32,11.32L204.69,120H112a8,8,0,0,0,0,16h92.69l-26.35,26.34a8,8,0,0,0,11.32,11.32l40-40A8,8,0,0,0,229.66,122.34Z",
        ),
        (
            "pulse",
            "M240,128a8,8,0,0,1-8,8H204.94l-37.78,75.58A8,8,0,0,1,160,216h-.4a8,8,0,0,1-7.08-5.14L95.35,60.76,63.28,131.31A8,8,0,0,1,56,136H24a8,8,0,0,1,0-16H50.85L88.72,36.69a8,8,0,0,1,14.76.46l57.51,151,31.85-63.71A8,8,0,0,1,200,120h32A8,8,0,0,1,240,128Z",
        ),
        (
            "folder",
            "M216,72H131.31L104,44.69A15.86,15.86,0,0,0,92.69,40H40A16,16,0,0,0,24,56V200.62A15.4,15.4,0,0,0,39.38,216H216.89A15.13,15.13,0,0,0,232,200.89V88A16,16,0,0,0,216,72ZM40,56H92.69l16,16H40ZM216,200H40V88H216Z",
        ),
        (
            "play",
            "M232.4,114.49,88.32,26.35a16,16,0,0,0-16.2-.3A15.86,15.86,0,0,0,64,39.87V216.13A15.94,15.94,0,0,0,80,232a16.07,16.07,0,0,0,8.36-2.35L232.4,141.51a15.81,15.81,0,0,0,0-27ZM80,215.94V40l143.83,88Z",
        ),
        (
            "check-circle",
            "M173.66,98.34a8,8,0,0,1,0,11.32l-56,56a8,8,0,0,1-11.32,0l-24-24a8,8,0,0,1,11.32-11.32L112,148.69l50.34-50.35A8,8,0,0,1,173.66,98.34ZM232,128A104,104,0,1,1,128,24,104.11,104.11,0,0,1,232,128Zm-16,0a88,88,0,1,0-88,88A88.1,88.1,0,0,0,216,128Z",
        ),
        (
            "copy",
            "M216,32H88a8,8,0,0,0-8,8V80H40a8,8,0,0,0-8,8V216a8,8,0,0,0,8,8H168a8,8,0,0,0,8-8V176h40a8,8,0,0,0,8-8V40A8,8,0,0,0,216,32ZM160,208H48V96H160Zm48-48H176V88a8,8,0,0,0-8-8H96V48H208Z",
        ),
        (
            "plus",
            "M224,128a8,8,0,0,1-8,8H136v80a8,8,0,0,1-16,0V136H40a8,8,0,0,1,0-16h80V40a8,8,0,0,1,16,0v80h80A8,8,0,0,1,224,128Z",
        ),
        // De Phosphor, en el commit de arriba: ningún boceto los trae.
        (
            "caret-down",
            "M213.66,101.66l-80,80a8,8,0,0,1-11.32,0l-80-80A8,8,0,0,1,53.66,90.34L128,164.69l74.34-74.35a8,8,0,0,1,11.32,11.32Z",
        ),
        (
            "caret-up",
            "M213.66,165.66a8,8,0,0,1-11.32,0L128,91.31,53.66,165.66a8,8,0,0,1-11.32-11.32l80-80a8,8,0,0,1,11.32,0l80,80A8,8,0,0,1,213.66,165.66Z",
        ),
        (
            "x-circle",
            "M165.66,101.66,139.31,128l26.35,26.34a8,8,0,0,1-11.32,11.32L128,139.31l-26.34,26.35a8,8,0,0,1-11.32-11.32L116.69,128,90.34,101.66a8,8,0,0,1,11.32-11.32L128,116.69l26.34-26.35a8,8,0,0,1,11.32,11.32ZM232,128A104,104,0,1,1,128,24,104.11,104.11,0,0,1,232,128Zm-16,0a88,88,0,1,0-88,88A88.1,88.1,0,0,0,216,128Z",
        ),
    ];

    /// Cuántos px de `[x0, x1)` de una imagen de `width` px de ancho no son negros.
    fn lit(pixels: &[u8], width: usize, x0: usize, x1: usize) -> usize {
        pixels
            .chunks(4)
            .enumerate()
            .filter(|(i, p)| (x0..x1).contains(&(i % width)) && p[..3].iter().any(|&c| c > 0))
            .count()
    }

    #[test]
    fn icons_draw() {
        // Un nombre que no está, a la izquierda, y la ×, a la derecha: el primero ocupa su caja y no dibuja nada.
        let pixels = render(
            row![icon("no-existe", 14.0, INK), icon("x", 14.0, INK)].into(),
            Size::new(28.0, 14.0),
        );
        assert_eq!(lit(&pixels, 28, 0, 14), 0, "la caja vacía");
        assert!(lit(&pixels, 28, 14, 28) > 20, "la × se ve en su caja");
        for (name, _) in ICONS.iter() {
            let pixels = render(icon(name, 14.0, INK), Size::new(14.0, 14.0));
            // Los menos, una flecha: un solo trazo.
            assert!(lit(&pixels, 14, 0, 14) > 15, "{name}");
            // Relleno, no solo un contorno: a 64 px hay tinta llena de lado a lado de algún trazo.
            let pixels = render(icon(name, 64.0, INK), Size::new(64.0, 64.0));
            let full = pixels
                .chunks(4)
                .filter(|p| p[..3] == [0xcd, 0xc4, 0xba])
                .count();
            assert!(full > 60, "{name}: {full} px llenos");
        }
    }

    #[test]
    fn logos_draw_with_their_holes() {
        for (name, _) in AGENTES.iter() {
            let pixels = render(logo(name, 14.0, INK), Size::new(14.0, 14.0));
            assert!(lit(&pixels, 14, 0, 14) > 20, "{name}");
        }
        // Los ojos de Claude son huecos: en su renglón hay tinta, hueco y tinta.
        let pixels = render(logo("claude", 96.0, INK), Size::new(96.0, 96.0));
        let en = |x: usize| pixels[(38 * 96 + x) * 4] > 100;
        assert!(en(16) && !en(27) && en(48) && !en(69) && en(78));
    }

    #[test]
    fn the_vendored_icons_are_the_mock_ones() {
        assert_eq!(ICONS.len(), 22);
        for &(name, _) in ICONS.iter() {
            let svg = ICONS.iter().find(|(n, _)| *n == name).map(|(_, s)| s);
            let mock = MOCK
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, d)| parse(d).unwrap());
            assert_eq!(svg, Some(&mock), "{name}");
        }
    }

    #[test]
    fn every_mock_icon_parses_inside_its_box() {
        for (name, d) in MOCK {
            let segs = parse(d).unwrap_or_else(|e| panic!("{name}: {e}"));
            let points: Vec<Point> = segs
                .iter()
                .flat_map(|s| match *s {
                    Seg::Move(p) | Seg::Line(p) => vec![p],
                    Seg::Cubic(a, b, p) => vec![a, b, p],
                    Seg::Quad(a, p) => vec![a, p],
                    Seg::Close => vec![],
                })
                .collect();
            assert!(points.len() > 4, "{name}");
            let (mut lo, mut hi) = (Point::new(f32::MAX, f32::MAX), Point::ORIGIN);
            for p in &points {
                assert!(p.x.is_finite() && p.y.is_finite(), "{name}: {p:?}");
                lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
            }
            assert!(lo.x >= 0.0 && lo.y >= 0.0, "{name}: {lo:?}");
            assert!(hi.x <= VIEW && hi.y <= VIEW, "{name}: {hi:?}");
            assert!(
                hi.x - lo.x > 90.0 && hi.y - lo.y > 90.0,
                "{name}: {lo:?} {hi:?}"
            );
        }
    }

    #[test]
    fn relative_and_implicit_commands_land_where_they_should() {
        // m y sus pares siguientes (l implícitas), h y v relativas, y una S que refleja el control de la C.
        let segs = parse("m10 10 5 0h5v5c0 5 5 5 5 0s5-5 5 0z").unwrap();
        assert_eq!(
            segs,
            [
                Seg::Move(Point::new(10.0, 10.0)),
                Seg::Line(Point::new(15.0, 10.0)),
                Seg::Line(Point::new(20.0, 10.0)),
                Seg::Line(Point::new(20.0, 15.0)),
                Seg::Cubic(
                    Point::new(20.0, 20.0),
                    Point::new(25.0, 20.0),
                    Point::new(25.0, 15.0)
                ),
                Seg::Cubic(
                    Point::new(25.0, 10.0),
                    Point::new(30.0, 10.0),
                    Point::new(30.0, 15.0)
                ),
                Seg::Close,
            ]
        );
        // Q y T, y un arco de media vuelta que termina donde dice.
        let segs = parse("M0,0Q5,5,10,0T20,0A5,5,0,0,1,30,0").unwrap();
        assert_eq!(
            segs[1],
            Seg::Quad(Point::new(5.0, 5.0), Point::new(10.0, 0.0))
        );
        assert_eq!(
            segs[2],
            Seg::Quad(Point::new(15.0, -5.0), Point::new(20.0, 0.0))
        );
        let Some(Seg::Cubic(_, _, end)) = segs.last() else {
            panic!("{segs:?}");
        };
        assert!((end.x - 30.0).abs() < 1e-3 && end.y.abs() < 1e-3, "{end:?}");
        // Banderas pegadas: «a5 5 0 0110 0» es large 0, sweep 1, a (10, 0).
        assert!(parse("M0 0a5 5 0 0110 0").is_ok());
    }

    #[test]
    fn malformed_paths_are_errors() {
        for d in [
            "",
            "   ",
            "garbage",
            "L10,10",
            "10,10",
            "M10",
            "M10,",
            "M10,10 K5,5",
            "M10,10 L5",
            "M1e,5",
            "M.,5",
            "M--5,5",
            "M10,10 A8,8,0,2,1,5,5",
            "M10,10 A8,8,0,0",
            "M10,10 Z 5",
            "M10,10 L5,5 ☃",
            "M1e99999,0",
        ] {
            assert!(parse(d).is_err(), "«{d}» se leyó");
        }
    }
}
