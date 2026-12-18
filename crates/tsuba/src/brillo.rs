//! La tinta de las pestañas cuyo agente trabaja, te espera, dio error o terminó: un color sólido detrás del texto de
//! su ficha, en canvas. En la activa rellena la forma de su ficha en la placa (`frame::camino_de_la_ficha`) con la
//! mitad de tinta; en las demás, la ficha de la fila (`pildora`), en una capa debajo de las fichas (`Tintas`).
//!
//! El reloj de cada ficha (`Brillo`) da su tinta (`Tinta`): un color sólido por estado que se mueve a su modo, con los
//! keyframes del boceto (`barre`, `late` y `llena` en `pestana-movimiento.html`). Trabaja barre la ficha, te espera y
//! el error laten, y terminó la llena una vez y se apaga. Las fichas en el mismo estado van con un solo reloj.

use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Path};
use iced::{Color, Rectangle, Renderer, Size, Theme, mouse};
use tsuba_plugin::RunState;

use crate::app::{App, Message};
use crate::header::{Growth, MARCO_RADIO};
use crate::look::{self, ease, fade};
use crate::motion::Tramo;
use crate::tabs::Tab;

/// Lo que tarda en aparecer cuando su agente empieza a trabajar.
pub(crate) const ENTRA: Duration = Duration::from_millis(600);
/// Lo que tarda en irse cuando su agente deja de trabajar.
pub(crate) const SE_VA: Duration = Duration::from_millis(500);
/// Cada cuánto se redibuja mientras solo brilla algo: menos de 30 veces por segundo, no un cuadro por refresco.
pub(crate) const CUADRO: Duration = Duration::from_millis(34);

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
/// La tinta quieta de «te espera» y del error, con «reducir»: el mismo 16 % del fondo ámbar de la barra
/// (`look::fondo_ambar`, en look.rs). Si cambia uno, que cambie el otro.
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

    /// La tinta de `tab` en el instante de la vista, si tiene.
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

/// La forma de una ficha de la fila en `r`: su rectángulo, con las esquinas del marco (`header::MARCO_RADIO`).
pub(crate) fn pildora(r: Rectangle) -> Path {
    Path::rounded_rectangle(r.position(), r.size(), MARCO_RADIO.into())
}

/// `forma` rellena con `tinta` en un lienzo de `lienzo`, solo en la franja de `caja` que va teñida: de `desde` a
/// `hasta` de su ancho, a todo su alto, y sin salir del lienzo. Sin alfa o sin franja, nada. Va en su propia geometría,
/// con la franja de límite: `Frame::with_clip` no sirve, porque tiny-skia pega lo dibujado sin recortarlo, y el límite
/// de una geometría sí lo recortan tiny-skia y wgpu. Se dibuja en las coordenadas del lienzo.
pub(crate) fn pintar(
    renderer: &Renderer,
    lienzo: Size,
    forma: &Path,
    caja: Rectangle,
    tinta: Tinta,
) -> Option<canvas::Geometry> {
    let franja = Rectangle {
        x: caja.x + tinta.desde * caja.width,
        y: caja.y,
        width: (tinta.hasta - tinta.desde) * caja.width,
        height: caja.height,
    }
    .intersection(&Rectangle::with_size(lienzo))
    .filter(|_| tinta.alfa > 0.0)?;
    let mut frame = canvas::Frame::with_bounds(renderer, franja);
    frame.fill(forma, fade(tinta.color, tinta.alfa));
    Some(frame.into_geometry())
}

/// Las tintas de las fichas de la fila: cada una, su rect en px del lienzo y su tinta. Van debajo de las fichas, así
/// que el texto y la × quedan encima. Es inerte: no pone cursor y gana el de la ficha.
pub(crate) struct Tintas(pub(crate) Vec<(Rectangle, Tinta)>);

