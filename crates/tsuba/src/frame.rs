//! La placa de la ventana, el marco y la terminal en dos tonos con un borde de 1 px, y las zonas desde donde se arrastra
//! o se redimensiona. La geometría es pura; `Plate` la dibuja debajo de todo y pone el cursor de redimensionar.

use iced::widget::canvas::path::Builder;
use iced::widget::canvas::{self, Fill, Path, Stroke, fill::Rule};
use iced::window::Direction;
use iced::{Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::app::Message;
use crate::bindings::Os;
use crate::brillo::{self, Tinta};
use crate::chrome::{AXIS, BAR, Chrome, PANEL_GAP, RAIL};
use crate::layout::Rect;
use crate::look::{self, marco, terminal};

/// Ancho de la franja de cada borde que redimensiona la ventana, en px lógicos.
pub const EDGE: f32 = 6.0;
/// Grosor del borde de la placa.
const BORDER_W: f32 = 1.0;
/// Radio de las esquinas de la terminal.
pub(crate) const TERMINAL_RADIUS: f32 = 10.0;
/// Dónde empieza la ficha activa: llega hasta la terminal, con `AXIS` a media altura.
pub(crate) const TAB_TOP: f32 = 2.0 * AXIS - BAR;
/// Radio con que la ficha activa se abre hacia la terminal, abajo a cada lado.
pub(crate) const TAB_FLARE: f32 = 6.0;

/// Las cuatro esquinas de la placa: (0, 0), (W, 0), (W, H) y (0, H).
pub fn plate_points(size: Size) -> [Point; 4] {
    outline(size, 0.0)
}

/// El contorno de la placa metido `inset` px hacia adentro, en el mismo orden que `plate_points`.
fn outline(size: Size, inset: f32) -> [Point; 4] {
    let (w, h, d) = (size.width, size.height, inset);
    [
        Point::new(d, d),
        Point::new(w - d, d),
        Point::new(w - d, h - d),
        Point::new(d, h - d),
    ]
}

#[derive(Clone, Copy, Debug)]
pub enum Zone {
    Drag,
    Resize(Direction),
}

impl PartialEq for Zone {
    fn eq(&self, other: &Zone) -> bool {
        match (self, other) {
            (Zone::Drag, Zone::Drag) => true,
            // `Direction` no deriva `PartialEq` en iced 0.14; sus variantes no llevan datos.
            (Zone::Resize(a), Zone::Resize(b)) => {
                std::mem::discriminant(a) == std::mem::discriminant(b)
            }
            _ => false,
        }
    }
}

impl Eq for Zone {}

/// Qué hace un clic en `p`, en px lógicos de una ventana de `size`:
/// - sobre un control (`controls`) nada: el clic es del control, aunque caiga en la franja de un borde;
/// - en Linux, a `EDGE` o menos de un borde, redimensiona; en una esquina, en diagonal. En la Mac nunca: la ventana
///   se redimensiona sola;
/// - en el resto del encabezado arrastra la ventana;
/// - en cualquier otro lado nada: el cuerpo es de los paneles y los divisores, y el riel y el pie tendrán los suyos.
pub fn zone_at(p: Point, size: Size, chrome: &Chrome, controls: &[Rect], os: Os) -> Option<Zone> {
    if controls.iter().any(|r| contains(r, p)) {
        return None;
    }
    if os == Os::Linux
        && let Some(d) = edge(p, size)
    {
        return Some(Zone::Resize(d));
    }
    contains(&chrome.header, p).then_some(Zone::Drag)
}

/// Lo que una pulsación hace con la ventana: lo de su zona o, con doble clic donde se arrastra, maximizarla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    Zone(Zone),
    Maximize,
}

/// Los clics seguidos sobre la ventana: recuerda si el anterior cayó donde se arrastra.
#[derive(Clone, Copy, Debug, Default)]
pub struct Series {
    after_drag: bool,
}

