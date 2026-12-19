//! La tinta de las pestañas cuyo agente trabaja, te espera, dio error o terminó: un color sólido detrás del texto de
//! su ficha, en canvas. En la activa rellena la forma de su ficha en la placa (`frame::camino_de_la_ficha`) con la
//! mitad de tinta; en las demás, la ficha de la fila (`pildora`), en una capa debajo de las fichas (`Tintas`).
//!
//! El reloj de cada ficha (`Brillo`) da su tinta (`Tinta`): un color sólido por estado que respira, sube y baja sin
//! moverse de lugar (`respiro`). Cada estado a su ritmo: te espera y el error, rápido, de urgencia; trabaja, más
//! despacio; terminó, el más tranquilo, y hasta que ves su pestaña (`App::brillos`). Las fichas con el mismo
//! ritmo van en fase: todas cuentan desde el mismo origen.

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Path};
use iced::{Color, Rectangle, Renderer, Theme, mouse};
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

/// Un respiro de «te espera» y del error: el más rápido, de urgencia.
pub(crate) const RESPIRA_ESPERA: Duration = Duration::from_millis(900);
/// Un respiro de «trabaja»: más lento que «te espera» y más rápido que «terminó».
pub(crate) const RESPIRA_TRABAJA: Duration = Duration::from_millis(1800);
/// Un respiro de «terminó»: el más tranquilo.
pub(crate) const RESPIRA_TERMINO: Duration = Duration::from_millis(3500);

/// La tinta de «trabaja» y de «terminó» al respirar: de la menor a la mayor.
const TINTA_TRANQUILA: (f32, f32) = (0.04, 0.18);
/// La tinta de «te espera» y del error al respirar: de la menor a la mayor.
const TINTA_URGENTE: (f32, f32) = (0.06, 0.28);
/// La tinta quieta de «trabaja» y de «terminó», con «reducir».
const QUIETA_TRANQUILA: f32 = 0.14;
/// La tinta quieta de «te espera» y del error, con «reducir»: el mismo 16 % del fondo ámbar de la barra
/// (`look::fondo_ambar`, en look.rs). Si cambia uno, que cambie el otro.
const QUIETA_URGENTE: f32 = 0.16;

/// La fase de `pasado` en un ciclo de `ciclo`, en [0, 1).
fn fase(pasado: Duration, ciclo: Duration) -> f32 {
    let resto = pasado.as_nanos() % ciclo.as_nanos();
    // En f32 lo que queda justo antes del final del ciclo puede redondear a 1: es 0.
    (resto as f32 / ciclo.as_nanos() as f32).rem_euclid(1.0)
}

/// El alfa de `tinte` tras `pasado` respirando: sube y baja suave, en coseno, de su menor al empezar el ciclo a su
/// mayor a la mitad.
pub(crate) fn respiro(tinte: Tinte, pasado: Duration) -> f32 {
    let (ciclo, (bajo, alto)) = match tinte {
        Tinte::Espera | Tinte::Error => (RESPIRA_ESPERA, TINTA_URGENTE),
        Tinte::Trabaja => (RESPIRA_TRABAJA, TINTA_TRANQUILA),
        Tinte::Termino => (RESPIRA_TERMINO, TINTA_TRANQUILA),
    };
    bajo + (alto - bajo) * (1.0 - (TAU * fase(pasado, ciclo)).cos()) / 2.0
}

/// Qué dice la tinta de una ficha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tinte {
    Trabaja,
    Espera,
    Error,
    Termino,
}

/// La tinta de una ficha en un instante: su color y cuánto se ve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tinta {
    pub(crate) color: Color,
    pub(crate) alfa: f32,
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

/// El reloj de la tinta de una pestaña: su tinte, desde cuándo respira y cuánto se ve. Aparece en `ENTRA` y se va en
/// `SE_VA`; al cambiar de tinte no vuelve a entrar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Brillo {
    pub(crate) tinte: Tinte,
    origen: Instant,
    alfa: Tramo,
}

/// `dura`, o nada con «reducir».
fn dura(dura: Duration, reducir: bool) -> Duration {
    if reducir { Duration::ZERO } else { dura }
}

