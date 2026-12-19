//! El pie: la celda de ajustes sobre el riel y la barra de abajo (boceto `.foot`). A la izquierda de la barra, la
//! carpeta y la rama del panel con foco y los campos que mandan los plugins: textos, medidores y anillos. A la
//! derecha, el aviso de la app, si hay, y el agente del panel: su punto, su dibujo, su estado y desde cuándo, un
//! botón a su panel. Sin agente, ahí van los demás eventos y el reloj. Antes del agente o del reloj, la pastilla de
//! un plan (`plan_vista.rs`) o de un tablero del taisho (`taisho_vista.rs`) escondidos.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::mem::MaybeUninit;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iced::widget::canvas::{self, Path, Stroke, path::Arc};
use iced::widget::text::Wrapping;
use iced::widget::tooltip::Position;
use iced::widget::{Row, canvas as canvas_widget, container, row, space, stack, text};
use iced::{
    Background, Border, Center, Color, Element, Fill, Padding, Radians, Rectangle, Renderer, Theme,
    mouse,
};
use tsuba_plugin::{BlockedKind, Field, PlanCard, RunState, TaishoCard};

use crate::agente_dibujo::{self, dibujo};
use crate::agentes_vista;
use crate::app::Message;
use crate::chrome::{Chrome, PANEL_GAP, RAIL};
use crate::header::{MIN_CELLS, cells, cortar, state_color, text_width};
use crate::icons::{ENGRANE, icon};
use crate::idioma::t;
use crate::layout::Rect;
use crate::look::{self, GHOST_FONT, UI_FONT, UI_SIZE, fade};
use crate::plan_vista::{self, NODO, Vista, anillo, hechas, listo, punto};
use crate::rail::{boton, hint};
use crate::salir::AlVolver;
use crate::sheet_spec::{cut, tone};
use crate::taisho_vista::{self, cuantos, llave, oferta, poco, queda, van};
use crate::tocable::{self, ENCOGE, ENCOGE_RENGLON, Estilo, Tocable};
use crate::vistazo::Mira;

/// Lo que se ve si la hora local no se puede saber.
const NO_CLOCK: &str = "--:--";

/// De la orilla del panel de la terminal a la barra, a cada lado.
const PAD: f32 = 16.0;
/// Entre las piezas de la barra, y entre lo que lleva cada una.
const ITEM_GAP: f32 = 18.0;
const GAP: f32 = 7.0;
/// Lado de los íconos y del anillo.
const ICON: f32 = 14.0;
/// Lo más que mide el nombre de la carpeta, el de la rama o el del lado.
const NOMBRE_MAX: f32 = 180.0;
/// Lo más largo que se lee de un texto de un campo o de un nombre, y de la hora de un evento, en letras.
const FIELD_MAX: usize = 120;
const TIME_MAX: usize = 12;
/// La barrita de un medidor y el alfa de su riel.
const BARRITA: (f32, f32) = (46.0, 4.0);
const BARRITA_RIEL: f32 = 0.2;
/// El radio y el grosor del anillo, y el alfa de su riel.
const RING: (f32, f32) = (5.0, 2.4);
const RING_RIEL: f32 = 0.22;
/// Desde qué porcentaje van en ámbar el contexto y los límites.
const ALTO: f32 = 80.0;
/// La pastilla del modelo: su margen a cada lado, su alto y su radio.
const PILL_PAD: f32 = 9.0;
const PILL_H: f32 = 22.0;
const PILL_RADIUS: f32 = 10.0;
/// El botón de un evento: lo más que mide, su alto, su margen a cada lado, lo que va entre sus partes y su radio.
const EVENT_MAX: f32 = 520.0;
const EVENT_H: f32 = 24.0;
const EVENT_PAD: f32 = 10.0;
const EVENT_GAP: f32 = 9.0;
const EVENT_RADIUS: f32 = 6.0;
/// Lo que el botón del agente se sale del margen de la barra.
const EVENT_OUT: f32 = 8.0;
/// El punto de un estado, y el grosor del que va en contorno.
const DOT: f32 = 7.0;
const DOT_LINE: f32 = 1.5;
/// La pastilla de un plan o de un tablero (`.pastilla` de sus bocetos): su alto, lo que separa sus partes, el punto de
/// un plan (el de un tablero es `NODO`), su kanji y su letra, y el alfa de su borde en ámbar.
const PLAN_H: f32 = 20.0;
const PLAN_GAP: f32 = 8.0;
const PLAN_PUNTO: f32 = 6.0;
const PLAN_KANJI: f32 = 12.0;
const PLAN_LETRA: f32 = 11.0;
const PLAN_BORDE: f32 = 0.6;
/// Lo que se queda la carpeta cuando falta lugar, entre los `keep` de los campos.
const KEEP_CARPETA: u16 = 5;
/// Más que cualquier campo: la rama es lo último que se va.
const KEEP_RAMA: u16 = u16::MAX;
/// Lo que el redondeo puede hacer que falte.
const ROUNDING: f32 = 0.01;
/// Lo que una pieza que abre algo se sale de lo que dibuja, a cada lado, dentro de su `Tocable`: su fondo encendido.
/// Se come del hueco que la separa de las demás, y el texto no se mueve.
pub(crate) const PIEZA_PAD: f32 = 6.0;
/// El fondo de una pastilla que abre algo, encima (`.pieza.pastilla:hover`): la tinta al 14 %.
const PILL_ENCIMA: f32 = 0.14;

/// De qué es el aviso del pie: el que espera confirmación va en óxido; el de la configuración o una división que no
/// cabe, en tenue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoticeKind {
    Confirm,
    Info,
}

impl NoticeKind {
    fn color(self) -> Color {
        match self {
            NoticeKind::Confirm => look::oxido(),
            NoticeKind::Info => look::tenue(),
        }
    }
}

/// La hora local de `now`, «21:34». Con `localtime_r`: la de la zona del sistema, con su horario de verano.
pub fn clock(now: SystemTime) -> String {
    let secs: libc::time_t = match now.duration_since(UNIX_EPOCH) {
        Ok(after) => libc::time_t::try_from(after.as_secs()).unwrap_or(libc::time_t::MAX),
        Err(before) => {
            -libc::time_t::try_from(before.duration().as_secs()).unwrap_or(libc::time_t::MAX)
        }
    };
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `localtime_r` solo lee `secs` y escribe en `tm`, los dos vivos durante la llamada; es la versión
    // reentrante, sin estado compartido entre hilos.
    let filled = unsafe { !libc::localtime_r(&secs, tm.as_mut_ptr()).is_null() };
    if !filled {
        return NO_CLOCK.to_owned();
    }
    // SAFETY: `localtime_r` no devolvió nulo, así que llenó `tm`.
    let tm = unsafe { tm.assume_init() };
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

/// Cuánto pasó desde `since` (en segundos desde la época): «ahora», «1 min», «2 h», «3 d». Uno que todavía no llega es
/// «ahora»: el reloj de la app va hasta medio minuto atrás.
pub fn desde(since: u64, now: SystemTime, lang: &str) -> String {
    let now = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match now.saturating_sub(since) / 60 {
        0 => t(lang, "ahora").to_owned(),
        m if m < 60 => format!("{m} min"),
        m if m < 24 * 60 => format!("{} h", m / 60),
        m => format!("{} d", m / (24 * 60)),
    }
}

/// Desde cuándo está un evento (`Field::Event`) en su estado, como se lee: «1 min» si corre, «hace 2 min» si espera
/// y la hora si ya acabó. De un agente que sigue en el estado con el que volvió (`al_volver`) no se sabe: vacío, o
/// «mientras no estabas» si terminó sin ti.
pub fn cuando<'a>(
    event: &'a Field,
    al_volver: Option<&AlVolver>,
    now: SystemTime,
    lang: &str,
) -> Cow<'a, str> {
    let Field::Event {
        state,
        time,
        agent,
        since,
        kind,
        ..
    } = event
    else {
        return "".into();
    };
    let al_volver =
        al_volver.filter(|v| !agent.is_empty() && state.is_some_and(|s| v.es(s, *kind)));
    match (since, state) {
        _ if al_volver.is_some_and(|v| v.termino.is_some()) => {
            t(lang, "mientras-no-estabas").into()
        }
        _ if al_volver.is_some() => "".into(),
        (None, _) => cut(time, TIME_MAX),
        // Lo que ya acabó dice a qué hora.
        (Some(s), Some(RunState::Done | RunState::Error)) => UNIX_EPOCH
            .checked_add(Duration::from_secs(*s))
            .map_or_else(|| NO_CLOCK.to_owned(), clock)
            .into(),
        (Some(s), _) => {
            let va = desde(*s, now, lang);
            if *state == Some(RunState::Blocked) && va != t(lang, "ahora") {
                t(lang, "hace").replace("{t}", &va).into()
            } else {
                va.into()
            }
        }
    }
}

/// Lo que se ve en el pie del panel con foco.
pub struct Pie<'a> {
    /// El nombre de la carpeta.
    pub carpeta: Option<String>,
    pub rama: Option<&'a str>,
    /// Si la rama abre su vistazo: solo en un proyecto, que tiene worktrees (`vistazo.rs`).
    pub rama_abre: bool,
    /// Los campos de los plugins. Si uno es el evento de un agente, todos son de su plugin (`plugins::Campos`).
    pub fields: &'a [Field],
    /// Lo que abre cada uno de `fields`, si abre algo; uno de más o de menos no abre nada.
    pub miras: Vec<Option<Mira>>,
    /// El vistazo abierto: su pieza se queda encendida.
    pub abierta: Option<&'a Mira>,
    /// El plan del agente, si va en su pastilla (`plan_vista.rs`).
    pub plan: Option<&'a PlanCard>,
    /// El tablero del taisho, si va en su pastilla, y su última línea (`taisho_vista.rs`).
    pub taisho: Option<(&'a TaishoCard, String)>,
    pub notice: Option<(&'a str, NoticeKind)>,
    /// El reloj, ya escrito, y la hora con la que se cuenta desde cuándo.
    pub clock: &'a str,
    pub hora: SystemTime,
    /// El estado con el que volvió el agente, si sigue en él.
    pub al_volver: Option<&'a AlVolver>,
    /// El kanji y el nombre del lado del panel; sin kanji, lo que dice la de uno que ya no está en la lista («sin
    /// lado»). `None` en el lado por omisión, que no se anuncia.
    pub lado: Option<(Option<char>, &'a str)>,
    pub lang: &'static str,
    /// El avance de la fuente de la interfaz.
    pub advance: f32,
    /// «Reducir movimiento»: lo que se toca llega a su estado en el primer cuadro.
    pub reducir: bool,
}

impl<'a> Pie<'a> {
    /// El agente del panel. Uno que terminó mientras no estabas se ve aunque su plugin no haya dicho nada todavía.
    fn agente(&self) -> Option<Evento<'a>> {
        self.fields
            .iter()
            .filter_map(|f| Evento::de(f, self))
            .find(|e| !e.agent.is_empty())
            .or_else(|| {
                Some(Evento {
                    state: Some(RunState::Done),
                    agent: self.al_volver?.termino.as_deref()?,
                    dice: t(self.lang, "listo").into(),
                    cuando: t(self.lang, "mientras-no-estabas").into(),
                    pide: false,
                    button: None,
                })
            })
    }
}

/// Un evento con sus textos ya hechos: lo que dice y desde cuándo.
#[derive(Clone, Debug, PartialEq)]
struct Evento<'a> {
    state: Option<RunState>,
    agent: &'a str,
    dice: Cow<'a, str>,
    /// Vacío si no se sabe.
    cuando: Cow<'a, str>,
    /// Pide permiso: el único que lleva fondo.
    pide: bool,
    /// Sin él no es de un plugin, y un clic no hace nada.
    button: Option<&'a str>,
}

impl<'a> Evento<'a> {
    fn de(field: &'a Field, pie: &Pie<'a>) -> Option<Evento<'a>> {
        let Field::Event {
            state,
            text,
            button,
            agent,
            kind,
            ..
        } = field
        else {
            return None;
        };
        Some(Evento {
            state: *state,
            agent,
            dice: field_text(text),
            cuando: cuando(field, pie.al_volver, pie.hora, pie.lang),
            pide: !agent.is_empty()
                && *state == Some(RunState::Blocked)
                && *kind == BlockedKind::Permission,
            button: Some(button),
        })
    }

    /// Lo que mide sin lo que dice.
    fn fijo(&self, advance: f32) -> f32 {
        let marca = match self.state {
            Some(RunState::Done) => ICON + EVENT_GAP,
            Some(RunState::Idle) | None => 0.0,
            Some(_) => DOT + EVENT_GAP,
        };
        let dibujo = if self.agent.is_empty() {
            0.0
        } else {
            agente_dibujo::ANCHO + EVENT_GAP
        };
        let cuando = if self.cuando.is_empty() {
            0.0
        } else {
            EVENT_GAP + width(&self.cuando, advance)
        };
        2.0 * EVENT_PAD + marca + dibujo + cuando
    }

    /// Con lo que dice cortado para medir a lo más `room` y `EVENT_MAX`; `None` si no quedaría casi nada.
    fn cabe(self, room: f32, advance: f32) -> Option<Evento<'a>> {
        let room = room.min(EVENT_MAX) - self.fijo(advance);
        let dice = en(&self.dice, room, advance)?.into();
        Some(Evento { dice, ..self })
    }

    fn vista(self, advance: f32, reducir: bool) -> Element<'a, Message> {
        let w = self.fijo(advance) + width(&self.dice, advance);
        let (tinta, apagado) = if self.pide {
            (look::ambar(), look::ambar())
        } else {
            (look::tinta(), look::apagado())
        };
        let mut dentro = row![].spacing(EVENT_GAP).align_y(Center);
        if let Some(marca) = marca(self.state) {
            dentro = dentro.push(marca);
        }
        if !self.agent.is_empty() {
            dentro = dentro.push(dibujo(self.agent, 1.0));
        }
        dentro = dentro.push(label(self.dice, tinta, advance));
        if !self.cuando.is_empty() {
            dentro = dentro.push(label(self.cuando, apagado, advance));
        }
        let dentro = container(dentro.height(Fill))
            .padding([0.0, EVENT_PAD])
            .width(w)
            .height(EVENT_H);
        // Sin botón, un clic no hace nada: va sin `Tocable`, con su fondo de hoy (H5).
        let Some(b) = self.button else {
            let fondo = self.pide.then(look::fondo_ambar);
            return dentro
                .style(move |_| container::Style {
                    background: fondo.map(Background::Color),
                    border: iced::border::rounded(EVENT_RADIUS),
                    ..container::Style::default()
                })
                .into();
        };
        // Encima, la tinta al 6 % de un renglón; el que pide permiso conserva su fondo ámbar, también encima.
        let estilo = if self.pide {
            tocable::quieto(look::fondo_ambar(), tocable::nada(), tinta).encoge(ENCOGE_RENGLON)
        } else {
            tocable::renglon(tinta, tinta)
        };
        Element::new(
            Tocable::new(dentro, estilo)
                .radio(EVENT_RADIUS)
                .on_press(Some(Message::FooterClick(b.to_owned())))
                .reducir(reducir),
        )
    }
}