impl canvas::Program<Message> for Tintas {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        self.0
            .iter()
            .filter_map(|&(r, tinta)| pintar(renderer, bounds.size(), &pildora(r), r, tinta))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use iced::widget::canvas;
    use iced::widget::canvas::path::lyon_path::PathEvent;
    use iced::widget::canvas::path::lyon_path::iterator::PathIterator;
    use iced::{Color, Fill, Point, Size, Theme, window};
    use tsuba_plugin::RunState;

    use super::*;
    use crate::bindings::Os;
    use crate::chrome::{BAR, Chrome, RAIL};
    use crate::frame::{self, Lado, Plate, TAB_FLARE, TAB_TOP, paneles};
    use crate::grid::PaneId;
    use crate::header::tests::{is, px, render, render_a};
    use crate::header::{Growth, PILL_H, PILL_Y};
    use crate::layout::{Dir, Node};
    use crate::look::{INK, NEGRO, ease, sobre};
    use crate::motion::Grow;
    use crate::tab_life::tests::with_tabs;

    /// Los extremos de cada línea del camino aplanado, en orden, y si se cierra.
    fn aplanado(camino: &Path) -> (Vec<Point>, bool) {
        let mut puntos = Vec::new();
        let mut cerrado = false;
        for event in camino.raw().iter().flattened(0.1) {
            match event {
                PathEvent::Line { from, to } => {
                    if puntos.is_empty() {
                        puntos.push(Point::new(from.x, from.y));
                    }
                    puntos.push(Point::new(to.x, to.y));
                }
                PathEvent::End { close, .. } => cerrado |= close,
                _ => {}
            }
        }
        (puntos, cerrado)
    }

    /// Una ficha de 100 × 26 en (10, 10), en un lienzo de 120 × 46.
    const FICHA: Rectangle = Rectangle {
        x: 10.0,
        y: 10.0,
        width: 100.0,
        height: 26.0,
    };

    fn tenida(tinta: Tinta) -> Vec<u8> {
        render(
            canvas(Tintas(vec![(FICHA, tinta)]))
                .width(Fill)
                .height(Fill)
                .into(),
            Size::new(120.0, 46.0),
        )
    }

    /// `INK` al 50 %, de `desde` a `hasta`.
    fn franja(desde: f32, hasta: f32) -> Tinta {
        Tinta {
            color: INK,
            alfa: 0.5,
            desde,
            hasta,
        }
    }

