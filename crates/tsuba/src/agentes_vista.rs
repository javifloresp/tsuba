//! Los agentes de un plan y su hilo (boceto `tablero-agentes.html`): quién trabaja en él, qué hace ahora, cuánto lleva
//! y cuántos tokens va gastando, y lo que el taisho les encarga y lo que le contestan. Es un bloque: el tablero del
//! taisho lo pone bajo el renglón de su plan y la tarjeta del plan, bajo su tarea. Lo mandan los plugins en
//! `TaishoPlan` y `PlanCard` (`agents` y `thread`); aquí van lo puro, las medidas del boceto y la vista.

use std::collections::{HashMap, HashSet};
use std::f32::consts::FRAC_PI_2;
use std::time::{Duration, Instant, UNIX_EPOCH};

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, Widget, layout, renderer};
use iced::gradient::{self, Gradient};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{Column, button, column, container, row, scrollable, space, stack};
use iced::{
    Background, Center, Color, Element, Event, Fill, Length, Padding, Radians, Rectangle, Renderer,
    Size, Theme, Vector, mouse,
};
use tsuba_plugin::{AgentKind, PlanAgent, QUIETO, ThreadMsg, Way};
use unicode_segmentation::UnicodeSegmentation;

use crate::app::{App, Message};
use crate::dossier::{ROTULO, con_halo, con_halo_fuerte, raya, rotulo};
use crate::header::{cells, cortar, text_width};
use crate::icons::girado;
use crate::idioma::t;
use crate::look::{self, LENTO, MEDIO, RAPIDO, UI_FONT, UI_SIZE, ease, fade, sale};
use crate::motion::{Tramo, paso_con};
use crate::plan_vista::{CHECK, CHECK_ICONO, GAP, NODO, VALOR, anillo, punto};
use crate::registro_vista::mezcla;
use crate::status::{clock, desde};

// Las medidas del boceto (`.agentes`, `.agente`, `.hilo`, `.msg`).

/// Lo que entra el bloque bajo su plan (`.agentes > div`, `margin-left`); después va su raya de 1 px.
const SANGRIA: f32 = 22.0;
/// Un agente (`.agente`): su alto y lo de adentro, arriba, a la derecha, abajo y a la izquierda.
const AGENTE_H: f32 = 44.0;
const AGENTE_PAD: [f32; 4] = [6.0, 16.0, 6.0, 7.0];
/// Su papel y su tarea (`.quien`), lo que hace (`.hace`) con su renglón, el renglón de cuánto lleva y sus tokens (`.va`)
/// y lo que separa los dos renglones de la izquierda (`row-gap`).
const QUIEN: f32 = 11.5;
const HACE: f32 = 11.0;
const HACE_LH: f32 = 1.35;
const VA_LH: f32 = 1.45;
const ENTRE: f32 = 3.0;
/// Lo que crece cada renglón de la izquierda para medir, con `ENTRE`, lo que `.va`, que abarca los dos (`grid-row: 1 /
/// 3`): así el papel queda a la altura de cuánto lleva.
const REPARTO: f32 = (2.0 * HACE * VA_LH - (QUIEN + ENTRE + HACE * HACE_LH)) / 2.0;
/// El hilo (`.hilo`): lo de arriba, su margen y su relleno sin la raya, y el margen de abajo; dónde va la raya y el
/// relleno de abajo.
const HILO_TOP: f32 = 14.0;
const HILO_BOTTOM: f32 = 10.0;
const HILO_RAYA: f32 = 4.0;
const HILO_PIE: f32 = 2.0;
/// Su cabeza (`.hilo-cab`, `.mas`): lo de arriba y abajo de «N mensajes», lo que la separa del primer mensaje y lo que
/// separa la flecha.
const MAS_PAD: f32 = 2.0;
const CAB_BOTTOM: f32 = 4.0;
pub(crate) const FLECHA_GAP: f32 = 6.0;
/// Un mensaje (`.msg`): lo de arriba y lo de abajo, su renglón, cuántos renglones se ven cerrado, lo que separa la hora
/// y lo que hay entre la hora y el texto (`.que`).
const MSG_PAD: f32 = 5.0;
const MSG_LH: f32 = 1.4;
const MSG_LINEAS: usize = 2;
const HORA_GAP: f32 = 8.0;
const QUE_TOP: f32 = 2.0;

// Lo que se mueve (`interaccion.html` y las transiciones del boceto).

/// El bloque de un plan y los mensajes de antes del hilo se abren y se cierran en `LENTO` con `sale`
/// (`grid-template-rows`), y su flecha gira con ellos (`.flecha`).
const ABRE: Duration = LENTO;
/// Lo que hace un agente, cuando cambia, entra fundiéndose desde `SUBE` px más abajo en `MEDIO` con `sale` (`@keyframes
/// cambia`).
const ENTRA: Duration = MEDIO;
pub(crate) const SUBE: f32 = 3.0;
/// El fondo de un renglón: tinta al `ENCIMA` bajo el mouse, en `MEDIO` con `ease`, y al `APRETADO` mientras se aprieta,
/// en `RAPIDO`; al soltarlo vuelve en `MEDIO`, como los botones del registro (`registro_vista.rs`).
const PASA: Duration = MEDIO;
const APRIETA: Duration = RAPIDO;
pub(crate) const ENCIMA: f32 = 0.06;
pub(crate) const APRETADO: f32 = 0.16;

/// Si `a` lleva `QUIETO` sin actividad nueva a la hora `ahora`. Uno que terminó nunca está quieto.
pub(crate) fn quieto(a: &PlanAgent, ahora: u64) -> bool {
    a.finished.is_none() && ahora.saturating_sub(a.last) >= QUIETO
}

/// Cuántos están quietos.
pub(crate) fn quietos(agentes: &[PlanAgent], ahora: u64) -> usize {
    agentes.iter().filter(|a| quieto(a, ahora)).count()
}

/// Cuántos no han terminado.
pub(crate) fn activos(agentes: &[PlanAgent]) -> usize {
    agentes.iter().filter(|a| a.finished.is_none()).count()
}

/// Los tokens como en el boceto: «950», «80 k», «210 k», «1.2 M».
pub(crate) fn tokens_cortos(n: u64) -> String {
    match n {
        n if n < 1_000 => n.to_string(),
        // Lo que redondea a 1000 k ya es un millón.
        n if n < 999_500 => format!("{} k", (n + 500) / 1_000),
        n => format!("{:.1} M", n as f64 / 1e6),
    }
}

/// Lo que dice ahora: `stalled` si está quieto y lo trae; si no, `doing`.
pub(crate) fn hace(a: &PlanAgent, ahora: u64) -> &str {
    if quieto(a, ahora) && !a.stalled.is_empty() {
        &a.stalled
    } else {
        &a.doing
    }
}

/// La llave con que se mueve algo de `de`, por su `id`: el bloque de un plan en un tablero (`de` es la llave del
/// tablero) o en su tarjeta (`agentes`), los mensajes de antes de un hilo (`hilo`) y el renglón de un agente (`de` es
/// su plan).
pub(crate) fn llave(de: &str, id: &str) -> String {
    format!("{de}\n{id}")
}

/// Lo que se mueve de los agentes y de su hilo, con el instante en que empezó: cuánto se ve cada bloque y cada hilo que
/// se abre o se cierra, lo que hace cada agente desde que cambió y el fondo de los renglones bajo el mouse. Lo guarda la
/// app (`App::agentes_mov`) y la vista lo lee con el instante del cuadro.
#[derive(Default)]
pub(crate) struct AgentesMov {
    /// Cuánto se ve cada bloque y cada hilo, de 0 a 1, por su llave (`llave`), desde que se abrió o se cerró.
    abre: HashMap<String, Tramo>,
    /// Cuándo cambió lo que hace cada agente, por su id, y a qué: entra desde ahí. Se guarda mientras el agente se vea,
    /// para que lo mismo, llegado por otra tarjeta, no vuelva a entrar.
    cambios: HashMap<String, (Instant, String)>,
    /// El renglón bajo el mouse, por su llave.
    encima: Option<String>,
    /// El que se está apretando.
    apretado: Option<String>,
    /// Lo encendido y lo apretado de cada renglón que no está en reposo, de 0 a 1.
    fondos: HashMap<String, Fondo>,
}

/// Lo encendido (`ease`) y lo apretado (`sale`) de un renglón.
#[derive(Clone, Copy)]
struct Fondo {
    encima: Tramo,
    apretado: Tramo,
}

impl Default for Fondo {
    fn default() -> Fondo {
        Fondo {
            encima: Tramo::new(0.0).con(ease),
            apretado: Tramo::new(0.0),
        }
    }
}

impl AgentesMov {
    /// Lo que se ve, de 0 a 1, de lo que se abre con `llave`, que ahora está `abierto`. Si se abrió o se cerró por
    /// fuera (`App::revisar_agentes`, que olvida lo de un plan que se fue), ya está en su lugar.
    pub(crate) fn abierto(&self, llave: &str, abierto: bool, now: Instant) -> f32 {
        let destino = f32::from(u8::from(abierto));
        match self.abre.get(llave) {
            Some(t) if t.destino() == destino => t.at(now),
            _ => destino,
        }
    }

    /// Lo de `llave` pasa de `antes` a `ahora` (abierto o cerrado): va desde donde se ve en `now`, en `ABRE`, o de golpe
    /// si no se mueve nada (`reducir`).
    pub(crate) fn abrir(
        &mut self,
        llave: String,
        antes: bool,
        ahora: bool,
        now: Instant,
        reducir: bool,
    ) {
        let mut t = Tramo::new(self.abierto(&llave, antes, now));
        t.ir(f32::from(u8::from(ahora)), dura(ABRE, reducir), now);
        self.abre.insert(llave, t);
    }

    /// El agente `agente` pasó a hacer `doing`: entra en `now`. Si ya entraba eso mismo (llegó por el tablero y por la
    /// tarjeta), no vuelve a empezar.
    pub(crate) fn cambio(&mut self, agente: &str, doing: &str, now: Instant) {
        if self.cambios.get(agente).is_some_and(|(_, d)| d == doing) {
            return;
        }
        self.cambios
            .insert(agente.to_owned(), (now, doing.to_owned()));
    }

