//! El haz de brillo de la pestaña cuyo agente trabaja, dibujado a mano en canvas: un tramo que avanza a lo largo de un
//! camino. En la activa el camino es el borde de su ficha en la placa (`frame::camino_de_la_ficha`); en las demás, una
//! pastilla alrededor de la ficha (`pastilla`).
//!
//! El perfil del boceto (un cónico: nada de 0° a 240°, el color a 330°, nada a 360°) se pone sobre el largo del camino,
//! no alrededor de un centro. El camino se aplana y se parte en trozos de hasta `PASO` px; cada trozo lleva la luz de su
//! punto medio en escalones de 1/`ESCALONES`, y los trozos seguidos del mismo escalón van en un solo trazo.
//!
//! El reloj de cada ficha (`Brillo`) da su tinta (`Tinta`): un color sólido por estado que se mueve a su modo, con los
//! keyframes del boceto (`barre`, `late` y `llena` en `pestana-movimiento.html`). Trabaja barre la ficha, te espera y
//! el error laten, y terminó la llena una vez y se apaga. Las fichas en el mismo estado van con un solo reloj.

use std::time::{Duration, Instant};

use iced::widget::canvas::path::lyon_path::PathEvent;
use iced::widget::canvas::path::lyon_path::iterator::PathIterator;
use iced::widget::canvas::{self, LineCap, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};
use tsuba_plugin::RunState;

use crate::app::{App, Message};
use crate::header::Growth;
use crate::look::{self, ease, fade};
use crate::motion::Tramo;
use crate::tabs::Tab;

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

/// Lo que tarda el haz en dar una vuelta.
pub(crate) const VUELTA: Duration = Duration::from_millis(1960);
/// Lo que tarda en aparecer cuando su agente empieza a trabajar.
pub(crate) const ENTRA: Duration = Duration::from_millis(600);
/// Lo que tarda en irse cuando su agente deja de trabajar.
pub(crate) const SE_VA: Duration = Duration::from_millis(500);
/// Cada cuánto se redibuja mientras solo brilla algo: menos de 30 veces por segundo, no un cuadro por refresco.
pub(crate) const CUADRO: Duration = Duration::from_millis(34);

/// Cuánto ha girado el haz tras `pasado`, en grados de [0, 360): una vuelta cada `VUELTA`, a paso parejo.
pub(crate) fn giro(pasado: Duration) -> f32 {
    let resto = pasado.as_nanos() % VUELTA.as_nanos();
    // En f32 lo que queda justo antes de la vuelta puede redondear a 360: es 0.
    (resto as f32 / VUELTA.as_nanos() as f32 * 360.0).rem_euclid(360.0)
}

/// Lo que tarda «trabaja» en barrer la ficha: la llena desde la izquierda y la vacía hacia la derecha.
pub(crate) const BARRE: Duration = Duration::from_millis(3000);
/// Cada cuánto late «te espera»: dos golpes por ciclo.
pub(crate) const LATE: Duration = Duration::from_millis(2400);
/// Lo que tarda «terminó» en llenar la ficha.
pub(crate) const LLENA: Duration = Duration::from_millis(500);
/// Cuándo ya se apagó «terminó», contado desde que terminó.
pub(crate) const TERMINA: Duration = Duration::from_millis(2000);

/// La tinta de «trabaja».
const TINTA_TRABAJA: f32 = 0.14;
/// La tinta quieta de «te espera» y del error, con «reducir» (la de `look::fondo_ambar`).
const TINTA_QUIETA: f32 = 0.16;
/// La tinta de «terminó» al llenarse.
const TINTA_TERMINO: f32 = 0.2;
/// Los keyframes de `late`: (fase, alfa). Golpes al 6 % y al 20 % del ciclo; entre ellos y en reposo, abajo.
const GOLPES: [(f32, f32); 6] = [
    (0.0, 0.06),
    (0.06, 0.26),
    (0.13, 0.06),
    (0.20, 0.26),
    (0.30, 0.06),
    (1.0, 0.06),
];

/// La fase de `pasado` en un ciclo de `ciclo`, en [0, 1).
fn fase(pasado: Duration, ciclo: Duration) -> f32 {
    let resto = pasado.as_nanos() % ciclo.as_nanos();
    // En f32 lo que queda justo antes del final del ciclo puede redondear a 1: es 0.
    (resto as f32 / ciclo.as_nanos() as f32).rem_euclid(1.0)
}

/// La curva de `barre`: `cubic-bezier(0.65, 0, 0.35, 1)`.
fn curva_barre(t: f32) -> f32 {
    look::cubic_bezier(0.65, 0.0, 0.35, 1.0, t)
}

/// La curva de `late`: `ease-out` de CSS.
fn curva_late(t: f32) -> f32 {
    look::cubic_bezier(0.0, 0.0, 0.58, 1.0, t)
}

/// La curva de `llena`: `cubic-bezier(0.22, 0.61, 0.36, 1)`.
fn curva_llena(t: f32) -> f32 {
    look::cubic_bezier(0.22, 0.61, 0.36, 1.0, t)
}