impl Brillo {
    /// Uno de `tinte` que respira desde `origen` y empieza a aparecer en `now`.
    pub(crate) fn nace(tinte: Tinte, origen: Instant, now: Instant, reducir: bool) -> Brillo {
        let mut alfa = Tramo::new(0.0).con(ease);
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

    /// La tinta en `now`, ya por lo que se ve. Con «reducir», quieta: la tranquila o la urgente. El color se lee del
    /// tema aquí: puede cambiar mientras dura.
    pub(crate) fn tinta(&self, now: Instant, reducir: bool) -> Tinta {
        let pasado = now.saturating_duration_since(self.origen);
        let color = match self.tinte {
            Tinte::Trabaja => look::trabajando(),
            Tinte::Espera => look::ambar(),
            Tinte::Error => look::peligro(),
            Tinte::Termino => look::verde(),
        };
        let alfa = match self.tinte {
            Tinte::Trabaja | Tinte::Termino if reducir => QUIETA_TRANQUILA,
            Tinte::Espera | Tinte::Error if reducir => QUIETA_URGENTE,
            tinte => respiro(tinte, pasado),
        };
        Tinta {
            color,
            alfa: alfa * self.alfa.at(now),
        }
    }

    /// Si ya se fue: va a nada y llegó.
    pub(crate) fn se_fue(&self, now: Instant) -> bool {
        self.alfa.destino() == 0.0 && !self.alfa.moving(now)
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
    /// `Error` es error. Al pasar a `Done` con un brillo, respira «terminó» hasta que lo ves: su pestaña al frente con la
    /// ventana con foco. Si queda al frente sin foco (estás en otra app), espera a que vuelvas. Sin brillo, nada. Lo que
    /// nace o cambia de tinte toma el origen común: el de un brillo vivo, o `now` si no hay ninguno. Así las fichas con
    /// el mismo ritmo van en fase.
    pub(crate) fn brillos(&mut self) {
        let (now, reducir) = (self.now, self.reducir);
        let vista = self.window_focused.then_some(self.active);
        let estados: Vec<Option<RunState>> =
            self.tabs.iter().map(|tab| self.tab_badge(tab)).collect();
        let origen = self
            .tabs
            .iter()
            .find_map(|tab| tab.brillo.as_ref())
            .map_or(now, |b| b.origen);
        for (t, (tab, estado)) in self.tabs.iter_mut().zip(estados).enumerate() {
            let tinte = match estado {
                Some(RunState::Working) => Some(Tinte::Trabaja),
                Some(RunState::Blocked) => Some(Tinte::Espera),
                Some(RunState::Error) => Some(Tinte::Error),
                Some(RunState::Done | RunState::Idle) | None => None,
            };
            match &mut tab.brillo {
                None => tab.brillo = tinte.map(|t| Brillo::nace(t, origen, now, reducir)),
                Some(brillo) if tinte.is_some() => brillo.sigue(tinte, origen, now, reducir),
                // «Terminó» sigue hasta que lo ves.
                Some(brillo) if brillo.tinte == Tinte::Termino => {}
                Some(brillo) if estado == Some(RunState::Done) => {
                    brillo.sigue(Some(Tinte::Termino), origen, now, reducir);
                }
                Some(brillo) => brillo.sigue(None, origen, now, reducir),
            }
            // Se quita el que ya se fue, y «terminó» si ya lo ves: también el que acaba de terminar al frente.
            let visto = |b: &Brillo| b.tinte == Tinte::Termino && vista == Some(t);
            if tab
                .brillo
                .as_ref()
                .is_some_and(|b| b.se_fue(now) || visto(b))
            {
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

/// `forma` rellena con `tinta`, sin salir de `limite`, en px del lienzo. Sin alfa, nada. Va en su propia geometría,
/// con su límite: `Frame::with_clip` no sirve, porque tiny-skia pega lo dibujado sin recortarlo, y el límite
/// de una geometría sí lo recortan tiny-skia y wgpu. Se dibuja en las coordenadas del lienzo.
pub(crate) fn pintar(
    renderer: &Renderer,
    limite: Rectangle,
    forma: &Path,
    tinta: Tinta,
) -> Option<canvas::Geometry> {
    if tinta.alfa <= 0.0 {
        return None;
    }
    let mut frame = canvas::Frame::with_bounds(renderer, limite);
    frame.fill(forma, fade(tinta.color, tinta.alfa));
    Some(frame.into_geometry())
}

/// Las tintas de las fichas de la fila: de cada una, lo que se ve y su ficha entera, en px del lienzo,
/// y su tinta. Van debajo de las fichas, así que el texto y la × quedan encima. Es inerte: no pone cursor y gana el de la ficha.
pub(crate) struct Tintas(pub(crate) Vec<(Rectangle, Rectangle, Tinta)>);

impl canvas::Program<Message> for Tintas {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        self.0
            .iter()
            .filter_map(|&(visto, r, tinta)| pintar(renderer, visto, &pildora(r), tinta))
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
            canvas(Tintas(vec![(FICHA, FICHA, tinta)]))
                .width(Fill)
                .height(Fill)
                .into(),
            Size::new(120.0, 46.0),
        )
    }

    /// `INK` al 50 %.
    const ENTERA: Tinta = Tinta {
        color: INK,
        alfa: 0.5,
    };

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
        let pixels = tenida(ENTERA);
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
        // Sin alfa no pinta nada.
        let nada = |pixels: Vec<u8>| pixels.chunks(4).all(|p| p[..3] == [0, 0, 0]);
        assert!(nada(tenida(Tinta {
            alfa: 0.0,
            ..ENTERA
        })));
    }

    #[test]
    fn the_plate_tints_the_tab_and_never_the_terminal() {
        let (x, w) = (300.0, 120.0);
        let sin = placa(None);
        let en = |pixels: &[u8], x: f32, y: f32| px(pixels, 1078.0, x, y);
        // Toda la ficha, de orilla a orilla, y nada fuera de ella ni en la terminal: de la orilla del panel (y = BAR)
        // hacia abajo, igual.
        let con = placa(Some(ENTERA));
        let y = TAB_TOP + 2.0;
        for x in [x + w / 4.0, x + w * 3.0 / 4.0] {
            let fondo = color(en(&sin, x, y));
            assert!(is(en(&con, x, y), sobre(INK, 0.5, fondo)), "{x}");
        }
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

    fn cerca(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    /// Que `tinte` respire cada `ciclo` de `bajo` a `alto`: lo menor al empezar el ciclo, lo mayor a la mitad, a medio
    /// camino en los cuartos; sube toda la primera mitad y baja toda la segunda, en su lugar y sin saltos.
    fn respira_cada(tinte: Tinte, ciclo: u64, (bajo, alto): (f32, f32)) {
        let a = |n| respiro(tinte, ms(n));
        let medio = (bajo + alto) / 2.0;
        for (n, esperado) in [
            (0, bajo),
            (ciclo / 4, medio),
            (ciclo / 2, alto),
            (ciclo * 3 / 4, medio),
            (ciclo, bajo),
        ] {
            assert!(cerca(a(n), esperado), "{tinte:?} en {n}: {}", a(n));
        }
        let paso = ciclo / 36;
        for n in (0..ciclo / 2 - paso).step_by(paso as usize) {
            assert!(a(n + paso) > a(n), "{tinte:?} sube en {n}");
            let m = ciclo / 2 + n;
            assert!(a(m + paso) < a(m), "{tinte:?} baja en {m}");
        }
        // Nunca sale de su menor y su mayor, tampoco tras un día.
        for n in (0..10_000).step_by(37).chain([86_400_000 + 449]) {
            let x = a(n);
            assert!(
                (bajo - 1e-4..=alto + 1e-4).contains(&x),
                "{tinte:?} en {n}: {x}"
            );
        }
    }

    #[test]
    fn each_state_breathes_at_its_own_pace() {
        // Te espera y el error, los más rápidos y con más tinta; trabaja, más despacio; terminó, el más tranquilo.
        respira_cada(Tinte::Espera, 900, (0.06, 0.28));
        respira_cada(Tinte::Error, 900, (0.06, 0.28));
        respira_cada(Tinte::Trabaja, 1800, (0.04, 0.18));
        respira_cada(Tinte::Termino, 3500, (0.04, 0.18));
        assert_eq!(RESPIRA_ESPERA, ms(900));
        assert_eq!(RESPIRA_TRABAJA, ms(1800));
        assert_eq!(RESPIRA_TERMINO, ms(3500));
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
        let respira = |n| respiro(Tinte::Trabaja, ms(n));
        assert!((tinta(&app, t0 + ms(300)).alfa - respira(300) * ease(0.5)).abs() < 1e-4);
        // Respira desde que nació: entera, en su punto del ciclo.
        assert_eq!(tinta(&app, t0 + ENTRA).alfa, respira(600));
        assert!(cerca(tinta(&app, t0 + ms(900)).alfa, 0.18));
        assert!(cerca(tinta(&app, t0 + ms(1800)).alfa, 0.04));
        assert_eq!(tinta(&app, t0 + ENTRA).color, look::trabajando());
        // Un mensaje que no es `Frame` puede dejar `now` antes del origen: no respira hacia atrás.
        assert_eq!(tinta(&app, t0 - ms(5)).alfa, 0.0);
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
    fn waiting_breathes_fast_in_amber_and_error_in_red() {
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
            assert_eq!(tinta.alfa, respiro(Tinte::Espera, t - b.origen));
        }
        // El reloj es el de `t0`: a 450 ms de un ciclo de 900, lo mayor; al empezar otro, lo menor.
        assert!(cerca(b.tinta(t0 + ms(1350), false).alfa, 0.28));
        assert!(cerca(b.tinta(t0 + ms(1800), false).alfa, 0.06));
        assert_eq!(app.ritmo(), Ritmo::Brillo, "respira: sigue el reloj");
        let t2 = t1 + ms(500);
        marca(&mut app, 101, RunState::Error, t2);
        let b = brillo(&app, 1);
        assert_eq!(b.tinte, Tinte::Error);
        let tinta = b.tinta(t2 + ms(300), false);
        assert_eq!(tinta.color, look::peligro());
        assert_eq!(tinta.alfa, respiro(Tinte::Error, t2 + ms(300) - b.origen));
    }

    #[test]
    fn tabs_in_the_same_state_breathe_in_phase() {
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
    fn tabs_that_finished_at_different_times_breathe_in_phase() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        marca(&mut app, 102, RunState::Working, t0 + ms(400));
        marca(&mut app, 101, RunState::Done, t0 + ms(1000));
        marca(&mut app, 102, RunState::Done, t0 + ms(2300));
        let (b1, b2) = (brillo(&app, 1), brillo(&app, 2));
        assert_eq!((b1.tinte, b2.tinte), (Tinte::Termino, Tinte::Termino));
        for n in (0..8000).step_by(61) {
            let t = t0 + ms(2300) + ms(n);
            assert_eq!(b1.tinta(t, false), b2.tinta(t, false), "{n}");
        }
    }

    #[test]
    fn done_breathes_in_green_until_you_enter_the_tab() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        let t1 = t0 + ms(1000);
        marca(&mut app, 101, RunState::Done, t1);
        let b = brillo(&app, 1);
        assert_eq!(b.tinte, Tinte::Termino);
        // En verde, con el reloj común: el de cuando empezó a trabajar.
        assert_eq!(b.origen, t0);
        let tinta = b.tinta(t1, false);
        assert_eq!(tinta.color, look::verde());
        assert_eq!(tinta.alfa, respiro(Tinte::Termino, t1 - t0));
        // Sigue respirando pasados los 2 s, y los 20.
        for n in [2000, 5000, 20_000] {
            let _ = app.update(Message::Frame(t1 + ms(n)));
            assert_eq!(brillo(&app, 1).tinte, Tinte::Termino, "{n}");
        }
        // Lo menor y lo mayor de su ciclo de 3,5 s.
        let b = brillo(&app, 1);
        assert!(cerca(b.tinta(t0 + ms(35_000), false).alfa, 0.04));
        assert!(cerca(b.tinta(t0 + ms(36_750), false).alfa, 0.18));
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        assert!(!app.moving(), "respirar no pide cuadros enteros");
        // Entrar a su pestaña la quita, y ya no pide cuadros.
        let _ = app.update(Message::SelectTab(1));
        assert!(app.tabs[1].brillo.is_none());
        assert_eq!(app.tinta_de(&app.tabs[1]), None);
        let _ = app.update(Message::Frame(t1 + ms(21_000)));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // No vuelve: ni con otros cuadros ni al salir de ella, aunque su agente siga en «terminó».
        let _ = app.update(Message::SelectTab(0));
        let _ = app.update(Message::Frame(t1 + ms(22_000)));
        assert!(app.tabs[1].brillo.is_none());
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Hasta el siguiente «terminó».
        marca(&mut app, 101, RunState::Working, t1 + ms(23_000));
        marca(&mut app, 101, RunState::Done, t1 + ms(25_000));
        assert_eq!(brillo(&app, 1).tinte, Tinte::Termino);
        // Una pestaña que ya nace terminada no se tiñe.
        let mut app = with_tabs(&["a", "b"], 0);
        let t = app.now + ms(10);
        marca(&mut app, 101, RunState::Done, t);
        assert!(app.tabs[1].brillo.is_none());
    }

    #[test]
    fn done_on_the_active_tab_is_not_tinted() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 100, RunState::Working, t0);
        assert_eq!(brillo(&app, 0).tinte, Tinte::Trabaja);
        // Termina con su pestaña al frente: ya la estás viendo. Se quita en el mismo cuadro, sin verde.
        let t1 = t0 + ms(2000);
        marca(&mut app, 100, RunState::Done, t1);
        assert!(app.tabs[0].brillo.is_none());
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Y al salir de ella enseguida tampoco aparece.
        let _ = app.update(Message::SelectTab(1));
        let _ = app.update(Message::Frame(t1 + ms(100)));
        assert!(app.tabs[0].brillo.is_none());
    }

    #[test]
    fn done_that_becomes_active_without_focus_waits_for_the_window() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        marca(&mut app, 101, RunState::Done, t0 + ms(1000));
        assert_eq!(brillo(&app, 1).tinte, Tinte::Termino);
        // Mientras estás en otra app se cierra la activa, y «b», que terminó, queda al frente: no la has visto.
        let _ = app.update(Message::Window(window::Event::Unfocused));
        assert!(!app.window_focused);
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active, 0);
        let _ = app.update(Message::Frame(t0 + ms(3000)));
        assert_eq!(brillo(&app, 0).tinte, Tinte::Termino, "espera a la ventana");
        // Al volver a la ventana la ves: se quita.
        let _ = app.update(Message::Window(window::Event::Focused));
        assert!(app.tabs[0].brillo.is_none());
        let _ = app.update(Message::Frame(t0 + ms(10_000)));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Lo mismo si termina al frente mientras estás en otra app: verde hasta que vuelves.
        marca(&mut app, 101, RunState::Working, t0 + ms(11_000));
        let _ = app.update(Message::Window(window::Event::Unfocused));
        marca(&mut app, 101, RunState::Done, t0 + ms(12_000));
        assert_eq!(brillo(&app, 0).tinte, Tinte::Termino);
        let _ = app.update(Message::Window(window::Event::Focused));
        assert!(app.tabs[0].brillo.is_none());
    }