    /// Cuánto ha entrado lo que hace `agente`, de 0 a 1: 1 si no ha cambiado.
    pub(crate) fn entra(&self, agente: &str, now: Instant) -> f32 {
        self.cambios.get(agente).map_or(1.0, |(desde, _)| {
            paso_con(
                now.saturating_duration_since(*desde),
                Duration::ZERO,
                ENTRA,
                sale,
            )
        })
    }

    /// Cuánto tiempo de `ENTRA` lleva lo que hace `agente` desde que cambió, de 0 a 1, sin curva: 1 si no ha cambiado.
    pub(crate) fn pasado(&self, agente: &str, now: Instant) -> f32 {
        self.cambios.get(agente).map_or(1.0, |(desde, _)| {
            paso_con(
                now.saturating_duration_since(*desde),
                Duration::ZERO,
                ENTRA,
                |t| t,
            )
        })
    }

    /// Si el renglón `llave` es el que la app tiene bajo el mouse.
    pub(crate) fn es_el_de_encima(&self, llave: &str) -> bool {
        self.encima.as_deref() == Some(llave)
    }

    /// El mouse entró al renglón `llave` (`si`) o salió de él. Salir de uno que ya no era el de encima no apaga al que sí.
    pub(crate) fn encima(&mut self, llave: String, si: bool, now: Instant, reducir: bool) {
        if si {
            if let Some(antes) = self.encima.take().filter(|antes| *antes != llave) {
                self.fondo_de(antes)
                    .encima
                    .ir(0.0, dura(PASA, reducir), now);
            }
            self.fondo_de(llave.clone())
                .encima
                .ir(1.0, dura(PASA, reducir), now);
            self.encima = Some(llave);
        } else if self.encima.as_ref() == Some(&llave) {
            self.encima = None;
            self.fondo_de(llave)
                .encima
                .ir(0.0, dura(PASA, reducir), now);
        }
        self.olvidar_quietos(now);
    }

    /// Se aprieta el renglón `llave`.
    pub(crate) fn apretar(&mut self, llave: String, now: Instant, reducir: bool) {
        self.soltar(now, reducir);
        self.fondo_de(llave.clone())
            .apretado
            .ir(1.0, dura(APRIETA, reducir), now);
        self.apretado = Some(llave);
    }

    /// Se soltó el botón del mouse, donde sea: el apretado vuelve.
    pub(crate) fn soltar(&mut self, now: Instant, reducir: bool) {
        if let Some(llave) = self.apretado.take() {
            self.fondo_de(llave)
                .apretado
                .ir(0.0, dura(PASA, reducir), now);
        }
    }

    /// El alfa de la tinta en el fondo del renglón `llave`: de nada a `ENCIMA` con el mouse encima, y hacia `APRETADO`
    /// mientras se aprieta.
    pub(crate) fn fondo(&self, llave: &str, now: Instant) -> f32 {
        let encima = ENCIMA * self.encendido(llave, now);
        encima + (APRETADO - encima) * self.hundido(llave, now)
    }

    /// Cuánto tiene el mouse encima el renglón `llave`, de 0 a 1 (con `ease`): así cambia de color un mensaje.
    pub(crate) fn encendido(&self, llave: &str, now: Instant) -> f32 {
        self.fondos.get(llave).map_or(0.0, |f| f.encima.at(now))
    }

    /// Cuánto está apretado el renglón `llave`, de 0 a 1.
    pub(crate) fn hundido(&self, llave: &str, now: Instant) -> f32 {
        self.fondos.get(llave).map_or(0.0, |f| f.apretado.at(now))
    }

    /// Olvida lo abierto que no está en `llaves` y lo que hacían los agentes que no están en `agentes`: lo de planes y
    /// agentes que ya no se ven (`App::revisar_agentes`).
    pub(crate) fn podar(&mut self, llaves: &HashSet<String>, agentes: &HashSet<&str>) {
        self.abre.retain(|llave, _| llaves.contains(llave));
        self.cambios.retain(|id, _| agentes.contains(id.as_str()));
    }

    /// Si algo se mueve en `now`: mientras tanto se piden cuadros.
    pub(crate) fn moving(&self, now: Instant) -> bool {
        self.abre.values().any(|t| t.moving(now))
            || self
                .cambios
                .values()
                .any(|(desde, _)| now.saturating_duration_since(*desde) < ENTRA)
            || self
                .fondos
                .values()
                .any(|f| f.encima.moving(now) || f.apretado.moving(now))
    }

    fn fondo_de(&mut self, llave: String) -> &mut Fondo {
        self.fondos.entry(llave).or_default()
    }

    /// Los renglones apagados y quietos no se guardan.
    fn olvidar_quietos(&mut self, now: Instant) {
        self.fondos.retain(|_, f| {
            f.encima.destino() > 0.0
                || f.apretado.destino() > 0.0
                || f.encima.moving(now)
                || f.apretado.moving(now)
        });
    }
}

/// El alfa del punto de un agente que trabaja mientras entra lo que hace, con `pasado` el tiempo de `ENTRA` que lleva (de
/// 0 a 1, sin curva): baja parejo a 0.35 a la mitad y vuelve, una sola vez (el `late` del boceto, que ahí late sin parar;
/// aquí solo cuando cambia, Ruling).
pub(crate) fn latido(pasado: f32) -> f32 {
    1.0 - 0.65 * (std::f32::consts::PI * pasado).sin()
}

/// `d`, o nada si no se mueve nada.
fn dura(d: Duration, reducir: bool) -> Duration {
    if reducir { Duration::ZERO } else { d }
}

/// Lo abierto del bloque de un plan: cuánto se ven los mensajes de antes del hilo (de 0 a 1, mientras se abren o se
/// cierran), los mensajes que se leen enteros y el subagente con su detalle.
pub(crate) struct Abierto<'a> {
    pub hilo: f32,
    pub mensajes: &'a HashSet<String>,
    pub sub: Option<&'a str>,
}

/// Lo que mide el bloque, `ancho` px de ancho; `advance` es el de `UI_SIZE`. Sin agentes ni mensajes, nada.
pub(crate) fn alto_del_bloque(
    agentes: &[PlanAgent],
    hilo: &[ThreadMsg],
    abierto: &Abierto,
    ancho: f32,
    advance: f32,
) -> f32 {
    let fila = ancho - SANGRIA - 1.0;
    let mut alto = 0.0;
    for a in agentes {
        alto += AGENTE_H;
        if con_detalle(a, abierto) {
            alto += alto_del_detalle(a, fila, advance);
        }
    }
    if !hilo.is_empty() {
        alto += alto_del_hilo(hilo, abierto, fila, advance);
    }
    alto
}

/// El bloque de los agentes del plan `plan` y su hilo, `ancho` px de ancho: su sangría y su raya, y a su derecha, sobre
/// un fundido al fondo de la placa (por el grabado), los agentes y el hilo.
pub(crate) fn bloque<'a>(
    plan: &str,
    agentes: &'a [PlanAgent],
    hilo: &'a [ThreadMsg],
    abierto: &Abierto,
    ancho: f32,
    app: &App,
) -> Element<'a, Message> {
    let (advance, lang) = (app.ui_advance, app.lang);
    if agentes.is_empty() && hilo.is_empty() {
        return space().width(ancho).into();
    }
    let fila = ancho - SANGRIA - 1.0;
    let mut c: Column<'a, Message> = column![];
    for a in agentes {
        c = c.push(agente(plan, a, fila, app));
        if con_detalle(a, abierto) {
            c = c.push(detalle(a, fila, advance, lang));
        }
    }
    if !hilo.is_empty() {
        c = c.push(el_hilo(plan, hilo, abierto, fila, app));
    }
    let fundido = container(c).width(Fill).style(|_| {
        // `linear-gradient(to right, transparent 40%, alzado al 80 % 75%)`.
        let alzado = look::alzado();
        let hacia = gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_2))
            .add_stop(0.4, fade(alzado, 0.0))
            .add_stop(0.75, fade(alzado, 0.8));
        container::Style {
            background: Some(Background::Gradient(Gradient::Linear(hacia))),
            ..container::Style::default()
        }
    });
    // La raya, encima: mide lo que el bloque.
    stack![
        row![space().width(SANGRIA + 1.0), fundido].width(ancho),
        row![space().width(SANGRIA), raya(1.0, Fill, look::linea_suave())],
    ]
    .into()
}

/// Los agentes de `ahora` que ya estaban en `antes` haciendo otra cosa. Uno nuevo no: no se sabe qué hacía.
pub(crate) fn cambiaron(antes: &[&PlanAgent], ahora: &[&PlanAgent]) -> Vec<(String, String)> {
    ahora
        .iter()
        .filter(|a| antes.iter().any(|b| b.id == a.id && b.doing != a.doing))
        .map(|a| (a.id.clone(), a.doing.clone()))
        .collect()
}

/// `bloque`, del que se ve `t` de su alto `alto` mientras se abre o se cierra: cortado abajo, como el `overflow:
/// hidden` del boceto. Entero, tal cual.
pub(crate) fn a_medias<'a>(
    bloque: impl Into<Element<'a, Message>>,
    alto: f32,
    t: f32,
) -> Element<'a, Message> {
    if t >= 1.0 {
        return bloque.into();
    }
    // Un `scrollable` sin barra: deja al bloque medir lo suyo y lo corta en su alto. Mientras se mueve, nadie lo desplaza.
    scrollable(bloque)
        .direction(Direction::Vertical(Scrollbar::hidden()))
        .width(Fill)
        .height(alto * t)
        .into()
}

/// La flecha de lo que se abre (`.flecha`): `›` cerrado y hacia abajo abierto, girando con `t`, lo que se ve.
pub(crate) fn flecha<'a>(t: f32) -> Element<'a, Message> {
    girado(
        "caret-down",
        CHECK_ICONO,
        look::apagado(),
        (t - 1.0) * FRAC_PI_2,
    )
}

impl App {
    /// Si algo de los agentes se mueve: mientras tanto se piden cuadros.
    pub(crate) fn agentes_moving(&self) -> bool {
        self.agentes_mov.moving(self.now)
    }