impl Series {
    /// Lo que hace la pulsación número `n` de su serie (1 el clic, 2 el doble clic) en la zona `zone` (`zone_at`).
    /// Como en una barra de título: el doble clic maximiza si sus dos clics cayeron donde se arrastra, y del tercero
    /// en adelante se vuelve a arrastrar. Si el primero cayó en un control, el segundo solo arrastra: la × de la última
    /// ficha cierra su pestaña y deja hueco justo donde cae el segundo. En un control, en el cuerpo o en un borde,
    /// cada clic hace lo de su zona.
    pub fn press(&mut self, zone: Option<Zone>, n: u32) -> Option<Grab> {
        let after_drag = std::mem::replace(&mut self.after_drag, zone == Some(Zone::Drag));
        match zone? {
            Zone::Drag if n == 2 && after_drag => Some(Grab::Maximize),
            zone => Some(Grab::Zone(zone)),
        }
    }
}

/// El borde o la esquina a `EDGE` o menos de `p`, si hay.
fn edge(p: Point, size: Size) -> Option<Direction> {
    let (w, h) = (size.width, size.height);
    let (west, east) = (p.x <= EDGE, p.x >= w - EDGE);
    let (north, south) = (p.y <= EDGE, p.y >= h - EDGE);
    let d = if south && west {
        Direction::SouthWest
    } else if south && east {
        Direction::SouthEast
    } else if north && west {
        Direction::NorthWest
    } else if north && east {
        Direction::NorthEast
    } else if west {
        Direction::West
    } else if east {
        Direction::East
    } else if north {
        Direction::North
    } else if south {
        Direction::South
    } else {
        return None;
    };
    Some(d)
}

pub(crate) fn contains(r: &Rect, p: Point) -> bool {
    p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h
}

/// La página de una pestaña en la placa (`pagina.rs`): un panel como el de la terminal, a su derecha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lado {
    /// Lo que mide de ancho, desde el marco de la derecha.
    pub ancho: f32,
    /// Si se ve por debajo de la placa, bajo su barra: ahí no se pinta nada.
    pub hueco: bool,
}

/// El panel de la terminal de una ventana de `size` y, si la hay, el de su página de `ancho`: entre el encabezado y el
/// riel, con `PANEL_GAP` de marco a la derecha, abajo (la barra del pie va dentro del de la terminal) y entre los dos. Se
/// miden desde la orilla de la ventana.
pub fn paneles(size: Size, ancho: Option<f32>) -> (Rect, Option<Rect>) {
    let (fin, h) = (size.width - PANEL_GAP, size.height - PANEL_GAP - BAR);
    let panel = |x: f32, fin: f32| Rect {
        x,
        y: BAR,
        w: fin - x,
        h,
    };
    match ancho {
        None => (panel(RAIL, fin), None),
        Some(w) => (panel(RAIL, fin - w - PANEL_GAP), Some(panel(fin - w, fin))),
    }
}

/// Agrega a `b` los paneles de una ventana de `size`, de esquinas redondas, y unida a uno por arriba la ficha activa `tab`
/// (x y ancho). Es un solo contorno por panel: los dos tonos son translúcidos y dos figuras encimadas se notarían.
fn contorno(b: &mut Builder, size: Size, tab: Option<(f32, f32)>, pagina: Option<Lado>) {
    for (at, tab) in paneles_y_ficha(size, tab, pagina).into_iter().flatten() {
        panel(b, &at, tab);
    }
}

/// Un panel y la ficha activa (x y ancho), si nace de él y la placa la dibuja.
type PanelConFicha = (Rect, Option<(f32, f32)>);

/// Los paneles de una ventana de `size` (la terminal y, si se ve, la página), cada uno con la ficha activa `tab` si
/// nace de él y la placa la dibuja.
///
/// La ficha nace del panel que más tenga debajo. Si se sale de él, la esquina de ese lado queda recta para unirse a ella;
/// sin página no se sale nunca, y en una ventana angosta, donde pasaría de las esquinas, no se dibuja.
fn paneles_y_ficha(
    size: Size,
    tab: Option<(f32, f32)>,
    pagina: Option<Lado>,
) -> [Option<PanelConFicha>; 2] {
    let (terminal, pagina) = paneles(size, pagina.map(|l| l.ancho));
    let tab = tab.filter(|(_, w)| *w > 0.0);
    let Some(pagina) = pagina else {
        let cabe = |&(x, w): &(f32, f32)| {
            let r = radio(&terminal);
            x - TAB_FLARE >= terminal.x + r && x + w + TAB_FLARE <= terminal.x + terminal.w - r
        };
        return [Some((terminal, tab.filter(cabe))), None];
    };
    let debajo = |p: &Rect, (x, w): (f32, f32)| (x + w).min(p.x + p.w) - x.max(p.x);
    let de_la_pagina = tab.is_some_and(|t| debajo(&pagina, t) > debajo(&terminal, t));
    [
        Some((terminal, tab.filter(|_| !de_la_pagina))),
        Some((pagina, tab.filter(|_| de_la_pagina))),
    ]
}