/// Qué parte del ancho de la ficha va teñida tras `pasado` barriendo, `(desde, hasta)` en fracciones de 0 a 1: en la
/// primera mitad del ciclo se llena desde la izquierda y en la segunda se vacía hacia la derecha.
pub(crate) fn barrido(pasado: Duration) -> (f32, f32) {
    let p = fase(pasado, BARRE);
    if p < 0.5 {
        (0.0, curva_barre(p / 0.5))
    } else {
        (curva_barre((p - 0.5) / 0.5), 1.0)
    }
}

/// El alfa de «te espera» tras `pasado`: entre los keyframes de `GOLPES`, con `ease-out` en cada tramo.
pub(crate) fn latido(pasado: Duration) -> f32 {
    let p = fase(pasado, LATE);
    for par in GOLPES.windows(2) {
        let ((p0, a0), (p1, a1)) = (par[0], par[1]);
        if p < p1 {
            return a0 + (a1 - a0) * curva_late((p - p0) / (p1 - p0));
        }
    }
    GOLPES[0].1
}

/// «Terminó» tras `pasado`: `(hasta, alfa)`. Llena la ficha desde la izquierda en `LLENA` y se apaga hasta `TERMINA`;
/// desde ahí, nada.
pub(crate) fn llenado(pasado: Duration) -> Option<(f32, f32)> {
    if pasado < LLENA {
        Some((
            curva_llena(pasado.as_secs_f32() / LLENA.as_secs_f32()),
            TINTA_TERMINO,
        ))
    } else if pasado < TERMINA {
        let t = (pasado - LLENA).as_secs_f32() / (TERMINA - LLENA).as_secs_f32();
        Some((1.0, TINTA_TERMINO * (1.0 - curva_llena(t))))
    } else {
        None
    }
}

/// Qué dice la tinta de una ficha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tinte {
    Trabaja,
    Espera,
    Error,
    Termino,
}

/// La tinta de una ficha en un instante: su color, cuánto se ve, y desde y hasta dónde del ancho va teñida (en
/// fracciones de 0 a 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tinta {
    pub(crate) color: Color,
    pub(crate) alfa: f32,
    pub(crate) desde: f32,
    pub(crate) hasta: f32,
}

impl Tinta {
    /// La misma con la mitad de alfa: la de la pestaña activa.
    // Sin uso aún fuera de las pruebas: la dibuja la tarea 2 del plan.
    #[allow(dead_code)]
    pub(crate) fn mitad(self) -> Tinta {
        Tinta {
            alfa: self.alfa / 2.0,
            ..self
        }
    }
}

/// El reloj de la tinta de una pestaña: su tinte, desde cuándo corre su movimiento y cuánto se ve. Aparece en `ENTRA`
/// y se va en `SE_VA`; al cambiar de tinte no vuelve a entrar. «Terminó» nace entero y se va solo en `TERMINA`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Brillo {
    tinte: Tinte,
    origen: Instant,
    alfa: Tramo,
}

/// `dura`, o nada con «reducir».
fn dura(dura: Duration, reducir: bool) -> Duration {
    if reducir { Duration::ZERO } else { dura }
}

impl Brillo {
    /// Uno de `tinte` cuyo movimiento corre desde `origen`, que empieza a aparecer en `now`. «Terminó» ya está entero.
    pub(crate) fn nace(tinte: Tinte, origen: Instant, now: Instant, reducir: bool) -> Brillo {
        let entero = if tinte == Tinte::Termino { 1.0 } else { 0.0 };
        let mut alfa = Tramo::new(entero).con(ease);
        alfa.ir(1.0, dura(ENTRA, reducir), now);
        Brillo {
            tinte,
            origen,
            alfa,
        }
    }

    /// Lo que da el estado de su agente en `now`. Con un tinte va a entero en `ENTRA` desde donde esté; si es otro,
    /// lo toma con `origen`. Sin tinte va a nada en `SE_VA`. Pedir lo que ya pidió no reinicia nada.
    pub(crate) fn sigue(
        &mut self,
        tinte: Option<Tinte>,
        origen: Instant,
        now: Instant,
        reducir: bool,
    ) {
        match tinte {
            Some(tinte) => {
                if tinte != self.tinte {
                    self.tinte = tinte;
                    self.origen = origen;
                }
                self.alfa.ir(1.0, dura(ENTRA, reducir), now);
            }
            None => self.alfa.ir(0.0, dura(SE_VA, reducir), now),
        }
    }