/// Una pieza de la barra, con sus textos como se van a ver: `ancho` mide lo que dibuja `vista`.
#[derive(Clone, Debug, PartialEq)]
enum Pieza<'a> {
    Carpeta(String),
    /// La rama, y si abre su vistazo (`Pie::rama_abre`).
    Rama(String, bool),
    /// Un campo que no es un evento, con lo que abre, si abre algo.
    Campo(&'a Field, Option<Mira>),
    Aviso(String, NoticeKind),
    Evento(Evento<'a>),
    Pastilla(Pastilla),
    /// El kanji del lado, si tiene, y su nombre ya cortado: «私 Personal».
    Lado(Option<char>, String),
    Reloj(&'a str),
}

impl<'a> Pieza<'a> {
    /// Lo que abre al tocarla: la carpeta y el lado, siempre; la rama, en un proyecto; un campo, si su plugin lo dice.
    fn mira(&self) -> Option<Mira> {
        match self {
            Pieza::Carpeta(_) => Some(Mira::Carpeta),
            Pieza::Rama(_, abre) => abre.then_some(Mira::Rama),
            Pieza::Campo(_, mira) => mira.clone(),
            Pieza::Lado(..) => Some(Mira::Lado),
            Pieza::Aviso(..) | Pieza::Evento(_) | Pieza::Pastilla(_) | Pieza::Reloj(_) => None,
        }
    }

    /// Si va en una pastilla: el modelo y el lado. La que abre algo es ella misma el botón, sin margen de más.
    fn en_pastilla(&self) -> bool {
        matches!(
            self,
            Pieza::Lado(..) | Pieza::Campo(Field::Text { pill: true, .. }, _)
        )
    }

    /// Lo que su `Tocable` se sale a cada lado de lo que dibuja: `PIEZA_PAD` si abre algo y no es una pastilla.
    fn sobra(&self) -> f32 {
        if self.mira().is_some() && !self.en_pastilla() {
            PIEZA_PAD
        } else {
            0.0
        }
    }

    fn ancho(&self, advance: f32) -> f32 {
        let width = |s: &str| width(s, advance);
        let dibuja = match self {
            Pieza::Carpeta(s) | Pieza::Rama(s, _) => ICON + GAP + width(s),
            Pieza::Campo(field, _) => ancho_de(field, advance),
            Pieza::Aviso(s, _) => width(s),
            Pieza::Evento(e) => e.fijo(advance) + width(&e.dice),
            Pieza::Pastilla(p) => {
                let letras = text_width(cells(&p.dice), advance * PLAN_LETRA / UI_SIZE);
                2.0 * PILL_PAD + p.lado + PLAN_KANJI + 2.0 * PLAN_GAP + letras
            }
            Pieza::Lado(kanji, s) => 2.0 * PILL_PAD + con_kanji(*kanji) + width(s),
            Pieza::Reloj(s) => width(s),
        };
        dibuja + 2.0 * self.sobra()
    }

    /// Lo que ocupa de la barra con el `ITEM_GAP` que lleva detrás: lo que su `Tocable` se sale se come del hueco.
    fn ocupa(&self, advance: f32) -> f32 {
        self.ancho(advance) - 2.0 * self.sobra() + ITEM_GAP
    }

    /// Lo que mide de alto lo que se toca: una pastilla, `PILL_H`; lo demás, `EVENT_H`.
    fn alto(&self) -> f32 {
        if self.en_pastilla() { PILL_H } else { EVENT_H }
    }

    /// `abierta` es el vistazo abierto: la pieza que lo abre se queda encendida.
    fn vista(self, advance: f32, abierta: Option<&Mira>, reducir: bool) -> Element<'a, Message> {
        let w = self.ancho(advance);
        let mira = self.mira();
        let pastilla = self.en_pastilla();
        // En la que abre algo, lo que hoy va en `apagado` toma la letra del `Tocable`, que sube a tinta encima. Lo demás
        // conserva su color.
        let (dentro, reposo) = match self {
            Pieza::Carpeta(s) => (
                con_icono("folder", look::apagado(), suelta(s, advance)),
                look::apagado(),
            ),
            // La que no abre nada, en tinta como siempre, sin `Tocable`.
            Pieza::Rama(s, abre) => {
                let s = if abre {
                    suelta(s, advance)
                } else {
                    label(s, look::tinta(), advance)
                };
                (con_icono("git-branch", look::apagado(), s), look::tinta())
            }
            Pieza::Campo(field, _) => (campo(field, advance, mira.is_some()), look::apagado()),
            Pieza::Lado(kanji, s) => {
                let kanji = kanji.map(|k| {
                    text(k.to_string())
                        .font(GHOST_FONT)
                        .size(PLAN_KANJI)
                        .line_height(1.0)
                        .width(PLAN_KANJI)
                });
                let dentro = row![]
                    .push(kanji)
                    .push(suelta(s, advance))
                    .spacing(PLAN_GAP)
                    .align_y(Center);
                (dentro.into(), look::tinta())
            }
            Pieza::Aviso(s, kind) => return label(s, kind.color(), advance),
            Pieza::Evento(e) => return e.vista(advance, reducir),
            Pieza::Pastilla(p) => return p.vista(w, reducir),
            Pieza::Reloj(s) => return label(s, look::apagado(), advance),
        };
        let Some(mira) = mira else {
            return dentro;
        };
        let abierta = abierta == Some(&mira);
        let (dentro, estilo, radio) = if pastilla {
            let dentro = container(dentro)
                .padding([0.0, PILL_PAD])
                .height(PILL_H)
                .align_y(Center);
            (dentro, de_pastilla(reposo), PILL_RADIUS)
        } else {
            let dentro = container(dentro)
                .padding([0.0, PIEZA_PAD])
                .height(EVENT_H)
                .align_y(Center);
            let estilo = tocable::renglon(reposo, look::tinta()).encoge(ENCOGE);
            (dentro, estilo, EVENT_RADIUS)
        };
        let encendida = Estilo {
            reposo: estilo.encima,
            ..estilo
        };
        Element::new(
            Tocable::new(dentro, estilo)
                .radio(radio)
                .on_press(Some(Message::Mirar(mira)))
                .elegida(encendida, abierta)
                .reducir(reducir),
        )
    }
}

/// Una pastilla que abre algo (el modelo, el lado), con la letra en `letra`: su fondo de hoy en reposo
/// (`look::realce`), al `PILL_ENCIMA` encima y al 16 % al apretar, y se encoge a `ENCOGE`.
fn de_pastilla(letra: Color) -> Estilo {
    let mut estilo = tocable::opcion(tocable::nada(), letra, letra);
    estilo.reposo.fondo = look::realce();
    estilo.encima.fondo = fade(look::tinta(), PILL_ENCIMA);
    estilo
}

/// La fracción de un campo, de 0 a 1: lo que no es finito cuenta como 0 y lo demás se lleva al borde.
fn ratio(r: f32) -> f32 {
    if r.is_finite() {
        r.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// El color de un porcentaje: ámbar desde `ALTO`, tal como se lee, redondeado.
fn color_de(r: f32) -> Color {
    if (ratio(r) * 100.0).round() >= ALTO {
        look::ambar()
    } else {
        look::tinta()
    }
}

/// Un texto de fuera en una línea, cortado a `FIELD_MAX` letras: el de un plugin puede medir un MB, y una carpeta
/// (OSC 7) puede llevar saltos en su nombre.
pub(crate) fn field_text(s: &str) -> Cow<'_, str> {
    cut(s, FIELD_MAX)
}

/// El ancho de un texto de la barra, por celdas, como las fichas.
fn width(s: &str, advance: f32) -> f32 {
    text_width(cells(s), advance)
}

/// `s` en `room` px, cortado con «…»; `None` si de uno que no cabe no quedarían ni `MIN_CELLS` celdas.
fn en(s: &str, room: f32, advance: f32) -> Option<String> {
    let menos = width(s, advance).min(text_width(MIN_CELLS, advance));
    (room >= menos).then(|| cortar(s, advance, room))
}

/// La etiqueta de un medidor, en minúsculas, como en el boceto.
fn etiqueta(s: &str) -> String {
    field_text(s).to_lowercase()
}

/// Lo que mide un campo que no es un evento.
fn ancho_de(field: &Field, advance: f32) -> f32 {
    let width = |s: &str| width(&field_text(s), advance);
    match field {
        Field::Meter {
            label, text, bar, ..
        } => {
            let barrita = if *bar { BARRITA.0 + GAP } else { 0.0 };
            text_width(cells(&etiqueta(label)), advance) + GAP + barrita + width(text)
        }
        Field::Text {
            text, pill, icon, ..
        } => {
            let icono = if icon.is_some() { ICON + GAP } else { 0.0 };
            let margen = if *pill { 2.0 * PILL_PAD } else { 0.0 };
            icono + width(text) + margen
        }
        Field::Ring { before, after, .. } => width(before) + GAP + ICON + GAP + width(after),
        Field::Event { .. } => 0.0,
    }
}

/// Reparte `room`, la barra sin sus márgenes, y da lo que va a la izquierda y lo que va a la derecha. Cada pieza de la
/// izquierda, y el aviso, llevan `ITEM_GAP` detrás (`Pieza::ocupa`).
///
/// Primero el agente, que nunca se corta (solo si él solo no cabe), o el reloj. Luego el aviso, cortado a lo que
/// quede; luego la ficha del lado, pegada al agente o al reloj, con su nombre cortado si hace falta y su kanji siempre
/// (cede solo si no cabe ni el kanji con «…»); luego la pastilla, entera y pegada a la ficha, o al agente o al reloj;
/// luego, sin agente, los eventos de los demás plugins, también cortados. De lo de la izquierda, la rama es lo último
/// que se va, y antes se corta; lo demás se queda por su `keep`, el mayor primero y, si son iguales, el que va antes,
/// hasta el primero que no cabe.
fn reparto<'a>(pie: &Pie<'a>, agente: Option<Evento<'a>>, room: f32) -> [Vec<Pieza<'a>>; 2] {
    let a = pie.advance;
    let mut derecha = Vec::new();
    // El agente que terminó sin ti, si ningún plugin ha dicho nada de él, va solo.
    let fields = match &agente {
        Some(e) if e.button.is_none() => &[],
        _ => pie.fields,
    };
    let con_agente = agente.is_some();
    let ultimo = match agente {
        Some(e) => {
            let libre = (room.min(EVENT_MAX) - e.fijo(a)).max(0.0);
            let dice = cortar(&e.dice, a, libre).into();
            Pieza::Evento(Evento { dice, ..e })
        }
        None => Pieza::Reloj(pie.clock),
    };
    let mut libre = room - ultimo.ancho(a);
    if let Some((s, kind)) = pie.notice
        && let Some(s) = en(s, libre - ITEM_GAP, a)
    {
        derecha.push(Pieza::Aviso(s, kind));
        libre -= derecha[0].ocupa(a);
    }
    let lado = pie.lado.and_then(|(kanji, nombre)| {
        let nombre = field_text(nombre);
        let cabe = (libre - ITEM_GAP - 2.0 * PILL_PAD - con_kanji(kanji)).min(NOMBRE_MAX);
        // Con kanji, la ficha se queda mientras quepa con «…»; sin él, como el aviso.
        let nombre = match kanji {
            Some(_) => (cabe >= width("…", a)).then(|| cortar(&nombre, a, cabe)),
            None => en(&nombre, cabe, a),
        }?;
        Some(Pieza::Lado(kanji, nombre))
    });
    if let Some(l) = &lado {
        libre -= l.ocupa(a);
    }
    // Nunca las dos: con un tablero en la pestaña no hay plan (`plan_a_la_vista`).
    let tablero = pie
        .taisho
        .as_ref()
        .map(|(card, ultima)| Pastilla::del_tablero(card, ultima, pie.hora, pie.lang));
    let pastilla = tablero
        .or_else(|| pie.plan.map(|card| Pastilla::del_plan(card, pie.lang)))
        .map(Pieza::Pastilla)
        .filter(|p| p.ocupa(a) <= libre);
    if let Some(p) = &pastilla {
        libre -= p.ocupa(a);
    }
    if !con_agente {
        for field in fields {
            let Some(e) = Evento::de(field, pie) else {
                continue;
            };
            let Some(e) = e.cabe(libre - ITEM_GAP, a) else {
                break;
            };
            let e = Pieza::Evento(e);
            libre -= e.ocupa(a);
            derecha.push(e);
        }
    }
    derecha.extend(pastilla);
    derecha.extend(lado);
    derecha.push(ultimo);

    let nombre = |s: &str, room: f32| en(&field_text(s), (room - ICON - GAP).min(NOMBRE_MAX), a);
    let carpeta = pie.carpeta.as_deref().and_then(|s| nombre(s, f32::MAX));
    let rama = pie.rama.and_then(|s| nombre(s, libre - ITEM_GAP));
    let campos = fields.iter().enumerate().filter_map(|(i, f)| match f {
        Field::Meter { keep, .. } | Field::Text { keep, .. } | Field::Ring { keep, .. } => {
            let mira = pie.miras.get(i).cloned().flatten();
            Some((Pieza::Campo(f, mira), (*keep).into()))
        }
        Field::Event { .. } => None,
    });
    let piezas: Vec<(Pieza<'a>, u16)> = carpeta
        .map(|s| (Pieza::Carpeta(s), KEEP_CARPETA))
        .into_iter()
        .chain(rama.map(|s| (Pieza::Rama(s, pie.rama_abre), KEEP_RAMA)))
        .chain(campos)
        .collect();
    let mut orden: Vec<usize> = (0..piezas.len()).collect();
    orden.sort_by_key(|&i| Reverse(piezas[i].1));
    let caben = orden
        .iter()
        .take_while(|&&i| {
            libre -= piezas[i].0.ocupa(a);
            libre >= -ROUNDING
        })
        .count();
    let mut quedan = orden[..caben].to_vec();
    quedan.sort_unstable();
    let izquierda = quedan.into_iter().map(|i| piezas[i].0.clone()).collect();
    [izquierda, derecha]
}

/// Lo que el kanji de la ficha del lado, si tiene, le suma a su nombre.
fn con_kanji(kanji: Option<char>) -> f32 {
    kanji.map_or(0.0, |_| PLAN_KANJI + PLAN_GAP)
}

/// Si el pie cabe: en una ventana más baja que el encabezado y el pie juntos se le encimaría al encabezado, y no se
/// arma.
pub fn fits(chrome: &Chrome) -> bool {
    chrome.footer.y >= chrome.header.y + chrome.header.h
}

/// El pie, a todo lo ancho de donde se ponga: la celda de ajustes con el engrane, que abre la ventana de ajustes, sobre
/// el riel, y la barra dentro del panel de la terminal.
pub fn footer<'a>(chrome: &Chrome, pie: Pie<'a>) -> Element<'a, Message> {
    let footer = chrome.footer;
    if !fits(chrome) {
        return space().into();
    }
    let settings = container(boton(
        ENGRANE,
        t(pie.lang, "ajustes"),
        Message::AbrirAjustes,
        pie.reducir,
    ))
    .width(RAIL)
    .height(Fill)
    .align_x(Center)
    .align_y(Center);

    let (fuera, [izquierda, derecha]) = barra(chrome, &pie);
    // Lo que se sale el `Tocable` de la primera y de la última se come del margen: el texto no se mueve.
    let antes = izquierda.first().map_or(0.0, Pieza::sobra);
    let despues = derecha.last().map_or(0.0, Pieza::sobra);
    let [izquierda, derecha] = [izquierda, derecha].map(|piezas| fila(piezas, &pie));
    let bar = row![izquierda, space::horizontal(), derecha]
        .padding(
            Padding::ZERO
                .left(PAD - antes)
                .right(PANEL_GAP + PAD - fuera - despues),
        )
        .width(Fill)
        .height(Fill)
        .align_y(Center);

    // La barra va dentro del panel de la terminal, que termina `PANEL_GAP` antes del borde: una línea la separa de la
    // rejilla, y el engrane se alinea con ella.
    let line = container(space())
        .width(Fill)
        .height(1.0)
        .style(|_| container::Style::default().background(look::linea_suave()));
    container(stack![
        row![settings, container(bar).width(Fill).height(Fill).clip(true)],
        container(line).padding(Padding::ZERO.left(RAIL).right(PANEL_GAP)),
    ])
    .padding(Padding::ZERO.bottom(PANEL_GAP))
    .width(Fill)
    .height(footer.h)
    .into()
}

/// Lo que el agente se sale del margen derecho de la barra, y lo que va a cada lado: la cuenta de `footer`, que
/// `sitios` repite.
fn barra<'a>(chrome: &Chrome, pie: &Pie<'a>) -> (f32, [Vec<Pieza<'a>>; 2]) {
    let agente = pie.agente();
    let fuera = if agente.is_some() { EVENT_OUT } else { 0.0 };
    let room = (chrome.footer.w - RAIL - PANEL_GAP - 2.0 * PAD + fuera).max(0.0);
    (fuera, reparto(pie, agente, room))
}

/// Las piezas en fila, con `ITEM_GAP` entre lo que dibuja una y lo que dibuja la siguiente: lo que se sale un
/// `Tocable` (`Pieza::sobra`) se come del hueco.
fn fila<'a>(piezas: Vec<Pieza<'a>>, pie: &Pie<'a>) -> Element<'a, Message> {
    let mut fila = Row::new().align_y(Center);
    let mut antes = None;
    for p in piezas {
        let sobra = p.sobra();
        if let Some(antes) = antes {
            fila = fila.push(space().width(ITEM_GAP - antes - sobra));
        }
        antes = Some(sobra);
        fila = fila.push(p.vista(pie.advance, pie.abierta, pie.reducir));
    }
    fila.into()
}

/// Dónde va cada pieza que abre un vistazo, en px lógicos de la ventana, con la misma cuenta que `footer`: ahí ancla
/// su vistazo (`App::vistazo_rect`). Es el rect de su `Tocable`. Una que no cupo no tiene sitio.
pub(crate) fn sitios(chrome: &Chrome, pie: &Pie<'_>) -> Vec<(Mira, Rect)> {
    if !fits(chrome) {
        return Vec::new();
    }
    let (a, footer) = (pie.advance, chrome.footer);
    let (fuera, [izquierda, derecha]) = barra(chrome, pie);
    let medio = footer.y + (footer.h - PANEL_GAP) / 2.0;
    let sitio = |p: &Pieza<'_>, x: f32| {
        let h = p.alto();
        let w = p.ancho(a);
        p.mira().map(|m| {
            let y = medio - h / 2.0;
            (m, Rect { x, y, w, h })
        })
    };
    // Las de la izquierda, desde el margen.
    let mut sitios = Vec::new();
    let mut x = footer.x + RAIL + PAD;
    for p in &izquierda {
        sitios.extend(sitio(p, x - p.sobra()));
        x += p.ocupa(a);
    }
    // Las de la derecha, de la última hacia atrás, desde su margen.
    let mut fin = footer.x + footer.w - (PANEL_GAP + PAD - fuera);
    let mut derechas = Vec::new();
    for p in derecha.iter().rev() {
        let x = fin + p.sobra() - p.ancho(a);
        derechas.extend(sitio(p, x));
        fin = x + p.sobra() - ITEM_GAP;
    }
    sitios.extend(derechas.into_iter().rev());
    sitios
}