/// La forma de la ficha activa `tab`, la que tiñe su tinta (`brillo`): su borde, del pie de su curva izquierda (o de su
/// orilla, si de ese lado no hay curva) al de la derecha, cerrado por la orilla de arriba del panel, sin bajar por él.
/// Es el mismo borde que dibuja la placa. `None` donde la placa no dibuja la ficha: sin ficha, de ancho 0 o donde no
/// cabe.
pub(crate) fn camino_de_la_ficha(
    size: Size,
    tab: Option<(f32, f32)>,
    pagina: Option<Lado>,
) -> Option<Path> {
    let (at, tab) = paneles_y_ficha(size, tab, pagina)
        .into_iter()
        .flatten()
        .find_map(|(at, tab)| Some((at, tab?)))?;
    if at.w <= 0.0 || at.h <= 0.0 {
        return None;
    }
    Some(Path::new(|b| {
        borde_de_la_ficha(b, tab, at.y, lados(&at, tab), Builder::move_to);
        b.close();
    }))
}

fn radio(p: &Rect) -> f32 {
    TERMINAL_RADIUS.min(p.w / 2.0).min(p.h / 2.0)
}

/// Si la ficha `(x, w)` cae antes de la esquina redonda de `at`, a la izquierda y a la derecha: de ese lado se abre con
/// una curva hacia el panel.
fn lados(at: &Rect, (x, w): (f32, f32)) -> (bool, bool) {
    let r = radio(at);
    (
        x - TAB_FLARE >= at.x + r,
        x + w + TAB_FLARE <= at.x + at.w - r,
    )
}

/// El borde de la ficha `(x, w)` sobre la orilla `y0` del panel: del pie de la izquierda sube, cruza arriba y baja al
/// pie de la derecha. Con `izquierda` o `derecha`, de ese lado se abre con una curva de `TAB_FLARE`. `desde` lleva el
/// trazo a su primer punto: `line_to` si sigue a la orilla del panel, `move_to` si empieza ahí.
fn borde_de_la_ficha(
    b: &mut Builder,
    (x, w): (f32, f32),
    y0: f32,
    (izquierda, derecha): (bool, bool),
    desde: fn(&mut Builder, Point),
) {
    let p = Point::new;
    let t = TERMINAL_RADIUS.min(w / 2.0);
    if izquierda {
        desde(b, p(x - TAB_FLARE, y0));
        b.arc_to(p(x, y0), p(x, y0 - TAB_FLARE), TAB_FLARE);
    } else {
        desde(b, p(x, y0));
    }
    b.line_to(p(x, TAB_TOP + t));
    b.arc_to(p(x, TAB_TOP), p(x + t, TAB_TOP), t);
    b.line_to(p(x + w - t, TAB_TOP));
    b.arc_to(p(x + w, TAB_TOP), p(x + w, TAB_TOP + t), t);
    if derecha {
        b.line_to(p(x + w, y0 - TAB_FLARE));
        b.arc_to(p(x + w, y0), p(x + w + TAB_FLARE, y0), TAB_FLARE);
    } else {
        b.line_to(p(x + w, y0));
    }
}

/// Un panel de esquinas redondas, con la ficha `tab` unida por arriba.
fn panel(b: &mut Builder, at: &Rect, tab: Option<(f32, f32)>) {
    if at.w <= 0.0 || at.h <= 0.0 {
        return;
    }
    let (x0, y0, x1, y1) = (at.x, at.y, at.x + at.w, at.y + at.h);
    let p = Point::new;
    let r = radio(at);
    let (izquierda, derecha) = tab.map_or((true, true), |t| lados(at, t));
    b.move_to(if izquierda { p(x0 + r, y0) } else { p(x0, y0) });
    if let Some(tab) = tab {
        borde_de_la_ficha(b, tab, y0, (izquierda, derecha), Builder::line_to);
    }
    if derecha {
        b.line_to(p(x1 - r, y0));
        b.arc_to(p(x1, y0), p(x1, y0 + r), r);
    } else {
        b.line_to(p(x1, y0));
    }
    b.line_to(p(x1, y1 - r));
    b.arc_to(p(x1, y1), p(x1 - r, y1), r);
    b.line_to(p(x0 + r, y1));
    b.arc_to(p(x0, y1), p(x0, y1 - r), r);
    if izquierda {
        b.line_to(p(x0, y0 + r));
        b.arc_to(p(x0, y0), p(x0 + r, y0), r);
    }
    b.close();
}