    /// Lo abierto del bloque del plan `plan`.
    pub(crate) fn abierto(&self, plan: &str) -> Abierto<'_> {
        let hilo = self.hilos_abiertos.contains(plan);
        Abierto {
            hilo: self
                .agentes_mov
                .abierto(&llave("hilo", plan), hilo, self.now),
            mensajes: &self.mensajes_abiertos,
            sub: self
                .sub_abierto
                .as_ref()
                .filter(|(p, _)| p == plan)
                .map(|(_, a)| a.as_str()),
        }
    }

    /// Abre o cierra el hilo entero del plan `plan`.
    pub(crate) fn abrir_hilo(&mut self, plan: String) {
        let llave = llave("hilo", &plan);
        let antes = self.hilos_abiertos.remove(&plan);
        if !antes {
            self.hilos_abiertos.insert(plan);
        }
        let (now, reducir) = (self.now, self.reducir);
        self.agentes_mov.abrir(llave, antes, !antes, now, reducir);
    }

    /// Cambió lo que hacen los agentes de `cambios`, con lo que hacen ahora (`cambiaron`): entra lo nuevo, salvo que
    /// nada se mueva.
    pub(crate) fn notar_cambios(&mut self, cambios: Vec<(String, String)>) {
        if self.reducir {
            return;
        }
        for (id, doing) in cambios {
            self.agentes_mov.cambio(&id, &doing, self.now);
        }
    }

    /// Muestra entero el mensaje `id`, o lo vuelve a cerrar.
    pub(crate) fn abrir_mensaje(&mut self, id: String) {
        if !self.mensajes_abiertos.remove(&id) {
            self.mensajes_abiertos.insert(id);
        }
    }

    /// Abre el detalle del subagente `agente` del plan `plan`, y cierra el que estuviera abierto; si era ese, lo cierra.
    pub(crate) fn ver_subagente(&mut self, plan: String, agente: String) {
        let este = Some((plan, agente));
        self.sub_abierto = if self.sub_abierto == este { None } else { este };
    }
}

/// `s` para pintarlo: los controles (`\n`, `\t`) son espacios y los de formato bidi y los separadores de renglón y de
/// párrafo no están.
fn limpio(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{2028}' | '\u{2029}')
        })
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// `texto`, limpio, en renglones de `room` px, partido entre palabras; una palabra que no cabe sola se parte entre
/// clusters.
fn renglones(texto: &str, advance: f32, room: f32) -> Vec<String> {
    let cabe = |celdas: usize| text_width(celdas, advance) <= room;
    let mut r: Vec<String> = Vec::new();
    for palabra in limpio(texto).split_whitespace() {
        if let Some(ultimo) = r.last_mut()
            && cabe(cells(ultimo) + 1 + cells(palabra))
        {
            ultimo.push(' ');
            ultimo.push_str(palabra);
            continue;
        }
        let mut pedazo = String::new();
        for g in palabra.graphemes(true) {
            if !pedazo.is_empty() && !cabe(cells(&pedazo) + cells(g)) {
                r.push(std::mem::take(&mut pedazo));
            }
            pedazo.push_str(g);
        }
        r.push(pedazo);
    }
    r
}

/// Los renglones de un mensaje de `room` px: cerrado, los primeros `MSG_LINEAS` y, si hay más, el último con «…».
fn lo_que_se_lee(m: &ThreadMsg, abierto: bool, advance: f32, room: f32) -> Vec<String> {
    let mut r = renglones(&m.text, advance, room);
    if !abierto && r.len() > MSG_LINEAS {
        r.truncate(MSG_LINEAS);
        let ultimo = &mut r[MSG_LINEAS - 1];
        *ultimo = cortar(&format!("{ultimo}…"), advance, room);
    }
    r
}

/// El renglón de un mensaje y del detalle de un subagente.
fn renglon() -> f32 {
    VALOR * MSG_LH
}

/// Un texto de una línea de `size` con renglón de `alto`, sobre su halo.
fn letra<'a>(s: String, size: f32, alto: f32, color: Color) -> Element<'a, Message> {
    con_halo(s, UI_FONT, size, alto, color, look::alzado())
}

/// Un botón sin caja: solo lo de adentro.
fn sin_caja<'a>(dentro: impl Into<Element<'a, Message>>) -> button::Button<'a, Message> {
    button(dentro)
        .padding(0)
        .style(|_, _| button::Style::default())
}

/// Un agente: su punto, su papel y su tarea, lo que hace y, a la derecha, cuánto lleva y sus tokens. El que terminó,
/// en verde y apagado; el quieto, con el anillo ámbar y cuánto lleva quieto. Un clic en una sesión lleva a su pestaña;
/// en un subagente, abre su detalle. Lo que hace, recién cambiado, entra desde abajo; si el clic hace algo, el fondo se
/// enciende con el mouse encima y más al apretarlo.
fn agente<'a>(plan: &str, a: &PlanAgent, fila: f32, app: &App) -> Element<'a, Message> {
    let (hora, advance, lang, now) = (app.hora, app.ui_advance, app.lang, app.now);
    let ahora = hora.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let quieto = quieto(a, ahora);
    let tiempo = match a.finished {
        Some(fin) => desde(a.started, UNIX_EPOCH + Duration::from_secs(fin), lang),
        None if quieto => t(lang, "t-quieto").replace("{t}", &desde(a.last, hora, lang)),
        None => desde(a.started, hora, lang),
    };
    let tokens = a
        .tokens
        .map(|n| t(lang, "n-tok").replace("{n}", &tokens_cortos(n)));
    let va: Vec<String> = std::iter::once(tiempo).chain(tokens).collect();
    let (chico, mediano) = (advance * HACE / UI_SIZE, advance * QUIEN / UI_SIZE);
    let va_w = va
        .iter()
        .map(|s| text_width(cells(s), chico))
        .fold(0.0, f32::max);
    let [arriba, derecha, abajo, izquierda] = AGENTE_PAD;
    let room = fila - izquierda - derecha - CHECK - 2.0 * GAP - va_w;
    // «construye · T4»: el espacio de en medio es el de la letra.
    let espacio = text_width(1, mediano);
    let tarea = a.task.map(|n| format!("· T{n}"));
    let tarea_w = tarea
        .as_ref()
        .map_or(0.0, |s| espacio + text_width(cells(s), mediano));
    let papel = cortar(&limpio(&a.role), mediano, room - tarea_w);
    let quien = row![letra(papel, QUIEN, QUIEN, look::suave())]
        .push(tarea.map(|s| letra(s, QUIEN, QUIEN, look::apagado())))
        .spacing(espacio);
    let (marca, color) = if a.finished.is_some() {
        (punto(NODO, look::verde()), look::apagado())
    } else if quieto {
        (anillo(NODO, look::ambar()), look::tinta())
    } else {
        let latido = latido(app.agentes_mov.pasado(&a.id, now));
        (punto(NODO, fade(look::oxido(), latido)), look::tinta())
    };
    let haciendo = cortar(&limpio(hace(a, ahora)), chico, room);
    let entra = app.agentes_mov.entra(&a.id, now);
    let haciendo = Corrido {
        content: con_halo(
            haciendo,
            UI_FONT,
            HACE,
            HACE * HACE_LH,
            fade(color, entra),
            fade(look::alzado(), entra),
        ),
        dy: SUBE * (1.0 - entra),
    };
    let izquierda_col = column![
        // El papel arriba de su renglón y el punto en medio (`.pt { align-self: center }`).
        row![
            container(marca).width(CHECK).height(Fill).align_y(Center),
            quien
        ]
        .spacing(GAP)
        .height(QUIEN + REPARTO),
        row![space().width(CHECK), Element::new(haciendo)]
            .spacing(GAP)
            .height(HACE * HACE_LH + REPARTO),
    ]
    .spacing(ENTRE)
    .width(Fill);
    let va = column(va.into_iter().map(|s| {
        con_halo_fuerte(
            s,
            UI_FONT,
            HACE,
            HACE * VA_LH,
            look::apagado(),
            look::alzado(),
        )
    }))
    .align_x(iced::Alignment::End);
    let clic = match a.kind {
        AgentKind::Session => a.pane.clone().map(Message::IrAlAgente),
        AgentKind::Subagent => Some(Message::VerSubagente(plan.to_owned(), a.id.clone())),
    };
    let llave = llave(plan, &a.id);
    let alfa = app.agentes_mov.fondo(&llave, now);
    let boton = button(
        row![izquierda_col, va]
            .spacing(GAP)
            .align_y(Center)
            .height(Fill),
    )
    .padding(Padding {
        top: arriba,
        right: derecha,
        bottom: abajo,
        left: izquierda,
    })
    .width(Fill)
    .height(AGENTE_H)
    .style(move |_, _| fondo_al(alfa));
    match clic {
        Some(clic) => con_mouse(boton.on_press(clic), llave, app),
        None => boton.into(),
    }
}

/// `boton`, que avisa a la app cuando el mouse entra, sale y lo aprieta (`Renglon`), con la llave `llave`.
pub(crate) fn con_mouse<'a>(
    boton: impl Into<Element<'a, Message>>,
    llave: String,
    app: &App,
) -> Element<'a, Message> {
    Element::new(Renglon {
        encima: app.agentes_mov.es_el_de_encima(&llave),
        llave,
        boton: boton.into(),
    })
}

/// El fondo de un botón: tinta al `alfa`, o ninguno.
pub(crate) fn fondo_al(alfa: f32) -> button::Style {
    button::Style {
        background: (alfa > 0.0).then(|| Background::Color(fade(look::tinta(), alfa))),
        ..button::Style::default()
    }
}

/// Si bajo `a` va su detalle: es un subagente y es el abierto.
fn con_detalle(a: &PlanAgent, abierto: &Abierto) -> bool {
    a.kind == AgentKind::Subagent && abierto.sub == Some(a.id.as_str())
}

/// Si `texto` no dice nada en pantalla: está vacío, o es de blancos y controles.
fn en_blanco(texto: &str) -> bool {
    limpio(texto).trim().is_empty()
}

/// Las partes del detalle de un subagente, con su rótulo: su encargo, si lo trae, y su informe, en blanco si aún no lo
/// entrega.
fn secciones(a: &PlanAgent) -> Vec<(&'static str, &str)> {
    let encargo = (!en_blanco(&a.brief)).then_some(("encargo", a.brief.as_str()));
    encargo
        .into_iter()
        .chain([("informe", a.report.as_str())])
        .collect()
}

/// Lo que le queda al texto del detalle, alineado con el papel de su agente.
fn room_del_detalle(fila: f32) -> f32 {
    fila - AGENTE_PAD[3] - CHECK - GAP - AGENTE_PAD[1]
}