    /// La tinta en `now`, ya por lo que se ve. Con «reducir», trabaja y te espera quedan quietas y enteras, y terminó
    /// no tiñe. El color se lee del tema aquí: puede cambiar mientras dura.
    pub(crate) fn tinta(&self, now: Instant, reducir: bool) -> Tinta {
        let pasado = now.saturating_duration_since(self.origen);
        let color = match self.tinte {
            Tinte::Trabaja => look::trabajando(),
            Tinte::Espera => look::ambar(),
            Tinte::Error => look::peligro(),
            Tinte::Termino => look::verde(),
        };
        let (alfa, (desde, hasta)) = match self.tinte {
            Tinte::Trabaja if reducir => (TINTA_TRABAJA, (0.0, 1.0)),
            Tinte::Trabaja => (TINTA_TRABAJA, barrido(pasado)),
            Tinte::Espera | Tinte::Error if reducir => (TINTA_QUIETA, (0.0, 1.0)),
            Tinte::Espera | Tinte::Error => (latido(pasado), (0.0, 1.0)),
            Tinte::Termino => {
                let (hasta, alfa) = llenado(pasado).filter(|_| !reducir).unwrap_or((1.0, 0.0));
                (alfa, (0.0, hasta))
            }
        };
        Tinta {
            color,
            alfa: alfa * self.alfa.at(now),
            desde,
            hasta,
        }
    }

    /// El haz en `now`: quieto con «reducir». Gira desde `origen`.
    pub(crate) fn haz(&self, now: Instant, reducir: bool) -> Haz {
        Haz {
            giro: (!reducir).then(|| giro(now.saturating_duration_since(self.origen))),
            alfa: self.alfa.at(now),
        }
    }

    /// Si ya se fue: «terminó», desde `TERMINA` después de su origen; los demás, si van a nada y llegaron.
    pub(crate) fn se_fue(&self, now: Instant) -> bool {
        if self.tinte == Tinte::Termino {
            now.saturating_duration_since(self.origen) >= TERMINA
        } else {
            self.alfa.destino() == 0.0 && !self.alfa.moving(now)
        }
    }
}

/// Qué reloj pide la ventana principal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ritmo {
    /// Nada se mueve: ningún cuadro.
    Quieto,
    /// Solo brilla alguna ficha de la fila: un cuadro cada `CUADRO`.
    Brillo,
    /// Algo más se mueve: un cuadro por refresco de la pantalla.
    Todo,
}

impl App {
    /// Tras cada mensaje: nace el brillo de la pestaña cuyo agente da un tinte, sigue el de las que ya lo tenían y se
    /// quita el que ya se fue. El tinte sale del estado más urgente (`tab_badge`): `Working` trabaja, `Blocked` espera y
    /// `Error` es error. Al pasar a `Done` con un brillo, «terminó» lo llena una vez (con «reducir», se quita); sin
    /// brillo, nada. Lo que nace o cambia de tinte toma el origen común: el de un brillo vivo que no es «terminó», o
    /// `now` si no hay ninguno. Así las fichas en el mismo estado van en fase.
    pub(crate) fn brillos(&mut self) {
        let (now, reducir) = (self.now, self.reducir);
        let estados: Vec<Option<RunState>> =
            self.tabs.iter().map(|tab| self.tab_badge(tab)).collect();
        let origen = self
            .tabs
            .iter()
            .filter_map(|tab| tab.brillo.as_ref())
            .find(|b| b.tinte != Tinte::Termino)
            .map_or(now, |b| b.origen);
        for (tab, estado) in self.tabs.iter_mut().zip(estados) {
            let tinte = match estado {
                Some(RunState::Working) => Some(Tinte::Trabaja),
                Some(RunState::Blocked) => Some(Tinte::Espera),
                Some(RunState::Error) => Some(Tinte::Error),
                Some(RunState::Done | RunState::Idle) | None => None,
            };
            match &mut tab.brillo {
                None => tab.brillo = tinte.map(|t| Brillo::nace(t, origen, now, reducir)),
                Some(brillo) if tinte.is_some() => brillo.sigue(tinte, origen, now, reducir),
                // «Terminó» sigue hasta que se va solo.
                Some(brillo) if brillo.tinte == Tinte::Termino => {}
                Some(_) if estado == Some(RunState::Done) => {
                    tab.brillo = (!reducir).then(|| Brillo::nace(Tinte::Termino, now, now, false));
                }
                Some(brillo) => brillo.sigue(None, origen, now, reducir),
            }
            if tab.brillo.as_ref().is_some_and(|b| b.se_fue(now)) {
                tab.brillo = None;
            }
        }
    }

    /// El haz de `tab` en el instante de la vista, si brilla.
    pub(crate) fn haz_de(&self, tab: &Tab) -> Option<Haz> {
        tab.brillo.as_ref().map(|b| b.haz(self.now, self.reducir))
    }

    /// La tinta de `tab` en el instante de la vista, si tiene.
    // Sin uso aún fuera de las pruebas: la dibuja la tarea 2 del plan.
    #[allow(dead_code)]
    pub(crate) fn tinta_de(&self, tab: &Tab) -> Option<Tinta> {
        tab.brillo.as_ref().map(|b| b.tinta(self.now, self.reducir))
    }

    /// `Todo` si algo se mueve (`moving`); `Brillo` si, con la ventana a la vista (`se_ve`) y sin «reducir», alguna
    /// ficha de la fila brilla; si no, `Quieto`.
    pub(crate) fn ritmo(&self) -> Ritmo {
        if self.moving() {
            Ritmo::Todo
        } else if self.se_ve && !self.reducir && self.brilla_en_la_fila() {
            Ritmo::Brillo
        } else {
            Ritmo::Quieto
        }
    }