    fn placa(tinta: Option<Tinta>) -> Vec<u8> {
        let plate = Plate {
            opacity: 1.0,
            tab: Some((300.0, 120.0)),
            pagina: None,
            tinta,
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
    fn the_tab_shape_stays_on_the_tab() {
        let size = Size::new(1078.0, 811.0);
        let (x, w) = (300.0, 120.0);
        let camino = frame::camino_de_la_ficha(size, Some((x, w)), None).unwrap();
        let (puntos, cerrado) = aplanado(&camino);
        // Se cierra por la orilla de arriba del panel (y = BAR), de pie a pie de las dos curvas.
        assert!(cerrado);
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
        // Sin ficha, de ancho 0, o donde la placa no la dibuja (pegada al riel), no hay forma.
        assert!(frame::camino_de_la_ficha(size, None, None).is_none());
        assert!(frame::camino_de_la_ficha(size, Some((x, 0.0)), None).is_none());
        assert!(frame::camino_de_la_ficha(size, Some((RAIL, w)), None).is_none());
        // Con página y la ficha sobre ella, la forma sale del borde de la página (y = BAR, x dentro de la página).
        let ancho = 400.0;
        let pagina = paneles(size, Some(ancho)).1.unwrap();
        let lado = Lado {
            ancho,
            hueco: false,
        };
        let sobre_la_pagina = (pagina.x + 100.0, w);
        let camino = frame::camino_de_la_ficha(size, Some(sobre_la_pagina), Some(lado)).unwrap();
        let (puntos, _) = aplanado(&camino);
        for p in [puntos[0], *puntos.last().unwrap()] {
            assert!((p.y - BAR).abs() < 1e-3, "{p:?}");
            assert!(pagina.x <= p.x && p.x <= pagina.x + pagina.w, "{p:?}");
        }
    }

    #[test]
    fn the_tint_follows_the_pill_and_stays_inside() {
        let pixels = tenida(franja(0.0, 1.0));
        let en = |x: f32, y: f32| px(&pixels, 120.0, x, y);
        let centro = en(FICHA.x + FICHA.width / 2.0, FICHA.y + FICHA.height / 2.0);
        assert!(is(centro, sobre(INK, 0.5, NEGRO)), "{centro:?}");
        // Las esquinas quedan fuera del radio.
        let (x0, y0) = (FICHA.x, FICHA.y);
        let (x1, y1) = (FICHA.x + FICHA.width - 1.0, FICHA.y + FICHA.height - 1.0);
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            assert!(is(en(x, y), NEGRO), "({x}, {y}): {:?}", en(x, y));
        }
        // Nada fuera de la ficha.
        for fila in 0..46 {
            for col in 0..120 {
                let (c, f) = (col as f32, fila as f32);
                let dentro = (FICHA.x..FICHA.x + FICHA.width).contains(&c)
                    && (FICHA.y..FICHA.y + FICHA.height).contains(&f);
                if !dentro {
                    assert_eq!(en(c, f), [0, 0, 0], "({col}, {fila})");
                }
            }
        }
        // Sin alfa, o sin ancho, no pinta nada.
        let nada = |pixels: Vec<u8>| pixels.chunks(4).all(|p| p[..3] == [0, 0, 0]);
        assert!(nada(tenida(Tinta {
            alfa: 0.0,
            ..franja(0.0, 1.0)
        })));
        assert!(nada(tenida(franja(0.5, 0.5))));
    }

    #[test]
    fn the_sweep_is_clipped() {
        let medio = FICHA.y + FICHA.height / 2.0;
        let cuarto = FICHA.x + FICHA.width / 4.0;
        let tres_cuartos = FICHA.x + FICHA.width * 3.0 / 4.0;
        let tinta = sobre(INK, 0.5, NEGRO);
        let izquierda = tenida(franja(0.0, 0.5));
        assert!(is(px(&izquierda, 120.0, cuarto, medio), tinta));
        assert!(is(px(&izquierda, 120.0, tres_cuartos, medio), NEGRO));
        let derecha = tenida(franja(0.5, 1.0));
        assert!(is(px(&derecha, 120.0, cuarto, medio), NEGRO));
        assert!(is(px(&derecha, 120.0, tres_cuartos, medio), tinta));
    }

    #[test]
    fn the_plate_tints_the_tab_and_never_the_terminal() {
        let (x, w) = (300.0, 120.0);
        let sin = placa(None);
        let en = |pixels: &[u8], x: f32, y: f32| px(pixels, 1078.0, x, y);
        // La caja del barrido va de pie a pie de las dos curvas: su mitad izquierda es la mitad izquierda de la ficha.
        let con = placa(Some(Tinta {
            color: INK,
            alfa: 0.5,
            desde: 0.0,
            hasta: 0.5,
        }));
        let y = TAB_TOP + 2.0;
        let (izquierda, derecha) = (x + w / 4.0, x + w * 3.0 / 4.0);
        let fondo = |x| color(en(&sin, x, y));
        assert!(is(
            en(&con, izquierda, y),
            sobre(INK, 0.5, fondo(izquierda))
        ));
        assert_eq!(en(&con, derecha, y), en(&sin, derecha, y));
        // Toda la ficha, y nada fuera de ella ni en la terminal: de la orilla del panel (y = BAR) hacia abajo, igual.
        let con = placa(Some(franja(0.0, 1.0)));
        assert!(is(en(&con, derecha, y), sobre(INK, 0.5, fondo(derecha))));
        let (ancho, alto) = (1078usize, 811usize);
        for fila in 0..alto {
            for col in 0..ancho {
                let (c, f) = (col as f32, fila as f32);
                let en_la_ficha = c >= x - TAB_FLARE - 1.0 && c <= x + w + TAB_FLARE && f < BAR;
                if !en_la_ficha {
                    assert_eq!(en(&con, c, f), en(&sin, c, f), "({col}, {fila})");
                }
            }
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
        let alfa = |app: &App, t| brillo(app, 1).tinta(t, false).alfa;
        assert!((alfa(&app, medio) - 0.14 * ease(0.5)).abs() < 1e-3);
        let _ = app.handle(Message::SeVe(false));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Pasa tiempo tapada: un barrido que se congelara al taparse quedaría 50 ms atrás al volver.
        let _ = app.update(Message::Frame(medio + ms(50)));
        let _ = app.handle(Message::SeVe(true));
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        // Al volver, el alfa sigue donde iba, sin saltos: el mismo en `medio` y luego sube hasta entero.
        let vuelve = medio + ms(150);
        let _ = app.update(Message::Frame(vuelve));
        assert!((alfa(&app, medio) - 0.14 * ease(0.5)).abs() < 1e-3);
        assert!((alfa(&app, vuelve) - 0.14 * ease(450.0 / 600.0)).abs() < 1e-3);
        let _ = app.update(Message::Frame(t0 + ms(2250)));
        let tinta = brillo(&app, 1).tinta(t0 + ms(2250), false);
        assert_eq!(tinta.alfa, 0.14);
        assert_eq!((tinta.desde, tinta.hasta), barrido(ms(2250)));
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

    fn color(p: [u8; 3]) -> Color {
        Color::from_rgb8(p[0], p[1], p[2])
    }

    /// `app` dibujada entera con su tinta y sin ella: la misma vista, con los estados de sus agentes y sin sus brillos.
    fn con_y_sin(app: &mut App) -> (Vec<u8>, Vec<u8>) {
        let size = Size::new(app.window.width, app.window.height);
        let con = render(app.view(), size);
        let brillos: Vec<_> = app.tabs.iter_mut().map(|t| t.brillo.take()).collect();
        let sin = render(app.view(), size);
        for (tab, brillo) in app.tabs.iter_mut().zip(brillos) {
            tab.brillo = brillo;
        }
        (con, sin)
    }

    /// Si los px de `a` y `b` son iguales en todo el rect `(x, y, w, h)` de la ventana de `app`.
    fn iguales(app: &App, a: &[u8], b: &[u8], (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        let ancho = app.window.width;
        (y as usize..(y + h) as usize).all(|fila| {
            (x as usize..(x + w) as usize).all(|col| {
                px(a, ancho, col as f32, fila as f32) == px(b, ancho, col as f32, fila as f32)
            })
        })
    }

    #[test]
    fn the_active_tints_on_the_plate_at_half() {
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        app.reducir = true;
        let t = app.now + ms(10);
        app.badges
            .insert(100, ("agentes".into(), RunState::Working));
        marca(&mut app, 102, RunState::Working, t);
        let (con, sin) = con_y_sin(&mut app);
        let f = fichas(&app);
        // La activa va en la placa: la placa dibuja su ficha.
        let slide = app.slide.as_ref().unwrap().at(app.now);
        assert!(
            frame::camino_de_la_ficha(app.window, Some(slide), app.pagina_en_la_placa()).is_some()
        );
        let w = app.window.width;
        let en = |pixels: &[u8], (x, y): (f32, f32)| px(pixels, w, x, y);
        let trabajando = |alfa: f32, at| sobre(look::trabajando(), alfa, color(en(&sin, at)));
        // La ficha 0, en la placa, a la mitad: arriba de la fila y a lo alto de la fila, sin otra tinta encima. Lejos
        // del texto, que va encima.
        let centro = slide.0 + slide.1 / 2.0;
        let fila = app.chrome.header.y + PILL_Y + 2.0;
        for at in [(centro, TAB_TOP + 2.0), (centro, fila)] {
            let p = en(&con, at);
            assert!(is(p, trabajando(0.07, at)), "{at:?}: {p:?}");
        }
        // La ficha 2, en la fila, con toda su tinta.
        let at = (f[2].0 + f[2].1 / 2.0, fila);
        let p = en(&con, at);
        assert!(is(p, trabajando(0.14, at)), "{p:?}");
        // La ficha 1, sin agente, no cambia.
        let (x1, w1) = f[1];
        let alto = app.chrome.header.y + PILL_Y;
        assert!(iguales(&app, &con, &sin, (x1, alto, w1, PILL_H)));
        // La terminal no se tiñe: de la orilla del panel hacia abajo, todo igual.
        assert!(iguales(
            &app,
            &con,
            &sin,
            (0.0, BAR, w, app.window.height - BAR)
        ));
    }

    #[test]
    fn the_tint_goes_under_the_text() {
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["agente", "agente"], 0);
        app.reducir = true;
        let t = app.now + ms(10);
        marca(&mut app, 100, RunState::Working, t);
        marca(&mut app, 101, RunState::Working, t);
        let (con, sin) = con_y_sin(&mut app);
        assert_ne!(con, sin, "se tiñe");
        let [r, g, b, _] = look::tinta().into_rgba8();
        let letra = sin
            .chunks(4)
            .zip(con.chunks(4))
            .filter(|(s, _)| s[..3] == [r, g, b]);
        let mut n = 0;
        for (s, c) in letra {
            assert_eq!(s, c);
            n += 1;
        }
        assert!(n > 0, "la ficha al frente tiene letra en `look::tinta`");
        // La ficha 1 va en la fila, no en la placa: su tinta la pone el encabezado, debajo de las fichas. Sin el marco
        // encima, su letra va en `look::apagado`; a escala 1 ningún px la cubre entero, así que cuenta el que queda a
        // un redondeo de ella, y ese conserva su color con la tinta. Si las tintas subieran sobre las fichas en el
        // `stack` del encabezado, se teñiría.
        let (x, w) = fichas(&app)[1];
        let y = app.chrome.header.y + PILL_Y;
        let ancho = app.window.width;
        let mut n = 0;
        for fila in y as usize..(y + PILL_H) as usize {
            for col in x as usize..(x + w) as usize {
                let (c, f) = (col as f32, fila as f32);
                let s = px(&sin, ancho, c, f);
                if is(s, look::apagado()) {
                    let p = px(&con, ancho, c, f);
                    assert!(is(p, color(s)), "({c}, {f}): {p:?} en vez de {s:?}");
                    n += 1;
                }
            }
        }
        assert!(n > 0, "la ficha en la fila tiene letra en `look::apagado`");
    }

    #[test]
    fn without_the_plate_tab_the_active_tints_as_a_pill() {
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        app.reducir = true;
        app.ajustes.enfocada = true;
        let t = app.now + ms(10);
        marca(&mut app, 100, RunState::Working, t);
        assert!(
            app.slide.is_some(),
            "la placa tiene la ficha; la vista no la pone"
        );
        let (con, sin) = con_y_sin(&mut app);
        let (x, w) = fichas(&app)[0];
        let ancho = app.window.width;
        let en = |pixels: &[u8], (x, y): (f32, f32)| px(pixels, ancho, x, y);
        // La ficha 0, en la fila, con toda su tinta.
        let y = app.chrome.header.y + PILL_Y;
        let at = (x + w / 2.0, y + 2.0);
        let p = en(&con, at);
        assert!(
            is(p, sobre(look::trabajando(), 0.14, color(en(&sin, at)))),
            "{p:?}"
        );
        // Sus esquinas, fuera del radio, no.
        let (x0, x1) = (x.ceil(), (x + w).floor() - 1.0);
        for at in [
            (x0, y),
            (x1, y),
            (x0, y + PILL_H - 1.0),
            (x1, y + PILL_H - 1.0),
        ] {
            assert_eq!(en(&con, at), en(&sin, at), "{at:?}");
        }
        // Lo demás queda igual, la placa incluida: solo cambia la ficha.
        let (alto, ancho_u) = (app.window.height as usize, ancho as usize);
        for fila in 0..alto {
            for col in 0..ancho_u {
                let (c, f) = (col as f32, fila as f32);
                let en_la_ficha = c >= x - 1.0 && c <= x + w && f >= y - 1.0 && f <= y + PILL_H;
                if !en_la_ficha {
                    assert_eq!(en(&con, (c, f)), en(&sin, (c, f)), "({c}, {f})");
                }
            }
        }
    }

    #[test]
    fn working_after_done_takes_the_common_clock_and_stays() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 102, RunState::Working, t0);
        marca(&mut app, 101, RunState::Working, t0);
        let t1 = t0 + ms(1000);
        marca(&mut app, 101, RunState::Done, t1);
        assert_eq!(brillo(&app, 1).tinte, Tinte::Termino);
        // Vuelve a trabajar mientras «terminó» sigue vivo: barre con el reloj de la 2, no con el de «terminó».
        marca(&mut app, 101, RunState::Working, t1 + ms(300));
        let b = brillo(&app, 1);
        assert_eq!(b.tinte, Tinte::Trabaja);
        assert_eq!(b.origen, brillo(&app, 2).origen);
        assert_eq!(b.origen, t0);
        // Y ya no se va en `TERMINA`: sigue mientras trabaja.
        assert!(!b.se_fue(t1 + TERMINA));
        let _ = app.update(Message::Frame(t1 + TERMINA + ms(10)));
        assert_eq!(brillo(&app, 1).tinte, Tinte::Trabaja);
    }

    /// Cuatro pestañas teñidas, a 3x:
    /// `TSUBA_PESTANA_PNG=pestanas.png cargo test -p tsuba --bin tsuba paints_the_tinted_tabs -- --ignored`. La
    /// activa trabaja a mitad del barrido; las otras: una espera en un golpe, otra con error y otra terminó hace 300 ms.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_tinted_tabs() {
        const ZOOM: u32 = 3;
        crate::palette::tests::space_mono();
        let out = std::env::var("TSUBA_PESTANA_PNG").expect("falta TSUBA_PESTANA_PNG");
        let mut app = with_tabs(&["caja", "pagos", "recibos", "docs"], 0);
        app.reducir = false;
        for (tab, programa) in app.tabs.iter().zip(["claude", "codex", "gemini", "claude"]) {
            app.told.insert(tab.focus, (None, Some(programa.into())));
        }
        let t0 = app.now + ms(10);
        for (pane, state) in [
            (100, RunState::Working),
            (101, RunState::Blocked),
            (102, RunState::Error),
            (103, RunState::Working),
        ] {
            app.badges.insert(pane, ("agentes".into(), state));
        }
        let _ = app.update(Message::Frame(t0));
        // 9750 ms: el barrido va a la mitad (750 de 3000) y el latido en su golpe (150 de 2400).
        let t = t0 + ms(9750);
        marca(&mut app, 103, RunState::Done, t - ms(300));
        let _ = app.update(Message::Frame(t));
        assert_eq!(brillo(&app, 3).tinte, Tinte::Termino);
        let vista = app.view();
        let mut tree = iced::advanced::widget::Tree::new(vista.as_widget());
        let pixels = render_a(ZOOM, &Theme::Dark, &mut tree, vista, app.window);
        let (w, h) = (
            app.window.width as u32 * ZOOM,
            app.window.height as u32 * ZOOM,
        );
        let color = ::image::ExtendedColorType::Rgba8;
        ::image::save_buffer(out, &pixels, w, h, color).unwrap();
    }
}