/// Lo que mide el detalle de `a`. Que aún no entrega su informe va en un renglón, en cualquier idioma.
fn alto_del_detalle(a: &PlanAgent, fila: f32, advance: f32) -> f32 {
    let advance = advance * VALOR / UI_SIZE;
    let room = room_del_detalle(fila);
    let secciones = secciones(a);
    let partes: f32 = secciones
        .iter()
        .map(|(_, texto)| {
            let lineas = renglones(texto, advance, room).len().max(1);
            ROTULO + CAB_BOTTOM + lineas as f32 * renglon()
        })
        .sum();
    partes + GAP * (secciones.len() - 1) as f32 + AGENTE_PAD[2]
}

/// El detalle de un subagente, bajo su renglón: «ENCARGO» y su encargo, «INFORME» y su informe.
fn detalle<'a>(a: &PlanAgent, fila: f32, advance: f32, lang: &str) -> Element<'a, Message> {
    let chico = advance * VALOR / UI_SIZE;
    let room = room_del_detalle(fila);
    let partes = secciones(a).into_iter().map(|(clave, texto)| {
        let lineas = if en_blanco(texto) {
            let falta = cortar(t(lang, "sin-informe"), chico, room);
            vec![letra(falta, VALOR, renglon(), look::apagado())]
        } else {
            renglones(texto, chico, room)
                .into_iter()
                .map(|l| letra(l, VALOR, renglon(), look::suave()))
                .collect()
        };
        column![
            container(rotulo(t(lang, clave).to_owned(), 1.0))
                .padding(Padding::ZERO.bottom(CAB_BOTTOM))
        ]
        .extend(lineas)
        .into()
    });
    column(partes)
        .spacing(GAP)
        .padding(
            Padding::ZERO
                .left(AGENTE_PAD[3] + CHECK + GAP)
                .right(AGENTE_PAD[1])
                .bottom(AGENTE_PAD[2]),
        )
        .into()
}

/// Lo que le queda a un mensaje del hilo.
fn room_del_hilo(fila: f32) -> f32 {
    fila - AGENTE_PAD[3] - AGENTE_PAD[1]
}

/// Los mensajes de antes, que abre «N mensajes», y el último, que siempre se ve.
fn partes(hilo: &[ThreadMsg]) -> (&[ThreadMsg], &[ThreadMsg]) {
    hilo.split_at(hilo.len().saturating_sub(1))
}

/// Lo que miden `mensajes` en renglones de `room` px; `advance` es el de `VALOR`.
fn alto_de(mensajes: &[ThreadMsg], abierto: &Abierto, advance: f32, room: f32) -> f32 {
    mensajes
        .iter()
        .map(|m| {
            let lineas = lo_que_se_lee(m, abierto.mensajes.contains(&m.id), advance, room);
            alto_del_mensaje(lineas.len())
        })
        .sum()
}

/// Lo que mide el hilo, con al menos un mensaje: los de antes, lo que se vean.
fn alto_del_hilo(hilo: &[ThreadMsg], abierto: &Abierto, fila: f32, advance: f32) -> f32 {
    let advance = advance * VALOR / UI_SIZE;
    let room = room_del_hilo(fila);
    let (antes, ultimo) = partes(hilo);
    let mensajes = alto_de(antes, abierto, advance, room) * abierto.hilo
        + alto_de(ultimo, abierto, advance, room);
    HILO_TOP + 1.0 + VALOR + 2.0 * MAS_PAD + CAB_BOTTOM + mensajes + HILO_PIE + HILO_BOTTOM
}

fn alto_del_mensaje(lineas: usize) -> f32 {
    2.0 * MSG_PAD + renglon() + QUE_TOP + lineas as f32 * renglon()
}

/// El hilo: su raya, «EL HILO» y, si son varios, «N mensajes ›», que abre los de antes y gira su flecha mientras se
/// abren; luego los mensajes.
fn el_hilo<'a>(
    plan: &str,
    hilo: &[ThreadMsg],
    abierto: &Abierto,
    fila: f32,
    app: &App,
) -> Element<'a, Message> {
    let (advance, lang, now) = (app.ui_advance, app.lang, app.now);
    let chico = advance * VALOR / UI_SIZE;
    let room = room_del_hilo(fila);
    // «N mensajes» va a hueso con el mouse encima (`.mas:hover`) y su fondo se enciende al apretarlo.
    let mas = (hilo.len() > 1).then(|| {
        let n = t(lang, "n-mensajes").replace("{n}", &hilo.len().to_string());
        let llave = llave("mas", plan);
        let (encendido, alfa) = (
            app.agentes_mov.encendido(&llave, now),
            APRETADO * app.agentes_mov.hundido(&llave, now),
        );
        let color = mezcla(look::suave(), look::tinta(), encendido);
        let boton = sin_caja(
            row![
                con_halo_fuerte(n, UI_FONT, VALOR, VALOR, color, look::alzado()),
                flecha(abierto.hilo),
            ]
            .spacing(FLECHA_GAP)
            .align_y(Center),
        )
        .padding([MAS_PAD, 0.0])
        .on_press(Message::AbrirHilo(plan.to_owned()))
        .style(move |_, _| fondo_al(alfa));
        con_mouse(boton, llave, app)
    });
    let cabeza = row![container(rotulo(t(lang, "el-hilo").to_owned(), 1.0)).width(Fill)]
        .push(mas)
        .align_y(Center)
        .height(VALOR + 2.0 * MAS_PAD);
    let mensajes = |de: &[ThreadMsg]| {
        let de: Vec<Element<'a, Message>> = de
            .iter()
            .map(|m| {
                let lineas = lo_que_se_lee(m, abierto.mensajes.contains(&m.id), chico, room);
                mensaje(m, lineas, abierto.mensajes.contains(&m.id), room, app)
            })
            .collect();
        column(de)
    };
    let (antes, ultimo) = partes(hilo);
    let antes = (abierto.hilo > 0.0).then(|| {
        let alto = alto_de(antes, abierto, chico, room);
        a_medias(mensajes(antes), alto, abierto.hilo)
    });
    column![
        raya(Fill, 1.0, look::linea_suave()),
        container(cabeza).padding(Padding::ZERO.top(HILO_TOP - HILO_RAYA).bottom(CAB_BOTTOM)),
    ]
    .push(antes)
    .push(mensajes(ultimo))
    .padding(Padding {
        top: HILO_RAYA,
        right: AGENTE_PAD[1],
        bottom: HILO_PIE + HILO_BOTTOM,
        left: AGENTE_PAD[3],
    })
    .into()
}

/// Un mensaje: su hora, hacia dónde va y de quién, y debajo sus `lineas`, en tinta si está abierto o con el mouse
/// encima (`.msg:hover .que`). Un clic lo abre o lo cierra; al apretarlo, su fondo se enciende.
fn mensaje<'a>(
    m: &ThreadMsg,
    lineas: Vec<String>,
    abierto: bool,
    room: f32,
    app: &App,
) -> Element<'a, Message> {
    let advance = app.ui_advance * VALOR / UI_SIZE;
    let llave = llave("mensaje", &m.id);
    let (encendido, alfa) = (
        app.agentes_mov.encendido(&llave, app.now),
        APRETADO * app.agentes_mov.hundido(&llave, app.now),
    );
    let hora = clock(UNIX_EPOCH + Duration::from_secs(m.at));
    let flecha = match m.way {
        Way::ToAgent => "→",
        Way::FromAgent => "←",
    };
    let espacio = text_width(1, advance);
    let antes = text_width(cells(&hora), advance) + HORA_GAP + text_width(cells(flecha), advance);
    let quien = cortar(&limpio(&m.who), advance, room - antes - espacio);
    let de = row![
        letra(hora, VALOR, renglon(), look::apagado()),
        row![
            letra(flecha.into(), VALOR, renglon(), look::tenue()),
            letra(quien, VALOR, renglon(), look::tinta()),
        ]
        .spacing(espacio),
    ]
    .spacing(HORA_GAP);
    let color = if abierto {
        look::tinta()
    } else {
        mezcla(look::suave(), look::tinta(), encendido)
    };
    let que = column(
        lineas
            .into_iter()
            .map(|l| letra(l, VALOR, renglon(), color)),
    )
    .padding(Padding::ZERO.top(QUE_TOP));
    let boton = sin_caja(column![de, que])
        .padding([MSG_PAD, 0.0])
        .width(Fill)
        .on_press(Message::AbrirMensaje(m.id.clone()))
        .style(move |_, _| fondo_al(alfa));
    con_mouse(boton, llave, app)
}

/// Lo que hace un agente, `dy` px más abajo al dibujarlo, sin cambiar su lugar (`transform: translateY` del boceto):
/// así entra desde abajo sin mover lo demás del renglón.
struct Corrido<'a> {
    content: Element<'a, Message>,
    dy: f32,
}

impl Widget<Message, Theme, Renderer> for Corrido<'_> {
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        renderer.with_translation(Vector::new(0.0, self.dy), |r| {
            self.content
                .as_widget()
                .draw(tree, r, theme, style, layout, cursor, viewport);
        });
    }
}

/// Un renglón que hace algo con un clic (un plan que abre su bloque, un agente, un mensaje, «N mensajes»): le dice a
/// la app si el mouse está encima (`EncimaDeRenglon`) cuando no es lo que ella cree (`encima`), y cuándo lo aprietan
/// (`ApretarRenglon`), sin quitarle el clic a su botón. Un `mouse_area` no sirve: no ve lo que el botón ya capturó, y
/// su salida no dice de cuál sale, así que al subir de un renglón al de arriba la salida del de abajo apagaría al nuevo.
struct Renglon<'a> {
    boton: Element<'a, Message>,
    llave: String,
    encima: bool,
}