/// La placa: el marco (`marco`), la terminal y la página con la ficha activa (`terminal`) y un borde `look::borde` de 1 px. Va
/// debajo de todo y a todo el tamaño de la ventana. Los dos tonos no se enciman, porque son translúcidos y se
/// sumarían. El trazo se mete medio grosor, para que la orilla de la ventana no lo corte a la mitad.
///
/// No lleva caché: son dos contornos de pocos puntos y la ficha se desliza. Lo que se dibuja sale del tamaño del lienzo
/// y no de `chrome`, que cambia después. `chrome`, `controls` y `os` son para el cursor: sale de `zone_at`, la misma que
/// decide el clic.
pub struct Plate {
    /// La de `App::opacidad`.
    pub opacity: f32,
    /// El x y el ancho de la ficha activa (`motion::Slide`). `None` si está oculta o ninguna va resaltada.
    pub tab: Option<(f32, f32)>,
    /// La página de la pestaña, si se ve.
    pub pagina: Option<Lado>,
    /// La tinta de la activa, ya a la mitad, si su agente la da: rellena su ficha (`camino_de_la_ficha`).
    pub tinta: Option<Tinta>,
    pub chrome: Chrome,
    pub controls: Vec<Rect>,
    pub os: Os,
}

impl canvas::Program<Message> for Plate {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let size = bounds.size();
        let mut frame = canvas::Frame::new(renderer, size);
        frame.fill(
            &Path::new(|b| {
                b.rectangle(Point::ORIGIN, size);
                contorno(b, size, self.tab, self.pagina);
            }),
            Fill {
                rule: Rule::EvenOdd,
                ..marco(self.opacity).into()
            },
        );
        frame.fill(
            &Path::new(|b| {
                contorno(b, size, self.tab, self.pagina);
                if let Some(lado) = self.pagina.filter(|l| l.hueco) {
                    crate::pagina::hueco(b, size, lado.ancho);
                }
            }),
            Fill {
                rule: Rule::EvenOdd,
                ..terminal(self.opacity).into()
            },
        );
        let mut capas = vec![frame.into_geometry()];
        // La tinta de la activa, en su propia geometría (`brillo::pintar`), entre los tonos y el borde. El barrido va
        // de pie a pie de las curvas de la ficha, a todo el alto: solo la ficha está en la forma.
        if let Some(tinta) = self.tinta
            && let Some((x, w)) = self.tab
            && let Some(forma) = camino_de_la_ficha(size, self.tab, self.pagina)
        {
            let caja = Rectangle {
                x: x - TAB_FLARE,
                y: 0.0,
                width: w + 2.0 * TAB_FLARE,
                height: size.height,
            };
            capas.extend(brillo::pintar(renderer, size, &forma, caja, tinta));
        }
        let mut borde = canvas::Frame::new(renderer, size);
        borde.stroke(
            &polygon(&outline(size, BORDER_W / 2.0)),
            Stroke::default()
                .with_color(look::borde())
                .with_width(BORDER_W),
        );
        capas.push(borde.into_geometry());
        capas
    }

    /// Solo pone un cursor sobre los bordes de redimensionar; las capas de arriba ganan si ponen el suyo (`Stack`
    /// toma el primero que no sea `None` de arriba hacia abajo).
    fn mouse_interaction(
        &self,
        _state: &(),
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        let Some(p) = cursor.position_in(bounds) else {
            return mouse::Interaction::None;
        };
        match zone_at(p, bounds.size(), &self.chrome, &self.controls, self.os) {
            Some(Zone::Resize(d)) => resize_cursor(d),
            _ => mouse::Interaction::None,
        }
    }
}

fn resize_cursor(d: Direction) -> mouse::Interaction {
    match d {
        Direction::West | Direction::East => mouse::Interaction::ResizingHorizontally,
        Direction::North | Direction::South => mouse::Interaction::ResizingVertically,
        Direction::NorthEast | Direction::SouthWest => mouse::Interaction::ResizingDiagonallyUp,
        Direction::NorthWest | Direction::SouthEast => mouse::Interaction::ResizingDiagonallyDown,
    }
}