/// Un texto de la barra en una línea, en lo que mide por celdas.
fn label<'a>(s: impl Into<Cow<'a, str>>, color: Color, advance: f32) -> Element<'a, Message> {
    linea(s.into(), Some(color), advance)
}

/// Un texto de la barra sin color propio: lleva la letra del `Tocable` que lo contiene.
fn suelta<'a>(s: impl Into<Cow<'a, str>>, advance: f32) -> Element<'a, Message> {
    linea(s.into(), None, advance)
}

fn linea(s: Cow<'_, str>, color: Option<Color>, advance: f32) -> Element<'_, Message> {
    let w = width(&s, advance);
    let line = text(s).font(UI_FONT).size(UI_SIZE).wrapping(Wrapping::None);
    let line = match color {
        Some(c) => line.color(c),
        None => line,
    };
    container(line).width(w).clip(true).into()
}

/// `content` con el ícono `name` antes.
fn con_icono<'a>(name: &str, color: Color, content: Element<'a, Message>) -> Element<'a, Message> {
    row![icon(name, ICON, color), content]
        .spacing(GAP)
        .align_y(Center)
        .into()
}

/// Un campo que no es un evento, con su `tip`, si trae, al pasar el puntero:
/// - `Meter`: la etiqueta, la barrita, si lleva, y el valor;
/// - `Text`: el texto en su tono; con un ícono, el tono es el del ícono. El de una pastilla va en la suya;
/// - `Ring`: el anillo de su fracción entre sus dos textos.
///
/// El que abre algo (`toca`) va en un `Tocable`, que es su pastilla, si lleva, y da la letra de lo que hoy va en
/// `apagado`. No lleva `tip`: lo dice su vistazo.
fn campo<'a>(field: &'a Field, advance: f32, toca: bool) -> Element<'a, Message> {
    let texto = |s: &'a str, color| label(field_text(s), color, advance);
    let apagado = |s: Cow<'a, str>| {
        if toca {
            suelta(s, advance)
        } else {
            label(s, look::apagado(), advance)
        }
    };
    let junto = |content: iced::widget::Row<'a, Message>| content.spacing(GAP).align_y(Center);
    let (content, tip): (Element<'a, Message>, &str) = match field {
        Field::Meter {
            label: k,
            ratio: r,
            text: v,
            bar,
            tip,
            ..
        } => {
            let color = color_de(*r);
            let mut content = row![apagado(etiqueta(k).into())];
            if *bar {
                content = content.push(barrita(ratio(*r), color));
            }
            (junto(content.push(texto(v, color))).into(), tip)
        }
        Field::Text {
            text,
            tone: t,
            pill,
            icon,
            ..
        } => {
            let content = match icon {
                Some(name) => con_icono(name, tone(t), apagado(field_text(text))),
                None => texto(text, tone(t)),
            };
            let content = if *pill && !toca {
                pastilla(content)
            } else {
                content
            };
            (content, "")
        }
        Field::Ring {
            ratio: r,
            before,
            after,
            tip,
            ..
        } => {
            let color = color_de(*r);
            let anillo = canvas_widget(Ring(ratio(*r), color))
                .width(ICON)
                .height(ICON);
            let content = junto(row![
                apagado(field_text(before)),
                anillo,
                texto(after, color)
            ]);
            (content.into(), tip)
        }
        Field::Event { .. } => (space().into(), ""),
    };
    if tip.is_empty() || toca {
        content
    } else {
        hint(content, field_text(tip), Position::Top)
    }
}

fn pastilla<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    container(content)
        .padding([0.0, PILL_PAD])
        .height(PILL_H)
        .align_y(Center)
        .style(|_| {
            container::Style::default()
                .background(look::realce())
                .border(iced::border::rounded(PILL_RADIUS))
        })
        .into()
}

/// Lo que dice la pastilla de un plan: la tarea que corre y cuántas van, o que ya está.
fn dice_el_plan(card: &PlanCard, lang: &str) -> String {
    let van = format!("{}/{}", hechas(card), card.total);
    match &card.current {
        _ if listo(card) => format!("{} · {van}", t(lang, "listo").to_lowercase()),
        Some(tarea) => format!("T{} · {van}", tarea.n),
        None => van,
    }
}

/// La pastilla de un plan o de un tablero escondidos, con sus textos ya hechos.
#[derive(Clone, Debug, PartialEq)]
struct Pastilla {
    /// De quién es, en `App::vistas_de_plan`.
    id: String,
    kanji: char,
    dice: String,
    /// Lo que dice con el mouse encima.
    asoma: String,
    /// Lo que mide su punto.
    lado: f32,
    /// El color del punto, si nada espera a la persona.
    tono: Color,
    /// Algo espera a la persona o queda poco contexto: toda en ámbar.
    ambar: bool,
    /// Un agente se quedó quieto y nada espera: su punto es un anillo ámbar y lo demás sigue igual.
    anillo: bool,
}

impl Pastilla {
    fn del_plan(card: &PlanCard, lang: &str) -> Pastilla {
        let tono = if listo(card) {
            look::verde()
        } else {
            look::oxido()
        };
        Pastilla {
            id: card.id.clone(),
            kanji: plan_vista::KANJI,
            dice: dice_el_plan(card, lang),
            asoma: asoma_del_plan(card),
            lado: PLAN_PUNTO,
            tono,
            ambar: card.stuck.is_some(),
            anillo: false,
        }
    }

    /// La del tablero `card`, con su última línea, a la hora `hora`. Si le queda poco contexto, cuánto; si no, si nada
    /// espera a la persona y algún agente de sus planes está quieto, cuántos, con el anillo; si no, cuántos planes, cómo
    /// van y cuántos agentes no han terminado, si hay. En ámbar, por el contexto o porque algo espera a la persona,
    /// también su respuesta a quién pasarle el mando.
    fn del_tablero(card: &TaishoCard, ultima: &str, hora: SystemTime, lang: &str) -> Pastilla {
        let ahora = hora.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let poco = card.ctx.filter(|ctx| poco(*ctx));
        let espera = card.stuck.is_some()
            || oferta(card).is_some()
            || card.plans.iter().any(|p| p.stuck.is_some());
        let ambar = poco.is_some() || espera;
        let agentes = card.plans.iter().map(|p| p.agents.as_slice());
        let activos: usize = agentes.clone().map(agentes_vista::activos).sum();
        let quietos: usize = agentes.map(|a| agentes_vista::quietos(a, ahora)).sum();
        let anillo = !ambar && quietos > 0;
        let dice = match poco {
            Some(ctx) => queda(ctx, lang),
            None if anillo => {
                let cuantos = match quietos {
                    1 => t(lang, "un-quieto").to_owned(),
                    n => t(lang, "n-quietos").replace("{n}", &n.to_string()),
                };
                format!("{cuantos} · {}", van(card))
            }
            None => {
                let planes = format!("{} · {}", cuantos(card, lang), van(card));
                match activos {
                    0 => planes,
                    1 => format!("{planes} · {}", t(lang, "un-agente")),
                    n => format!(
                        "{planes} · {}",
                        t(lang, "n-agentes").replace("{n}", &n.to_string())
                    ),
                }
            }
        };
        Pastilla {
            id: llave(card),
            kanji: taisho_vista::KANJI,
            dice,
            asoma: ultima.to_owned(),
            lado: NODO,
            tono: look::oxido(),
            ambar,
            anillo,
        }
    }

    /// De `w` px: un clic trae completo lo que esconde.
    fn vista<'a>(self, w: f32, reducir: bool) -> Element<'a, Message> {
        let (tono, letra, borde) = if self.ambar {
            let ambar = look::ambar();
            (ambar, ambar, fade(ambar, PLAN_BORDE))
        } else {
            (self.tono, look::tinta(), look::linea_fuerte())
        };
        let marca = if self.anillo {
            anillo(self.lado, look::ambar())
        } else {
            punto(self.lado, tono)
        };
        let dentro = row![
            marca,
            text(self.kanji.to_string())
                .font(GHOST_FONT)
                .size(PLAN_KANJI)
                .line_height(1.0)
                .width(PLAN_KANJI)
                .color(letra),
            text(self.dice)
                .font(UI_FONT)
                .size(PLAN_LETRA)
                .wrapping(Wrapping::None)
                .color(letra),
        ]
        .spacing(PLAN_GAP)
        .align_y(Center)
        .height(Fill);
        // Su borde de hoy en reposo y la tinta al 70 % encima; su letra trae su color. La de ámbar conserva su ámbar:
        // encima y presionada, su borde sube a su tono entero.
        let mut estilo = tocable::opcion(borde, letra, letra);
        if self.ambar {
            estilo.encima.borde = look::ambar();
            estilo.presionado.borde = look::ambar();
        }
        let boton = Tocable::new(container(dentro).padding([0.0, PILL_PAD]), estilo)
            .width(w)
            .height(PLAN_H)
            .radio(PILL_RADIUS)
            .on_press(Some(Message::VistaDePlan(self.id, Vista::Completa)))
            .reducir(reducir);
        hint(Element::new(boton), self.asoma, Position::Top)
    }
}

/// Lo que dice la pastilla de un plan con el mouse encima: la tarea que corre o, si no hay, el nombre del plan.
fn asoma_del_plan(card: &PlanCard) -> String {
    let tip = match &card.current {
        Some(tarea) => format!("T{} · {}", tarea.n, tarea.title),
        None => card.name.clone(),
    };
    field_text(&tip).into_owned()
}

/// La barrita de un medidor, con su fracción en `color`.
fn barrita<'a>(fraccion: f32, color: Color) -> Element<'a, Message> {
    let (w, h) = BARRITA;
    let barra = |w: f32, color: Color| {
        container(space()).width(w).height(h).style(move |_| {
            container::Style::default()
                .background(color)
                .border(iced::border::rounded(h / 2.0))
        })
    };
    stack![
        barra(w, fade(look::tinta(), BARRITA_RIEL)),
        barra(w * fraccion, color)
    ]
    .into()
}

/// La marca de un estado: una palomita si terminó y, si no, un punto de `DOT` px, relleno si trabaja y en contorno si
/// espera o falló. En reposo, ninguna. Del color de la ficha (`header::state_color`).
fn marca<'a>(state: Option<RunState>) -> Option<Element<'a, Message>> {
    let color = state_color(state)?;
    if state == Some(RunState::Done) {
        return Some(icon("check", ICON, color));
    }
    let relleno = state == Some(RunState::Working);
    let punto = container(space())
        .width(DOT)
        .height(DOT)
        .style(move |_| container::Style {
            background: relleno.then_some(Background::Color(color)),
            border: Border {
                color,
                width: if relleno { 0.0 } else { DOT_LINE },
                radius: (DOT / 2.0).into(),
            },
            ..container::Style::default()
        });
    Some(punto.into())
}

/// Un anillo en una caja de `ICON` px: su fracción, de un color, desde arriba y en el sentido del reloj.
struct Ring(f32, Color);