impl Widget<Message, Theme, Renderer> for Renglon<'_> {
    fn tag(&self) -> tree::Tag {
        self.boton.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.boton.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.boton.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.boton.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.boton.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.boton.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.boton
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let Event::Mouse(ev) = event else {
            self.boton.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
            return;
        };
        let sobre = cursor.is_over(layout.bounds());
        if sobre
            && !shell.is_event_captured()
            && matches!(ev, mouse::Event::ButtonPressed(mouse::Button::Left))
        {
            shell.publish(Message::ApretarRenglon(self.llave.clone()));
        }
        self.boton.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        if sobre != self.encima {
            shell.publish(Message::EncimaDeRenglon(self.llave.clone(), sobre));
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.boton
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.boton
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use iced::advanced::layout::Limits;
    use iced::advanced::widget::Tree;
    use iced::advanced::{Layout, Shell, clipboard};
    use iced::{Color, Point, Rectangle, Size, mouse};
    use std::f32::consts::FRAC_PI_4;
    use std::time::Instant;
    use tsuba_plugin::{AgentKind, PlanAgent, ThreadMsg, Way};

    use super::*;
    use crate::header::tests::{headless, px, render};
    use crate::panel_proyecto::tests::{donde, entintado, hay, textos_de};
    use crate::plan_vista::tests::{AHORA, VENTANA, mesa};
    use crate::status::clock;

    /// El tablero del taisho por dentro, sin su borde: el ancho que le toca al bloque bajo un plan.
    const ANCHO: f32 = 398.0;
    const LIENZO: Size = Size::new(ANCHO, 4000.0);
    const PLAN: &str = "2026-12-12-qr";

    fn app() -> App {
        mesa(1, VENTANA)
    }

    /// El constructor de la tarea 4 del boceto: lleva 12 min, hizo algo hace 30 s y gastó 210 000 tokens.
    fn agente() -> PlanAgent {
        PlanAgent {
            id: "a1".into(),
            kind: AgentKind::Subagent,
            role: "construye".into(),
            task: Some(4),
            doing: "corre cargo test --workspace".into(),
            started: AHORA - 12 * 60,
            last: AHORA - 30,
            tokens: Some(210_000),
            ..PlanAgent::default()
        }
    }

    /// `n` mensajes del hilo, uno por minuto, el último hace un minuto: van y vienen.
    fn mensajes(n: u64) -> Vec<ThreadMsg> {
        (1..=n)
            .map(|i| ThreadMsg {
                id: format!("s1:{i}"),
                at: AHORA - (n + 1 - i) * 60,
                way: if i % 2 == 1 {
                    Way::ToAgent
                } else {
                    Way::FromAgent
                },
                who: "construye".into(),
                text: format!("Mensaje {i}: haz la tarea {i}."),
            })
            .collect()
    }

    fn el_bloque<'a>(
        app: &'a App,
        agentes: &'a [PlanAgent],
        hilo: &'a [ThreadMsg],
    ) -> Element<'a, Message> {
        bloque(PLAN, agentes, hilo, &app.abierto(PLAN), ANCHO, app)
    }

    fn textos(app: &App, agentes: &[PlanAgent], hilo: &[ThreadMsg]) -> Vec<(String, Rectangle)> {
        textos_de(el_bloque(app, agentes, hilo), LIENZO)
    }

    /// Los textos del bloque, de arriba abajo y de izquierda a derecha.
    fn dice(app: &App, agentes: &[PlanAgent], hilo: &[ThreadMsg]) -> Vec<String> {
        let mut t = textos(app, agentes, hilo);
        // Al px: lo que va a la misma altura se lee de izquierda a derecha.
        t.sort_by(|(_, a), (_, b)| (a.y.round(), a.x).partial_cmp(&(b.y.round(), b.x)).unwrap());
        t.into_iter().map(|(s, _)| s).collect()
    }

    /// Lo que mide el bloque dibujado.
    fn alto_dibujado(app: &App, agentes: &[PlanAgent], hilo: &[ThreadMsg]) -> f32 {
        let renderer = headless();
        let mut e = el_bloque(app, agentes, hilo);
        let mut tree = Tree::new(e.as_widget());
        let limites = Limits::new(Size::ZERO, LIENZO);
        e.as_widget_mut()
            .layout(&mut tree, &renderer, &limites)
            .size()
            .height
    }

    fn alto_calculado(app: &App, agentes: &[PlanAgent], hilo: &[ThreadMsg]) -> f32 {
        alto_del_bloque(agentes, hilo, &app.abierto(PLAN), ANCHO, app.ui_advance)
    }

    /// Lo que se mueve, ya en su lugar.
    pub(crate) fn asentar(app: &mut App) {
        let _ = app.update(Message::Frame(app.now + LENTO));
    }

    /// Si `m` solo mueve algo: el fondo de un renglón bajo el mouse o apretado.
    fn mueve(m: &Message) -> bool {
        matches!(m, Message::EncimaDeRenglon(..) | Message::ApretarRenglon(_))
    }

    /// Un clic en el texto `en` del bloque: lo que mandan sus botones, que ya recibió la app, sin lo que solo mueve, y
    /// ya en su lugar.
    fn clic(app: &mut App, agentes: &[PlanAgent], hilo: &[ThreadMsg], en: &str) -> Vec<Message> {
        let r = donde(&textos(app, agentes, hilo), en);
        let p = Point::new(r.center_x(), r.center_y());
        let mut mandados = Vec::new();
        {
            let renderer = headless();
            let mut e = el_bloque(app, agentes, hilo);
            let mut tree = Tree::new(e.as_widget());
            let limites = Limits::new(Size::ZERO, LIENZO);
            let node = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
            for ev in [
                mouse::Event::ButtonPressed(mouse::Button::Left),
                mouse::Event::ButtonReleased(mouse::Button::Left),
            ] {
                let mut shell = Shell::new(&mut mandados);
                e.as_widget_mut().update(
                    &mut tree,
                    &iced::Event::Mouse(ev),
                    Layout::new(&node),
                    mouse::Cursor::Available(p),
                    &renderer,
                    &mut clipboard::Null,
                    &mut shell,
                    &Rectangle::with_size(LIENZO),
                );
            }
        }
        for m in mandados.clone() {
            let _ = app.update(m);
        }
        asentar(app);
        mandados.retain(|m| !mueve(m));
        mandados
    }

    /// Si `p` está más cerca de `c` que de `otro`.
    fn mas_cerca(p: [u8; 3], c: Color, otro: Color) -> bool {
        let lejos = |c: Color| {
            let [r, g, b, _] = c.into_rgba8();
            p.iter()
                .zip([r, g, b])
                .map(|(&a, b)| u32::from(a.abs_diff(b)))
                .sum::<u32>()
        };
        lejos(c) < lejos(otro)
    }

    /// El color del centro del punto del agente cuyo papel es `papel` y el de su orilla izquierda.
    fn punto_de(app: &App, agentes: &[PlanAgent], papel: &str) -> ([u8; 3], [u8; 3]) {
        let y = donde(&textos(app, agentes, &[]), papel).center_y();
        let pixels = render(el_bloque(app, agentes, &[]), LIENZO);
        let x = SANGRIA + 1.0 + AGENTE_PAD[3];
        let at = |x: f32| px(&pixels, ANCHO, x, y);
        (at(x + NODO / 2.0), at(x + 0.5))
    }

    #[test]
    fn tokens_read_short() {
        assert_eq!(
            [950, 80_400, 210_000, 1_234_000].map(tokens_cortos),
            ["950", "80 k", "210 k", "1.2 M"]
        );
        // Lo que redondea a mil k ya es un millón.
        assert_eq!(tokens_cortos(999_600), "1.0 M");
    }

    #[test]
    fn an_agent_says_role_task_doing_time_and_tokens() {
        let app = app();
        let agentes = [agente()];
        assert_eq!(
            dice(&app, &agentes, &[]),
            [
                "construye",
                "· T4",
                "12 min",
                "corre cargo test --workspace",
                "210 k tok"
            ]
        );
        let t = textos(&app, &agentes, &[]);
        // El papel y la tarea en un renglón; lo que hace, debajo y alineado con el papel; el tiempo y los tokens a la
        // derecha, uno sobre otro.
        let [papel, tarea, haciendo, tiempo, tokens] = [
            "construye",
            "· T4",
            "corre cargo test --workspace",
            "12 min",
            "210 k tok",
        ]
        .map(|s| donde(&t, s));
        assert_eq!(papel.center_y(), tarea.center_y());
        assert!(haciendo.y > papel.y + papel.height && haciendo.x == papel.x);
        assert!(tokens.y > tiempo.y);
        assert!((tiempo.x + tiempo.width - (ANCHO - AGENTE_PAD[1])).abs() < 1.0);
        assert!((tokens.x + tokens.width - (ANCHO - AGENTE_PAD[1])).abs() < 1.0);
        // Sin tarea ni tokens, no los dice.
        let mut sin = agente();
        (sin.task, sin.tokens) = (None, None);
        assert_eq!(
            dice(&app, &[sin], &[]),
            ["construye", "12 min", "corre cargo test --workspace"]
        );
        // Lo largo se corta dentro de su renglón.
        let mut largo = agente();
        largo.doing = "lee ".repeat(60);
        let t = textos(&app, &[largo], &[]);
        let (haciendo, tiempo) = (
            t.iter().find(|(s, _)| s.starts_with("lee")).unwrap(),
            donde(&t, "12 min"),
        );
        assert!(haciendo.0.ends_with('…'), "{}", haciendo.0);
        assert!(haciendo.1.x + haciendo.1.width <= tiempo.x - GAP + 1.0);
    }

    #[test]
    fn a_long_tool_is_quieto_after_five_minutes() {
        let mut a = agente();
        a.stalled = "espera cargo test".into();
        a.last = AHORA - 299;
        assert!(!quieto(&a, AHORA));
        assert_eq!(hace(&a, AHORA), "corre cargo test --workspace");
        a.last = AHORA - 360;
        assert!(quieto(&a, AHORA));
        assert_eq!(hace(&a, AHORA), "espera cargo test");
        let app = app();
        let t = dice(&app, std::slice::from_ref(&a), &[]);
        assert!(t.contains(&"6 min quieto".to_owned()), "{t:?}");
        assert!(t.contains(&"espera cargo test".to_owned()), "{t:?}");
        assert!(!t.contains(&"12 min".to_owned()), "{t:?}");
        // Su punto es un anillo ámbar: la orilla en ámbar, el centro no.
        let (centro, orilla) = punto_de(&app, std::slice::from_ref(&a), "construye");
        assert!(mas_cerca(orilla, look::ambar(), Color::BLACK), "{orilla:?}");
        assert!(
            !mas_cerca(centro, look::ambar(), Color::BLACK),
            "{centro:?}"
        );
        // Sin lo que espera, dice lo que hacía, y el anillo sigue.
        a.stalled.clear();
        assert_eq!(hace(&a, AHORA), "corre cargo test --workspace");
        let (_, orilla) = punto_de(&app, std::slice::from_ref(&a), "construye");
        assert!(mas_cerca(orilla, look::ambar(), Color::BLACK), "{orilla:?}");
        // El que trabaja lleva el punto en óxido.
        let (centro, _) = punto_de(&app, &[agente()], "construye");
        assert!(
            mas_cerca(centro, look::oxido(), look::ambar()),
            "{centro:?}"
        );
        assert_eq!(quietos(&[agente(), a], AHORA), 1);
    }

    #[test]
    fn a_finished_agent_is_green_and_not_quieto() {
        let mut a = agente();
        a.role = "revisa".into();
        a.doing = "terminó: aprobado".into();
        (a.started, a.last, a.finished) = (AHORA - 40 * 60, AHORA - 31 * 60, Some(AHORA - 31 * 60));
        assert!(!quieto(&a, AHORA));
        assert_eq!(
            (quietos(&[a.clone()], AHORA), activos(&[a.clone()])),
            (0, 0)
        );
        assert_eq!(activos(&[a.clone(), agente()]), 1);
        let app = app();
        let t = dice(&app, std::slice::from_ref(&a), &[]);
        // Lo que tardó, no lo que pasó desde que empezó.
        assert!(t.contains(&"9 min".to_owned()), "{t:?}");
        assert!(!t.iter().any(|s| s.contains("quieto")), "{t:?}");
        let (centro, _) = punto_de(&app, std::slice::from_ref(&a), "revisa");
        assert!(
            mas_cerca(centro, look::verde(), look::oxido()),
            "{centro:?}"
        );
        // Lo que hizo, apagado: ningún px pasa de `apagado`. Lo de uno que trabaja va en tinta, y sí.
        let mas_claro = |a: &PlanAgent, que: &str| {
            let agentes = std::slice::from_ref(a);
            let r = donde(&textos(&app, agentes, &[]), que);
            let pixels = render(el_bloque(&app, agentes, &[]), LIENZO);
            assert!(entintado(&pixels, ANCHO, r), "{que}");
            let ys = r.y as u32..(r.y + r.height).ceil() as u32;
            let xs = move || r.x as u32..(r.x + r.width).ceil() as u32;
            ys.flat_map(|y| xs().map(move |x| (x, y)))
                .map(|(x, y)| px(&pixels, ANCHO, x as f32, y as f32))
                .max_by_key(|p| p.iter().map(|&c| u32::from(c)).sum::<u32>())
                .unwrap()
        };
        let [r, g, b, _] = look::apagado().into_rgba8();
        let no_pasa = |p: [u8; 3]| {
            p.iter()
                .zip([r, g, b])
                .all(|(&c, tope)| c <= tope.saturating_add(2))
        };
        let hizo = mas_claro(&a, "terminó: aprobado");
        assert!(no_pasa(hizo), "{hizo:?}");
        let hace = mas_claro(&agente(), "corre cargo test --workspace");
        assert!(!no_pasa(hace), "{hace:?}");
    }

    #[test]
    fn the_thread_shows_the_last_and_counts_the_rest() {
        let mut app = app();
        let hilo = mensajes(4);
        let agentes = [agente()];
        let t = dice(&app, &agentes, &hilo);
        assert!(t.contains(&"EL HILO".to_owned()), "{t:?}");
        assert!(t.contains(&"4 mensajes".to_owned()), "{t:?}");
        let ultimo = "Mensaje 4: haz la tarea 4.";
        assert!(t.contains(&ultimo.to_owned()), "{t:?}");
        assert!(!t.iter().any(|s| s.starts_with("Mensaje 1")), "{t:?}");
        // Su hora, de dónde a dónde y quién.
        let hora = clock(UNIX_EPOCH + Duration::from_secs(AHORA - 60));
        let i = t.iter().position(|s| *s == hora).expect("la hora");
        assert_eq!(t[i + 1..i + 4], ["←", "construye", ultimo]);
        // «4 mensajes» abre los cuatro, en orden, y otra vez los cierra.
        let mandado = clic(&mut app, &agentes, &hilo, "4 mensajes");
        assert!(matches!(&mandado[..], [Message::AbrirHilo(p)] if p == PLAN));
        let t = dice(&app, &agentes, &hilo);
        let vistos: Vec<_> = t.iter().filter(|s| s.starts_with("Mensaje")).collect();
        assert_eq!(vistos.len(), 4, "{t:?}");
        assert!(vistos.is_sorted(), "{vistos:?}");
        assert!(t.contains(&"→".to_owned()) && t.contains(&"←".to_owned()));
        clic(&mut app, &agentes, &hilo, "4 mensajes");
        assert_eq!(
            dice(&app, &agentes, &hilo)
                .iter()
                .filter(|s| s.starts_with("Mensaje"))
                .count(),
            1
        );
        // Con uno, sin botón.
        let uno = mensajes(1);
        let t = dice(&app, &agentes, &uno);
        assert!(t.contains(&"EL HILO".to_owned()), "{t:?}");
        assert!(!t.iter().any(|s| s.contains("mensaje")), "{t:?}");
        // Sin mensajes, sin hilo.
        assert!(!dice(&app, &agentes, &[]).contains(&"EL HILO".to_owned()));
    }

    #[test]
    fn a_message_opens_whole() {
        let mut app = app();
        let mut texto = String::new();
        let mut i = 0;
        while texto.len() < 4000 {
            texto.push_str(&format!("palabra{i} "));
            i += 1;
        }
        texto.push_str("fin.");
        let hilo = [ThreadMsg {
            id: "s1:7".into(),
            at: AHORA - 60,
            way: Way::ToAgent,
            who: "construye".into(),
            text: texto,
        }];
        let cerrado = alto_calculado(&app, &[], &hilo);
        let t = dice(&app, &[], &hilo);
        let renglones: Vec<_> = t.iter().filter(|s| s.starts_with("palabra")).collect();
        assert_eq!(renglones.len(), MSG_LINEAS, "{t:?}");
        assert!(renglones[1].ends_with('…'), "{renglones:?}");
        assert!(!t.iter().any(|s| s.ends_with("fin.")));
        // Un clic lo abre entero: crece, y se lee hasta el final.
        let mandado = clic(&mut app, &[], &hilo, "construye");
        assert!(matches!(&mandado[..], [Message::AbrirMensaje(id)] if id == "s1:7"));
        let abierto = alto_calculado(&app, &[], &hilo);
        assert!(abierto > cerrado + 20.0 * VALOR, "{cerrado} → {abierto}");
        let t = dice(&app, &[], &hilo);
        assert!(t.iter().any(|s| s.ends_with("fin.")), "{t:?}");
        assert!(!t.iter().any(|s| s.ends_with('…')), "{t:?}");
        // Ningún renglón pasa del ancho del hilo.
        let t = textos(&app, &[], &hilo);
        let orilla = ANCHO - AGENTE_PAD[1];
        assert!(t.iter().all(|(_, r)| r.x + r.width <= orilla + 1.0));
        // Otro clic lo cierra.
        clic(&mut app, &[], &hilo, "construye");
        assert_eq!(alto_calculado(&app, &[], &hilo), cerrado);
    }

    #[test]
    fn a_subagent_opens_its_detail() {
        let mut app = app();
        let mut a = agente();
        a.brief = "Haz la tarea 4: el QR se genera con el monto.".into();
        a.report = "T4 lista: 1979 pruebas pasan.".into();
        let agentes = [a];
        let antes = dice(&app, &agentes, &[]);
        assert!(!antes.contains(&"ENCARGO".to_owned()));
        let mandado = clic(&mut app, &agentes, &[], "construye");
        assert!(matches!(&mandado[..], [Message::VerSubagente(p, id)] if p == PLAN && id == "a1"));
        let t = dice(&app, &agentes, &[]);
        let desde = t.iter().position(|s| s == "ENCARGO").expect("el encargo");
        assert_eq!(
            t[desde..],
            [
                "ENCARGO",
                "Haz la tarea 4: el QR se genera con el monto.",
                "INFORME",
                "T4 lista: 1979 pruebas pasan."
            ]
        );
        // Sin informe, lo dice.
        let mut sin = agentes.clone();
        sin[0].report.clear();
        let t = dice(&app, &sin, &[]);
        assert_eq!(
            t.last().map(String::as_str),
            Some("Todavía no entrega su informe.")
        );
        // Es de su plan: en otro no se abre.
        let otro = bloque("otro", &agentes, &[], &app.abierto("otro"), ANCHO, &app);
        assert!(!hay(&textos_de(otro, LIENZO), "ENCARGO"));
        // Otro clic lo cierra.
        clic(&mut app, &agentes, &[], "construye");
        assert_eq!(dice(&app, &agentes, &[]), antes);
    }

    #[test]
    fn a_session_goes_to_its_tab() {
        let mut app = app();
        let mut s = agente();
        (s.kind, s.role, s.pane) = (AgentKind::Session, "sesión".into(), Some("7-3".into()));
        let mandado = clic(&mut app, &[s.clone()], &[], "sesión");
        assert!(matches!(&mandado[..], [Message::IrAlAgente(p)] if p == "7-3"));
        // Sin panel, el clic no hace nada.
        s.pane = None;
        assert!(clic(&mut app, &[s], &[], "sesión").is_empty());
    }

    #[test]
    fn control_and_bidi_never_reach_the_screen() {
        let app = app();
        let mut a = agente();
        a.role = "cons\ttruye".into();
        a.doing = "corre\ncargo\u{202E} test\u{2028}".into();
        let t = dice(&app, &[a], &[]);
        assert!(t.contains(&"cons truye".to_owned()), "{t:?}");
        assert!(t.contains(&"corre cargo test".to_owned()), "{t:?}");
    }

    #[test]
    fn the_height_is_what_is_drawn() {
        let mut app = app();
        let mut a = agente();
        a.brief = "Haz la tarea 4. ".repeat(20);
        let mut s = agente();
        (s.id, s.kind, s.role) = ("s1".into(), AgentKind::Session, "sesión".into());
        let agentes = [a, s];
        let mut hilo = mensajes(4);
        hilo[3].text = "Un mensaje largo de varias palabras. ".repeat(12);
        let mide = |app: &App, agentes: &[PlanAgent], hilo: &[ThreadMsg]| {
            let (calculado, dibujado) = (
                alto_calculado(app, agentes, hilo),
                alto_dibujado(app, agentes, hilo),
            );
            // Al centésimo: iced suma los renglones en otro orden, y en f32 puede salir un ulp distinto.
            assert!(
                (calculado - dibujado).abs() < 0.01,
                "{calculado} ≠ {dibujado}"
            );
            calculado
        };
        assert_eq!(mide(&app, &[], &[]), 0.0);
        let solo = mide(&app, &agentes, &[]);
        assert_eq!(solo, 2.0 * AGENTE_H);
        let cerrado = mide(&app, &agentes, &hilo);
        assert!(cerrado > solo);
        mide(&app, &[], &hilo);
        let _ = app.update(Message::AbrirHilo(PLAN.into()));
        asentar(&mut app);
        let abierto = mide(&app, &agentes, &hilo);
        assert!(abierto > cerrado);
        // Cada mensaje trae su instante, que en las pruebas va detrás del cuadro de `asentar`.
        let _ = app.update(Message::AbrirMensaje("s1:4".into()));
        asentar(&mut app);
        assert!(mide(&app, &agentes, &hilo) > abierto);
        let _ = app.update(Message::VerSubagente(PLAN.into(), "a1".into()));
        asentar(&mut app);
        assert!(mide(&app, &agentes, &hilo) > abierto);
        // El detalle sin encargo ni informe también.
        let mut sin = agentes.clone();
        sin[0].brief.clear();
        let en_espanol = mide(&app, &sin, &hilo);
        // Un encargo o un informe de solo blancos tampoco se dibuja: el informe dice que falta.
        let mut blancos = agentes.clone();
        (blancos[0].brief, blancos[0].report) = (" \n\t".into(), " ".into());
        assert_eq!(mide(&app, &blancos, &hilo), en_espanol);
        let t = dice(&app, &blancos, &[]);
        assert!(!t.contains(&"ENCARGO".to_owned()), "{t:?}");
        assert!(
            t.contains(&"Todavía no entrega su informe.".to_owned()),
            "{t:?}"
        );
        // Que no entrega su informe mide lo mismo en los dos idiomas: `alto_del_bloque` no sabe cuál.
        app.lang = "en";
        assert_eq!(mide(&app, &sin, &hilo), en_espanol);
        // Mientras se cierra el hilo, también: lo que se ve de los de antes. Se vuelve a abrir de golpe, para que se
        // cierre desde entero: cada mensaje trae su instante, que aquí va detrás del de `asentar`.
        app.reducir = true;
        let _ = app.update(Message::AbrirHilo(PLAN.into()));
        let _ = app.update(Message::AbrirHilo(PLAN.into()));
        app.reducir = false;
        let entero = mide(&app, &agentes, &hilo);
        let _ = app.update(Message::AbrirHilo(PLAN.into()));
        let t0 = app.now;
        let _ = app.update(Message::Frame(t0 + LENTO / 2));
        let medio = mide(&app, &agentes, &hilo);
        let _ = app.update(Message::Frame(t0 + LENTO));
        let cerrado = mide(&app, &agentes, &hilo);
        assert!(
            cerrado < medio && medio < entero,
            "{cerrado} {medio} {entero}"
        );
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Los mensajes que mandan los widgets del bloque con los eventos `evs` del mouse en `p`, sin dárselos a la app.
    fn eventos(app: &App, agentes: &[PlanAgent], p: Point, evs: &[mouse::Event]) -> Vec<Message> {
        eventos_con(app, agentes, &[], p, evs)
    }

    /// Como `eventos`, con el hilo `hilo`.
    fn eventos_con(
        app: &App,
        agentes: &[PlanAgent],
        hilo: &[ThreadMsg],
        p: Point,
        evs: &[mouse::Event],
    ) -> Vec<Message> {
        let mut mandados = Vec::new();
        let renderer = headless();
        let mut e = el_bloque(app, agentes, hilo);
        let mut tree = Tree::new(e.as_widget());
        let limites = Limits::new(Size::ZERO, LIENZO);
        let node = e.as_widget_mut().layout(&mut tree, &renderer, &limites);
        for ev in evs {
            let mut shell = Shell::new(&mut mandados);
            e.as_widget_mut().update(
                &mut tree,
                &iced::Event::Mouse(*ev),
                Layout::new(&node),
                mouse::Cursor::Available(p),
                &renderer,
                &mut clipboard::Null,
                &mut shell,
                &Rectangle::with_size(LIENZO),
            );
        }
        mandados
    }

    /// La tarjeta del plan 7 con el agente del boceto haciendo `doing`, que llega al panel de `mesa`.
    fn llega_haciendo(app: &mut App, doing: &str) {
        let mut a = agente();
        a.doing = doing.into();
        let mut card = crate::plan_vista::tests::plan_7();
        card.agents = vec![a];
        crate::plan_vista::tests::llega(app, 100, Some(card));
    }

    /// La primera fila de px, desde arriba, con tinta en `r`, y cuántos px con tinta hay ahí.
    fn tinta_en(pixels: &[u8], r: Rectangle) -> (Option<u32>, usize) {
        let entintado = |x: u32, y: u32| {
            px(pixels, ANCHO, x as f32, y as f32)
                .iter()
                .any(|&c| c > 60)
        };
        let ys = r.y as u32..(r.y + r.height).ceil() as u32;
        let xs = || r.x as u32..(r.x + r.width).ceil() as u32;
        let arriba = ys.clone().find(|&y| xs().any(|x| entintado(x, y)));
        let cuantos = ys
            .flat_map(|y| xs().map(move |x| (x, y)))
            .filter(|&(x, y)| entintado(x, y))
            .count();
        (arriba, cuantos)
    }

    #[test]
    fn a_new_doing_rises_3_px_in_180_ms() {
        let mut app = app();
        // El que llega por primera vez, o con lo mismo, no entra: no se sabe qué hacía, o no cambió.
        llega_haciendo(&mut app, "corre cargo test --workspace");
        assert_eq!(app.agentes_mov.entra("a1", app.now), 1.0);
        llega_haciendo(&mut app, "corre cargo test --workspace");
        assert!(!app.agentes_moving());
        let agentes = app.plan_a_la_vista().unwrap().agents.clone();
        let quieto = render(el_bloque(&app, &agentes, &[]), LIENZO);
        // Cambia: entra en `MEDIO` con `sale`, y luego se queda quieto (el punto no late).
        llega_haciendo(&mut app, "lee el resultado: 1980 pasan");
        let t0 = app.now;
        let agentes = app.plan_a_la_vista().unwrap().agents.clone();
        assert!(app.agentes_moving());
        let entra = |app: &App, n| app.agentes_mov.entra("a1", t0 + ms(n));
        assert_eq!(entra(&app, 0), 0.0);
        assert!((entra(&app, 90) - sale(0.5)).abs() < 1e-4);
        assert_eq!(entra(&app, 180), 1.0);
        // Dibujado: al empezar no se ve; poco después, se ve tenue y más abajo; a los 180 ms, en su lugar.
        let r = donde(&textos(&app, &agentes, &[]), "lee el resultado: 1980 pasan");
        let r = Rectangle {
            height: r.height + SUBE + 1.0,
            ..r
        };
        let (_, al_empezar) = tinta_en(&render(el_bloque(&app, &agentes, &[]), LIENZO), r);
        assert_eq!(al_empezar, 0);
        let _ = app.update(Message::Frame(t0 + ms(15)));
        assert!(SUBE * (1.0 - entra(&app, 15)) >= 1.5);
        let (abajo, tenue) = tinta_en(&render(el_bloque(&app, &agentes, &[]), LIENZO), r);
        let _ = app.update(Message::Frame(t0 + ENTRA));
        assert!(!app.agentes_moving());
        let (arriba, entera) = tinta_en(&render(el_bloque(&app, &agentes, &[]), LIENZO), r);
        assert!(tenue > 0 && entera > 0);
        assert!(abajo.unwrap() > arriba.unwrap(), "{abajo:?} {arriba:?}");
        // Lo que hacía antes estaba donde está lo nuevo.
        let antes = donde(
            &textos(&app, &[agente()], &[]),
            "corre cargo test --workspace",
        );
        assert_eq!(antes.y, r.y);
        assert!(tinta_en(&quieto, r).1 > 0);
    }

    #[test]
    fn hover_colors_ease_in_180_ms() {
        let (a1, a2) = (llave(PLAN, "a1"), llave(PLAN, "a2"));
        let t0 = Instant::now();
        let mut m = AgentesMov::default();
        m.encima(a1.clone(), true, t0, false);
        assert!(m.es_el_de_encima(&a1));
        assert_eq!(m.fondo(&a1, t0), 0.0);
        assert!((m.fondo(&a1, t0 + ms(90)) - ENCIMA * ease(0.5)).abs() < 1e-5);
        assert!(m.moving(t0 + ms(179)));
        assert_eq!(m.fondo(&a1, t0 + MEDIO), ENCIMA);
        assert!(!m.moving(t0 + MEDIO));
        // Sube al de arriba en un solo movimiento: la salida del de abajo llega después y no apaga al nuevo.
        let t1 = t0 + ms(400);
        m.encima(a2.clone(), true, t1, false);
        m.encima(a1.clone(), false, t1, false);
        assert!(m.es_el_de_encima(&a2));
        assert_eq!(m.fondo(&a2, t1 + MEDIO), ENCIMA);
        // El que deja se apaga igual, en `MEDIO`.
        assert!((m.fondo(&a1, t1 + ms(90)) - ENCIMA * (1.0 - ease(0.5))).abs() < 1e-5);
        assert_eq!(m.fondo(&a1, t1 + MEDIO), 0.0);

        // En el bloque: el renglón avisa al entrar el mouse, una vez, y su fondo se enciende.
        let mut app = app();
        let agentes = [agente()];
        let p = donde(&textos(&app, &agentes, &[]), "construye").center();
        let mover = [mouse::Event::CursorMoved { position: p }];
        let mandado = eventos(&app, &agentes, p, &mover);
        assert!(
            matches!(&mandado[..], [Message::EncimaDeRenglon(l, true)] if *l == a1),
            "{mandado:?}"
        );
        let apagado = render(el_bloque(&app, &agentes, &[]), LIENZO);
        let _ = app.update(mandado[0].clone());
        assert!(app.agentes_moving());
        asentar(&mut app);
        assert!(eventos(&app, &agentes, p, &mover).is_empty());
        let encendido = render(el_bloque(&app, &agentes, &[]), LIENZO);
        // Donde no hay letra, a la izquierda del punto: más claro.
        let x = SANGRIA + 1.0 + 2.0;
        let claro = |pixels: &[u8]| {
            px(pixels, ANCHO, x, p.y)
                .iter()
                .map(|&c| u32::from(c))
                .sum::<u32>()
        };
        assert!(claro(&encendido) > claro(&apagado));
        // Al salir, avisa que sale de ese.
        let fuera = Point::new(p.x, AGENTE_H + 20.0);
        let mandado = eventos(
            &app,
            &agentes,
            fuera,
            &[mouse::Event::CursorMoved { position: fuera }],
        );
        assert!(
            matches!(&mandado[..], [Message::EncimaDeRenglon(l, false)] if *l == a1),
            "{mandado:?}"
        );
        // Uno cuyo clic no hace nada no se enciende.
        let mut s = agente();
        (s.kind, s.pane) = (AgentKind::Session, None);
        assert!(eventos(&app, &[s], p, &mover).is_empty());
    }

    #[test]
    fn a_press_darkens_for_120_ms() {
        let a1 = llave(PLAN, "a1");
        let t0 = Instant::now();
        let mut m = AgentesMov::default();
        m.encima(a1.clone(), true, t0, false);
        let t1 = t0 + MEDIO;
        m.apretar(a1.clone(), t1, false);
        assert_eq!(m.fondo(&a1, t1), ENCIMA);
        let medio = ENCIMA + (APRETADO - ENCIMA) * sale(0.5);
        assert!((m.fondo(&a1, t1 + ms(60)) - medio).abs() < 1e-5);
        assert!(m.moving(t1 + ms(119)));
        assert_eq!(m.fondo(&a1, t1 + RAPIDO), APRETADO);
        assert!(!m.moving(t1 + RAPIDO));
        // Apretado se queda mientras no se suelte; al soltar, vuelve a lo de encima en `MEDIO`.
        assert_eq!(m.fondo(&a1, t1 + ms(900)), APRETADO);
        let t2 = t1 + ms(1000);
        m.soltar(t2, false);
        assert_eq!(m.fondo(&a1, t2 + MEDIO), ENCIMA);
        assert!(!m.moving(t2 + MEDIO));

        // En el bloque: apretar avisa sin quitarle el clic al botón, y la app lo suelta con el botón del mouse.
        let mut app = app();
        let agentes = [agente()];
        let p = donde(&textos(&app, &agentes, &[]), "construye").center();
        let clic = [
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ];
        let mandado = eventos(&app, &agentes, p, &clic);
        assert!(
            mandado
                .iter()
                .any(|m| matches!(m, Message::ApretarRenglon(l) if *l == a1)),
            "{mandado:?}"
        );
        assert!(
            mandado
                .iter()
                .any(|m| matches!(m, Message::VerSubagente(_, id) if id == "a1")),
            "{mandado:?}"
        );
        let _ = app.update(Message::ApretarRenglon(a1.clone()));
        let t0 = app.now;
        assert!((app.agentes_mov.fondo(&a1, t0 + RAPIDO) - APRETADO).abs() < 1e-5);
        let _ = app.update(Message::Pointer(
            mouse::Event::ButtonReleased(mouse::Button::Left),
            iced::event::Status::Captured,
        ));
        let t1 = app.now;
        assert_eq!(app.agentes_mov.fondo(&a1, t1 + MEDIO), 0.0);
    }

    #[test]
    fn messages_light_up_and_sink() {
        let mut app = app();
        let hilo = mensajes(2);
        let ultimo = "Mensaje 2: haz la tarea 2.";
        let r = donde(&textos(&app, &[], &hilo), ultimo);
        let p = r.center();
        let msg = llave("mensaje", "s1:2");
        // Encima: avisa, y el texto va de `suave` a tinta en `MEDIO` con `ease`.
        let mover = [mouse::Event::CursorMoved { position: p }];
        let mandado = eventos_con(&app, &[], &hilo, p, &mover);
        assert!(
            matches!(&mandado[..], [Message::EncimaDeRenglon(l, true)] if *l == msg),
            "{mandado:?}"
        );
        let claro = |app: &App| {
            let pixels = render(el_bloque(app, &[], &hilo), LIENZO);
            let ys = r.y as u32..(r.y + r.height) as u32;
            ys.flat_map(|y| (r.x as u32..(r.x + r.width) as u32).map(move |x| (x, y)))
                .map(|(x, y)| {
                    px(&pixels, ANCHO, x as f32, y as f32)
                        .iter()
                        .map(|&c| u32::from(c))
                        .sum::<u32>()
                })
                .max()
                .unwrap()
        };
        let antes = claro(&app);
        let _ = app.update(mandado[0].clone());
        let t0 = app.now;
        assert!((app.agentes_mov.encendido(&msg, t0 + ms(90)) - ease(0.5)).abs() < 1e-5);
        asentar(&mut app);
        assert!(claro(&app) > antes, "{} ≤ {antes}", claro(&app));
        // Apretarlo enciende su fondo al 16 % y el clic lo sigue abriendo.
        let clic = [
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ];
        let mandado = eventos_con(&app, &[], &hilo, p, &clic);
        assert!(
            mandado
                .iter()
                .any(|m| matches!(m, Message::ApretarRenglon(l) if *l == msg))
        );
        assert!(
            mandado
                .iter()
                .any(|m| matches!(m, Message::AbrirMensaje(id) if id == "s1:2"))
        );
        let _ = app.update(Message::ApretarRenglon(msg.clone()));
        let t1 = app.now;
        assert!((app.agentes_mov.hundido(&msg, t1 + RAPIDO) - 1.0).abs() < 1e-6);
        // «N mensajes», igual: avisa al entrar y al apretar, y su clic abre el hilo.
        let mas = llave("mas", PLAN);
        let p = donde(&textos(&app, &[], &hilo), "2 mensajes").center();
        let mover = [mouse::Event::CursorMoved { position: p }];
        let mandado = eventos_con(&app, &[], &hilo, p, &mover);
        // Y el mensaje, que la app todavía tiene encima, avisa que el mouse salió de él.
        assert!(
            matches!(&mandado[..], [Message::EncimaDeRenglon(l, true), Message::EncimaDeRenglon(m, false)]
                if *l == mas && *m == msg),
            "{mandado:?}"
        );
        let mandado = eventos_con(&app, &[], &hilo, p, &clic);
        assert!(
            mandado
                .iter()
                .any(|m| matches!(m, Message::ApretarRenglon(l) if *l == mas))
        );
        assert!(
            mandado
                .iter()
                .any(|m| matches!(m, Message::AbrirHilo(id) if id == PLAN))
        );
    }

    #[test]
    fn the_working_dot_pulses_once_when_doing_changes() {
        // De entero a 0.35 y de vuelta, una vez.
        assert_eq!(latido(0.0), 1.0);
        assert!((latido(0.5) - 0.35).abs() < 1e-6);
        assert!((latido(1.0) - 1.0).abs() < 1e-6);
        let mut app = app();
        llega_haciendo(&mut app, "corre cargo test --workspace");
        let agentes = app.plan_a_la_vista().unwrap().agents.clone();
        let entero = punto_de(&app, &agentes, "construye").0;
        llega_haciendo(&mut app, "lee el resultado: 1980 pasan");
        let t0 = app.now;
        let agentes = app.plan_a_la_vista().unwrap().agents.clone();
        let suma = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        // Parejo en el tiempo, sin la curva: lo más tenue a la mitad de `ENTRA`, entero al principio y al final.
        let alfa = |app: &App, d| latido(app.agentes_mov.pasado("a1", t0 + d));
        assert_eq!(alfa(&app, Duration::ZERO), 1.0);
        assert!((alfa(&app, ENTRA / 4) - (1.0 - 0.65 * FRAC_PI_4.sin())).abs() < 1e-3);
        assert!((alfa(&app, ENTRA / 2) - 0.35).abs() < 1e-3);
        assert!((alfa(&app, ENTRA) - 1.0).abs() < 1e-6);
        let _ = app.update(Message::Frame(t0 + ENTRA / 4));
        let cuarto = punto_de(&app, &agentes, "construye").0;
        let _ = app.update(Message::Frame(t0 + ENTRA / 2));
        let medio = punto_de(&app, &agentes, "construye").0;
        let _ = app.update(Message::Frame(t0 + ENTRA));
        let fin = punto_de(&app, &agentes, "construye").0;
        assert!(
            suma(medio) < suma(cuarto) && suma(cuarto) < suma(fin),
            "{medio:?} {cuarto:?} {fin:?}"
        );
        assert_eq!(fin, entero);
        assert!(!app.agentes_moving());
    }

    #[test]
    fn the_same_doing_from_another_card_does_not_enter_again() {
        let t0 = Instant::now();
        let mut m = AgentesMov::default();
        m.cambio("a1", "lee", t0);
        // El tablero y la tarjeta traen lo mismo: el segundo no vuelve a empezar.
        m.cambio("a1", "lee", t0 + ms(50));
        assert!((m.entra("a1", t0 + ms(90)) - sale(0.5)).abs() < 1e-5);
        // Tampoco después de entrar.
        m.cambio("a1", "lee", t0 + ms(2000));
        assert_eq!(m.entra("a1", t0 + ms(2000)), 1.0);
        // Otra cosa sí.
        m.cambio("a1", "escribe", t0 + ms(3000));
        assert_eq!(m.entra("a1", t0 + ms(3000)), 0.0);
    }

    #[test]
    fn what_moves_is_forgotten_with_its_plan() {
        let mut app = app();
        llega_haciendo(&mut app, "corre cargo test --workspace");
        let id = crate::plan_vista::tests::plan_7().id;
        let _ = app.update(Message::AgentesDePlan(id.clone()));
        llega_haciendo(&mut app, "lee el resultado: 1980 pasan");
        assert!(app.agentes_mov.abre.contains_key(&llave("agentes", &id)));
        assert!(app.agentes_mov.cambios.contains_key("a1"));
        // Se queda sin agentes: se olvida lo que se movía de su bloque y de su agente.
        let sin = crate::plan_vista::tests::plan_7();
        crate::plan_vista::tests::llega(&mut app, 100, Some(sin));
        assert!(!app.agentes_mov.abre.contains_key(&llave("agentes", &id)));
        assert!(!app.agentes_mov.cambios.contains_key("a1"));
    }
}