    #[test]
    fn entering_one_done_tab_leaves_the_others_green() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        marca(&mut app, 102, RunState::Working, t0);
        marca(&mut app, 101, RunState::Done, t0 + ms(1000));
        marca(&mut app, 102, RunState::Done, t0 + ms(1000));
        // De la 0 a la 2: la 2 se quita y la 1, que no viste, sigue en verde.
        let _ = app.update(Message::SelectTab(2));
        assert!(app.tabs[2].brillo.is_none());
        assert_eq!(brillo(&app, 1).tinte, Tinte::Termino);
        let _ = app.update(Message::Frame(t0 + ms(5000)));
        assert_eq!(brillo(&app, 1).tinte, Tinte::Termino);
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        // Y se quita al entrar a ella. Pasado el deslizar de la ficha, nada pide cuadros.
        let _ = app.update(Message::SelectTab(1));
        assert!(app.tabs[1].brillo.is_none());
        let _ = app.update(Message::Frame(t0 + ms(10_000)));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
    }

    #[test]
    fn a_short_pause_does_not_restart_the_breath() {
        let mut app = with_tabs(&["a", "b"], 0);
        let t0 = app.now + ms(10);
        marca(&mut app, 101, RunState::Working, t0);
        marca(&mut app, 101, RunState::Idle, t0 + ms(1000));
        let alfa = |app: &App, t| brillo(app, 1).tinta(t, false).alfa;
        let llevaba = alfa(&app, t0 + ms(1200));
        let respira = |n| respiro(Tinte::Trabaja, ms(n));
        assert!(0.0 < llevaba && llevaba < respira(1200), "{llevaba}");
        marca(&mut app, 101, RunState::Working, t0 + ms(1200));
        assert!((alfa(&app, t0 + ms(1200)) - llevaba).abs() < 1e-4);
        // Vuelve a subir hacia donde va el respiro, en el mismo ciclo: el reloj no volvió a empezar.
        let sube = |n| alfa(&app, t0 + ms(n)) / respira(n);
        assert!(sube(1300) > llevaba / respira(1200), "vuelve a subir");
        assert_eq!(alfa(&app, t0 + ms(1200) + ENTRA), respira(1800));
        assert_eq!(brillo(&app, 1).origen, t0);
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
        let respira = |t: Instant| respiro(Tinte::Trabaja, t - t0);
        assert!((alfa(&app, medio) - respira(medio) * ease(0.5)).abs() < 1e-4);
        let _ = app.handle(Message::SeVe(false));
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        // Pasa tiempo tapada: un respiro que se congelara al taparse quedaría 50 ms atrás al volver.
        let _ = app.update(Message::Frame(medio + ms(50)));
        let _ = app.handle(Message::SeVe(true));
        assert_eq!(app.ritmo(), Ritmo::Brillo);
        // Al volver, el alfa sigue donde iba, sin saltos: el mismo en `medio` y luego sube hasta entero.
        let vuelve = medio + ms(150);
        let _ = app.update(Message::Frame(vuelve));
        assert!((alfa(&app, medio) - respira(medio) * ease(0.5)).abs() < 1e-4);
        assert!((alfa(&app, vuelve) - respira(vuelve) * ease(450.0 / 600.0)).abs() < 1e-4);
        let _ = app.update(Message::Frame(t0 + ms(2700)));
        assert!(cerca(alfa(&app, t0 + ms(2700)), 0.18));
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
        let quieta = |color, alfa| Tinta { color, alfa };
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
        // Terminar queda quieto en verde hasta que entras.
        marca(&mut app, 101, RunState::Done, t0 + ms(10));
        for n in [10, 500, 3000, 20_000] {
            let _ = app.update(Message::Frame(t0 + ms(n)));
            assert_eq!(
                brillo(&app, 1).tinta(t0 + ms(n), true),
                quieta(look::verde(), 0.14),
                "{n}"
            );
        }
        assert_eq!(app.ritmo(), Ritmo::Quieto);
        let _ = app.update(Message::SelectTab(1));
        assert!(app.tabs[1].brillo.is_none());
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
        // Vuelve a trabajar mientras «terminó» sigue vivo: respira en fase con la 2, que nunca dejó de trabajar.
        marca(&mut app, 101, RunState::Working, t1 + ms(300));
        let b = brillo(&app, 1);
        assert_eq!(b.tinte, Tinte::Trabaja);
        assert_eq!(b.origen, brillo(&app, 2).origen);
        assert_eq!(b.origen, t0);
        let t = t1 + ms(5000);
        assert_eq!(b.tinta(t, false), brillo(&app, 2).tinta(t, false));
        // Y sigue mientras trabaja.
        let _ = app.update(Message::Frame(t));
        assert_eq!(brillo(&app, 1).tinte, Tinte::Trabaja);
    }

    /// Los cuatro estados en cinco pestañas, a 3x:
    /// `TSUBA_PESTANA_PNG=pestanas.png cargo test -p tsuba --bin tsuba paints_the_tinted_tabs -- --ignored`. La
    /// activa trabaja (a la mitad, en la placa); las otras: una te espera, otra con error, otra terminó y otra trabaja.
    /// En un instante con todas bien teñidas: los tres ritmos no llegan juntos a lo más alto.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_tinted_tabs() {
        const ZOOM: u32 = 3;
        crate::palette::tests::space_mono();
        let out = std::env::var("TSUBA_PESTANA_PNG").expect("falta TSUBA_PESTANA_PNG");
        let mut app = with_tabs(&["caja", "pagos", "recibos", "docs", "api"], 0);
        app.reducir = false;
        for (tab, programa) in app
            .tabs
            .iter()
            .zip(["claude", "codex", "gemini", "claude", "codex"])
        {
            app.told.insert(tab.focus, (None, Some(programa.into())));
        }
        let t0 = app.now + ms(10);
        for (pane, state) in [
            (100, RunState::Working),
            (101, RunState::Blocked),
            (102, RunState::Error),
            (103, RunState::Working),
            (104, RunState::Working),
        ] {
            app.badges.insert(pane, ("agentes".into(), state));
        }
        let _ = app.update(Message::Frame(t0));
        // 103 200 ms: te espera a 600 de 900 (22,5 %), trabaja a 600 de 1800 (14,5 %) y terminó a 1700 de 3500
        // (17,9 %, casi lo más alto).
        let t = t0 + ms(103_200);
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