fn polygon(points: &[Point]) -> Path {
    Path::new(|b| {
        if let Some((first, rest)) = points.split_first() {
            b.move_to(*first);
            for p in rest {
                b.line_to(*p);
            }
            b.close();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: f32 = 800.0;
    const H: f32 = 600.0;

    fn size() -> Size {
        Size::new(W, H)
    }

    fn zone(x: f32, y: f32, os: Os, controls: &[Rect]) -> Option<Zone> {
        zone_at(
            Point::new(x, y),
            size(),
            &Chrome::new(size(), os),
            controls,
            os,
        )
    }

    fn resize(d: Direction) -> Option<Zone> {
        Some(Zone::Resize(d))
    }

    #[test]
    fn the_plate_is_a_rectangle() {
        let corners = [(0.0, 0.0), (W, 0.0), (W, H), (0.0, H)];
        assert_eq!(
            plate_points(Size::new(800.0, 600.0)),
            corners.map(|(x, y)| Point::new(x, y))
        );
    }

    #[test]
    fn linux_edges_resize() {
        let at = |x, y| zone(x, y, Os::Linux, &[]);
        assert_eq!(at(2.0, 300.0), resize(Direction::West));
        assert_eq!(at(W - 2.0, H - 40.0), resize(Direction::East));
        assert_eq!(at(400.0, 2.0), resize(Direction::North));
        assert_eq!(at(400.0, H - 2.0), resize(Direction::South));
        assert_eq!(at(2.0, 2.0), resize(Direction::NorthWest));
        assert_eq!(at(W - 2.0, 2.0), resize(Direction::NorthEast));
        assert_eq!(at(2.0, H - 2.0), resize(Direction::SouthWest));
        assert_eq!(at(W - 2.0, H - 2.0), resize(Direction::SouthEast));
        // Justo dentro de la franja, sí; justo fuera, ya no.
        assert_eq!(at(EDGE, 300.0), resize(Direction::West));
        assert_eq!(at(EDGE + 1.0, 300.0), None);
        // Una ventana más chica que las franjas juntas no entra en pánico: el pie se encima con el encabezado.
        for (w, h) in [(0.0, 0.0), (10.0, 10.0), (40.0, 80.0)] {
            let tiny = Size::new(w, h);
            let chrome = Chrome::new(tiny, Os::Linux);
            zone_at(Point::new(w / 2.0, h / 2.0), tiny, &chrome, &[], Os::Linux);
            for (x, y) in [(0.0, 0.0), (w, h)] {
                let z = zone_at(Point::new(x, y), tiny, &chrome, &[], Os::Linux);
                assert!(
                    matches!(z, Some(Zone::Resize(_))),
                    "{w}×{h} en ({x}, {y}): {z:?}"
                );
            }
        }
    }

    #[test]
    fn corners_still_resize_on_linux() {
        let at = |x, y| zone(x, y, Os::Linux, &[]);
        // La esquina de abajo a la izquierda, donde antes caía el corte: sigue redimensionando en diagonal.
        assert_eq!(at(2.0, H - 2.0), resize(Direction::SouthWest));
        assert_eq!(at(W - 2.0, H - 2.0), resize(Direction::SouthEast));
        // Sobre la diagonal del corte de antes, lejos de los bordes, ya es la ventana: no redimensiona.
        assert_eq!(at(16.0, H - 16.0), None);
        assert_eq!(at(W - 16.0, H - 16.0), None);
    }

    #[test]
    fn mac_has_no_resize_zones() {
        for x in [0.0, 2.0, 16.0, 400.0, W - 16.0, W - 2.0, W] {
            for y in [0.0, 2.0, 30.0, 300.0, H - 40.0, H - 16.0, H - 2.0, H] {
                let z = zone(x, y, Os::Mac, &[]);
                assert!(!matches!(z, Some(Zone::Resize(_))), "({x}, {y}): {z:?}");
            }
        }
        // El hueco del encabezado sí arrastra.
        assert_eq!(zone(400.0, 2.0, Os::Mac, &[]), Some(Zone::Drag));
    }

    #[test]
    fn drag_zones_avoid_controls() {
        let ficha = Rect {
            x: 100.0,
            y: 4.0,
            w: 160.0,
            h: 40.0,
        };
        for os in [Os::Linux, Os::Mac] {
            // Dentro de un control: nada, ni en su orilla de arriba, que cae en la franja de redimensionar.
            assert_eq!(zone(180.0, 24.0, os, &[ficha]), None, "{os:?}");
            assert_eq!(zone(180.0, 5.0, os, &[ficha]), None, "{os:?}");
            // En el hueco del encabezado, a los lados del control: arrastra.
            assert_eq!(zone(60.0, 24.0, os, &[ficha]), Some(Zone::Drag), "{os:?}");
            assert_eq!(zone(500.0, 24.0, os, &[ficha]), Some(Zone::Drag), "{os:?}");
            // En el cuerpo, en el riel y en el pie: nada (los paneles y los divisores son del cuerpo).
            let body = Chrome::new(size(), os).body;
            let center = (body.x + body.w / 2.0, body.y + body.h / 2.0);
            assert_eq!(zone(center.0, center.1, os, &[ficha]), None, "{os:?}");
            assert_eq!(
                zone(body.x + 1.0, body.y + 1.0, os, &[ficha]),
                None,
                "{os:?}"
            );
            assert_eq!(zone(32.0, 300.0, os, &[ficha]), None, "{os:?}");
            assert_eq!(zone(400.0, H - 24.0, os, &[ficha]), None, "{os:?}");
        }
    }

    #[test]
    fn a_double_click_maximizes_only_where_it_drags() {
        let ficha = Rect {
            x: 100.0,
            y: 4.0,
            w: 160.0,
            h: 40.0,
        };
        for os in [Os::Linux, Os::Mac] {
            let mut series = Series::default();
            let mut at = |x, y, n| series.press(zone(x, y, os, &[ficha]), n);
            // En el hueco del encabezado: un clic arrastra, dos maximizan, y del tercero en adelante se arrastra.
            assert_eq!(at(500.0, 24.0, 1), Some(Grab::Zone(Zone::Drag)), "{os:?}");
            assert_eq!(at(500.0, 24.0, 2), Some(Grab::Maximize), "{os:?}");
            for n in 3..=5 {
                assert_eq!(
                    at(500.0, 24.0, n),
                    Some(Grab::Zone(Zone::Drag)),
                    "{os:?} {n}"
                );
            }
            // En una ficha (o el `+`, o la marca), en el cuerpo y en el pie: nada, ni con dos clics.
            assert_eq!(at(180.0, 24.0, 1), None, "{os:?}");
            assert_eq!(at(180.0, 24.0, 2), None, "{os:?}");
            assert_eq!(at(400.0, 300.0, 2), None, "{os:?}");
            assert_eq!(at(400.0, H - 24.0, 2), None, "{os:?}");
        }
        // En un borde de Linux, dos clics redimensionan igual: solo el encabezado maximiza.
        let mut series = Series::default();
        let edge = zone(W - 2.0, 300.0, Os::Linux, &[]);
        let east = Some(Grab::Zone(Zone::Resize(Direction::East)));
        assert_eq!(series.press(edge, 1), east);
        assert_eq!(series.press(edge, 2), east);
    }

    #[test]
    fn a_double_click_that_starts_on_a_control_does_not_maximize() {
        // El primer clic cae en la × de la última ficha: un control, y la pestaña se cierra. Su ficha se va y deja
        // hueco del encabezado donde cae el segundo, que llega como doble clic.
        let cross = Rect {
            x: 400.0,
            y: 8.0,
            w: 40.0,
            h: 40.0,
        };
        for os in [Os::Linux, Os::Mac] {
            let mut series = Series::default();
            assert_eq!(
                series.press(zone(420.0, 28.0, os, &[cross]), 1),
                None,
                "{os:?}"
            );
            assert_eq!(
                series.press(zone(420.0, 28.0, os, &[]), 2),
                Some(Grab::Zone(Zone::Drag)),
                "{os:?}"
            );
            // El que sigue, ya con su anterior en el hueco, tampoco maximiza: es el tercero.
            assert_eq!(
                series.press(zone(420.0, 28.0, os, &[]), 3),
                Some(Grab::Zone(Zone::Drag)),
                "{os:?}"
            );
        }
    }
}