    /// Si brilla alguna de las fichas que se ven. Las que no caben en la fila (`header_layout`) brillan sin que nada
    /// se dibuje.
    fn brilla_en_la_fila(&self) -> bool {
        let fila = self.visibles();
        if !fila.iter().any(|&t| self.tabs[t].brillo.is_some()) {
            return false;
        }
        let caben = self.header_layout(&Growth::default()).xs.len();
        fila.iter()
            .take(caben)
            .any(|&t| self.tabs[t].brillo.is_some())
    }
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
    use std::time::{Duration, Instant};

    use iced::widget::canvas;
    use iced::{Color, Fill, Size, window};
    use tsuba_plugin::RunState;

    use super::*;
    use crate::bindings::Os;
    use crate::chrome::{BAR, Chrome, RAIL};
    use crate::frame::{self, Lado, Plate, TAB_FLARE, paneles};
    use crate::grid::PaneId;
    use crate::header::tests::{is, px, render};
    use crate::header::{Growth, PILL_H, PILL_Y};
    use crate::layout::{Dir, Node};
    use crate::look::{INK, NEGRO, ease, sobre};
    use crate::motion::{Grow, Slide};
    use crate::tab_life::tests::with_tabs;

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

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Pone el estado del panel `pane` y corre un cuadro en `t`.
    fn marca(app: &mut App, pane: PaneId, state: RunState, t: Instant) {
        app.badges.insert(pane, ("agentes".into(), state));
        let _ = app.update(Message::Frame(t));
    }

    /// El brillo de la pestaña `tab`.
    fn brillo(app: &App, tab: usize) -> &Brillo {
        app.tabs[tab].brillo.as_ref().expect("brilla")
    }

    #[test]
    fn one_turn_every_1_96_s() {
        assert_eq!(giro(Duration::ZERO), 0.0);
        assert!((giro(ms(980)) - 180.0).abs() < 1e-3);
        assert!(giro(VUELTA).abs() < 1e-3);
        assert!((giro(ms(2450)) - 90.0).abs() < 1e-3);
        // Siempre en [0, 360), también tras horas.
        for n in [1, 1959, 1961, 3_600_000, 86_400_000 + 1959] {
            let g = giro(ms(n));
            assert!((0.0..360.0).contains(&g), "{n}: {g}");
        }
    }

    #[test]
    fn the_sweep_fills_then_empties_to_the_right() {
        let cerca =
            |(a, b): (f32, f32), (c, d): (f32, f32)| (a - c).abs() < 1e-3 && (b - d).abs() < 1e-3;
        assert_eq!(barrido(Duration::ZERO), (0.0, 0.0));
        for (n, esperado) in [(750, (0.0, 0.5)), (1500, (0.0, 1.0)), (2250, (0.5, 1.0))] {
            assert!(cerca(barrido(ms(n)), esperado), "{n}: {:?}", barrido(ms(n)));
        }
        // Justo antes de la mitad ya va entera desde la izquierda; justo después empieza a vaciarse por la izquierda.
        assert!(cerca(barrido(ms(1499)), (0.0, 1.0)));
        assert_eq!(barrido(BARRE), (0.0, 0.0));
        for n in (0..10_000).step_by(37).chain([86_400_000 + 1499]) {
            let (desde, hasta) = barrido(ms(n));
            assert!(
                (0.0..=1.0).contains(&desde) && (0.0..=1.0).contains(&hasta) && desde <= hasta,
                "{n}: {desde} {hasta}"
            );
        }
    }

    #[test]
    fn waiting_beats_twice_every_2_4_s() {
        for (n, a) in [
            (0, 0.06),
            (144, 0.26),
            (312, 0.06),
            (480, 0.26),
            (720, 0.06),
            (1200, 0.06),
        ] {
            assert!((latido(ms(n)) - a).abs() < 1e-3, "{n}: {}", latido(ms(n)));
        }
        // Sube en el primer golpe.
        assert!(latido(ms(50)) > latido(Duration::ZERO));
        assert!(latido(ms(100)) > latido(ms(50)));
        assert_eq!(latido(LATE), latido(Duration::ZERO));
    }

    #[test]
    fn done_fills_once_and_fades_by_two_seconds() {
        assert_eq!(llenado(Duration::ZERO), Some((0.0, 0.2)));
        assert_eq!(llenado(LLENA), Some((1.0, 0.2)));
        let (hasta, alfa) = llenado(ms(1999)).unwrap();
        assert_eq!(hasta, 1.0);
        assert!((0.0..0.01).contains(&alfa), "{alfa}");
        assert_eq!(llenado(TERMINA), None);
        assert_eq!(llenado(ms(5000)), None);
    }