impl canvas::Program<Message> for Ring {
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
        let center = frame.center();
        let (radius, thick) = RING;
        let stroke = |color| Stroke::default().with_width(thick).with_color(color);
        let riel = fade(look::tinta(), RING_RIEL);
        frame.stroke(&Path::circle(center, radius), stroke(riel));
        if self.0 > 0.0 {
            let top = -std::f32::consts::FRAC_PI_2;
            let arc = Path::new(|p| {
                p.arc(Arc {
                    center,
                    radius,
                    start_angle: Radians(top),
                    end_angle: Radians(top + self.0 * std::f32::consts::TAU),
                });
            });
            frame.stroke(&arc, stroke(self.1));
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::clipboard;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    use iced::advanced::{Layout, Shell};
    use iced::{Point, Size, Vector};
    use tsuba_plugin::{FromPlugin, PlanAgent, QUIETO, Tone};

    use super::*;
    use crate::app::App;
    use crate::bindings::Os;
    use crate::chrome::{BAR, FOOT};
    use crate::font::ui_advance;
    use crate::header::tests::{headless, is, px, render, render_a};
    use crate::look::tests::poner;
    use crate::look::{AMBER, DIM, GREEN, INK, MUTED, RUST, sobre};
    use crate::palette::tests::space_mono;
    use crate::panel_proyecto::tests::{donde, hay, textos, textos_de};
    use crate::plan_vista::tests::{espera, plan_7};
    use crate::tab_life::tests::with_tabs;
    use crate::taisho_vista::tests::al_mando;
    use crate::tema::contraste;
    use crate::tema::tests::los_14;

    /// La hora de las pruebas, en segundos desde la época.
    const HORA: u64 = 1_800_000_000;

    fn a_las(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn meter(label: &str, ratio: f32, text: &str, bar: bool, keep: u8) -> Field {
        Field::Meter {
            label: label.into(),
            ratio,
            text: text.into(),
            bar,
            tip: String::new(),
            keep,
        }
    }

    fn texto(text: &str, tone: Tone, pill: bool, icon: Option<&str>, keep: u8) -> Field {
        Field::Text {
            text: text.into(),
            tone,
            pill,
            icon: icon.map(str::to_owned),
            keep,
        }
    }

    fn semana(ratio: f32, after: &str) -> Field {
        Field::Ring {
            ratio,
            before: "7 d".into(),
            after: after.into(),
            tip: "se reinicia el lunes".into(),
            keep: 2,
        }
    }

    /// El evento de `agent`, que empezó hace `hace` segundos.
    fn evento(agent: &str, state: RunState, kind: BlockedKind, text: &str, hace: u64) -> Field {
        Field::Event {
            state: Some(state),
            text: text.into(),
            time: "14:02".into(),
            button: "agent-panel".into(),
            agent: agent.into(),
            since: Some(HORA - hace),
            kind,
        }
    }

    fn trabaja() -> Field {
        evento(
            "claude",
            RunState::Working,
            BlockedKind::None,
            "Trabajando",
            70,
        )
    }

    fn pide() -> Field {
        evento(
            "claude",
            RunState::Blocked,
            BlockedKind::Permission,
            "Pide permiso",
            125,
        )
    }

    fn github() -> Field {
        Field::Event {
            state: Some(RunState::Blocked),
            text: "PR #318 espera tu revisión".into(),
            time: "17:00".into(),
            button: "github-prs".into(),
            agent: String::new(),
            since: Some(HORA - 3700),
            kind: BlockedKind::None,
        }
    }

    fn ci() -> Field {
        texto("CI pasa", Tone::Green, false, Some("check-circle"), 4)
    }

    /// Los campos de Claude, como los manda `tsuba-agentes` (`docs/plugins.md`), con `evento`.
    fn claude(evento: Field) -> Vec<Field> {
        vec![
            meter("CTX", 0.47, "47 %", true, 6),
            texto("Opus 5.5", Tone::Ink, true, None, 4),
            meter("5 h", 0.77, "77 %", false, 3),
            semana(0.57, "57 %"),
            texto("$17.54", Tone::Ink, false, None, 1),
            evento,
        ]
    }

    /// El pie del boceto, con `fields`.
    fn pie(fields: &[Field]) -> Pie<'_> {
        Pie {
            carpeta: Some("tsuba".into()),
            rama: Some("main"),
            rama_abre: true,
            fields,
            miras: Vec::new(),
            abierta: None,
            plan: None,
            taisho: None,
            notice: None,
            clock: "21:40",
            hora: a_las(HORA),
            al_volver: None,
            lado: None,
            lang: "es",
            advance: ui_advance(),
            reducir: false,
        }
    }

    /// La ventana en la que la barra mide `barra` px, como las del boceto.
    fn ventana(barra: f32) -> Size {
        Size::new(barra + RAIL + PANEL_GAP, 800.0)
    }

    fn solo_el_pie(barra: f32, pie: Pie<'_>) -> (Element<'_, Message>, Size) {
        let size = ventana(barra);
        let chrome = Chrome::new(size, Os::Linux);
        (footer(&chrome, pie), Size::new(size.width, FOOT))
    }

    /// Los textos de la barra de `barra` px y dónde va cada uno, de izquierda a derecha.
    fn en_barra(barra: f32, pie: Pie<'_>) -> Vec<(String, Rectangle)> {
        let (element, size) = solo_el_pie(barra, pie);
        textos_de(element, size)
    }

    fn dicen(textos: &[(String, Rectangle)]) -> Vec<&str> {
        textos.iter().map(|(s, _)| s.as_str()).collect()
    }

    fn pinta(barra: f32, pie: Pie<'_>) -> Vec<u8> {
        let (element, size) = solo_el_pie(barra, pie);
        render(element, size)
    }

    /// El color a 4 px a la izquierda de `texto` y a media altura: el fondo de su pieza.
    fn fondo_de(texto: &str, pie: Pie<'_>, otra_vez: Pie<'_>) -> [u8; 3] {
        let r = donde(&en_barra(1200.0, pie), texto);
        px(
            &pinta(1200.0, otra_vez),
            ventana(1200.0).width,
            r.x - 4.0,
            r.center_y(),
        )
    }

    fn is_hh_mm(s: &str) -> bool {
        let b = s.as_bytes();
        b.len() == 5
            && b[2] == b':'
            && [0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit())
            && s[..2] < *"24"
            && s[3..] < *"60"
    }

    #[test]
    fn clock_is_hh_mm() {
        let day = Duration::from_secs(24 * 60 * 60);
        for at in [
            SystemTime::now(),
            UNIX_EPOCH,
            UNIX_EPOCH + day * 365 * 30 + Duration::from_secs(13 * 3600 + 7 * 60),
            UNIX_EPOCH - day,
        ] {
            let text = clock(at);
            assert!(is_hh_mm(&text), "{at:?} -> {text:?}");
        }
        // Un minuto después, otro minuto.
        let at = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        assert_ne!(clock(at), clock(at + Duration::from_secs(60)));
    }

    #[test]
    fn since_reads_in_one_unit() {
        for (secs, es) in [
            (0, "ahora"),
            (59, "ahora"),
            (60, "1 min"),
            (3599, "59 min"),
            (3600, "1 h"),
            (86_399, "23 h"),
            (86_400, "1 d"),
            (3 * 86_400, "3 d"),
        ] {
            assert_eq!(desde(HORA, a_las(HORA + secs), "es"), es, "{secs}");
        }
        assert_eq!(desde(HORA, a_las(HORA), "en"), "now");
        // Uno que empezó después de la última vez que se miró el reloj.
        assert_eq!(desde(HORA + 20, a_las(HORA), "es"), "ahora");
    }

    #[test]
    fn the_settings_cell_is_in_line_with_the_bar() {
        space_mono();
        let width = ventana(1200.0).width;
        let pixels = pinta(1200.0, pie(&[]));
        let rows: Vec<usize> = (1..FOOT as usize)
            .filter(|&y| {
                (0..RAIL as usize).any(|x| is(px(&pixels, width, x as f32, y as f32), DIM))
            })
            .collect();
        let (top, bottom) = (rows[0] as f32, rows[rows.len() - 1] as f32 + 1.0);
        assert!(
            ((top + bottom) / 2.0 - 16.0).abs() <= 1.0,
            "{top}..{bottom}"
        );
        // Un clic ahí abre los ajustes: `ajustes::tests::the_rail_cell_opens_settings`.
    }

    #[test]
    fn the_bar_reads_like_the_mock() {
        space_mono();
        let fields = claude(trabaja());
        let textos = en_barra(1200.0, pie(&fields));
        assert_eq!(
            dicen(&textos),
            [
                "tsuba",
                "main",
                "ctx",
                "47 %",
                "Opus 5.5",
                "5 h",
                "77 %",
                "7 d",
                "57 %",
                "$17.54",
                "Trabajando",
                "1 min"
            ]
        );
        // A 16 px de la orilla de la terminal, tras su ícono; y el botón del agente se sale 8 de ese margen. Cada texto
        // mide sus celdas redondeadas hacia arriba: de ahí el px de más.
        assert_eq!(textos[0].1.x, RAIL + 16.0 + 14.0 + 7.0);
        let (_, fin) = textos[textos.len() - 1];
        let orilla = RAIL + 1200.0;
        assert!((orilla - (fin.x + fin.width) - (16.0 - 8.0 + 10.0)).abs() < 1.0);
    }

    #[test]
    fn the_pill_names_its_task_under_the_mouse() {
        let mut plan = plan_7();
        assert_eq!(asoma_del_plan(&plan), "T8 · La ventana de ajustes");
        plan.current = None;
        assert_eq!(asoma_del_plan(&plan), "GitHub, nativo");
        // La de un tablero dice su última línea, entera.
        let ultima = "Corte de caja te espera hace 6 min.";
        let pastilla = Pastilla::del_tablero(&al_mando(), ultima, a_las(HORA), "es");
        assert_eq!(pastilla.asoma, ultima);
    }

    /// `fields` con el plan del boceto en su pastilla.
    fn con_plan<'a>(fields: &'a [Field], plan: &'a PlanCard) -> Pie<'a> {
        Pie {
            plan: Some(plan),
            ..pie(fields)
        }
    }

    #[test]
    fn the_pill_is_next_to_the_agent() {
        space_mono();
        let plan = plan_7();
        let fields = claude(trabaja());
        let textos = en_barra(1200.0, con_plan(&fields, &plan));
        let n = textos.len();
        assert_eq!(
            dicen(&textos)[n - 4..],
            ["計", "T8 · 7/11", "Trabajando", "1 min"]
        );
        // Su borde está a 18 px del botón del agente: entre su texto y «Trabajando» van su margen, los 18 y el margen,
        // el punto y el dibujo del agente.
        let (pastilla, agente) = (donde(&textos, "T8 · 7/11"), donde(&textos, "Trabajando"));
        let hueco = agente.x - (pastilla.x + pastilla.width);
        let esperado = 9.0 + ITEM_GAP + EVENT_PAD + DOT + 2.0 * EVENT_GAP + agente_dibujo::ANCHO;
        assert!((hueco - esperado).abs() < 1.5, "{hueco} y {esperado}");
    }

    #[test]
    fn without_an_agent_it_is_before_the_clock() {
        space_mono();
        let plan = plan_7();
        let fields = [ci(), github()];
        let con_aviso = Pie {
            notice: Some(("No se pudo crear", NoticeKind::Info)),
            ..con_plan(&fields, &plan)
        };
        let textos = en_barra(1300.0, con_aviso);
        let n = textos.len();
        assert_eq!(
            dicen(&textos)[n - 6..],
            [
                "No se pudo crear",
                "PR #318 espera tu revisión",
                "hace 1 h",
                "計",
                "T8 · 7/11",
                "21:40"
            ]
        );
    }

    #[test]
    fn the_pill_leaves_before_the_agent_and_the_notice() {
        space_mono();
        let plan = plan_7();
        let fields = claude(pide());
        let aviso = "No se pudo crear";
        let mut vistas = [0; 2];
        for barra in 260..1300 {
            let con_aviso = Pie {
                notice: Some((aviso, NoticeKind::Info)),
                ..con_plan(&fields, &plan)
            };
            let textos = en_barra(barra as f32, con_aviso);
            let n = textos.len();
            assert_eq!(dicen(&textos)[n - 2..], ["Pide permiso", "hace 2 min"]);
            let cabe = |s: &str| hay(&textos, s);
            let pastilla = cabe("T8 · 7/11");
            vistas[usize::from(pastilla)] += 1;
            assert!(!pastilla || cabe(aviso), "{barra}: {textos:?}");
            // Entera o nada, y lo de la izquierda se va antes.
            assert_eq!(pastilla, cabe("計"), "{barra}");
            assert!(pastilla || !cabe("tsuba"), "{barra}: {textos:?}");
            for par in textos.windows(2) {
                let (a, b) = (par[0].1, par[1].1);
                assert!(a.x + a.width < b.x, "{barra}: {textos:?}");
            }
            assert!(textos[0].1.x >= RAIL + PAD, "{barra}: {textos:?}");
        }
        assert!(vistas[0] > 50 && vistas[1] > 500, "{vistas:?}");
    }

    #[test]
    fn the_pill_says_where_the_plan_is() {
        space_mono();
        let fields = claude(trabaja());
        // Su borde, que va del punto hacia la izquierda, y su letra.
        let borde_y_letra = |plan: &PlanCard| {
            let textos = en_barra(1200.0, con_plan(&fields, plan));
            let r = donde(&textos, "計");
            let pixels = pinta(1200.0, con_plan(&fields, plan));
            let en = |x: f32, y: f32| px(&pixels, ventana(1200.0).width, x, y);
            let x = r.x - 8.0 - 6.0 - 9.0;
            let borde = (0..3)
                .map(|dx| en(x + dx as f32, r.center_y()))
                .max_by_key(|p| p[0])
                .expect("hay tres");
            let i = textos.iter().position(|(s, _)| s == "計").expect("計");
            (
                borde,
                mas_claro(&pixels, ventana(1200.0).width, textos[i + 1].1),
            )
        };
        let dice = |plan: &PlanCard| {
            let textos = en_barra(1200.0, con_plan(&fields, plan));
            let i = textos.iter().position(|(s, _)| s == "計").expect("計");
            let (texto, r) = textos[i + 1].clone();
            // El color del punto: antes del kanji.
            let pixels = pinta(1200.0, con_plan(&fields, plan));
            let x = textos[i].1.x - 8.0 - 3.0;
            let punto = px(&pixels, ventana(1200.0).width, x, r.center_y());
            (texto, punto)
        };
        let mut plan = plan_7();
        let (texto, punto) = dice(&plan);
        assert_eq!(texto, "T8 · 7/11");
        assert!(es_de(punto, look::oxido()), "{punto:?}");
        let (borde, letra) = borde_y_letra(&plan);
        assert!(es_de(letra, look::tinta()), "{letra:?}");
        assert!(borde[0].abs_diff(borde[2]) < 20, "sin tono: {borde:?}");
        // Atorado, en ámbar, y dice lo mismo: el porqué lo dice el agente.
        for stuck in [
            espera(BlockedKind::Permission, 6),
            Some(tsuba_plugin::Stuck::Note {
                text: "¿A o B?".into(),
            }),
        ] {
            plan.stuck = stuck;
            let (texto, punto) = dice(&plan);
            assert_eq!(texto, "T8 · 7/11");
            assert!(es_de(punto, look::ambar()), "{punto:?}");
            let (borde, letra) = borde_y_letra(&plan);
            assert!(es_de(letra, look::ambar()), "{letra:?}");
            assert!(borde[0] > 2 * borde[2], "ámbar: {borde:?}");
        }
        // Entre una tarea y la siguiente.
        (plan.stuck, plan.current) = (None, None);
        assert_eq!(dice(&plan).0, "7/11");
        // Terminado.
        plan.total = 7;
        let (texto, punto) = dice(&plan);
        assert_eq!(texto, "listo · 7/7");
        assert!(es_de(punto, look::verde()), "{punto:?}");
    }

    /// `fields` con el tablero `card` en su pastilla.
    fn con_tablero<'a>(fields: &'a [Field], card: &'a TaishoCard) -> Pie<'a> {
        Pie {
            taisho: Some((card, "Nada te espera.".into())),
            ..pie(fields)
        }
    }

    /// Lo que dice la pastilla del tablero `card`, y los colores del centro de su punto, su letra, su borde y la orilla
    /// de su punto.
    fn pastilla_de(card: &TaishoCard) -> (String, [[u8; 3]; 4]) {
        space_mono();
        let fields = claude(trabaja());
        let textos = en_barra(1200.0, con_tablero(&fields, card));
        let i = textos.iter().position(|(s, _)| s == "将").expect("将");
        let (kanji, (texto, r)) = (textos[i].1, textos[i + 1].clone());
        let pixels = pinta(1200.0, con_tablero(&fields, card));
        let ancho = ventana(1200.0).width;
        let punto = kanji.x - 8.0 - 3.5;
        let borde = (0..3)
            .map(|dx| px(&pixels, ancho, punto - 3.5 - 9.0 + dx as f32, r.center_y()))
            .max_by_key(|p| p[0])
            .expect("hay tres");
        // El px más ámbar de la orilla izquierda del punto.
        let orilla = [3.0, 2.5, 2.0]
            .map(|dx| px(&pixels, ancho, punto - dx, r.center_y()))
            .into_iter()
            .max_by_key(|p| p[0])
            .expect("hay tres");
        let punto = px(&pixels, ancho, punto, r.center_y());
        (texto, [punto, mas_claro(&pixels, ancho, r), borde, orilla])
    }

    /// Un agente del tablero: lleva `quieto` segundos sin actividad nueva a la hora de las pruebas y, si `terminado`,
    /// ya terminó.
    fn agente(quieto: u64, terminado: bool) -> PlanAgent {
        PlanAgent {
            id: format!("a{quieto}"),
            role: "construye".into(),
            started: HORA - 3600,
            last: HORA - quieto,
            finished: terminado.then_some(HORA - quieto),
            ..PlanAgent::default()
        }
    }

    #[test]
    fn the_pill_counts_agents() {
        let mut card = al_mando();
        card.plans[1].stuck = None;
        // Sin agentes, como hoy.
        assert_eq!(pastilla_de(&card).0, "3 planes · 17/23");
        // El que terminó no cuenta, aunque lleve rato sin hacer nada.
        card.plans[0].agents = vec![agente(30, false), agente(3600, true)];
        let (texto, [punto, letra, borde, _]) = pastilla_de(&card);
        assert_eq!(texto, "3 planes · 17/23 · 1 agente");
        assert!(es_de(punto, look::oxido()), "{punto:?}");
        assert!(es_de(letra, look::tinta()), "{letra:?}");
        assert!(borde[0] <= 2 * borde[2], "{borde:?}");
        // Los de todos los planes, también el que ya está listo.
        card.plans[1].agents = vec![agente(60, false)];
        card.plans[2].agents = vec![agente(QUIETO - 1, false)];
        assert_eq!(pastilla_de(&card).0, "3 planes · 17/23 · 3 agentes");
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "en");
        assert_eq!(pastilla.dice, "3 plans · 17/23 · 3 agents");
        card.plans[1].agents.clear();
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "en");
        assert_eq!(pastilla.dice, "3 plans · 17/23 · 2 agents");
        card.plans[2].agents.clear();
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "en");
        assert_eq!(pastilla.dice, "3 plans · 17/23 · 1 agent");
    }

    #[test]
    fn a_quiet_agent_changes_the_pill() {
        let mut card = al_mando();
        card.plans[1].stuck = None;
        card.plans[0].agents = vec![agente(30, false), agente(QUIETO, false)];
        card.plans[1].agents = vec![agente(3600, true)];
        let (texto, [centro, letra, borde, orilla]) = pastilla_de(&card);
        assert_eq!(texto, "1 quieto · 17/23");
        // Su punto es un anillo ámbar: la orilla en ámbar y el centro no.
        assert!(!es_de(centro, look::ambar()), "{centro:?}");
        assert!(es_de(orilla, look::ambar()), "{orilla:?}");
        // La letra sigue en tinta y el borde no se vuelve ámbar.
        assert!(es_de(letra, look::tinta()), "{letra:?}");
        assert!(borde[0] <= 2 * borde[2], "{borde:?}");
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "es");
        assert!(pastilla.anillo && !pastilla.ambar, "{pastilla:?}");
        // Los de todos los planes.
        card.plans[2].agents = vec![agente(20 * 60, false)];
        assert_eq!(pastilla_de(&card).0, "2 quietos · 17/23");
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "en");
        assert_eq!(pastilla.dice, "2 idle · 17/23");
        card.plans[2].agents.clear();
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "en");
        assert_eq!(pastilla.dice, "1 idle · 17/23");
        // Sin quietos, sin anillo.
        card.plans[0].agents.pop();
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "es");
        assert!(!pastilla.anillo, "{pastilla:?}");
    }

    #[test]
    fn waiting_wins_over_quieto_in_the_pill() {
        // «Corte de caja» espera un permiso y otro plan tiene un quieto.
        let mut card = al_mando();
        card.plans[0].agents = vec![agente(30, false), agente(QUIETO + 60, false)];
        card.plans[1].agents = vec![agente(10, false)];
        let (texto, [punto, letra, borde, _]) = pastilla_de(&card);
        assert_eq!(texto, "3 planes · 17/23 · 3 agentes");
        assert!(es_de(punto, look::ambar()), "{punto:?}");
        assert!(es_de(letra, look::ambar()), "{letra:?}");
        assert!(borde[0] > 2 * borde[2], "{borde:?}");
        let pastilla = Pastilla::del_tablero(&card, "", a_las(HORA), "es");
        assert!(pastilla.ambar && !pastilla.anillo, "{pastilla:?}");
    }

    #[test]
    fn the_pill_warns_of_low_context() {
        let mut card = al_mando();
        card.plans[1].stuck = None;
        for (ctx, en_ambar, dice) in [
            (Some(0.42), false, "3 planes · 17/23"),
            (Some(0.79), false, "3 planes · 17/23"),
            (None, false, "3 planes · 17/23"),
            // Con el redondeo del tablero.
            (Some(0.796), true, "queda 20 %"),
            (Some(0.86), true, "queda 14 %"),
        ] {
            card.ctx = ctx;
            let (texto, [punto, letra, borde, _]) = pastilla_de(&card);
            assert_eq!(texto, dice);
            let (tono, tinta) = if en_ambar {
                (look::ambar(), look::ambar())
            } else {
                (look::oxido(), look::tinta())
            };
            assert!(es_de(punto, tono), "{ctx:?}: {punto:?}");
            assert!(es_de(letra, tinta), "{ctx:?}: {letra:?}");
            assert_eq!(borde[0] > 2 * borde[2], en_ambar, "{ctx:?}: {borde:?}");
        }
        // También con agentes, y con uno quieto: el contexto va primero.
        card.plans[0].agents = vec![agente(30, false), agente(QUIETO, false)];
        let (texto, [punto, ..]) = pastilla_de(&card);
        assert_eq!(texto, "queda 14 %");
        assert!(es_de(punto, look::ambar()), "{punto:?}");
        (card.ctx, card.plans) = (Some(0.42), card.plans[..1].to_vec());
        card.plans[0].agents.clear();
        assert_eq!(pastilla_de(&card).0, "1 plan · 3/6");
    }

    #[test]
    fn the_pill_is_amber_if_something_waits() {
        // El taisho, uno de sus planes o la respuesta a su oferta: el texto no cambia.
        let mut el = al_mando();
        el.stuck = el.plans[1].stuck.take();
        let mut ofrece = al_mando();
        ofrece.plans[1].stuck = None;
        ofrece.relief = Some(tsuba_plugin::Relief {
            choices: Vec::new(),
            chosen: None,
        });
        let mut contestada = ofrece.clone();
        contestada.relief.as_mut().unwrap().chosen = Some(String::new());
        let (texto, [punto, ..]) = pastilla_de(&contestada);
        assert_eq!(texto, "3 planes · 17/23");
        assert!(es_de(punto, look::oxido()), "{punto:?}");
        for card in [al_mando(), el, ofrece] {
            let (texto, [punto, letra, borde, _]) = pastilla_de(&card);
            assert_eq!(texto, "3 planes · 17/23");
            assert!(es_de(punto, look::ambar()), "{punto:?}");
            assert!(es_de(letra, look::ambar()), "{letra:?}");
            assert!(borde[0] > 2 * borde[2], "{borde:?}");
        }
    }

    #[test]
    fn the_agent_is_never_cut() {
        space_mono();
        let rama = "feat/una-rama-con-un-nombre-larguisimo-que-no-cabe-en-ningun";
        assert_eq!(rama.len(), 60);
        let fields = claude(pide());
        let con_rama = || Pie {
            rama: Some(rama),
            ..pie(&fields)
        };
        let textos = en_barra(480.0, con_rama());
        let (nombre, r) = &textos[0];
        assert!(nombre.ends_with('…') && nombre.len() > 10, "{textos:?}");
        assert!(r.width <= 180.0, "{r:?}");
        assert_eq!(dicen(&textos)[1..], ["Pide permiso", "hace 2 min"]);

        // El agente se dibuja igual que en una barra donde sobra lugar.
        let boton = |barra: f32| {
            let (w, pixels) = (ventana(barra).width, pinta(barra, con_rama()));
            let x0 = (w - PANEL_GAP - 8.0 - 230.0) as usize;
            (0..FOOT as usize)
                .flat_map(|y| (x0..x0 + 238).map(move |x| (x, y)))
                .map(|(x, y)| px(&pixels, w, x as f32, y as f32))
                .collect::<Vec<_>>()
        };
        // Salvo el suavizado de las curvas, que cambia con la x.
        for (a, b) in boton(480.0).into_iter().zip(boton(1200.0)) {
            assert!(
                a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 16),
                "{a:?} {b:?}"
            );
        }

        // En cualquier ancho, entero, y nada se le encima.
        for barra in 260..1300 {
            let textos = en_barra(barra as f32, con_rama());
            let n = textos.len();
            assert_eq!(dicen(&textos)[n - 2..], ["Pide permiso", "hace 2 min"]);
            for par in textos.windows(2) {
                let (a, b) = (par[0].1, par[1].1);
                assert!(a.x + a.width < b.x, "{barra}: {textos:?}");
            }
            assert!(textos[0].1.x >= RAIL + PAD, "{barra}: {textos:?}");
        }
    }

    #[test]
    fn without_an_agent_everything_still_fits() {
        space_mono();
        let aviso = "No se pudo crear el worktree";
        let fields = [ci(), github(), texto("otro", Tone::Dim, false, None, 2)];
        // Desde el ancho en que cabe el reloj.
        for barra in 70..1300 {
            let con_aviso = Pie {
                notice: Some((aviso, NoticeKind::Info)),
                ..pie(&fields)
            };
            let textos = en_barra(barra as f32, con_aviso);
            let (ultimo, r) = &textos[textos.len() - 1];
            assert_eq!(ultimo, "21:40", "{barra}: {textos:?}");
            let sobra = RAIL + barra as f32 - PAD - (r.x + r.width);
            assert!((0.0..1.0).contains(&sobra), "{barra}: {textos:?}");
            for par in textos.windows(2) {
                let (a, b) = (par[0].1, par[1].1);
                assert!(a.x + a.width < b.x, "{barra}: {textos:?}");
            }
            assert!(textos[0].1.x >= RAIL + PAD, "{barra}: {textos:?}");
            // El evento cede antes que el aviso, y lo de la izquierda antes que el evento.
            let cabe = |s: &str| hay(&textos, s);
            assert!(cabe(aviso) || !cabe("hace 1 h"), "{barra}: {textos:?}");
            let revision = cabe("PR #318 espera tu revisión");
            assert!(revision || !cabe("CI pasa"), "{barra}: {textos:?}");
        }
    }

    #[test]
    fn names_go_in_one_line() {
        space_mono();
        // Una carpeta puede llevar saltos: OSC 7 acepta `%0A`.
        let textos = en_barra(
            900.0,
            Pie {
                carpeta: Some("a\nb\nc".into()),
                rama: Some("d\ne"),
                ..pie(&[])
            },
        );
        assert_eq!(dicen(&textos), ["a b c", "d e", "21:40"]);
        assert!(textos.iter().all(|(_, r)| r.height < 20.0), "{textos:?}");
    }

    /// El px más claro del rect: el que más se acerca al color de un texto o de un trazo suavizado.
    fn mas_claro(pixels: &[u8], width: f32, r: Rectangle) -> [u8; 3] {
        (0..FOOT as usize)
            .flat_map(|y| (r.x as usize..(r.x + r.width) as usize).map(move |x| (x, y)))
            .map(|(x, y)| px(pixels, width, x as f32, y as f32))
            .max_by_key(|p| p.iter().map(|&c| u32::from(c)).sum::<u32>())
            .expect("un rect con px")
    }

    /// Si `p` es de un texto o un trazo en `color` sobre negro: su tono, y casi todo su brillo.
    fn es_de(p: [u8; 3], color: Color) -> bool {
        let c = color.into_rgba8();
        let (tope_p, tope_c) = (
            f32::from(*p.iter().max().unwrap()),
            f32::from(c[0].max(c[1])),
        );
        let mismo_tono = p
            .iter()
            .zip(c)
            .all(|(&p, c)| (f32::from(p) / tope_p - f32::from(c) / tope_c).abs() < 0.04);
        mismo_tono && tope_p >= 0.8 * tope_c && tope_p <= tope_c + 3.0
    }

    #[test]
    fn the_names_and_the_notice_are_drawn_in_their_colors() {
        space_mono();
        let w = ventana(1200.0).width;
        let fields = claude(trabaja());
        for (kind, color) in [(NoticeKind::Confirm, RUST), (NoticeKind::Info, DIM)] {
            let con = || Pie {
                notice: Some(("un aviso", kind)),
                ..pie(&fields)
            };
            let (textos, pixels) = (en_barra(1200.0, con()), pinta(1200.0, con()));
            for (texto, color) in [
                ("tsuba", MUTED),
                ("main", INK),
                ("ctx", MUTED),
                ("Opus 5.5", INK),
                ("$17.54", INK),
                ("un aviso", color),
            ] {
                let p = mas_claro(&pixels, w, donde(&textos, texto));
                assert!(es_de(p, color), "{texto}: {p:?}");
            }
            // El ícono de cada nombre es el suyo, salvo el suavizado, que cambia con la x.
            for (texto, nombre) in [("tsuba", "folder"), ("main", "git-branch")] {
                let suelto = render(icon(nombre, ICON, look::apagado()), Size::new(ICON, ICON));
                let x0 = donde(&textos, texto).x - GAP - ICON;
                let y0 = (FOOT - PANEL_GAP - ICON) / 2.0;
                for (x, y) in (0..14).flat_map(|x| (0..14).map(move |y| (x as f32, y as f32))) {
                    let (a, b) = (px(&pixels, w, x0 + x, y0 + y), px(&suelto, ICON, x, y));
                    let igual = a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 16);
                    assert!(igual, "{nombre} en ({x}, {y}): {a:?} {b:?}");
                }
            }
            // El modelo, en su pastilla: hasta 9 px del texto, y no más allá.
            let r = donde(&textos, "Opus 5.5");
            let a_la_izquierda = |d: f32| px(&pixels, w, r.x - d, r.center_y());
            assert!(is(a_la_izquierda(7.0), sobre(INK, 0.08, Color::BLACK)));
            assert!(is(a_la_izquierda(11.0), Color::BLACK));
            // La línea de arriba, de orilla a orilla de la terminal.
            let linea = sobre(INK, 0.13, Color::BLACK);
            for (x, hay) in [
                (RAIL - 1.0, false),
                (RAIL, true),
                (600.0, true),
                (w - PANEL_GAP - 1.0, true),
                (w - PANEL_GAP, false),
            ] {
                let fondo = if hay { linea } else { Color::BLACK };
                assert!(is(px(&pixels, w, x, 0.0), fondo), "la línea en {x}");
            }
        }
    }

    #[test]
    fn a_text_takes_its_tone_or_its_icon_does() {
        space_mono();
        let w = ventana(900.0).width;
        for (tone, color, nombre) in [
            (Tone::Green, GREEN, "check-circle"),
            (Tone::Rust, RUST, "x-circle"),
        ] {
            let con = texto("CI falla", tone.clone(), false, Some(nombre), 4);
            let sin = texto("PR #12 espera", tone.clone(), false, None, 4);
            let fields = [con, sin];
            let textos = en_barra(900.0, pie(&fields));
            let pixels = pinta(900.0, pie(&fields));
            let con = donde(&textos, "CI falla");
            let icono = Rectangle {
                x: con.x - GAP - ICON,
                width: ICON,
                ..con
            };
            for (que, r, color) in [
                ("el ícono", icono, color),
                ("su texto", con, MUTED),
                ("el texto sin ícono", donde(&textos, "PR #12 espera"), color),
            ] {
                let p = mas_claro(&pixels, w, r);
                assert!(es_de(p, color), "{tone:?}, {que}: {p:?}");
            }
        }
    }

    #[test]
    fn the_meter_and_the_ring_stop_at_their_fraction() {
        space_mono();
        let w = ventana(900.0).width;
        let medio = (FOOT - PANEL_GAP) / 2.0;
        for (ratio, dice) in [(0.25, "25 %"), (0.75, "75 %")] {
            let fields = [meter("CTX", ratio, dice, true, 6), semana(ratio, "x %")];
            let textos = en_barra(900.0, pie(&fields));
            let pixels = pinta(900.0, pie(&fields));
            let barrita = donde(&textos, dice).x - GAP - BARRITA.0;
            let centro = donde(&textos, "x %").x - GAP - ICON / 2.0;
            for parte in [0.1, 0.35, 0.65, 0.9] {
                let angulo = parte * std::f32::consts::TAU;
                let x = centro + RING.0 * angulo.sin();
                let y = medio - RING.0 * angulo.cos();
                for (que, p, riel) in [
                    (
                        "barrita",
                        px(&pixels, w, barrita + parte * BARRITA.0, medio),
                        0.2,
                    ),
                    ("anillo", px(&pixels, w, x, y), 0.22),
                ] {
                    // Lo lleno llega casi a la tinta (205); el riel se queda en su parte de ella.
                    let lleno = p[0] > 130;
                    assert_eq!(lleno, parte < ratio, "{que} al {dice}, en {parte}: {p:?}");
                    let riel = riel * 205.0;
                    let se_ve = f32::from(p[0]) > 0.6 * riel;
                    assert!(se_ve, "{que} al {dice}, sin riel en {parte}: {p:?}");
                }
            }
        }
    }

    #[test]
    fn fields_leave_in_order() {
        space_mono();
        let fields = claude(trabaja());
        let de = ["$17.54", "57 %", "77 %", "Opus 5.5", "tsuba", "47 %"];
        let mut idos: Vec<&str> = Vec::new();
        for barra in (400..=1200).rev() {
            let textos = en_barra(barra as f32, pie(&fields));
            for fijo in ["main", "Trabajando", "1 min"] {
                assert!(hay(&textos, fijo), "{barra}: {textos:?}");
            }
            // Ninguno vuelve.
            assert!(idos.iter().all(|s| !hay(&textos, s)), "{barra}: {textos:?}");
            for campo in de {
                if !hay(&textos, campo) && !idos.contains(&campo) {
                    idos.push(campo);
                }
            }
        }
        assert_eq!(idos, de);
    }

    #[test]
    fn the_notice_comes_before_the_left() {
        space_mono();
        let fields = claude(pide());
        let aviso = "El pegado trae saltos de línea · ⌘V otra vez para pegar";
        let con = |aviso| Pie {
            notice: Some((aviso, NoticeKind::Confirm)),
            ..pie(&fields)
        };
        // Entero, junto al agente: lo de la izquierda cede.
        let textos = en_barra(760.0, con(aviso));
        assert_eq!(
            dicen(&textos),
            ["main", aviso, "Pide permiso", "hace 2 min"]
        );
        // Uno que no cabe se corta, y la izquierda se va entera.
        let largo = "x".repeat(400);
        let textos = en_barra(720.0, con(&largo));
        assert!(textos[0].0.ends_with('…'), "{textos:?}");
        assert_eq!(dicen(&textos)[1..], ["Pide permiso", "hace 2 min"]);
        assert!(textos[0].1.x >= RAIL + PAD, "{textos:?}");
        // Sin agente, también antes que el evento de otro plugin.
        let fields = [ci(), github()];
        let textos = en_barra(
            560.0,
            Pie {
                notice: Some((aviso, NoticeKind::Info)),
                ..pie(&fields)
            },
        );
        assert_eq!(dicen(&textos), ["main", aviso, "21:40"]);
    }

    /// `fields` en el lado «私 Personal».
    fn en_personal(fields: &[Field]) -> Pie<'_> {
        Pie {
            lado: Some((Some('私'), "Personal")),
            ..pie(fields)
        }
    }

    #[test]
    fn a_side_shows_in_the_footer() {
        space_mono();
        let fields = [ci(), github()];
        let textos = en_barra(1200.0, en_personal(&fields));
        let n = textos.len();
        assert_eq!(dicen(&textos)[n - 3..], ["私", "Personal", "21:40"]);
        // Con agente, junto a él.
        let fields = claude(pide());
        let textos = en_barra(1200.0, en_personal(&fields));
        let n = textos.len();
        assert_eq!(
            dicen(&textos)[n - 4..],
            ["私", "Personal", "Pide permiso", "hace 2 min"]
        );
        // Un lado que se quitó: la ficha lo dice, sin kanji.
        let fields = [ci(), github()];
        let quitado = Pie {
            lado: Some((None, "sin lado")),
            ..pie(&fields)
        };
        let textos = en_barra(1200.0, quitado);
        let n = textos.len();
        assert_eq!(dicen(&textos)[n - 2..], ["sin lado", "21:40"]);
    }

    #[test]
    fn the_default_side_shows_nothing() {
        space_mono();
        let fields = [ci(), github()];
        let con = en_barra(1200.0, en_personal(&fields));
        let sin = en_barra(1200.0, pie(&fields));
        assert!(!sin.iter().any(|(s, _)| s.contains("Personal")), "{sin:?}");
        assert_eq!(sin.len() + 2, con.len());
        // Lo que dibuja es una pastilla: lleva fondo.
        let fondo = fondo_de("私", en_personal(&fields), en_personal(&fields));
        let barra = fondo_de("21:40", pie(&fields), pie(&fields));
        assert_ne!(fondo, barra);
    }

    #[test]
    fn the_side_gives_way_before_the_clock() {
        space_mono();
        let fields = [ci(), github()];
        let mut vistas = [0; 2];
        // Desde el ancho en que cabe el reloj.
        for barra in 70..1300 {
            let textos = en_barra(barra as f32, en_personal(&fields));
            let (ultimo, r) = &textos[textos.len() - 1];
            assert_eq!(ultimo, "21:40", "{barra}: {textos:?}");
            let sobra = RAIL + barra as f32 - PAD - (r.x + r.width);
            assert!((0.0..1.0).contains(&sobra), "{barra}: {textos:?}");
            for par in textos.windows(2) {
                let (a, b) = (par[0].1, par[1].1);
                assert!(a.x + a.width < b.x, "{barra}: {textos:?}");
            }
            assert!(textos[0].1.x >= RAIL + PAD, "{barra}: {textos:?}");
            let cabe = |s: &str| hay(&textos, s);
            // El kanji siempre con su nombre, entero o cortado.
            let lado = cabe("私");
            vistas[usize::from(lado)] += 1;
            if lado {
                let i = textos.iter().position(|(s, _)| s == "私").unwrap();
                let nombre = &textos[i + 1].0;
                assert!(
                    nombre == "Personal" || nombre.ends_with('…'),
                    "{barra}: {textos:?}"
                );
            }
            // Lo demás cede antes que ella: solo la rama, cortada, cabe donde ya no cupo.
            let evento = textos.iter().any(|(s, _)| s.starts_with("PR #"));
            let otros = cabe("tsuba") || cabe("CI pasa") || evento;
            assert!(lado || !otros, "{barra}: {textos:?}");
        }
        assert!(vistas[0] > 10 && vistas[1] > 500, "{vistas:?}");
    }

    #[test]
    fn a_long_side_name_is_shortened_not_dropped() {
        space_mono();
        let fields = [ci(), github()];
        let largo = "Personal".repeat(8)[..60].to_owned();
        let con_largo = |barra: f32| {
            en_barra(
                barra,
                Pie {
                    lado: Some((Some('私'), &largo)),
                    ..pie(&fields)
                },
            )
        };
        let textos = con_largo(1200.0);
        let n = textos.len();
        assert_eq!(dicen(&textos)[n - 3], "私", "{textos:?}");
        let nombre = &textos[n - 2].0;
        assert!(nombre.ends_with('…'), "{textos:?}");
        assert!(
            largo.starts_with(nombre.trim_end_matches('…')),
            "{textos:?}"
        );
        assert_eq!(dicen(&textos)[n - 1], "21:40");
        // En la barra más angosta que todavía deja el kanji con «…», la ficha sigue; en una que no, cede.
        let solo = |textos: &[(String, Rectangle)]| {
            let i = textos.iter().position(|(s, _)| s == "私")?;
            Some(textos[i + 1].0.clone())
        };
        let angostas: Vec<Option<String>> = (70..400).map(|b| solo(&con_largo(b as f32))).collect();
        assert!(angostas.contains(&Some("…".into())), "{angostas:?}");
        assert!(angostas.contains(&None), "{angostas:?}");
    }

    #[test]
    fn no_agent_shows_folder_branch_and_ci() {
        space_mono();
        let fields = [ci(), github()];
        let textos = en_barra(900.0, pie(&fields));
        assert_eq!(
            dicen(&textos),
            [
                "tsuba",
                "main",
                "CI pasa",
                "PR #318 espera tu revisión",
                "hace 1 h",
                "21:40"
            ]
        );
        let (_, reloj) = textos[5];
        let orilla = RAIL + 900.0;
        assert!((orilla - (reloj.x + reloj.width) - 16.0).abs() < 1.0);
        // Al angostar, la CI cede antes que la carpeta, y el evento se corta.
        let textos = en_barra(480.0, pie(&fields));
        assert_eq!(textos[0].0, "main");
        let textos = en_barra(300.0, pie(&fields));
        assert!(textos[0].0.starts_with("PR #") && textos[0].0.ends_with('…'));
        // Sin nada que decir, el reloj.
        let nada = Pie {
            carpeta: None,
            rama: None,
            ..pie(&[])
        };
        assert_eq!(dicen(&en_barra(900.0, nada)), ["21:40"]);
    }

    /// Si en el rect hay un px ámbar: `is` no sirve en un texto, que casi nunca llega a su color entero.
    fn ambar_en(pixels: &[u8], width: f32, r: Rectangle) -> bool {
        (0..FOOT as usize).any(|y| {
            (r.x as usize..(r.x + r.width) as usize).any(|x| {
                let [r, _, b] = px(pixels, width, x as f32, y as f32).map(f32::from);
                r > 90.0 && b < 0.6 * r
            })
        })
    }

    #[test]
    fn amber_from_eighty() {
        space_mono();
        // El color sale del número que se lee: 0.796 dice «80 %».
        for (ratio, dice, alto) in [
            (0.79, "79 %", false),
            (0.796, "80 %", true),
            (0.8, "80 %", true),
            (1.0, "130 %", true),
            (f32::NAN, "0 %", false),
        ] {
            let fields = [
                meter("CTX", ratio, dice, true, 6),
                meter("5 h", ratio, dice, false, 3),
                semana(ratio, dice),
            ];
            let textos = en_barra(900.0, pie(&fields));
            let (w, pixels) = (ventana(900.0).width, pinta(900.0, pie(&fields)));
            let valores: Vec<Rectangle> = textos
                .iter()
                .filter(|(s, _)| s == dice)
                .map(|(_, r)| *r)
                .collect();
            assert_eq!(valores.len(), 3);
            for r in &valores {
                assert_eq!(ambar_en(&pixels, w, *r), alto, "{ratio}: {r:?}");
            }
            // La barrita y el anillo, antes de su valor.
            for (r, ancho) in [(valores[0], BARRITA.0), (valores[2], ICON)] {
                let dibujo = Rectangle {
                    x: r.x - GAP - ancho,
                    width: ancho,
                    ..r
                };
                assert_eq!(ambar_en(&pixels, w, dibujo), alto, "{ratio}");
            }
            for etiqueta in ["ctx", "5 h", "7 d"] {
                assert!(!ambar_en(&pixels, w, donde(&textos, etiqueta)), "{ratio}");
            }
        }
        // Medio punto se lee hacia arriba en el plugin (`{:.0}`) y aquí.
        assert_eq!(format!("{:.0}", 79.5), "80");
        assert_eq!(color_de(79.5 / 100.0), look::ambar());
    }

    #[test]
    fn done_shows_its_hour() {
        space_mono();
        let fin = |state, text| evento("claude", state, BlockedKind::None, text, 600);
        for (state, text) in [(RunState::Done, "Listo"), (RunState::Error, "Error")] {
            let fields = [fin(state, text)];
            let hora = clock(a_las(HORA - 600));
            let textos = en_barra(900.0, pie(&fields));
            assert_eq!(dicen(&textos), ["tsuba", "main", text, hora.as_str()]);
        }
        // Con la ventana cerrada no se sabe a qué hora: la del plugin es de cuando volvió. Su botón sigue.
        let fields = claude(fin(RunState::Done, "Listo"));
        let info = tsuba_sesion::PaneInfo {
            pane: 1,
            title: None,
            pwd: None,
            program: Some("claude".into()),
            cwd: None,
            command: None,
            exited: None,
            news: true,
            status: vec![tsuba_term::Event::ProgramStatus {
                id: String::new(),
                app: "claude-code".into(),
                state: RunState::Done,
                kind: BlockedKind::None,
                progress: None,
                title: String::new(),
                message: String::new(),
            }],
        };
        let volvio = AlVolver::de(&info, 60).expect("trae un estado");
        let ausente = |fields, lang| Pie {
            al_volver: Some(&volvio),
            lang,
            ..pie(fields)
        };
        let textos = en_barra(1200.0, ausente(&fields, "es"));
        assert_eq!(dicen(&textos)[10..], ["Listo", "mientras no estabas"]);
        let dicho = ausente(&fields, "es").agente().expect("el agente");
        assert_eq!(dicho.button, Some("agent-panel"));
        // Antes de que hable el plugin, y sin los campos de otros.
        let otros = [ci(), github()];
        let textos = en_barra(1200.0, ausente(&otros, "en"));
        assert_eq!(
            dicen(&textos),
            ["tsuba", "main", "Done", "while you were away"]
        );
        // Si ya anda en otra cosa, eso es lo que se ve.
        let fields = [pide()];
        let textos = en_barra(900.0, ausente(&fields, "es"));
        assert_eq!(dicen(&textos)[2..], ["Pide permiso", "hace 2 min"]);
    }

    #[test]
    fn only_what_waits_says_ago() {
        space_mono();
        let espera = |kind, hace| evento("codex", RunState::Blocked, kind, "x", hace);
        let cuando = |field: &Field, lang| {
            let pie = Pie { lang, ..pie(&[]) };
            let e = Evento::de(field, &pie).expect("un evento");
            e.cuando.into_owned()
        };
        assert_eq!(
            cuando(&espera(BlockedKind::Question, 130), "es"),
            "hace 2 min"
        );
        assert_eq!(cuando(&espera(BlockedKind::Auth, 7300), "en"), "2 h ago");
        // «hace ahora» no se dice.
        assert_eq!(cuando(&espera(BlockedKind::Permission, 5), "es"), "ahora");
        let reposo = evento("codex", RunState::Idle, BlockedKind::None, "x", 130);
        assert_eq!(cuando(&reposo, "es"), "2 min");
        // Un plugin de antes no manda `since`: queda su hora.
        let mut viejo = trabaja();
        if let Field::Event { since, .. } = &mut viejo {
            *since = None;
        }
        assert_eq!(cuando(&viejo, "es"), "14:02");
    }

    #[test]
    fn only_a_permission_has_a_background() {
        use BlockedKind::{Auth, None as Nada, Permission, Question};
        space_mono();
        let terminal = Color::BLACK;
        for (agent, state, kind, con) in [
            ("claude", RunState::Blocked, Permission, true),
            ("codex", RunState::Blocked, Permission, true),
            ("claude", RunState::Blocked, Question, false),
            ("claude", RunState::Blocked, Auth, false),
            ("claude", RunState::Blocked, Nada, false),
            ("claude", RunState::Working, Nada, false),
            ("claude", RunState::Done, Nada, false),
            // El de otro plugin no es de un agente, diga lo que diga.
            ("", RunState::Blocked, Permission, false),
        ] {
            let fields = [evento(agent, state, kind, "estado", 125)];
            let fondo = fondo_de("estado", pie(&fields), pie(&fields));
            let esperado = if con {
                sobre(AMBER, 0.16, terminal)
            } else {
                terminal
            };
            assert!(is(fondo, esperado), "{agent} {state:?} {kind:?}: {fondo:?}");
        }
    }

    #[test]
    fn the_dot_is_the_color_of_the_tab() {
        use crate::header::state_dot;
        use crate::tema::Tema;
        use crate::tema::tests::tema;

        // El tono del px más claro: sobre negro, el suavizado oscurece un color pero no cambia la razón entre canales.
        let tono = |element: Element<'_, Message>| {
            let pixels = render(element, Size::new(ICON, ICON));
            let claro = pixels
                .chunks(4)
                .map(|p| [p[0], p[1], p[2]].map(f32::from))
                .max_by(|a, b| a.iter().sum::<f32>().total_cmp(&b.iter().sum()))
                .expect("hay px");
            let tope = claro.iter().copied().fold(1.0, f32::max);
            claro.map(|c| c / tope)
        };
        // En cutlass el acento es un verde: el que trabaja lleva otro color.
        for (nombre, t) in [("hueso", Tema::hueso()), ("cutlass", tema("cutlass"))] {
            let _hueso = poner(t);
            for state in [
                RunState::Working,
                RunState::Blocked,
                RunState::Done,
                RunState::Error,
            ] {
                let barra = tono(marca(Some(state)).expect("una marca"));
                let ficha = tono(state_dot(Some(state)));
                let igual = barra.iter().zip(ficha).all(|(a, b)| (a - b).abs() < 0.03);
                assert!(igual, "{nombre}, {state:?}: {barra:?} {ficha:?}");
            }
            assert!(marca(Some(RunState::Idle)).is_none() && marca(None).is_none());
        }
    }

    #[test]
    fn the_footer_event_and_pill_answer_with_time() {
        use std::time::Instant;

        use crate::look::MEDIO;
        use crate::tema::Tema;
        use crate::tocable::tests::{Viva, mano};
        use crate::tocable::{BORDE_ENCIMA, FONDO_ENCIMA};

        space_mono();
        let _hueso = poner(Tema::hueso());
        let (tinta, negro) = (look::tinta(), Color::BLACK);
        let seis = sobre(tinta, FONDO_ENCIMA, negro);
        let t0 = Instant::now();
        let (a, size) = (ui_advance(), Size::new(600.0, 80.0));
        let en = |p: &[u8], q: Point| px(p, size.width, q.x, q.y);

        // El evento de un agente: encima, la tinta al 6 % y no el realce al 8 %.
        let fondo = Point::new(4.0, EVENT_H / 2.0);
        let campos = [trabaja()];
        let evento = Evento::de(&campos[0], &pie(&campos)).expect("un evento");
        let mut v = Viva::de(evento.vista(a, false), size);
        let [reposo, medio, lit] = v.llega(fondo, t0);
        assert_eq!(
            mano(&v, mouse::Cursor::Available(fondo)),
            mouse::Interaction::Pointer
        );
        assert!(is(en(&reposo, fondo), negro), "{:?}", en(&reposo, fondo));
        assert!(!is(en(&medio, fondo), negro), "{:?}", en(&medio, fondo));
        assert!(is(en(&lit, fondo), seis), "{:?}", en(&lit, fondo));
        assert!(!is(
            en(&lit, fondo),
            sobre(look::realce(), look::realce().a, negro)
        ));
        // El que pide permiso conserva su fondo ámbar, también encima.
        let pide = [pide()];
        let ambar = sobre(look::fondo_ambar(), look::fondo_ambar().a, negro);
        let evento = Evento::de(&pide[0], &pie(&pide)).expect("un evento");
        let mut v = Viva::de(evento.vista(a, false), size);
        let [reposo, _, lit] = v.llega(fondo, t0);
        assert!(is(en(&reposo, fondo), ambar), "{:?}", en(&reposo, fondo));
        assert!(is(en(&lit, fondo), ambar), "{:?}", en(&lit, fondo));

        // La pastilla: su borde de hoy en reposo. Encima, la normal lo sube a la tinta al 70 % y la de ámbar a su ámbar
        // entero. Su globo va arriba, donde sobra lugar.
        let arriba = 50.0;
        let borde = Point::new(100.0, arriba);
        let plan = plan_7();
        for ambar in [false, true] {
            let pastilla = Pastilla {
                ambar,
                ..Pastilla::del_plan(&plan, "es")
            };
            let hoy = if ambar {
                fade(look::ambar(), PLAN_BORDE)
            } else {
                look::linea_fuerte()
            };
            let vista = iced::widget::column![space().height(arriba), pastilla.vista(200.0, false)];
            let mut v = Viva::de(vista.into(), size);
            let [reposo, _, lit] = v.llega(Point::new(100.0, arriba + PLAN_H / 2.0), t0);
            assert!(
                is(en(&reposo, borde), sobre(hoy, hoy.a, negro)),
                "{ambar}: {:?}",
                en(&reposo, borde)
            );
            // La de ámbar conserva su ámbar encima: su borde sube a su tono entero.
            let encima = if ambar {
                look::ambar()
            } else {
                sobre(tinta, BORDE_ENCIMA, seis)
            };
            assert!(
                is(en(&lit, borde), encima),
                "{ambar}: {:?} {encima:?}",
                en(&lit, borde)
            );
            // Presionada, la de ámbar sigue en su ámbar y la otra en tinta. Al encoger, su borde cae ~0.3 px adentro
            // del px que se mira y su luz se mezcla: se compara su tono, cada canal sobre el mayor.
            let apretada = v.aprieta(Point::new(100.0, arriba + PLAN_H / 2.0), t0 + MEDIO * 2);
            let tono = |[r, g, b]: [u8; 3]| {
                let c = [r, g, b].map(f32::from);
                let tope = c.iter().copied().fold(1.0, f32::max);
                c.map(|x| x / tope)
            };
            let [r, g, b, _] = if ambar { look::ambar() } else { tinta }.into_rgba8();
            let (hay, quiere) = (tono(en(&apretada, borde)), tono([r, g, b]));
            assert!(
                hay.iter().zip(quiere).all(|(a, b)| (a - b).abs() < 0.04),
                "{ambar}: {hay:?} {quiere:?}"
            );
            // El tono no basta: el ámbar al 60 % de reposo tiene el mismo que el entero. Presionada, más luz.
            let luz = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
            assert!(
                luz(en(&apretada, borde)) > luz(en(&reposo, borde)),
                "{ambar}: {:?} {:?}",
                en(&apretada, borde),
                en(&reposo, borde)
            );
        }
    }

    #[test]
    fn the_bar_reads_in_every_theme() {
        use crate::tocable::FONDO_ENCIMA;

        for (nombre, tema) in los_14() {
            let _hueso = poner(tema);
            let terminal = if tema.claro {
                sobre(look::terminal(1.0), 0.94, Color::BLACK)
            } else {
                look::terminal(1.0)
            };
            let encima = |c: Color| sobre(c, c.a, terminal);
            let textos = [
                ("tinta", look::tinta(), terminal),
                ("apagado", look::apagado(), terminal),
                ("tenue", look::tenue(), terminal),
                ("ámbar", look::ambar(), terminal),
                ("verde", look::verde(), terminal),
                ("peligro", look::peligro(), terminal),
                ("óxido", look::oxido(), terminal),
                ("el modelo", look::tinta(), encima(look::realce())),
                (
                    "el agente bajo el puntero",
                    look::apagado(),
                    encima(fade(look::tinta(), FONDO_ENCIMA)),
                ),
                (
                    "la pastilla bajo el puntero",
                    look::tinta(),
                    encima(fade(look::tinta(), FONDO_ENCIMA)),
                ),
                (
                    "la pastilla en ámbar bajo el puntero",
                    look::ambar(),
                    encima(fade(look::tinta(), FONDO_ENCIMA)),
                ),
                ("pide permiso", look::ambar(), encima(look::fondo_ambar())),
            ];
            for (que, color, fondo) in textos {
                let k = contraste(color, fondo);
                assert!(k >= 4.5, "{nombre}, {que}: {k}");
            }
        }
    }

    #[test]
    fn a_limit_says_when_it_resets() {
        space_mono();
        let fields = claude(trabaja());
        assert!(globo(|| pie(&fields), None).is_none());
        let tip = globo(|| pie(&fields), Some("57 %")).expect("el tooltip");
        // Mide lo que su texto, y va encima de la barra.
        assert!(
            tip.width >= width("se reinicia el lunes", ui_advance()),
            "{tip:?}"
        );
        // El contexto no trae: nada.
        assert!(globo(|| pie(&fields), Some("47 %")).is_none());
    }

    #[test]
    fn the_bar_follows_the_window_before_the_app_knows() {
        space_mono();
        // La vista de una ventana, en otra más ancha (`view::tests::the_frame_follows_the_window_before_the_app_knows`,
        // con el agente a la derecha).
        let fields = claude(pide());
        let (element, size) = solo_el_pie(900.0, pie(&fields));
        let ancha = textos_de(element, Size::new(size.width + 100.0, size.height));
        let antes = donde(&ancha, "hace 2 min");
        let despues = donde(&en_barra(1000.0, pie(&fields)), "hace 2 min");
        assert!((antes.x - despues.x).abs() < 0.01, "{antes:?} {despues:?}");
    }

    #[test]
    fn untrusted_fields_are_tamed() {
        space_mono();
        for (r, want) in [
            (f32::NAN, 0.0),
            (f32::INFINITY, 0.0),
            (f32::NEG_INFINITY, 0.0),
            (-2.0, 0.0),
            (0.25, 0.25),
            (7.0, 1.0),
        ] {
            assert_eq!(ratio(r), want, "{r}");
        }
        // Un texto de un MB mide lo de uno corto y no lleva saltos, y una hora imposible no tira nada.
        let huge = "a\n".repeat(500_000);
        let enorme = |agent: &str, since| Field::Event {
            state: Some(RunState::Done),
            text: huge.clone(),
            time: huge.clone(),
            button: "b".into(),
            agent: agent.into(),
            since,
            kind: BlockedKind::None,
        };
        for (agent, since) in [
            (huge.as_str(), Some(u64::MAX)),
            ("claude", None),
            ("", Some(u64::MAX)),
            ("", None),
        ] {
            let fields = [
                meter(&huge, f32::NAN, &huge, true, 255),
                texto(&huge, Tone::Ink, true, Some(&huge), 255),
                enorme(agent, since),
            ];
            for barra in [0.0, 100.0, 480.0, 1200.0, 4000.0] {
                let textos = en_barra(barra, pie(&fields));
                for (s, _) in &textos {
                    assert!(s.chars().count() <= FIELD_MAX && !s.contains('\n'));
                }
                let _ = pinta(barra, pie(&fields));
            }
            // El evento no pasa de su tope: la rama y la carpeta se siguen viendo.
            let textos = en_barra(1200.0, pie(&fields));
            assert!(hay(&textos, "main"), "{textos:?}");
        }
        // Miles de campos se reparten de una pasada, y ningún `keep` saca a la rama.
        let muchos = vec![texto("x", Tone::Ink, false, None, 255); 20_000];
        let textos = en_barra(480.0, pie(&muchos));
        assert!(hay(&textos, "main") && textos.len() < 40, "{textos:?}");
    }

    #[test]
    fn footer_fits_only_below_the_header() {
        let chrome = |h: f32| Chrome::new(iced::Size::new(800.0, h), Os::Linux);
        assert!(fits(&chrome(600.0)));
        assert!(fits(&chrome(BAR + FOOT)));
        for h in [BAR + FOOT - 1.0, BAR, 10.0, 0.0] {
            assert!(!fits(&chrome(h)), "{h}");
        }
    }

    #[test]
    fn each_notice_reads_its_role() {
        let t = crate::look::tests::roles_distintos();
        let _hueso = crate::look::tests::poner(t);
        assert_eq!(NoticeKind::Confirm.color(), t.acento_texto);
        assert_eq!(NoticeKind::Info.color(), t.tenue);
    }

    // --- En la app ---

    /// Una app con la pestaña «a» (el panel 100 con foco) a las `HORA`, con los campos que mandó cada plugin.
    fn con_campos(de: &[(&str, &[Field])]) -> App {
        space_mono();
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Window(iced::window::Event::Resized(Size::new(
            1200.0, 800.0,
        ))));
        let _ = app.update(Message::Clock(a_las(HORA)));
        for (name, fields) in de {
            manda(&mut app, name, fields.to_vec());
        }
        app
    }

    fn manda(app: &mut App, name: &str, fields: Vec<Field>) {
        let pane = app.pane_ref(100);
        let _ = app.update(Message::Plugin(
            name.into(),
            FromPlugin::Status { pane, fields },
        ));
    }

    #[test]
    fn the_time_moves_without_events() {
        let mut app = con_campos(&[("agentes", &claude(trabaja()))]);
        assert!(hay(&textos(&app), "1 min"));
        let _ = app.update(Message::Clock(a_las(HORA + 180)));
        assert!(hay(&textos(&app), "4 min"));
        manda(&mut app, "agentes", claude(pide()));
        assert!(hay(&textos(&app), "hace 5 min"));
    }

    #[test]
    fn an_agent_hides_github_and_the_clock() {
        let de_github = [ci(), github()];
        let mut app = con_campos(&[("agentes", &claude(trabaja())), ("github", &de_github)]);
        let reloj = clock(a_las(HORA));
        let vistos = |app: &App| {
            [
                "CI pasa",
                "PR #318 espera tu revisión",
                reloj.as_str(),
                "Trabajando",
                "47 %",
            ]
            .map(|s| hay(&textos(app), s))
        };
        assert_eq!(vistos(&app), [false, false, false, true, true]);
        // El agente salió: vuelven.
        manda(&mut app, "agentes", Vec::new());
        assert_eq!(vistos(&app), [true, true, true, false, false]);
    }

    #[test]
    fn the_agent_is_a_button_to_its_panel() {
        use tsuba_plugin::{Anchor, Sheet, ToPlugin};

        use crate::layers::Layer;
        use crate::look::LENTO;
        use crate::sheet_spec::tests::{click, to_uno};

        let mut app = con_campos(&[("uno", &claude(pide()))]);
        // El panel del agente abierto sobre el pie, del mismo plugin.
        let _ = app.update(Message::Plugin(
            "uno".into(),
            FromPlugin::Layer {
                id: "agente".into(),
                anchor: Anchor::Footer,
                sheet: Sheet {
                    label: "Agente".into(),
                    title: "claude".into(),
                    max_h: 200.0,
                    ..Sheet::default()
                },
            },
        ));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let agent = Layer::Plugin("uno".into(), "agente".into());
        assert_eq!(app.layers.top(), Some(&agent));
        let vistos = textos(&app);

        // Un clic en el agente va al plugin que lo mandó, y no cierra su capa: lo decide él.
        click(&mut app, donde(&vistos, "Pide permiso").center());
        assert_eq!(
            to_uno(&app),
            [ToPlugin::Clicked {
                layer: "footer".into(),
                button: "agent-panel".into()
            }]
        );
        assert_eq!(app.layers.top(), Some(&agent));

        // En otro lugar del pie, la capa se cierra, como siempre (Ruling R1).
        click(&mut app, donde(&vistos, "Opus 5.5").center());
        assert_eq!(app.layers.top(), None);
        assert_eq!(to_uno(&app).len(), 2, "{:?}", to_uno(&app));
    }

    /// Guarda la barra con la pastilla de un plan, a 2x, en `TSUBA_PASTILLA_PNG`, para compararla a ojo con el boceto:
    /// trabajando, pidiendo permiso y terminado a 1140 px; y en una barra de 420 y otra de 340, donde ya no cabe.
    /// `TSUBA_PASTILLA_PNG=barra.png cargo test -p tsuba paints_the_pill -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_pill() {
        const ZOOM: u32 = 2;
        space_mono();
        crate::caras::tests::ghost_font_installed();
        let out = std::env::var("TSUBA_PASTILLA_PNG").expect("falta TSUBA_PASTILLA_PNG");
        let (trabajando, mut permiso, mut terminado) = (plan_7(), plan_7(), plan_7());
        permiso.stuck = espera(BlockedKind::Permission, 6);
        (terminado.current, terminado.total) = (None, 7);
        let (trabaja, pide) = (claude(trabaja()), claude(pide()));
        let ancho = ventana(1140.0).width as usize * ZOOM as usize * 4;
        let mut todo = Vec::new();
        for (barra, fields, plan) in [
            (1140.0, &trabaja, &trabajando),
            (1140.0, &pide, &permiso),
            (1140.0, &trabaja, &terminado),
            (420.0, &pide, &permiso),
            (340.0, &pide, &permiso),
        ] {
            let (vista, size) = solo_el_pie(barra, con_plan(fields, plan));
            let mut tree = Tree::new(vista.as_widget());
            let pixels = render_a(ZOOM, &Theme::Dark, &mut tree, vista, size);
            for fila in pixels.chunks_exact((size.width as u32 * ZOOM * 4) as usize) {
                todo.extend_from_slice(fila);
                todo.resize(todo.len() + ancho - fila.len(), 60);
            }
            todo.resize(todo.len() + 16 * ancho, 60);
        }
        let (w, h) = (ancho / 4, todo.len() / ancho);
        let color = ::image::ExtendedColorType::Rgba8;
        ::image::save_buffer(out, &todo, w as u32, h as u32, color).unwrap();
    }

    // --- El pie tocable ---

    /// El vistazo `id` de `agentes`.
    fn de_agentes(id: &str) -> Mira {
        Mira::Plugin {
            plugin: "agentes".into(),
            id: id.into(),
        }
    }

    /// Lo que abre cada campo de `claude`: ctx, el modelo, los límites (5 h y 7 d) y el gasto; el evento, nada.
    fn miras_de_claude() -> Vec<Option<Mira>> {
        ["ctx", "modelo", "limites", "limites", "gasto"]
            .map(|id| Some(de_agentes(id)))
            .into_iter()
            .chain([None])
            .collect()
    }

    /// «Listo 08:14»: el agente terminó.
    fn listo() -> Field {
        Field::Event {
            state: Some(RunState::Done),
            text: "Listo".into(),
            time: "08:14".into(),
            button: "agent-panel".into(),
            agent: "claude".into(),
            since: None,
            kind: BlockedKind::None,
        }
    }

    /// El pie del boceto con todo lo que abre: la carpeta, la rama, los campos de `claude` con sus miras y el lado
    /// «私 Personal».
    fn tocable(fields: &[Field]) -> Pie<'_> {
        Pie {
            miras: miras_de_claude(),
            ..en_personal(fields)
        }
    }

    fn sobre_el(textos: &[(String, Rectangle)], t: &str) -> mouse::Cursor {
        mouse::Cursor::Available(donde(textos, t).center())
    }

    #[test]
    fn every_piece_that_opens_shows_the_hand() {
        use crate::tocable::tests::{Viva, mano};

        space_mono();
        let fields = claude(listo());
        let textos = en_barra(1400.0, tocable(&fields));
        let (element, size) = solo_el_pie(1400.0, tocable(&fields));
        let v = Viva::de(element, size);
        for pieza in [
            "tsuba", "main", "ctx", "47 %", "Opus 5.5", "5 h", "77 %", "7 d", "57 %", "$17.54",
            "私", "Personal", "Listo", "08:14",
        ] {
            assert_eq!(
                mano(&v, sobre_el(&textos, pieza)),
                mouse::Interaction::Pointer,
                "{pieza}"
            );
        }
        // Entre su ícono y su texto, también: la pieza entera.
        let r = donde(&textos, "tsuba");
        let entre = mouse::Cursor::Available(Point::new(r.x - GAP / 2.0, r.center_y()));
        assert_eq!(mano(&v, entre), mouse::Interaction::Pointer);

        // Sin agente: el reloj, un aviso y un campo de otro plugin, que no abre nada, no la dan. Lo de la barra que no
        // responde no dice nada del puntero (`None`): va la flecha de siempre.
        let fields = [ci()];
        let con_aviso = || Pie {
            notice: Some(("No se pudo crear", NoticeKind::Info)),
            ..pie(&fields)
        };
        let textos = en_barra(1400.0, con_aviso());
        let (element, size) = solo_el_pie(1400.0, con_aviso());
        let v = Viva::de(element, size);
        for quieto in ["21:40", "No se pudo crear", "CI pasa"] {
            assert_eq!(
                mano(&v, sobre_el(&textos, quieto)),
                mouse::Interaction::None,
                "{quieto}"
            );
        }
        assert_eq!(
            mano(&v, sobre_el(&textos, "main")),
            mouse::Interaction::Pointer
        );
        // La rama fuera de un proyecto no abre nada: ni mano ni sitio, y en su tinta de siempre.
        let sin_proyecto = || Pie {
            rama_abre: false,
            ..pie(&fields)
        };
        let textos = en_barra(1400.0, sin_proyecto());
        let (element, size) = solo_el_pie(1400.0, sin_proyecto());
        let v = Viva::de(element, size);
        assert_eq!(
            mano(&v, sobre_el(&textos, "main")),
            mouse::Interaction::None
        );
        let chrome = Chrome::new(ventana(1400.0), Os::Linux);
        let miras: Vec<Mira> = sitios(&chrome, &sin_proyecto())
            .into_iter()
            .map(|(m, _)| m)
            .collect();
        assert!(miras.contains(&Mira::Carpeta) && !miras.contains(&Mira::Rama));
    }

    #[test]
    fn pieces_answer_like_the_sketch() {
        use std::time::Instant;

        use crate::look::MEDIO;
        use crate::tema::Tema;
        use crate::tocable::tests::Viva;
        use crate::tocable::{FONDO_ENCIMA, FONDO_PRESION};

        space_mono();
        let _hueso = poner(Tema::hueso());
        let (tinta, negro) = (look::tinta(), Color::BLACK);
        let fields = claude(listo());
        let w = ventana(1400.0).width;
        let textos = en_barra(1400.0, tocable(&fields));
        let en = |p: &[u8], q: Point| px(p, w, q.x, q.y);
        // La carpeta: su fondo, en su margen antes del ícono, y su orilla.
        let carpeta = donde(&textos, "tsuba");
        let icono = carpeta.x - GAP - ICON;
        let fondo = Point::new(icono - PIEZA_PAD / 2.0, carpeta.center_y());
        let orilla = Point::new(icono - PIEZA_PAD + 0.5, carpeta.center_y());
        let (element, size) = solo_el_pie(1400.0, tocable(&fields));
        let mut v = Viva::de(element, size);
        let t0 = Instant::now();
        let [reposo, _, encima] = v.llega(carpeta.center(), t0);
        assert!(is(en(&reposo, fondo), negro), "{:?}", en(&reposo, fondo));
        let seis = sobre(tinta, FONDO_ENCIMA, negro);
        assert!(is(en(&encima, fondo), seis), "{:?}", en(&encima, fondo));
        assert!(is(en(&encima, orilla), seis), "{:?}", en(&encima, orilla));
        // Su letra sube de apagado a tinta.
        let letra = mas_claro(&reposo, w, carpeta);
        assert!(es_de(letra, look::apagado()), "{letra:?}");
        let letra = mas_claro(&encima, w, carpeta);
        assert!(es_de(letra, tinta), "{letra:?}");
        // Apretada, al 16 % y encogida a `ENCOGE`: su orilla ya no se pinta (69 px × 0.015, uno por lado).
        let apretada = v.aprieta(carpeta.center(), t0 + MEDIO * 2);
        let dieciseis = sobre(tinta, FONDO_PRESION, negro);
        assert!(
            is(en(&apretada, fondo), dieciseis),
            "{:?}",
            en(&apretada, fondo)
        );
        assert!(
            is(en(&apretada, orilla), negro),
            "{:?}",
            en(&apretada, orilla)
        );

        // La abierta se queda encendida, sin el puntero encima.
        let abierta = Mira::Carpeta;
        let con_abierta = Pie {
            abierta: Some(&abierta),
            ..tocable(&fields)
        };
        let p = pinta(1400.0, con_abierta);
        assert!(is(en(&p, fondo), seis), "{:?}", en(&p, fondo));
        // Las demás, no.
        let rama = donde(&textos, "main");
        let fondo_rama = Point::new(rama.x - GAP - ICON - PIEZA_PAD / 2.0, rama.center_y());
        assert!(is(en(&p, fondo_rama), negro), "{:?}", en(&p, fondo_rama));

        // El modelo y el lado conservan su pastilla: hasta 9 px de su texto, y no más allá. Encima, al 14 %.
        let p = pinta(1400.0, tocable(&fields));
        let realce = sobre(tinta, look::realce().a, negro);
        for texto in ["Opus 5.5", "私"] {
            let r = donde(&textos, texto);
            let a_la_izquierda = |d: f32| Point::new(r.x - d, r.center_y());
            assert!(is(en(&p, a_la_izquierda(7.0)), realce), "{texto}");
            assert!(is(en(&p, a_la_izquierda(11.0)), negro), "{texto}");
            let (element, size) = solo_el_pie(1400.0, tocable(&fields));
            let mut v = Viva::de(element, size);
            let [_, _, encima] = v.llega(r.center(), t0);
            let catorce = sobre(tinta, PILL_ENCIMA, negro);
            let q = a_la_izquierda(7.0);
            assert!(is(en(&encima, q), catorce), "{texto}: {:?}", en(&encima, q));
        }
    }

    #[test]
    fn the_text_does_not_move() {
        // Las x del texto de cada pieza en 715197e, antes de que el pie se tocara (`tocable(&claude(listo()))`, medidas
        // con `en_barra`): en 1400 cabe todo; en 600 se fueron el modelo, los límites y el gasto.
        const EN_1400: [(&str, f32); 14] = [
            ("tsuba", 89.0),
            ("main", 164.0),
            ("ctx", 211.0),
            ("47 %", 293.0),
            ("Opus 5.5", 349.0),
            ("5 h", 433.0),
            ("77 %", 462.0),
            ("7 d", 509.0),
            ("57 %", 559.0),
            ("$17.54", 606.0),
            ("私", 1185.0),
            ("Personal", 1205.0),
            ("Listo", 1353.0),
            ("08:14", 1398.0),
        ];
        const EN_600: [(&str, f32); 8] = [
            ("tsuba", 89.0),
            ("main", 164.0),
            ("ctx", 211.0),
            ("47 %", 293.0),
            ("私", 385.0),
            ("Personal", 405.0),
            ("Listo", 553.0),
            ("08:14", 598.0),
        ];
        space_mono();
        let fields = claude(listo());
        for (barra, antes) in [(1400.0, &EN_1400[..]), (600.0, &EN_600[..])] {
            let textos = en_barra(barra, tocable(&fields));
            let ahora: Vec<(&str, f32)> = textos.iter().map(|(s, r)| (s.as_str(), r.x)).collect();
            assert_eq!(ahora, antes, "{barra}");
        }
    }

    #[test]
    fn sitios_match_what_is_drawn() {
        use crate::tocable::tests::{Viva, mano};

        space_mono();
        let fields = claude(listo());
        let medio = (FOOT - PANEL_GAP) / 2.0;
        let todas = [
            Mira::Carpeta,
            Mira::Rama,
            de_agentes("ctx"),
            de_agentes("modelo"),
            de_agentes("limites"),
            de_agentes("limites"),
            de_agentes("gasto"),
            Mira::Lado,
        ];
        let sin_las_de_poco_keep = [Mira::Carpeta, Mira::Rama, de_agentes("ctx"), Mira::Lado];
        for (barra, miras) in [
            (1400.0, &todas[..]),
            (900.0, &todas[..]),
            (600.0, &sin_las_de_poco_keep[..]),
        ] {
            let chrome = Chrome::new(ventana(barra), Os::Linux);
            let sitios = sitios(&chrome, &tocable(&fields));
            let de: Vec<&Mira> = sitios.iter().map(|(m, _)| m).collect();
            assert_eq!(de, miras.iter().collect::<Vec<_>>(), "{barra}");
            // Lo que da la mano a media barra, de izquierda a derecha, después de la celda de ajustes: cada pieza que
            // abre algo y, al final, el agente.
            let (element, size) = solo_el_pie(barra, tocable(&fields));
            let v = Viva::de(element, size);
            let mut tramos: Vec<(f32, f32)> = Vec::new();
            let mut antes = false;
            for x in RAIL as usize..size.width as usize {
                let p = mouse::Cursor::Available(Point::new(x as f32 + 0.5, medio));
                let ahora = mano(&v, p) == mouse::Interaction::Pointer;
                match (antes, ahora) {
                    (false, true) => tramos.push((x as f32, x as f32 + 1.0)),
                    (true, true) => tramos.last_mut().expect("abierto").1 = x as f32 + 1.0,
                    _ => {}
                }
                antes = ahora;
            }
            assert_eq!(tramos.len(), sitios.len() + 1, "{barra}: {tramos:?}");
            for ((m, r), (x0, x1)) in sitios.iter().zip(&tramos) {
                assert!((r.x - x0).abs() <= 1.0, "{barra}, {m:?}: {r:?} {x0}");
                assert!((r.x + r.w - x1).abs() <= 1.0, "{barra}, {m:?}: {r:?} {x1}");
                let centro = r.y - chrome.footer.y + r.h / 2.0;
                assert!((centro - medio).abs() <= 0.5, "{barra}, {m:?}: {r:?}");
            }
            // El texto de una pieza sin pastilla va `PIEZA_PAD` adentro de su sitio.
            let ctx = sitios
                .iter()
                .find(|(m, _)| *m == de_agentes("ctx"))
                .expect("ctx")
                .1;
            let textos = en_barra(barra, tocable(&fields));
            assert!(
                (donde(&textos, "ctx").x - PIEZA_PAD - ctx.x).abs() <= 1.0,
                "{barra}: {ctx:?}"
            );
        }
    }

    #[test]
    fn done_keeps_its_click() {
        use crate::tocable::tests::{Viva, mano};

        space_mono();
        for (evento, dice) in [
            (listo(), "Listo"),
            (trabaja(), "Trabajando"),
            (pide(), "Pide permiso"),
        ] {
            let fields = claude(evento);
            let textos = en_barra(1400.0, tocable(&fields));
            let (element, size) = solo_el_pie(1400.0, tocable(&fields));
            let mut v = Viva::de(element, size);
            let sobre = sobre_el(&textos, dice);
            assert_eq!(mano(&v, sobre), mouse::Interaction::Pointer, "{dice}");
            let mouse::Cursor::Available(p) = sobre else {
                unreachable!()
            };
            v.raton(mouse::Event::CursorMoved { position: p }, sobre);
            v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), sobre);
            v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), sobre);
            assert!(
                matches!(v.mensajes.as_slice(), [Message::FooterClick(b)] if b == "agent-panel"),
                "{dice}: {:?}",
                v.mensajes
            );
        }
    }

    /// El globo que sale en la barra de 1200 de `pie` con el puntero sobre `texto`, o sin puntero, si sale.
    fn globo<'a>(pie: impl Fn() -> Pie<'a>, texto: Option<&str>) -> Option<Rectangle> {
        // Con sitio arriba para el `tooltip`, que va en otra capa.
        let alto = 100.0;
        let puntero = texto.map_or(mouse::Cursor::Unavailable, |t| {
            let r = donde(&en_barra(1200.0, pie()), t);
            mouse::Cursor::Available(r.center() + Vector::new(0.0, alto))
        });
        let (element, size) = solo_el_pie(1200.0, pie());
        let size = Size::new(size.width, size.height + alto);
        let mut element: Element<'_, Message> =
            iced::widget::column![space().height(alto), element].into();
        let renderer = headless();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let mut messages = Vec::new();
        element.as_widget_mut().update(
            &mut tree,
            &iced::Event::Mouse(mouse::Event::CursorMoved {
                position: Point::ORIGIN,
            }),
            Layout::new(&node),
            puntero,
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(size),
        );
        let capa = element.as_widget_mut().overlay(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &Rectangle::with_size(size),
            Vector::ZERO,
        );
        capa.map(|mut capa| {
            let node = capa.as_overlay_mut().layout(&renderer, size);
            node.children()[0].bounds()
        })
    }

    #[test]
    fn the_5h_and_7d_pieces_lose_their_tooltip_only_when_they_open() {
        space_mono();
        let mut fields = claude(trabaja());
        if let Field::Meter { tip, .. } = &mut fields[2] {
            *tip = "se renueva a las 18:00".into();
        }
        // Sin mira (los de otro plugin), el globo de hoy.
        for texto in ["77 %", "57 %"] {
            assert!(globo(|| pie(&fields), Some(texto)).is_some(), "{texto}");
        }
        // Con ella, lo dice su vistazo.
        let con_mira = || Pie {
            miras: miras_de_claude(),
            ..pie(&fields)
        };
        for texto in ["77 %", "57 %"] {
            assert!(globo(con_mira, Some(texto)).is_none(), "{texto}");
        }
    }

    /// Los vistazos que manda `agentes` para el panel 100, cada uno con los campos que lo abren.
    fn vistazos(app: &mut App, de: &[(&str, &[u8])]) {
        let pane = app.pane_ref(100);
        let vistazos = de
            .iter()
            .map(|(id, campos)| tsuba_plugin::Vistazo {
                id: (*id).into(),
                campos: campos.to_vec(),
                rotulo: "Rótulo".into(),
                titulo: (*id).into(),
                sub: String::new(),
                medidor: None,
                cifras: Vec::new(),
                renglones: Vec::new(),
                pista: String::new(),
                avance: false,
            })
            .collect();
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Vistazos { pane, vistazos },
        ));
    }

    #[test]
    fn the_glance_closes_when_its_piece_goes() {
        use crate::layers::Layer;

        let mut app = con_campos(&[("agentes", &claude(trabaja()))]);
        vistazos(&mut app, &[("ctx", &[0]), ("gasto", &[4])]);
        let ctx = de_agentes("ctx");
        let _ = app.update(Message::Mirar(ctx.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx.clone())));
        // Llega un Status sin el CTX, con su vistazo aún en la lista: su pieza ya no está. Sus vistazos pueden venir
        // detrás, así que espera al mensaje siguiente, sea cual sea, y ahí se cierra.
        manda(&mut app, "agentes", vec![trabaja()]);
        assert!(app.vistazo_de("agentes", "ctx").is_some());
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx.clone())));
        let _ = app.update(Message::Clock(a_las(HORA + 1)));
        assert_eq!(app.layers.top(), None);

        // El gasto, el primero que se va al angostar la ventana.
        manda(&mut app, "agentes", claude(trabaja()));
        let gasto = de_agentes("gasto");
        let _ = app.update(Message::Mirar(gasto.clone()));
        let abierto = Some(Layer::Vistazo(gasto));
        assert_eq!(app.layers.top().cloned(), abierto);
        let angosta = |app: &mut App, w: f32| {
            let size = Size::new(w, 800.0);
            let _ = app.update(Message::Window(iced::window::Event::Resized(size)));
        };
        angosta(&mut app, 1000.0);
        assert!(hay(&textos(&app), "$17.54"));
        assert_eq!(app.layers.top().cloned(), abierto);
        angosta(&mut app, 650.0);
        assert!(!hay(&textos(&app), "$17.54"));
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn a_status_does_not_close_the_glance_before_its_glances() {
        use crate::layers::Layer;

        // Los campos de `claude`: el gasto es el 4.
        let mut app = con_campos(&[("agentes", &claude(trabaja()))]);
        let antes: &[(&str, &[u8])] = &[("ctx", &[0]), ("limites", &[2, 3]), ("gasto", &[4])];
        vistazos(&mut app, antes);
        let gasto = de_agentes("gasto");
        let _ = app.update(Message::Mirar(gasto.clone()));
        let abierto = Some(Layer::Vistazo(gasto.clone()));
        assert_eq!(app.layers.top().cloned(), abierto);
        // Se reinicia la de 5 h: llegan los campos sin ella y, en otro mensaje, los vistazos con sus índices nuevos.
        // Entre los dos el gasto apunta al campo 4, que ya no existe, pero su pieza sigue en el pie.
        let mut sin_5h = claude(trabaja());
        sin_5h.remove(2);
        manda(&mut app, "agentes", sin_5h);
        assert_eq!(
            app.layers.top().cloned(),
            abierto,
            "se cerró entre los dos mensajes"
        );
        vistazos(
            &mut app,
            &[("ctx", &[0]), ("limites", &[2]), ("gasto", &[3])],
        );
        assert_eq!(app.layers.top().cloned(), abierto);
        assert!(app.vistazo_rect(&gasto).is_some());
    }

    #[test]
    fn a_loose_tab_with_git_has_a_still_branch_and_opens_its_account() {
        use crate::lados::LadoId;
        use crate::layers::Layer;
        use crate::panel_vista::tests::en_carpeta;
        use crate::proyecto::ProyectoId;
        use crate::tabs::Tab;
        use crate::vistazo::Ir;
        use crate::vistazo::tests::{kiosko, tres_lados};

        // Una pestaña suelta en un repo que no es proyecto, con rama, en el lado «私 Personal».
        let mut app = kiosko();
        app.lados = tres_lados();
        app.tabs.push(Tab::new(102, ProyectoId::Sueltas));
        en_carpeta(&mut app, 102, "/Users/ana/notas");
        app.panes.get_mut(&102).expect("el panel").lado = Some(LadoId("personal".into()));
        app.activar(2);
        let _ = app.update(Message::Expire);
        let _ = app.update(Message::Branch {
            dir: "/Users/ana/notas".into(),
            name: Some("main".into()),
        });
        let pie = app.pie();
        assert_eq!((pie.rama, pie.rama_abre), (Some("main"), false));
        // La rama: sin sitio ni mano, y tocarla no abre nada.
        let chrome = app.chrome_del_pie();
        let miras: Vec<Mira> = sitios(&chrome, &app.pie())
            .into_iter()
            .map(|(m, _)| m)
            .collect();
        assert!(
            !miras.contains(&Mira::Rama) && miras.contains(&Mira::Lado),
            "{miras:?}"
        );
        {
            let ventana = app.window;
            let textos = textos_de(footer(&chrome, app.pie()), ventana);
            let v = crate::tocable::tests::Viva::de(footer(&chrome, app.pie()), ventana);
            assert_eq!(
                crate::tocable::tests::mano(&v, sobre_el(&textos, "main")),
                mouse::Interaction::None
            );
        }
        let _ = app.update(Message::Mirar(Mira::Rama));
        assert_eq!(app.layers.top(), None);
        // La cuenta sí abre: los otros lados van a Ajustes → Lados, y no dice dónde vive.
        let _ = app.update(Message::Mirar(Mira::Lado));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(Mira::Lado)));
        let c = app.contenido(&Mira::Lado).expect("la cuenta");
        assert_eq!((c.titulo.as_str(), c.sub.as_str()), ("私 Personal", ""));
        let destinos: Vec<_> = c
            .filas
            .iter()
            .map(|f| match &f.accion {
                Some(Message::VistazoIr(ir)) => Some(ir.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            destinos,
            [
                Some(Ir::AjustesLados),
                None,
                Some(Ir::AjustesLados),
                Some(Ir::AjustesLados),
            ]
        );
    }

    #[test]
    fn the_branch_glance_closes_when_the_focus_leaves_git() {
        use crate::layers::Layer;
        use crate::panel_vista::tests::en_carpeta;
        use crate::proyecto::ProyectoId;
        use crate::tabs::Tab;

        // kiosko-api en `main`, con su rama en el pie, y una pestaña suelta en una carpeta sin git.
        let mut app = crate::vistazo::tests::kiosko();
        app.tabs.push(Tab::new(102, ProyectoId::Sueltas));
        en_carpeta(&mut app, 102, "/Users/ana/notas");
        let _ = app.update(Message::Mirar(Mira::Rama));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(Mira::Rama)));
        assert!(app.vistazo_rect(&Mira::Rama).is_some(), "sobre su pieza");
        // El foco pasa a la suelta, y git dice que ahí no hay rama: la pieza se va, y el vistazo con ella.
        app.activar(2);
        let _ = app.update(Message::Expire);
        let _ = app.update(Message::Branch {
            dir: "/Users/ana/notas".into(),
            name: None,
        });
        assert_eq!(app.pie().rama, None);
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn a_notice_that_takes_the_piece_closes_its_glance() {
        use std::time::Duration;

        use crate::layers::Layer;

        let mut app = con_campos(&[("agentes", &claude(trabaja()))]);
        let _ = app.update(Message::Window(iced::window::Event::Resized(Size::new(
            1000.0, 800.0,
        ))));
        vistazos(&mut app, &[("gasto", &[4])]);
        let gasto = de_agentes("gasto");
        let _ = app.update(Message::Mirar(gasto.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(gasto)));
        assert!(hay(&textos(&app), "$17.54"));
        // Un aviso largo le quita lugar al «$»: con el siguiente mensaje, cualquiera, el vistazo ya no se queda arriba.
        app.inform(
            "No se pudo crear el worktree: la carpeta ya existe".into(),
            Duration::from_secs(60),
        );
        let _ = app.update(Message::Clock(a_las(HORA)));
        assert!(!hay(&textos(&app), "$17.54"));
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn the_limits_glance_sits_on_the_first_of_its_pieces() {
        use crate::layers::Layer;

        // 5 h y 7 d abren el mismo vistazo: se ancla en el 5 h, el primero, como el boceto.
        let mut app = con_campos(&[("agentes", &claude(trabaja()))]);
        vistazos(&mut app, &[("limites", &[2, 3])]);
        let limites = de_agentes("limites");
        let _ = app.update(Message::Mirar(limites.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(limites.clone())));
        let at = app.vistazo_rect(&limites).expect("con su pieza");
        let vistos = textos(&app);
        let (cinco, siete) = (donde(&vistos, "5 h"), donde(&vistos, "7 d"));
        assert!(
            (at.x - (cinco.x - PIEZA_PAD)).abs() <= 1.0,
            "{at:?} {cinco:?}"
        );
        assert!(at.x < siete.x - PIEZA_PAD - 1.0, "{at:?} {siete:?}");
    }
}