    #[test]
    fn a_working_tab_tints_in_six_hundred_ms() {
        let mut app = with_tabs(&["a", "b"], 0);
        app.badges
            .insert(101, ("agentes".into(), RunState::Working));
        let t0 = app.now + ms(10);
        let _ = app.update(Message::Frame(t0));
        assert_eq!(brillo(&app, 1).tinte, Tinte::Trabaja);
        let tinta = |app: &App, t| brillo(app, 1).tinta(t, false);
        assert_eq!(tinta(&app, t0).alfa, 0.0);
        assert!((tinta(&app, t0 + ms(300)).alfa - 0.14 * ease(0.5)).abs() < 1e-3);
        assert_eq!(tinta(&app, t0 + ENTRA).alfa, 0.14);
        assert_eq!(tinta(&app, t0 + ENTRA).color, look::trabajando());
        // Barre desde que nació.
        let t = tinta(&app, t0 + ms(750));
        assert_eq!((t.desde, t.hasta), barrido(ms(750)));
        // Un mensaje que no es `Frame` puede dejar `now` antes del origen: no barre hacia atrás.
        let t = tinta(&app, t0 - ms(5));
        assert_eq!((t.desde, t.hasta), (0.0, 0.0));
        let _ = app.update(Message::Frame(t0 + ENTRA));
        assert_eq!(app.tinta_de(&app.tabs[1]), Some(tinta(&app, t0 + ENTRA)));
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        assert!(!app.moving(), "la tinta no pide cuadros enteros");
        assert!(CUADRO >= Duration::from_secs(1) / 30);
        // La pestaña 0, sin agente, no se tiñe.
        assert!(app.tabs[0].brillo.is_none());
        assert_eq!(app.tinta_de(&app.tabs[0]), None);
    }

    #[test]
    fn half_the_tint_is_half_the_alpha() {
        let tinta = Tinta {
            color: look::ambar(),
            alfa: 0.26,
            desde: 0.25,
            hasta: 1.0,
        };
        assert_eq!(
            tinta.mitad(),
            Tinta {
                alfa: 0.13,
                ..tinta
            }
        );
    }

    #[test]
    fn waiting_beats_in_amber_and_error_in_red() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        let t1 = t0 + ENTRA + ms(100);
        marca(&mut app, 101, RunState::Blocked, t1);
        // El mismo brillo, con otro tinte: no vuelve a entrar ni cambia de reloj.
        let b = brillo(&app, 1);
        assert_eq!(b.tinte, Tinte::Espera);
        assert_eq!(b.origen, t0);
        for t in [t1, t1 + ms(144), t1 + ms(500), t1 + ms(2000)] {
            let tinta = b.tinta(t, false);
            assert_eq!(tinta.color, look::ambar());
            assert_eq!(tinta.alfa, latido(t - b.origen));
            assert_eq!((tinta.desde, tinta.hasta), (0.0, 1.0));
        }
        assert_eq!(app.ritmo(), Ritmo::Brillo, "late: sigue el reloj");
        let t2 = t1 + ms(500);
        marca(&mut app, 101, RunState::Error, t2);
        let b = brillo(&app, 1);
        assert_eq!(b.tinte, Tinte::Error);
        let tinta = b.tinta(t2 + ms(300), false);
        assert_eq!(tinta.color, look::peligro());
        assert_eq!(tinta.alfa, latido(t2 + ms(300) - b.origen));
    }

    #[test]
    fn tabs_in_the_same_state_beat_in_phase() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Blocked, t0);
        marca(&mut app, 102, RunState::Blocked, t0 + ms(700));
        let (b1, b2) = (brillo(&app, 1), brillo(&app, 2));
        assert_eq!(b1.origen, b2.origen);
        let entraron = t0 + ms(700) + ENTRA;
        for n in (0..5000).step_by(53) {
            let t = entraron + ms(n);
            assert_eq!(b1.tinta(t, false), b2.tinta(t, false), "{n}");
        }
    }

    #[test]
    fn done_fires_once_and_stops_asking_for_frames() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        let t1 = t0 + ms(1000);
        marca(&mut app, 101, RunState::Done, t1);
        let b = brillo(&app, 1);
        assert_eq!(b.tinte, Tinte::Termino);
        assert_eq!(b.origen, t1);
        assert_eq!(
            b.tinta(t1, false),
            Tinta {
                color: look::verde(),
                alfa: 0.2,
                desde: 0.0,
                hasta: 0.0
            }
        );
        assert_eq!(b.tinta(t1 + LLENA, false).hasta, 1.0);
        // Ni otro cuadro ni cambiar de pestaña lo vuelven a disparar.
        let _ = app.update(Message::Frame(t1 + ms(1000)));
        assert_eq!(brillo(&app, 1).origen, t1);
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        let _ = app.update(Message::SelectTab(1));
        assert_eq!(brillo(&app, 1).origen, t1);
        let _ = app.update(Message::Frame(t1 + TERMINA));
        assert!(app.tabs[1].brillo.is_none());
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Una pestaña que ya nace terminada no se tiñe.
        marca(&mut app, 100, RunState::Done, t1 + TERMINA + ms(10));
        assert!(app.tabs[0].brillo.is_none());
    }

    #[test]
    fn a_short_pause_does_not_restart_the_sweep() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        marca(&mut app, 101, RunState::Idle, t0 + ms(1000));
        let alfa = |app: &App, t| brillo(app, 1).tinta(t, false).alfa;
        let llevaba = alfa(&app, t0 + ms(1200));
        assert!(0.0 < llevaba && llevaba < 0.14, "{llevaba}");
        marca(&mut app, 101, RunState::Working, t0 + ms(1200));
        assert!((alfa(&app, t0 + ms(1200)) - llevaba).abs() < 1e-4);
        assert!(alfa(&app, t0 + ms(1300)) > llevaba, "vuelve a subir");
        assert_eq!(alfa(&app, t0 + ms(1200) + ENTRA), 0.14);
        assert_eq!(brillo(&app, 1).origen, t0);
        let t = brillo(&app, 1).tinta(t0 + ms(1500), false);
        assert_eq!((t.desde, t.hasta), barrido(ms(1500)));
    }

    #[test]
    fn the_tint_is_that_of_the_most_urgent_state() {
        // La pestaña 0 con dos paneles, el 100 y el 200.
        let tinte = |estados: &[(PaneId, RunState)]| {
            let mut app = with_tabs(&["a", "b"], 0);
            app.tabs[0].root = Node::Split {
                dir: Dir::Right,
                ratio: 0.5,
                a: Box::new(Node::Leaf(100)),
                b: Box::new(Node::Leaf(200)),
            };
            let t = app.now + ms(10);
            for &(pane, state) in estados {
                app.badges.insert(pane, ("agentes".into(), state));
            }
            let _ = app.update(Message::Frame(t));
            app.tabs[0].brillo.as_ref().map(|b| b.tinte)
        };
        use RunState::*;
        assert_eq!(tinte(&[(100, Working), (200, Done)]), Some(Tinte::Trabaja));
        assert_eq!(tinte(&[(100, Working), (200, Idle)]), Some(Tinte::Trabaja));
        assert_eq!(tinte(&[(100, Working), (200, Error)]), Some(Tinte::Error));
        assert_eq!(
            tinte(&[(100, Working), (200, Blocked)]),
            Some(Tinte::Espera)
        );
        assert_eq!(tinte(&[(100, Error), (200, Blocked)]), Some(Tinte::Espera));
        assert_eq!(tinte(&[(100, Done)]), None);
        assert_eq!(tinte(&[(100, Idle)]), None);
    }

    #[test]
    fn at_rest_nothing_glows_and_nothing_ticks() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t = app.now + ms(10);
        let _ = app.update(Message::Frame(t));
        assert!(app.tabs.iter().all(|t| t.brillo.is_none()));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        app.badges.insert(100, ("agentes".into(), RunState::Done));
        marca(&mut app, 101, RunState::Idle, t + ms(10));
        assert!(app.tabs.iter().all(|t| t.brillo.is_none()));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
    }

    #[test]
    fn a_glow_hidden_for_lack_of_room_asks_for_nothing() {
        let nombres: Vec<String> = (0..40).map(|i| format!("pestaña-{i}")).collect();
        let nombres: Vec<&str> = nombres.iter().map(String::as_str).collect();
        let mut app = with_tabs(&nombres, 0);
        let se_ven = app.header_layout(&Growth::default()).xs.len();
        assert!(se_ven < nombres.len(), "alguna queda oculta");
        // Trabaja solo la última, que no se ve: brilla, pero no hay nada que dibujar.
        let t0 = app.now + ms(10);
        marca(&mut app, 139, RunState::Working, t0);
        let _ = app.update(Message::Frame(t0 + ENTRA));
        assert!(app.tabs[39].brillo.is_some());
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Y si trabaja una que se ve, sí.
        marca(&mut app, 100, RunState::Working, t0 + ENTRA);
        assert_eq!(app.ritmo(), Ritmo::Brillo);
    }

    #[test]
    fn a_glow_with_something_moving_asks_for_every_frame() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        let _ = app.update(Message::Frame(t0 + ENTRA));
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        // Una ficha que nace: el reloj es el de la pantalla, no el de 30 cuadros.
        app.tabs[0].grow = Some(Grow::birth(91.0, app.now));
        assert!(app.moving());
        assert_eq!(app.ritmo(), Ritmo::Todo);
    }

    #[test]
    fn a_hidden_window_asks_for_nothing_and_resumes_in_phase() {
        let mut app = with_tabs(&["a", "b"], 0);
        app.badges
            .insert(101, ("agentes".into(), RunState::Working));
        let t0 = app.now + ms(10);
        let _ = app.update(Message::Frame(t0)); // nace aquí: su `desde` es t0
        // Se tapa a media entrada. `SeVe` solo cambia `se_ve`: va por `handle`, porque `update` pondría el reloj en
        // `Instant::now()`, antes de los instantes de la prueba.
        let medio = t0 + ENTRA / 2;
        let _ = app.update(Message::Frame(medio));
        let alfa = |app: &App, t| brillo(app, 1).haz(t, false).alfa;
        assert!((alfa(&app, medio) - ease(0.5)).abs() < 1e-3);
        let _ = app.handle(Message::SeVe(false));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Pasa tiempo tapada: un giro que se congelara al taparse quedaría 50 ms atrás al volver.
        let _ = app.update(Message::Frame(medio + ms(50)));
        let _ = app.handle(Message::SeVe(true));
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        // Al volver, el alfa sigue donde iba, sin saltos: el mismo en `medio` y luego sube hasta entero.
        let vuelve = medio + ms(150);
        let _ = app.update(Message::Frame(vuelve));
        assert!((alfa(&app, medio) - ease(0.5)).abs() < 1e-3);
        assert!((alfa(&app, vuelve) - ease(450.0 / 600.0)).abs() < 1e-3);
        let _ = app.update(Message::Frame(t0 + ms(3000)));
        let haz = brillo(&app, 1).haz(t0 + ms(3000), false);
        assert_eq!(haz.alfa, 1.0);
        assert!((haz.giro.unwrap() - giro(ms(3000))).abs() < 1e-2);
    }

    #[test]
    fn focusing_the_window_shows_it() {
        let mut app = with_tabs(&["a", "b"], 0);
        app.se_ve = false;
        let _ = app.update(Message::Window(window::Event::Focused));
        assert!(app.se_ve);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn unfocusing_on_linux_asks_if_it_is_minimized() {
        let mut app = with_tabs(&["a", "b"], 0);
        app.window_id = Some(window::Id::unique());
        let task = app.update(Message::Window(window::Event::Unfocused));
        assert!(
            !crate::ajustes::tests::acciones(task).is_empty(),
            "pregunta si está minimizada"
        );
        assert!(app.se_ve, "no cambia hasta que llega la respuesta");
        let _ = app.update(Message::SeVe(false));
        assert!(!app.se_ve);
    }

    #[test]
    fn with_reduce_the_tint_is_whole_and_still() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        app.reducir = true;
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        marca(&mut app, 102, RunState::Blocked, t0);
        let quieta = |color, alfa| Tinta {
            color,
            alfa,
            desde: 0.0,
            hasta: 1.0,
        };
        for n in [0, 144, 750, 2250, 5000] {
            let t = t0 + ms(n);
            assert_eq!(
                brillo(&app, 1).tinta(t, true),
                quieta(look::trabajando(), 0.14),
                "{n}"
            );
            assert_eq!(
                brillo(&app, 2).tinta(t, true),
                quieta(look::ambar(), 0.16),
                "{n}"
            );
        }
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        marca(&mut app, 102, RunState::Error, t0 + ms(10));
        assert_eq!(
            brillo(&app, 2).tinta(t0 + ms(500), true),
            quieta(look::peligro(), 0.16)
        );
        // Terminar no llena nada: se quita en el mismo cuadro.
        marca(&mut app, 101, RunState::Done, t0 + ms(10));
        assert!(app.tabs[1].brillo.is_none());
        assert_eq!(app.ritmo(), Ritmo::Quieto);
    }

    /// Las fichas de `app` en la fila quieta, en px de la ventana.
    fn fichas(app: &App) -> Vec<(f32, f32)> {
        let fila = app.header_layout(&Growth::default());
        fila.xs.into_iter().zip(fila.widths).collect()
    }

    /// Un px de arriba del aro de la ficha `(x, w)` en el encabezado, en px de la ventana: a un cuarto de su ancho, lejos
    /// de donde el camino empieza y se cierra (arriba al centro), que tiny-skia suaviza por su cuenta.
    fn arriba_del_aro(app: &App, (x, w): (f32, f32)) -> (f32, f32) {
        ((x + w / 4.0).floor(), app.chrome.header.y + PILL_Y - 1.0)
    }

    fn color(p: [u8; 3]) -> Color {
        Color::from_rgb8(p[0], p[1], p[2])
    }

    fn luz_de(p: [u8; 3]) -> u32 {
        p.iter().map(|&c| u32::from(c)).sum()
    }

    #[test]
    fn the_active_glows_on_the_plate_and_the_others_as_pills() {
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        app.reducir = true;
        let size = Size::new(app.window.width, app.window.height);
        let t = app.now + ms(10);
        let _ = app.update(Message::Frame(t));
        let sin = render(app.view(), size);
        app.badges
            .insert(100, ("agentes".into(), RunState::Working));
        marca(&mut app, 102, RunState::Working, t + ms(10));
        let con = render(app.view(), size);
        let f = fichas(&app);
        // La activa va en la placa: la placa dibuja su ficha.
        let slide = app.slide.as_ref().unwrap().at(app.now);
        assert!(
            frame::camino_de_la_ficha(app.window, Some(slide), app.pagina_en_la_placa()).is_some()
        );
        let w = size.width;
        let en = |pixels: &[u8], (x, y): (f32, f32)| px(pixels, w, x, y);
        // La ficha 0, en la placa: el px de arriba al centro de su borde (TAB_TOP = 8) se aclara.
        let placa = (slide.0 + slide.1 / 2.0, 8.0);
        assert!(
            luz_de(en(&con, placa)) > luz_de(en(&sin, placa)),
            "{:?} {:?}",
            en(&con, placa),
            en(&sin, placa)
        );
        // Con «reducir» el borde va entero al `QUIETO`. Las fichas caen en px enteros y el trazo de 1 px se reparte
        // entre dos; con la ficha medio px más allá su lado izquierdo cubre la columna `slide.0` entera, y ahí el
        // valor se conoce. A media altura del lado, lejos de las curvas de arriba y del pie.
        let quieta = app.slide.replace(Slide::new(slide.0 + 0.5, slide.1));
        let brillo = app.tabs[0].brillo.take();
        let sin_medio = render(app.view(), size);
        app.tabs[0].brillo = brillo;
        let con_medio = render(app.view(), size);
        let lado = (slide.0, (8.0 + BAR) / 2.0);
        let p = en(&con_medio, lado);
        assert!(
            is(p, sobre(INK, QUIETO, color(en(&sin_medio, lado)))),
            "{p:?} sobre {:?}",
            en(&sin_medio, lado)
        );
        app.slide = quieta;
        // Y sin pastilla en el encabezado.
        let aro0 = arriba_del_aro(&app, f[0]);
        assert_eq!(en(&con, aro0), en(&sin, aro0));
        // La ficha 2: su aro, quieto, al `QUIETO`.
        let aro2 = arriba_del_aro(&app, f[2]);
        let p = en(&con, aro2);
        assert!(is(p, sobre(INK, QUIETO, color(en(&sin, aro2)))), "{p:?}");
        // La ficha 1, sin agente: igual.
        let aro1 = arriba_del_aro(&app, f[1]);
        assert_eq!(en(&con, aro1), en(&sin, aro1));
        // La orilla de arriba de la terminal, lejos de la ficha 0 y sus curvas: igual.
        let (x0, x1) = (
            slide.0 - TAB_FLARE - 2.0,
            slide.0 + slide.1 + TAB_FLARE + 2.0,
        );
        for fila in [BAR - 1.0, BAR, BAR + 1.0] {
            for col in (0..w as usize)
                .map(|c| c as f32)
                .filter(|&c| c < x0 || c > x1)
            {
                assert_eq!(
                    en(&con, (col, fila)),
                    en(&sin, (col, fila)),
                    "({col}, {fila})"
                );
            }
        }
    }

    #[test]
    fn without_the_plate_tab_the_active_glows_as_a_pill() {
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        app.reducir = true;
        app.ajustes.enfocada = true;
        let size = Size::new(app.window.width, app.window.height);
        let t = app.now + ms(10);
        marca(&mut app, 100, RunState::Working, t);
        assert!(
            app.slide.is_some(),
            "la placa tiene la ficha; la vista no la pone"
        );
        let con = render(app.view(), size);
        // La misma vista con el estado y sin el brillo: el punto de la ficha y el riel ya cambiaron con el estado.
        let brillo = app.tabs[0].brillo.take();
        assert!(brillo.is_some());
        let sin = render(app.view(), size);
        let (x, w) = fichas(&app)[0];
        let ancho = size.width;
        let en = |pixels: &[u8], (x, y): (f32, f32)| px(pixels, ancho, x, y);
        // El aro de la ficha 0 donde va en el encabezado: medio px fuera de la ficha, arriba y abajo, con la x de la
        // ventana menos la del encabezado de vuelta.
        let arriba = arriba_del_aro(&app, (x, w));
        let abajo = (arriba.0, app.chrome.header.y + PILL_Y + PILL_H);
        let medio = app.chrome.header.y + PILL_Y + PILL_H / 2.0;
        let (izquierda, derecha) = ((x - 1.0).floor(), (x + w).floor());
        for at in [arriba, abajo, (izquierda, medio), (derecha, medio)] {
            let p = en(&con, at);
            assert!(
                is(p, sobre(INK, QUIETO, color(en(&sin, at)))),
                "{at:?}: {p:?} sobre {:?}",
                en(&sin, at)
            );
        }
        // Ni un px más afuera ni más adentro: el aro es de 1 px.
        for at in [
            (arriba.0, arriba.1 - 1.0),
            (arriba.0, arriba.1 + 1.0),
            (abajo.0, abajo.1 - 1.0),
            (abajo.0, abajo.1 + 1.0),
            (izquierda - 1.0, medio),
            (izquierda + 1.0, medio),
            (derecha - 1.0, medio),
            (derecha + 1.0, medio),
        ] {
            assert_eq!(en(&con, at), en(&sin, at), "{at:?}");
        }
        // Lo demás queda igual, la placa incluida: solo cambia el aro.
        let (alto, ancho_u) = (size.height as usize, ancho as usize);
        let cerca = |col: f32, fila: f32| {
            col >= x - 2.0
                && col <= x + w + 2.0
                && fila >= app.chrome.header.y + PILL_Y - 2.0
                && fila <= app.chrome.header.y + PILL_Y + PILL_H + 2.0
        };
        for fila in 0..alto {
            for col in 0..ancho_u {
                let (c, f) = (col as f32, fila as f32);
                if !cerca(c, f) {
                    assert_eq!(en(&con, (c, f)), en(&sin, (c, f)), "({c}, {f})");
                }
            }
        }
    }
}
