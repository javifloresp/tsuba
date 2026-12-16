//! El estado de cada panel: qué agente corre, en qué anda y cuánto lleva usado. Puro: recibe los mensajes de la app,
//! lo que se leyó del rollout de Codex y las capturas de la línea de estado de Claude Code, y devuelve las fichas
//! (`Badge`), los campos del pie (`Status`) y sus vistazos (`Vistazos`) que cambiaron. No toca el disco.

use std::collections::BTreeMap;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tsuba_plugin::{BlockedKind, Field, FromPlugin, PaneRef, RunState, ToPlugin, Tone, Vistazo};

use crate::codex::{CodexEvent, CodexUsage};
use crate::consumo::Range;
use crate::hoy::Gasto;
use crate::idioma::t;
use crate::lineas::{self, Capture};
use crate::vistazos::{self, Datos};

/// El botón del `Event` del pie: su clic llega como `Clicked { layer: "footer", button: PANEL }` y abre el panel del
/// agente (Task 9), igual que el atajo del mismo nombre (⌘J).
pub const PANEL: &str = "agent-panel";

/// Cuánto antes del `Foreground` se buscan rollouts: la app revisa el primer plano cada segundo, y Codex pudo crear
/// su rollout antes de que se notara.
pub const CODEX_SLACK: Duration = Duration::from_secs(10);

/// Lo que dice el pie mientras un permiso espera en el panel del agente (permisos.rs).
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    /// Cuándo llegó la pregunta.
    pub at: SystemTime,
    /// El `settings.json` de Claude Code también tiene el hook de Raccoon: él también va a preguntar.
    pub raccoon: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
}

impl Agent {
    /// Su nombre en el protocolo (`Field::Event::agent`, `Aviso::agente`).
    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaneState {
    pub agent: Option<Agent>,
    /// `None`: la ranura de la ficha vacía.
    pub run: Option<RunState>,
    pub kind: BlockedKind,
    /// El `message` del último OSC 7501.
    pub message: String,
    /// El `title` del último OSC 7501.
    pub title: String,
    /// Desde cuándo está en `run` y, si espera, en `kind`.
    pub since: SystemTime,
    pub cwd: Option<PathBuf>,
    /// Desde cuándo está en `Blocked`, aunque cambie lo que espera.
    blocked: SystemTime,
    /// El `id` del OSC 7501 que puso el estado.
    status_id: String,
    /// Desde cuándo Codex está en primer plano (menos `CODEX_SLACK`): sus rollouts se buscan desde ahí.
    codex_since: Option<SystemTime>,
    /// Ya llegó algo del rollout de Codex: un `Notify` ya no hace falta para saber que terminó.
    rollout: bool,
    /// Cuándo llegó el último OSC 7501, aunque no cambiara nada.
    told: SystemTime,
    /// El último aviso (OSC 9 y 777) y cuándo llegó. Se va cuando empieza otro turno o llega un `message`.
    notice: Option<(String, SystemTime)>,
    /// La última captura de la línea de estado de Claude Code en este panel.
    capture: Option<Capture>,
    /// El uso que dijo el rollout de Codex.
    codex_usage: CodexUsage,
    /// Lo que gastaron los agentes hoy y en la semana, leído la última vez que se abrió el vistazo del gasto, y cuándo
    /// se leyó: pasada la medianoche ya no es de hoy.
    gasto: Option<(Gasto, SystemTime)>,
    /// La ficha que ya se mandó.
    shown: Option<RunState>,
    /// Los campos del pie que ya se mandaron.
    shown_fields: Vec<Field>,
    /// Los vistazos de esos campos que ya se mandaron.
    shown_vistazos: Vec<Vistazo>,
    /// Cuándo olvidó a su agente por última vez: una captura escrita antes es de ese agente y llegó tarde (M7.1).
    forgot: SystemTime,
    /// El permiso que espera en el panel del agente.
    waiting: Option<Waiting>,
    /// Desde cuándo el hook de las preguntas (preguntas.rs) tiene una esperando.
    question: Option<SystemTime>,
}

impl PaneState {
    fn new(cwd: Option<PathBuf>, now: SystemTime) -> PaneState {
        PaneState {
            agent: None,
            run: None,
            kind: BlockedKind::None,
            message: String::new(),
            title: String::new(),
            since: now,
            blocked: now,
            cwd,
            status_id: String::new(),
            codex_since: None,
            rollout: false,
            told: now,
            notice: None,
            capture: None,
            codex_usage: CodexUsage::default(),
            gasto: None,
            shown: None,
            shown_fields: Vec::new(),
            shown_vistazos: Vec::new(),
            forgot: SystemTime::UNIX_EPOCH,
            waiting: None,
            question: None,
        }
    }

    /// `kind` solo cuenta en `Blocked`. Al dejar de esperar se va el aviso que llegó mientras tanto («necesita tu
    /// permiso»): dejó de ser cierto. Uno que llegue antes que su `blocked` se queda: no sabemos en qué orden los manda
    /// Claude, y así no se distingue de uno que hablaba de otra cosa.
    fn set_run(&mut self, run: Option<RunState>, kind: BlockedKind, now: SystemTime) {
        let kind = match run {
            Some(RunState::Blocked) => kind,
            _ => BlockedKind::None,
        };
        match (self.run, run) {
            (Some(RunState::Blocked), Some(RunState::Blocked)) => {}
            (Some(RunState::Blocked), _) => {
                self.notice.take_if(|(_, at)| *at >= self.blocked);
            }
            (_, Some(RunState::Blocked)) => self.blocked = now,
            _ => {}
        }
        if (self.run, self.kind) != (run, kind) {
            (self.run, self.kind) = (run, kind);
            self.since = now;
        }
    }

    /// Sin estado: el que lo corría terminó.
    fn clear(&mut self, now: SystemTime) {
        self.set_run(None, BlockedKind::None, now);
        self.message.clear();
        self.title.clear();
        self.status_id.clear();
    }

    /// Ya no corre ningún agente.
    fn forget_agent(&mut self, now: SystemTime) {
        self.clear(now);
        self.forgot = now;
        self.agent = None;
        self.codex_since = None;
        self.rollout = false;
        self.notice = None;
        self.capture = None;
        self.codex_usage = CodexUsage::default();
        self.gasto = None;
    }

    /// Los campos del pie: el uso del agente y su estado. Sin agente, ninguno.
    fn fields(&self, limits: Option<&Capture>, now: SystemTime, lang: &str) -> Vec<Field> {
        let mut out = match self.agent {
            None => return Vec::new(),
            Some(Agent::Claude) => self
                .capture
                .as_ref()
                .map(|c| lineas::fields(c, limits, now, lang))
                .unwrap_or_default(),
            Some(Agent::Codex) => {
                let u = &self.codex_usage;
                lineas::usage_fields(&u.model, u.ctx, None, &u.limits, now, lang)
            }
        };
        if self.waiting.as_ref().is_some_and(|w| w.raccoon) {
            // Ruling R7. Es lo más importante del pie: se va al final.
            out.push(Field::Text {
                text: t(lang, "raccoon").into(),
                tone: Tone::Dim,
                pill: false,
                icon: None,
                keep: 7,
            });
        }
        out.extend(self.event(lang));
        out
    }

    /// Los vistazos de las piezas del uso en `fields`, los campos que dio `fields`. Sin agente, ninguno.
    fn vistazos(
        &self,
        fields: &[Field],
        limits: Option<&Capture>,
        now: SystemTime,
        lang: &str,
    ) -> Vec<Vistazo> {
        let de_la_cuenta;
        // Lo que se leyó otro día no es de hoy ni de esta semana: no sale.
        let gasto = self
            .gasto
            .as_ref()
            .filter(|(_, leido)| *leido >= Range::Today.start(now))
            .map(|(g, _)| g);
        let d = match (self.agent, &self.capture) {
            (Some(Agent::Claude), Some(c)) => {
                de_la_cuenta = lineas::limits(c, limits);
                Datos {
                    agente: "Claude Code",
                    model: &c.model,
                    model_id: &c.model_id,
                    ctx: c.ctx_used,
                    ctx_size: c.ctx_size,
                    cost: c.cost_usd,
                    duration: c.duration,
                    limits: &de_la_cuenta,
                    gasto,
                }
            }
            (Some(Agent::Codex), _) => {
                let u = &self.codex_usage;
                Datos {
                    agente: "Codex",
                    model: &u.model,
                    model_id: "",
                    ctx: u.ctx,
                    ctx_size: None,
                    cost: None,
                    duration: None,
                    limits: &u.limits,
                    gasto,
                }
            }
            _ => return Vec::new(),
        };
        vistazos::vistazos(fields, &d, now, lang)
    }

    /// Su estado, qué espera y desde cuándo. Un permiso que espera en el panel del agente gana a una pregunta que
    /// tiene el hook, y los dos a lo que dijo el agente.
    fn estado(&self) -> Option<(RunState, BlockedKind, SystemTime)> {
        match (&self.waiting, self.question) {
            (Some(w), _) => Some((RunState::Blocked, BlockedKind::Permission, w.at)),
            (None, Some(at)) => Some((RunState::Blocked, BlockedKind::Question, at)),
            (None, None) => Some((self.run?, self.kind, self.since)),
        }
    }

    /// El `Event` del pie: quién, su estado a secas y desde cuándo. Lo que dice con sus palabras mide lo que quiera: va
    /// en su panel (`Panes::said`). Sin estado, ninguno.
    fn event(&self, lang: &str) -> Option<Field> {
        let (run, kind, since) = self.estado()?;
        Some(Field::Event {
            state: Some(run),
            text: t(lang, describe(run, kind)).into(),
            time: clock(since),
            button: PANEL.into(),
            agent: self.agent?.name().into(),
            since: since.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs()),
            kind,
        })
    }
}

/// La clave del catálogo de un estado. El que espera sin decir qué, espera tu respuesta.
fn describe(run: RunState, kind: BlockedKind) -> &'static str {
    match (run, kind) {
        (RunState::Blocked, BlockedKind::Permission) => "pide-permiso",
        (RunState::Blocked, BlockedKind::Auth) => "espera-sesion",
        (RunState::Blocked, BlockedKind::Question | BlockedKind::None) => "espera-respuesta",
        (RunState::Working, _) => "trabajando",
        (RunState::Done, _) => "listo",
        (RunState::Error, _) => "error",
        (RunState::Idle, _) => "en-reposo",
    }
}

/// La hora local de `at`, «17:52», con `localtime_r`: la zona del sistema con su horario de verano, como el reloj de la
/// app (status.rs).
pub fn clock(at: SystemTime) -> String {
    local(at).map_or_else(String::new, |tm| {
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    })
}

/// La fecha y hora locales de `at` (`localtime_r`); también nombra los respaldos de instalar.rs.
pub fn local(at: SystemTime) -> Option<libc::tm> {
    let secs: libc::time_t = match at.duration_since(UNIX_EPOCH) {
        Ok(after) => libc::time_t::try_from(after.as_secs()).unwrap_or(libc::time_t::MAX),
        Err(before) => {
            -libc::time_t::try_from(before.duration().as_secs()).unwrap_or(libc::time_t::MAX)
        }
    };
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `localtime_r` solo lee `secs` y escribe en `tm`, los dos vivos durante la llamada; es la versión
    // reentrante, sin estado compartido entre hilos.
    let filled = unsafe { !libc::localtime_r(&secs, tm.as_mut_ptr()).is_null() };
    // SAFETY: `localtime_r` no devolvió nulo, así que llenó `tm`.
    filled.then(|| unsafe { tm.assume_init() })
}

/// Si el panel corre Claude Code: el `app` de su OSC 7501 (el encabezado de libghostty da `"claude-code"` de
/// ejemplo, sin confirmar en bytes reales) o el nombre del programa en primer plano. Ese nombre es `claude`, o su
/// versión a secas («2.1.341»): el instalador nativo nombra cada binario por su versión
/// (`~/.local/bin/claude` → `~/.local/share/claude/versions/2.1.341`) y en la Mac `proc_name` da ese nombre
/// (verificado con `ps -axo ucomm,comm` el 2026-12-10). La Task 7 suma la tercera señal: una captura de su línea de
/// estado con el `TSUBA_PANE` del panel.
fn is_claude(app: Option<&str>, program: Option<&str>) -> bool {
    app.is_some_and(|a| a.to_lowercase().starts_with("claude"))
        || program.is_some_and(|p| p == "claude" || is_version(p))
}

/// Tres números separados por puntos, sin nada más: «2.1.341».
fn is_version(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Lo que el aviso (avisos.rs) necesita de un panel con agente.
#[derive(Debug, PartialEq)]
pub struct Vista<'a> {
    pub agent: Agent,
    /// Como lo dice su pie: con qué espera y desde cuándo.
    pub estado: (RunState, BlockedKind, SystemTime),
    /// El `title` de su último OSC 7501; vacío si no dijo.
    pub title: &'a str,
    /// Lo último que dijo (`Panes::said`).
    pub said: Option<&'a str>,
}

/// Los paneles, por su `PaneRef`.
#[derive(Debug)]
pub struct Panes {
    each: BTreeMap<PaneRef, PaneState>,
    /// La captura de Claude Code con la lectura de límites más nueva, de cualquier sesión: los límites son de la
    /// cuenta.
    limits: Option<Capture>,
    /// El idioma de los campos del pie, el del `hello`.
    pub lang: &'static str,
}

impl Default for Panes {
    /// Sin `hello` todavía, en español.
    fn default() -> Panes {
        Panes {
            each: BTreeMap::new(),
            limits: None,
            lang: "es",
        }
    }
}

impl Panes {
    /// Un mensaje de la app. Devuelve las fichas y los campos del pie que cambiaron.
    pub fn apply(&mut self, msg: &ToPlugin, now: SystemTime) -> Vec<FromPlugin> {
        let pane = match msg {
            ToPlugin::PaneOpened { pane, cwd } => {
                let p = self
                    .each
                    .entry(pane.clone())
                    .or_insert_with(|| PaneState::new(None, now));
                if cwd.is_some() {
                    p.cwd.clone_from(cwd);
                }
                pane
            }
            ToPlugin::PaneClosed { pane } => {
                // La app ya quitó su ficha.
                self.each.remove(pane);
                return Vec::new();
            }
            ToPlugin::Cwd { pane, cwd } => {
                self.pane(pane, now).cwd = Some(cwd.clone());
                pane
            }
            ToPlugin::Foreground { pane, program } => {
                let p = self.pane(pane, now);
                match program.as_deref() {
                    // La shell volvió al primer plano: ningún agente corre ahí.
                    None => p.forget_agent(now),
                    Some("codex") => {
                        if p.agent != Some(Agent::Codex) {
                            p.forget_agent(now);
                            p.agent = Some(Agent::Codex);
                            p.codex_since = Some(now.checked_sub(CODEX_SLACK).unwrap_or(now));
                        }
                    }
                    Some(other) => {
                        if p.agent == Some(Agent::Codex) {
                            p.forget_agent(now);
                        }
                        if is_claude(None, Some(other)) {
                            p.agent = Some(Agent::Claude);
                        }
                    }
                }
                pane
            }
            ToPlugin::ProgramStatus {
                pane,
                id,
                app,
                state,
                kind,
                message,
                title,
                ..
            } => {
                let p = self.pane(pane, now);
                if is_claude(Some(app), None) {
                    p.agent = Some(Agent::Claude);
                }
                // Volver de `blocked` es el mismo turno.
                let turn = *state == RunState::Working
                    && !matches!(p.run, Some(RunState::Working | RunState::Blocked));
                if turn || !message.is_empty() {
                    p.notice = None;
                }
                p.set_run(Some(*state), *kind, now);
                p.told = now;
                p.message.clone_from(message);
                p.title.clone_from(title);
                p.status_id.clone_from(id);
                pane
            }
            ToPlugin::ProgramStatusClear { pane, id } => {
                let p = self.pane(pane, now);
                let under = p
                    .status_id
                    .strip_prefix(id.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
                if id.is_empty() || under {
                    p.clear(now);
                }
                pane
            }
            // El aviso va a su panel (`said`). El de Codex al terminar un turno, si su rollout no dijo nada, es además
            // su estado.
            ToPlugin::Notify { pane, title, body } => {
                let p = self.pane(pane, now);
                let text = if body.is_empty() { title } else { body };
                // El estado va antes: al dejar de esperar se lleva los avisos de la espera, y este es de después.
                if p.agent == Some(Agent::Codex) && !p.rollout {
                    p.set_run(Some(RunState::Done), BlockedKind::None, now);
                }
                // Sin agente es de otro programa. Uno que el agente mande antes de que se note que corre, se pierde.
                if p.agent.is_some() && !text.is_empty() {
                    p.notice = Some((text.clone(), now));
                }
                pane
            }
            // Se abrió el vistazo del gasto y se relee (`main::pide_al_consumo`): lo leído la vez anterior se va, y
            // mientras llega lo nuevo el vistazo dice solo lo de la sesión.
            ToPlugin::Vistazo { pane, id, .. } if id == vistazos::GASTO => {
                let Some(p) = self.each.get_mut(pane) else {
                    return Vec::new();
                };
                p.gasto = None;
                pane
            }
            // Ruling R10: el shell terminó el comando que corría el agente (los comandos del agente no mandan OSC
            // 133). Si no, un agente que muere sin limpiar su OSC 7501 dejaría la ficha en `working`.
            ToPlugin::CommandEnd { pane, .. } => {
                self.pane(pane, now).forget_agent(now);
                pane
            }
            ToPlugin::Hello { .. }
            | ToPlugin::Focus { .. }
            | ToPlugin::Shortcut { .. }
            | ToPlugin::Clicked { .. }
            | ToPlugin::LayerClosed { .. }
            | ToPlugin::ProjectOpened { .. }
            | ToPlugin::SettingsOpened { .. }
            | ToPlugin::Typed { .. }
            | ToPlugin::Vistazo { .. }
            | ToPlugin::Bye => return Vec::new(),
        };
        self.refresh(pane, now)
    }

    /// Una captura de la línea de estado de Claude Code. Va al panel de su `pane` (el `TSUBA_PANE` de donde corre) y
    /// lo marca como Claude (Ruling R2); sin panel se ignora. Si trae una lectura de límites más nueva que la conocida,
    /// cambia el anillo de todos los paneles con captura: los límites son de la cuenta.
    ///
    /// M7.1: una captura nunca crea un panel (uno cerrado no vuelve), y la escrita antes de que el panel olvidara a su
    /// agente (`CommandEnd`, la shell o Codex en primer plano) llegó tarde por el sondeo: no lo vuelve a marcar.
    pub fn capture(&mut self, c: Capture, now: SystemTime) -> Vec<FromPlugin> {
        let Some(pane) = c.pane.clone() else {
            return Vec::new();
        };
        let newer = (c.five_hour.is_some() || c.seven_day.is_some())
            && self.limits.as_ref().is_none_or(|l| c.at >= l.at);
        if newer {
            self.limits = Some(c.clone());
        }
        let current = self.each.get_mut(&pane).filter(|p| c.at >= p.forgot);
        if let Some(p) = current {
            if p.agent == Some(Agent::Codex) {
                // Codex ya no corre ahí. Un estado de 7501 que llegó sin saberse de quién era (su `app` no empezaba
                // con «claude») sí se queda: era de este Claude Code.
                p.forget_agent(now);
            }
            p.agent = Some(Agent::Claude);
            p.capture = Some(c);
        } else if !newer {
            return Vec::new();
        }
        if !newer {
            return self.refresh(&pane, now);
        }
        let all: Vec<PaneRef> = self
            .each
            .iter()
            .filter(|(_, p)| p.capture.is_some())
            .map(|(pane, _)| pane.clone())
            .collect();
        all.iter().flat_map(|p| self.refresh(p, now)).collect()
    }

    /// Lo que se leyó del rollout de Codex del panel. Devuelve las fichas y los campos del pie que cambiaron.
    pub fn codex(&mut self, pane: &str, events: &[CodexEvent], now: SystemTime) -> Vec<FromPlugin> {
        let Some(p) = self.each.get_mut(pane) else {
            return Vec::new();
        };
        if p.agent != Some(Agent::Codex) {
            return Vec::new();
        }
        for ev in events {
            p.rollout = true;
            match ev {
                CodexEvent::TaskStarted => {
                    p.set_run(Some(RunState::Working), BlockedKind::None, now)
                }
                CodexEvent::TaskComplete { .. } => {
                    p.set_run(Some(RunState::Done), BlockedKind::None, now)
                }
                CodexEvent::TokenCount { .. } | CodexEvent::Model(_) => p.codex_usage.sumar(ev),
            }
        }
        // Empezó otro turno y sigue. Uno que ya terminó se leyó tarde: el aviso puede ser el suyo. Los eventos no traen
        // hora: uno de este turno que llegó antes de leer su principio (hasta 1 s) también se va. Se acepta.
        if events.contains(&CodexEvent::TaskStarted) && p.run == Some(RunState::Working) {
            p.notice = None;
        }
        self.refresh(pane, now)
    }

    /// Los paneles con Codex en primer plano y carpeta conocida: dónde y desde cuándo buscar su rollout.
    pub fn codex_panes(&self) -> Vec<(PaneRef, PathBuf, SystemTime)> {
        self.each
            .iter()
            .filter(|(_, p)| p.agent == Some(Agent::Codex))
            .filter_map(|(pane, p)| Some((pane.clone(), p.cwd.clone()?, p.codex_since?)))
            .collect()
    }

    /// El agente que corre en el panel.
    pub fn agent(&self, pane: &str) -> Option<Agent> {
        self.each.get(pane)?.agent
    }

    /// La transcripción de Claude Code en el panel, según su última captura.
    pub fn transcript(&self, pane: &str) -> Option<&Path> {
        self.each.get(pane)?.capture.as_ref()?.transcript.as_deref()
    }

    /// El contexto que ha usado Claude Code en el panel, de 0 a 1, según su última captura.
    pub fn ctx(&self, pane: &str) -> Option<f32> {
        let usado = self.each.get(pane)?.capture.as_ref()?.ctx_used?;
        Some(lineas::ratio(usado))
    }

    /// La carpeta del agente del panel: la de su captura, o la del panel.
    pub fn dir(&self, pane: &str) -> Option<&Path> {
        let p = self.each.get(pane)?;
        p.capture
            .as_ref()
            .and_then(|c| c.cwd.as_deref())
            .or(p.cwd.as_deref())
    }

    /// Los paneles con Claude Code y transcripción conocida, y si su agente trabaja (`working` o `blocked`: a media
    /// respuesta).
    pub fn claude_transcripts(&self) -> Vec<(PaneRef, PathBuf, bool)> {
        self.each
            .iter()
            .filter(|(_, p)| p.agent == Some(Agent::Claude))
            .filter_map(|(pane, p)| {
                let path = p.capture.as_ref()?.transcript.clone()?;
                let busy = matches!(p.run, Some(RunState::Working | RunState::Blocked));
                Some((pane.clone(), path, busy))
            })
            .collect()
    }

    #[cfg(test)]
    pub fn get(&self, pane: &str) -> Option<&PaneState> {
        self.each.get(pane)
    }

    /// Si la app abrió ese panel.
    pub fn knows(&self, pane: &str) -> bool {
        self.each.contains_key(pane)
    }

    /// Los campos del pie del panel, como se mandan en su `Status`.
    pub fn fields(&self, pane: &str, now: SystemTime) -> Vec<Field> {
        self.each
            .get(pane)
            .map(|p| p.fields(self.limits.as_ref(), now, self.lang))
            .unwrap_or_default()
    }

    /// El estado del agente del panel.
    pub fn run(&self, pane: &str) -> Option<RunState> {
        self.each.get(pane)?.run
    }

    /// El estado del agente del panel como lo dice su pie: con qué espera y desde cuándo.
    pub fn estado(&self, pane: &str) -> Option<(RunState, BlockedKind, SystemTime)> {
        self.each.get(pane)?.estado()
    }

    /// Los paneles que abrió la app.
    pub fn refs(&self) -> impl Iterator<Item = &PaneRef> {
        self.each.keys()
    }

    /// Lo último que dijo el agente del panel y cuándo: su aviso, hasta que empieza otro turno, o el `message` de su
    /// estado. Va en su panel, no en el pie. Nada mientras espera un permiso: su tarjeta ya dice cuál.
    pub fn said(&self, pane: &str) -> Option<(&str, SystemTime)> {
        let p = self.each.get(pane)?;
        if p.agent.is_none() || p.waiting.is_some() {
            return None;
        }
        match &p.notice {
            Some((text, at)) => Some((text, *at)),
            None => (!p.message.is_empty()).then_some((p.message.as_str(), p.told)),
        }
    }

    /// Un permiso espera en el panel del agente (`Some`) o ya no (`None`). Devuelve los campos del pie si cambiaron.
    /// Una pregunta de permiso viene del hook de Claude Code: marca el panel como Claude si no corría nada conocido. No
    /// crea paneles.
    pub fn asking(
        &mut self,
        pane: &str,
        waiting: Option<Waiting>,
        now: SystemTime,
    ) -> Vec<FromPlugin> {
        let Some(p) = self.each.get_mut(pane) else {
            return Vec::new();
        };
        if waiting.is_some() && p.agent.is_none() {
            p.agent = Some(Agent::Claude);
        }
        // Ya no espera ese permiso: el aviso que llegó mientras tanto («necesita tu permiso») dejó de ser cierto.
        if let Some(was) = &p.waiting
            && waiting.as_ref().is_none_or(|w| w.at != was.at)
        {
            p.notice.take_if(|(_, at)| *at >= was.at);
        }
        p.waiting = waiting;
        self.refresh(pane, now)
    }

    /// Una pregunta espera en el hook de las preguntas (`Some`, desde cuándo) o ya no (`None`): la ficha y el pie dicen
    /// que espera tu respuesta. Devuelve los que cambiaron. Como `asking`: la pregunta viene del hook de Claude Code,
    /// marca el panel como Claude si no corría nada conocido, y no crea paneles.
    pub fn preguntando(
        &mut self,
        pane: &str,
        at: Option<SystemTime>,
        now: SystemTime,
    ) -> Vec<FromPlugin> {
        let Some(p) = self.each.get_mut(pane) else {
            return Vec::new();
        };
        if at.is_some() && p.agent.is_none() {
            p.agent = Some(Agent::Claude);
        }
        p.question = at;
        self.refresh(pane, now)
    }

    /// El gasto de hoy y la semana para el vistazo del gasto del panel, leído en `leido`: se queda hasta que su agente
    /// se va, se vuelve a abrir el vistazo o empieza otro día. Devuelve los vistazos si cambiaron. No crea paneles, y
    /// uno que llega cuando su agente ya se fue no se guarda.
    pub fn poner_gasto(
        &mut self,
        pane: &str,
        g: Gasto,
        leido: SystemTime,
        now: SystemTime,
    ) -> Vec<FromPlugin> {
        let Some(p) = self.each.get_mut(pane).filter(|p| p.agent.is_some()) else {
            return Vec::new();
        };
        p.gasto = Some((g, leido));
        self.refresh(pane, now)
    }

    /// Lo que el aviso necesita de un panel con agente y estado. Sin uno de los dos, nada.
    pub fn vista(&self, pane: &str) -> Option<Vista<'_>> {
        let p = self.each.get(pane)?;
        Some(Vista {
            agent: p.agent?,
            estado: p.estado()?,
            title: &p.title,
            said: self.said(pane).map(|(text, _)| text),
        })
    }

    fn pane(&mut self, pane: &str, now: SystemTime) -> &mut PaneState {
        self.each
            .entry(pane.to_owned())
            .or_insert_with(|| PaneState::new(None, now))
    }

    /// La ficha y los campos del pie del panel que cambiaron.
    fn refresh(&mut self, pane: &str, now: SystemTime) -> Vec<FromPlugin> {
        let mut out = self.badge(pane);
        out.extend(self.status(pane, now));
        out
    }

    /// Los campos del pie del panel y sus vistazos, los que no son los que ya se mandaron. Una lista vacía los quita.
    fn status(&mut self, pane: &str, now: SystemTime) -> Vec<FromPlugin> {
        let Panes { each, limits, lang } = self;
        let Some(p) = each.get_mut(pane) else {
            return Vec::new();
        };
        let fields = p.fields(limits.as_ref(), now, lang);
        let vistazos = p.vistazos(&fields, limits.as_ref(), now, lang);
        let mut out = Vec::new();
        if fields != p.shown_fields {
            p.shown_fields.clone_from(&fields);
            out.push(FromPlugin::Status {
                pane: pane.to_owned(),
                fields,
            });
        }
        if vistazos != p.shown_vistazos {
            p.shown_vistazos.clone_from(&vistazos);
            out.push(FromPlugin::Vistazos {
                pane: pane.to_owned(),
                vistazos,
            });
        }
        out
    }

    /// La ficha del panel, si no es la que ya se mandó.
    fn badge(&mut self, pane: &str) -> Vec<FromPlugin> {
        let Some(p) = self.each.get_mut(pane) else {
            return Vec::new();
        };
        // Como el pie: mientras un permiso o una pregunta esperan, la ficha dice que espera.
        let run = p.estado().map(|e| e.0);
        if p.shown == run {
            return Vec::new();
        }
        p.shown = run;
        vec![FromPlugin::Badge {
            pane: pane.to_owned(),
            state: run,
        }]
    }
}

#[cfg(test)]
mod tests {
    use tsuba_plugin::{Field, Tone};

    use super::*;
    use crate::ajustes::cuando;
    use crate::codex::Limit;
    use crate::lineas::Capture;

    const P: &str = "4127-3";

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
    }

    fn badge(state: Option<RunState>) -> Vec<FromPlugin> {
        vec![FromPlugin::Badge {
            pane: P.into(),
            state,
        }]
    }

    /// Solo las fichas: los campos del pie se prueban aparte.
    fn badges(out: Vec<FromPlugin>) -> Vec<FromPlugin> {
        out.into_iter()
            .filter(|m| matches!(m, FromPlugin::Badge { .. }))
            .collect()
    }

    fn status(app: &str, state: RunState, kind: BlockedKind) -> ToPlugin {
        ToPlugin::ProgramStatus {
            pane: P.into(),
            id: "s1".into(),
            app: app.into(),
            state,
            kind,
            progress: None,
            title: "Bash".into(),
            message: "cargo test".into(),
        }
    }

    fn opened(cwd: Option<&str>) -> Panes {
        let mut panes = Panes::default();
        let out = panes.apply(
            &ToPlugin::PaneOpened {
                pane: P.into(),
                cwd: cwd.map(PathBuf::from),
            },
            at(0),
        );
        assert!(out.is_empty(), "{out:?}");
        panes
    }

    fn foreground(program: Option<&str>) -> ToPlugin {
        ToPlugin::Foreground {
            pane: P.into(),
            program: program.map(str::to_owned),
        }
    }

    #[test]
    fn claude_state_follows_7501() {
        let mut panes = opened(Some("/r"));
        let working = status("claude-code", RunState::Working, BlockedKind::None);
        assert_eq!(
            badges(panes.apply(&working, at(1))),
            badge(Some(RunState::Working))
        );
        let p = panes.get(P).unwrap();
        assert_eq!(p.agent, Some(Agent::Claude));
        assert_eq!((p.message.as_str(), p.since), ("cargo test", at(1)));
        // El mismo estado otra vez no manda otra ficha.
        assert!(badges(panes.apply(&working, at(2))).is_empty());

        let asks = status("claude-code", RunState::Blocked, BlockedKind::Permission);
        assert_eq!(
            badges(panes.apply(&asks, at(3))),
            badge(Some(RunState::Blocked))
        );
        assert_eq!(panes.get(P).unwrap().kind, BlockedKind::Permission);

        // Un CLEAR de otro id no lo toca; el de un padre («s1» de «s1/x») o vacío sí.
        let clear = |id: &str| ToPlugin::ProgramStatusClear {
            pane: P.into(),
            id: id.into(),
        };
        assert!(badges(panes.apply(&clear("otro"), at(4))).is_empty());
        assert!(badges(panes.apply(&clear("s"), at(4))).is_empty());
        assert_eq!(badges(panes.apply(&clear("s1"), at(5))), badge(None));
        let p = panes.get(P).unwrap();
        assert_eq!((p.kind, p.message.as_str()), (BlockedKind::None, ""));
        let _ = panes.apply(&working, at(6));
        assert_eq!(badges(panes.apply(&clear(""), at(7))), badge(None));
    }

    #[test]
    fn claude_is_known_by_its_app_or_its_foreground() {
        let mut panes = opened(None);
        let _ = panes.apply(
            &status("Claude Code", RunState::Done, BlockedKind::None),
            at(1),
        );
        assert_eq!(panes.get(P).unwrap().agent, Some(Agent::Claude));

        // En la Mac el instalador nativo nombra el binario por su versión: `proc_name` da «2.1.341».
        for name in ["claude", "2.1.341", "10.0.2"] {
            let mut panes = opened(None);
            assert!(badges(panes.apply(&foreground(Some(name)), at(1))).is_empty());
            assert_eq!(panes.get(P).unwrap().agent, Some(Agent::Claude), "{name}");
        }
        for name in ["1.2", "v2.1.0", "2.1.341a", "2..1", "claude-x", "node"] {
            let mut panes = opened(None);
            let _ = panes.apply(&foreground(Some(name)), at(1));
            assert_eq!(panes.get(P).unwrap().agent, None, "{name}");
        }

        // Otro programa con OSC 7501 tiene ficha, pero no es un agente.
        let mut panes = opened(None);
        let out = panes.apply(&status("make", RunState::Working, BlockedKind::None), at(1));
        assert_eq!(out, badge(Some(RunState::Working)));
        assert_eq!(panes.get(P).unwrap().agent, None);
    }

    #[test]
    fn the_end_of_the_command_clears_the_agent() {
        // Ruling R10: Claude Code murió sin mandar CLEAR.
        let mut panes = opened(None);
        let _ = panes.apply(
            &status("claude-code", RunState::Working, BlockedKind::None),
            at(1),
        );
        let end = ToPlugin::CommandEnd {
            pane: P.into(),
            exit: Some(137),
        };
        assert_eq!(badges(panes.apply(&end, at(2))), badge(None));
        assert_eq!(panes.get(P).unwrap().agent, None);
        // La shell en primer plano también.
        let _ = panes.apply(
            &status("claude-code", RunState::Blocked, BlockedKind::Question),
            at(3),
        );
        assert_eq!(badges(panes.apply(&foreground(None), at(4))), badge(None));
        assert_eq!(panes.get(P).unwrap().agent, None);
    }

    #[test]
    fn codex_state_follows_its_rollout() {
        let mut panes = opened(Some("/r"));
        assert!(panes.codex_panes().is_empty());
        let _ = panes.apply(&foreground(Some("codex")), at(100));
        assert_eq!(
            panes.codex_panes(),
            [(P.to_owned(), PathBuf::from("/r"), at(100) - CODEX_SLACK)]
        );
        // Un `Foreground` repetido no mueve desde cuándo se busca.
        let _ = panes.apply(&foreground(Some("codex")), at(105));
        assert_eq!(panes.codex_panes()[0].2, at(100) - CODEX_SLACK);

        assert_eq!(
            badges(panes.codex(
                P,
                &[CodexEvent::Model("gpt-5".into()), CodexEvent::TaskStarted],
                at(101)
            )),
            badge(Some(RunState::Working))
        );
        assert_eq!(
            badges(panes.codex(P, &[CodexEvent::TaskComplete { duration_ms: 900 }], at(102))),
            badge(Some(RunState::Done))
        );
        // Con rollout, el aviso de Codex no cambia nada.
        let _ = panes.codex(P, &[CodexEvent::TaskStarted], at(103));
        let notify = ToPlugin::Notify {
            pane: P.into(),
            title: String::new(),
            body: "listo".into(),
        };
        assert!(badges(panes.apply(&notify, at(104))).is_empty());
        // Codex se fue del primer plano: sin ficha y sin rollout que seguir.
        assert_eq!(
            badges(panes.apply(&foreground(Some("vim")), at(110))),
            badge(None)
        );
        assert!(panes.codex_panes().is_empty());
        assert!(
            panes
                .codex(P, &[CodexEvent::TaskStarted], at(111))
                .is_empty()
        );
    }

    #[test]
    fn codex_without_rollout_is_done_by_its_notice() {
        let mut panes = opened(None);
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        // Sin carpeta no hay rollout que buscar.
        assert!(panes.codex_panes().is_empty());
        let notify = ToPlugin::Notify {
            pane: P.into(),
            title: String::new(),
            body: "listo".into(),
        };
        assert_eq!(
            badges(panes.apply(&notify, at(2))),
            badge(Some(RunState::Done))
        );
        // En un panel sin agente, un aviso no es un estado.
        let mut panes = opened(None);
        assert!(badges(panes.apply(&notify, at(2))).is_empty());
    }

    #[test]
    fn a_closed_pane_is_forgotten() {
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let out = panes.apply(&ToPlugin::PaneClosed { pane: P.into() }, at(2));
        assert!(out.is_empty());
        assert!(panes.get(P).is_none() && panes.codex_panes().is_empty());
    }

    fn capture(session: &str, pane: &str, five_hour: f32, at: SystemTime) -> Capture {
        Capture {
            session: session.into(),
            pane: Some(pane.into()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: Some(0.4),
            ctx_size: None,
            cost_usd: Some(1.0),
            duration: None,
            five_hour: Some(Limit {
                used: five_hour,
                window_minutes: 300,
                resets_at: Some(at + Duration::from_secs(3600)),
            }),
            seven_day: None,
            transcript: None,
            cwd: None,
            config: None,
            version: String::new(),
            at,
        }
    }

    /// El anillo del último `Status` de ese panel.
    fn ring(out: &[FromPlugin], pane: &str) -> Option<f32> {
        out.iter().rev().find_map(|m| match m {
            FromPlugin::Status { pane: p, fields } if p == pane => {
                fields.iter().find_map(|f| match f {
                    Field::Ring { ratio, .. } => Some(*ratio),
                    _ => None,
                })
            }
            _ => None,
        })
    }

    #[test]
    fn limits_take_the_newest_reading() {
        let mut panes = Panes::default();
        // Una captura no crea paneles (M7.1): los dos ya están abiertos.
        for pane in ["a", "b"] {
            let _ = panes.apply(
                &ToPlugin::PaneOpened {
                    pane: pane.into(),
                    cwd: None,
                },
                at(0),
            );
        }
        // La sesión vieja dijo 80 % en la ventana de 5 h; la nueva, después, 20 %.
        let out = panes.capture(capture("vieja", "a", 80.0, at(10)), at(10));
        assert_eq!(ring(&out, "a"), Some(0.8));
        let out = panes.capture(capture("nueva", "b", 20.0, at(20)), at(20));
        assert_eq!(ring(&out, "b"), Some(0.2));
        // Los límites son de la cuenta: el anillo de la vieja también dice 20 %.
        assert_eq!(ring(&out, "a"), Some(0.2));
        // Llega tarde una captura de la vieja escrita antes (en 5) con su 80 % y un costo: «la lectura más nueva» es la
        // captura escrita más reciente (la de b, en 20), no la última que llegó. El anillo sigue en 20 %.
        let mut old = capture("vieja", "a", 80.0, at(5));
        old.cost_usd = Some(2.0);
        let out = panes.capture(old, at(30));
        assert_eq!(ring(&out, "a"), Some(0.2));
    }

    /// Qué mandó, sin las fichas: `status` y `vistazos` con sus ids.
    fn sent(out: &[FromPlugin]) -> Vec<String> {
        out.iter()
            .filter_map(|m| match m {
                FromPlugin::Status { pane, .. } => Some(format!("status {pane}")),
                FromPlugin::Vistazos { pane, vistazos } => {
                    let ids: Vec<&str> = vistazos.iter().map(|v| v.id.as_str()).collect();
                    Some(format!("vistazos {pane} [{}]", ids.join(" ")))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn glances_are_sent_only_when_they_change() {
        let mut panes = opened(Some("/r"));
        let c = capture("s", P, 10.0, at(1));
        let out = panes.capture(c.clone(), at(1));
        assert_eq!(
            sent(&out),
            [
                format!("status {P}"),
                format!("vistazos {P} [ctx modelo limites gasto]")
            ]
        );
        // Lo mismo otra vez: nada.
        assert_eq!(sent(&panes.capture(c.clone(), at(1))), Vec::<String>::new());
        // Solo cambia lo que dice un vistazo (el tiempo de la sesión), no el pie: solo los vistazos.
        let mut later = c.clone();
        later.duration = Some(Duration::from_secs(600));
        later.at = at(2);
        let out = panes.capture(later, at(2));
        assert_eq!(
            sent(&out),
            [format!("vistazos {P} [ctx modelo limites gasto]")]
        );
        let Some(FromPlugin::Vistazos { vistazos, .. }) = out.last() else {
            panic!("{out:?}");
        };
        let modelo = vistazos.iter().find(|v| v.id == "modelo").unwrap();
        assert!(
            modelo.cifras.iter().any(|c| c.valor == "10 min"),
            "{modelo:?}"
        );
        // Sin agente: el pie y los vistazos se vacían, una sola vez.
        let end = ToPlugin::CommandEnd {
            pane: P.into(),
            exit: Some(0),
        };
        let out = panes.apply(&end, at(3));
        assert_eq!(
            sent(&out),
            [format!("status {P}"), format!("vistazos {P} []")]
        );
        assert_eq!(sent(&panes.apply(&end, at(4))), Vec::<String>::new());
        // Un panel que nunca tuvo agente no los manda.
        let mut quieto = opened(Some("/r"));
        let out = quieto.apply(&foreground(Some("vim")), at(1));
        assert_eq!(sent(&out), Vec::<String>::new());
    }

    /// Las cifras del vistazo del gasto de `pane` en lo que se mandó.
    fn cifras(out: &[FromPlugin], pane: &str) -> Vec<(String, String)> {
        let vistazos = out
            .iter()
            .find_map(|m| match m {
                FromPlugin::Vistazos { pane: p, vistazos } if p == pane => Some(vistazos),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{out:?}"));
        let gasto = vistazos.iter().find(|v| v.id == "gasto").unwrap();
        gasto
            .cifras
            .iter()
            .map(|c| (c.nombre.clone(), c.valor.clone()))
            .collect()
    }

    /// Lo de hoy, la semana y el proyecto que lee el vistazo del gasto.
    fn gasto_leido() -> crate::hoy::Gasto {
        crate::hoy::Gasto {
            hoy: Some(7.0),
            semana: Some(10.0),
            proyecto_hoy: Some(2.0),
        }
    }

    #[test]
    fn the_spend_goes_to_its_pane() {
        use crate::hoy::Gasto;

        let mut panes = Panes::default();
        for pane in ["p1", "p2"] {
            let _ = panes.apply(
                &ToPlugin::PaneOpened {
                    pane: pane.into(),
                    cwd: None,
                },
                at(0),
            );
            let _ = panes.capture(capture(&format!("s-{pane}"), pane, 10.0, at(1)), at(1));
        }
        let par = |nombre: &str, valor: &str| (nombre.to_owned(), valor.to_owned());
        let g = gasto_leido();
        let out = panes.poner_gasto("p1", g.clone(), at(2), at(2));
        // Solo los vistazos de p1: el pie no cambia y p2 tampoco.
        assert_eq!(sent(&out), ["vistazos p1 [ctx modelo limites gasto]"]);
        assert_eq!(
            cifras(&out, "p1"),
            [
                par("hoy", "$7.00"),
                par("esta semana", "$10.00"),
                par("este proyecto, hoy", "$2.00"),
            ]
        );
        // El mismo otra vez: nada.
        assert!(panes.poner_gasto("p1", g.clone(), at(2), at(2)).is_empty());
        // Sin lo del proyecto, esa cifra no sale.
        let sin = Gasto {
            proyecto_hoy: None,
            ..g.clone()
        };
        let out = panes.poner_gasto("p1", sin, at(2), at(2));
        assert_eq!(
            cifras(&out, "p1"),
            [par("hoy", "$7.00"), par("esta semana", "$10.00")]
        );
        // Un panel que la app no abrió no nace.
        assert!(panes.poner_gasto("p3", g.clone(), at(2), at(2)).is_empty());
        assert!(!panes.knows("p3"));
        // El gasto es del agente: cuando se va, se va con él, y uno que llega después no se guarda.
        let _ = panes.poner_gasto("p2", g.clone(), at(2), at(2));
        let end = ToPlugin::CommandEnd {
            pane: "p2".into(),
            exit: Some(0),
        };
        let _ = panes.apply(&end, at(3));
        assert!(panes.poner_gasto("p2", g, at(3), at(3)).is_empty());
        let out = panes.capture(capture("s-p2", "p2", 10.0, at(4)), at(4));
        assert_eq!(cifras(&out, "p2"), Vec::<(String, String)>::new());
    }

    #[test]
    fn yesterdays_spend_is_not_today() {
        use crate::consumo::Range;

        let ninguna = Vec::<(String, String)>::new();
        // Un día de verdad, en la zona del sistema: lo de ayer se leyó a las 23:00 y hoy es la 1:00.
        let medianoche = Range::Today.start(SystemTime::now());
        let hora = Duration::from_secs(3600);
        let (ayer, hoy, luego) = (medianoche - hora, medianoche + hora, medianoche + 2 * hora);
        let mut panes = opened(Some("/r"));
        let _ = panes.capture(capture("s", P, 10.0, ayer), ayer);
        let out = panes.poner_gasto(P, gasto_leido(), ayer, ayer);
        assert_eq!(cifras(&out, P).len(), 3, "{out:?}");
        // Pasada la medianoche, «hoy» ya no es ese: la primera captura de hoy lo quita.
        let out = panes.capture(capture("s", P, 10.0, hoy), hoy);
        assert_eq!(cifras(&out, P), ninguna);
        // Tampoco sale uno leído ayer que llega hoy.
        assert!(panes.poner_gasto(P, gasto_leido(), ayer, hoy).is_empty());
        // Uno leído hoy se queda todo el día.
        let _ = panes.poner_gasto(P, gasto_leido(), hoy, hoy);
        let out = panes.capture(capture("s", P, 20.0, luego), luego);
        assert_eq!(cifras(&out, P).len(), 3, "{out:?}");
    }

    #[test]
    fn reopening_the_spend_glance_forgets_the_old_figures() {
        let ninguna = Vec::<(String, String)>::new();
        let abre = |id: &str| ToPlugin::Vistazo {
            pane: P.into(),
            id: id.into(),
            dirs: vec![PathBuf::from("/Users/ana/kiosko-api")],
        };
        let mut panes = opened(Some("/r"));
        let _ = panes.capture(capture("s", P, 10.0, at(1)), at(1));
        let out = panes.poner_gasto(P, gasto_leido(), at(2), at(2));
        assert_eq!(cifras(&out, P).len(), 3, "{out:?}");
        // Otro vistazo no lo toca.
        assert!(panes.apply(&abre("ctx"), at(3)).is_empty());
        // Al reabrir el del gasto, lo leído antes se va mientras se relee: queda solo lo de la sesión.
        let out = panes.apply(&abre("gasto"), at(4));
        assert_eq!(cifras(&out, P), ninguna);
        // Hasta que llega lo nuevo.
        let out = panes.poner_gasto(P, gasto_leido(), at(5), at(5));
        assert_eq!(cifras(&out, P).len(), 3, "{out:?}");
        // Un panel que la app no abrió no nace.
        let otro = ToPlugin::Vistazo {
            pane: "p9".into(),
            id: "gasto".into(),
            dirs: Vec::new(),
        };
        assert!(panes.apply(&otro, at(6)).is_empty());
        assert!(!panes.knows("p9"));
    }

    #[test]
    fn a_capture_says_its_pane_runs_claude() {
        // Ruling R2, la tercera señal: un 7501 de un `app` que no se reconoce, y luego una captura de ese panel.
        let mut panes = opened(None);
        let _ = panes.apply(&status("cc", RunState::Working, BlockedKind::None), at(1));
        assert_eq!(panes.get(P).unwrap().agent, None);
        let out = panes.capture(capture("s", P, 10.0, at(2)), at(2));
        let p = panes.get(P).unwrap();
        assert_eq!(
            (p.agent, p.run),
            (Some(Agent::Claude), Some(RunState::Working))
        );
        assert!(badges(out).is_empty(), "la ficha no cambia");
        // Donde corría Codex, ahora corre Claude Code.
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let _ = panes.capture(capture("s", P, 10.0, at(2)), at(2));
        assert_eq!(panes.get(P).unwrap().agent, Some(Agent::Claude));
        assert!(panes.codex_panes().is_empty());
        // Una captura sin panel no toca nada.
        let mut outside = capture("s", P, 10.0, at(3));
        outside.pane = None;
        assert!(panes.capture(outside, at(3)).is_empty());
    }

    #[test]
    fn a_late_capture_does_not_bring_the_agent_back() {
        // M7.1: el sondeo de 1 s entrega tarde una captura escrita antes de que el panel olvidara a su agente.
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(
            &status("claude-code", RunState::Working, BlockedKind::None),
            at(1),
        );
        let end = ToPlugin::CommandEnd {
            pane: P.into(),
            exit: Some(0),
        };
        let _ = panes.apply(&end, at(10));
        let _ = panes.capture(capture("s", P, 10.0, at(9)), at(11));
        assert_eq!(panes.get(P).unwrap().agent, None, "tras CommandEnd");
        // La shell en primer plano, igual.
        let _ = panes.apply(&foreground(Some("claude")), at(20));
        let _ = panes.apply(&foreground(None), at(30));
        let _ = panes.capture(capture("s", P, 10.0, at(29)), at(31));
        assert_eq!(panes.get(P).unwrap().agent, None, "tras Foreground(None)");
        // Codex llegó al primer plano: una captura vieja de Claude Code no se lo quita.
        let _ = panes.apply(&foreground(Some("codex")), at(40));
        let _ = panes.capture(capture("s", P, 10.0, at(39)), at(41));
        assert_eq!(panes.get(P).unwrap().agent, Some(Agent::Codex));
        assert!(!panes.codex_panes().is_empty());
        // Una captura escrita después sí cuenta.
        let _ = panes.capture(capture("s", P, 10.0, at(50)), at(51));
        assert_eq!(panes.get(P).unwrap().agent, Some(Agent::Claude));
        // Un panel cerrado no vuelve por una captura.
        let _ = panes.apply(&ToPlugin::PaneClosed { pane: P.into() }, at(60));
        assert!(
            panes
                .capture(capture("s", P, 10.0, at(59)), at(61))
                .is_empty()
        );
        assert!(panes.get(P).is_none());
        // Ni uno que nunca se abrió.
        let _ = panes.capture(capture("s", "otro", 10.0, at(70)), at(70));
        assert!(panes.get("otro").is_none());
    }

    #[test]
    fn codex_tokens_out_of_range_do_not_overflow() {
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let huge = CodexEvent::TokenCount {
            input: 0,
            output: 0,
            last_input: u64::MAX,
            last_output: 5,
            context_window: Some(1),
            limits: Vec::new(),
        };
        let out = panes.codex(P, &[huge], at(2));
        // El contexto se acota a lleno.
        assert!(
            out.iter()
                .any(|m| matches!(m, FromPlugin::Status { fields, .. }
                if matches!(&fields[0], Field::Meter { ratio: 1.0, text, .. } if text == "100 %"))),
            "{out:?}"
        );
    }

    /// Los segundos de `since` de algo que empezó en `at(secs)`.
    fn epoch(secs: u64) -> Option<u64> {
        Some(1_000_000 + secs)
    }

    fn event(state: RunState, kind: BlockedKind, text: &str, agent: &str, secs: u64) -> Field {
        Field::Event {
            state: Some(state),
            text: text.into(),
            time: clock(at(secs)),
            button: PANEL.into(),
            agent: agent.into(),
            since: epoch(secs),
            kind,
        }
    }

    fn notify(body: &str) -> ToPlugin {
        ToPlugin::Notify {
            pane: P.into(),
            title: "Claude Code".into(),
            body: body.into(),
        }
    }

    #[test]
    fn the_event_says_who_and_since() {
        let mut panes = opened(None);
        // Un aviso sin estado no es un evento (C2).
        let _ = panes.apply(&foreground(Some("claude")), at(1));
        let _ = panes.apply(&notify("hola"), at(1));
        assert!(panes.fields(P, at(1)).is_empty());

        // Solo el estado, aunque el mensaje mida 256 letras.
        let mut working = status("claude-code", RunState::Working, BlockedKind::None);
        if let ToPlugin::ProgramStatus { message, .. } = &mut working {
            *message = "x".repeat(256);
        }
        let _ = panes.apply(&working, at(2));
        let trabaja = event(
            RunState::Working,
            BlockedKind::None,
            "Trabajando",
            "claude",
            2,
        );
        assert_eq!(panes.fields(P, at(2)), std::slice::from_ref(&trabaja));
        // Avisar otra vez lo mismo no mueve desde cuándo, ni manda otro pie; un aviso suelto, tampoco.
        assert!(panes.apply(&working, at(50)).is_empty());
        assert!(
            panes
                .apply(&notify("Listo para revisar"), at(60))
                .is_empty()
        );
        assert_eq!(panes.fields(P, at(60)), [trabaja]);

        // De un permiso a una pregunta es otro estado: empieza cuando cambia.
        let asks = |kind| status("claude-code", RunState::Blocked, kind);
        let _ = panes.apply(&asks(BlockedKind::Permission), at(70));
        let _ = panes.apply(&asks(BlockedKind::Permission), at(75));
        assert_eq!(
            panes.fields(P, at(75)),
            [event(
                RunState::Blocked,
                BlockedKind::Permission,
                "Pide permiso",
                "claude",
                70
            )]
        );
        let _ = panes.apply(&asks(BlockedKind::Question), at(80));
        assert_eq!(
            panes.fields(P, at(80)),
            [event(
                RunState::Blocked,
                BlockedKind::Question,
                "Espera tu respuesta",
                "claude",
                80
            )]
        );

        // Codex, por su rollout.
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let _ = panes.codex(P, &[CodexEvent::TaskStarted], at(3));
        let _ = panes.codex(P, &[CodexEvent::TaskStarted], at(9));
        assert_eq!(
            panes.fields(P, at(9)),
            [event(
                RunState::Working,
                BlockedKind::None,
                "Trabajando",
                "codex",
                3
            )]
        );

        // La shell vuelve: el pie se vacía.
        let out = panes.apply(&foreground(None), at(10));
        assert!(
            out.contains(&FromPlugin::Status {
                pane: P.into(),
                fields: Vec::new()
            }),
            "{out:?}"
        );
        // Un panel sin agente no tiene pie.
        let mut panes = opened(None);
        let out = panes.apply(&status("make", RunState::Working, BlockedKind::None), at(1));
        assert!(
            out.iter().all(|m| !matches!(m, FromPlugin::Status { .. })),
            "{out:?}"
        );
    }

    #[test]
    fn the_event_speaks_the_language_of_the_hello() {
        use BlockedKind::{Auth, None as Nada, Permission, Question};
        for (run, kind, es, en) in [
            (RunState::Working, Nada, "Trabajando", "Working"),
            (
                RunState::Blocked,
                Permission,
                "Pide permiso",
                "Needs permission",
            ),
            (
                RunState::Blocked,
                Question,
                "Espera tu respuesta",
                "Waiting for your answer",
            ),
            (
                RunState::Blocked,
                Nada,
                "Espera tu respuesta",
                "Waiting for your answer",
            ),
            (
                RunState::Blocked,
                Auth,
                "Espera que inicies sesión",
                "Waiting for you to sign in",
            ),
            (RunState::Done, Nada, "Listo", "Done"),
            (RunState::Error, Nada, "Error", "Error"),
            (RunState::Idle, Nada, "En reposo", "Idle"),
        ] {
            for (lang, text) in [("es", es), ("en", en)] {
                let mut panes = opened(None);
                panes.lang = lang;
                let _ = panes.apply(&status("claude-code", run, kind), at(1));
                assert_eq!(
                    panes.fields(P, at(1)),
                    [event(run, kind, text, "claude", 1)]
                );
            }
        }
    }

    #[test]
    fn a_waiting_permission_is_the_footer_event() {
        let mut panes = opened(None);
        let _ = panes.apply(
            &status("claude-code", RunState::Working, BlockedKind::None),
            at(1),
        );
        let waiting = |raccoon| Waiting { at: at(2), raccoon };
        // El pie; la ficha, si cambió, va antes.
        let fields = |out: &[FromPlugin]| match out {
            [
                FromPlugin::Badge { .. },
                FromPlugin::Status { pane, fields },
            ]
            | [FromPlugin::Status { pane, fields }]
                if pane == P =>
            {
                fields.clone()
            }
            other => panic!("{other:?}"),
        };
        // Desde cuándo espera, aunque el agente todavía no diga que se detuvo. La ficha también dice que espera.
        let pide = event(
            RunState::Blocked,
            BlockedKind::Permission,
            "Pide permiso",
            "claude",
            2,
        );
        let out = panes.asking(P, Some(waiting(false)), at(2));
        assert_eq!(badges(out.clone()), badge(Some(RunState::Blocked)));
        assert_eq!(fields(&out), std::slice::from_ref(&pide));
        // Un aviso después no lo tapa: el permiso es lo que importa.
        let out = panes.apply(&notify("Claude necesita tu permiso"), at(3));
        assert!(out.is_empty(), "{out:?}");
        // Con Raccoon, el pie lo dice, y es lo último que se va.
        for (lang, text) in [
            ("es", "Raccoon también pregunta"),
            ("en", "Raccoon is asking too"),
        ] {
            panes.lang = lang;
            let con_raccoon = fields(&panes.asking(P, Some(waiting(true)), at(2)));
            assert_eq!(
                con_raccoon[0],
                Field::Text {
                    text: text.into(),
                    tone: Tone::Dim,
                    pill: false,
                    icon: None,
                    keep: 7,
                }
            );
            assert_eq!(con_raccoon.len(), 2);
        }
        panes.lang = "es";
        // Contestado o retirado: el estado otra vez, desde que empezó, en el pie y en la ficha.
        let out = panes.asking(P, None, at(4));
        assert_eq!(badges(out.clone()), badge(Some(RunState::Working)));
        assert_eq!(
            fields(&out),
            [event(
                RunState::Working,
                BlockedKind::None,
                "Trabajando",
                "claude",
                1
            )]
        );
        // Un panel sin agente conocido pasa a ser de Claude Code; uno que la app no abrió no se crea.
        let mut panes = opened(None);
        assert!(panes.knows(P) && !panes.knows("otro"));
        assert_eq!(panes.agent(P), None);
        assert_eq!(
            fields(&panes.asking(P, Some(waiting(false)), at(2))).len(),
            1
        );
        assert_eq!(panes.agent(P), Some(Agent::Claude));
        assert!(panes.asking("otro", Some(waiting(false)), at(2)).is_empty());
        assert!(!panes.knows("otro"));
    }

    #[test]
    fn a_held_question_is_a_wait() {
        let mut panes = opened(None);
        let _ = panes.apply(
            &status("claude-code", RunState::Working, BlockedKind::None),
            at(1),
        );
        let espera = event(
            RunState::Blocked,
            BlockedKind::Question,
            "Espera tu respuesta",
            "claude",
            2,
        );
        let out = panes.preguntando(P, Some(at(2)), at(2));
        assert_eq!(
            out,
            [
                badge(Some(RunState::Blocked)).remove(0),
                FromPlugin::Status {
                    pane: P.into(),
                    fields: vec![espera],
                },
            ]
        );
        assert_eq!(
            panes.estado(P),
            Some((RunState::Blocked, BlockedKind::Question, at(2)))
        );
        // Contestada o soltada: el estado otra vez, desde que empezó.
        let out = panes.preguntando(P, None, at(3));
        assert_eq!(badges(out), badge(Some(RunState::Working)));
        assert_eq!(
            panes.estado(P),
            Some((RunState::Working, BlockedKind::None, at(1)))
        );
        // Un panel sin agente conocido pasa a ser de Claude Code; uno que la app no abrió no se crea.
        let mut panes = opened(None);
        let _ = panes.preguntando(P, Some(at(2)), at(2));
        assert_eq!(panes.agent(P), Some(Agent::Claude));
        assert!(panes.preguntando("otro", Some(at(2)), at(2)).is_empty());
        assert!(!panes.knows("otro"));
    }

    #[test]
    fn a_permission_wins_over_a_question() {
        let waiting = Some(Waiting {
            at: at(3),
            raccoon: false,
        });
        let permiso = Some((RunState::Blocked, BlockedKind::Permission, at(3)));
        let mut panes = opened(None);
        let _ = panes.apply(
            &status("claude-code", RunState::Working, BlockedKind::None),
            at(1),
        );
        let _ = panes.preguntando(P, Some(at(2)), at(2));
        let _ = panes.asking(P, waiting.clone(), at(3));
        assert_eq!(panes.estado(P), permiso);
        // En el otro orden, igual.
        let mut panes = opened(None);
        let _ = panes.asking(P, waiting, at(3));
        let _ = panes.preguntando(P, Some(at(4)), at(4));
        assert_eq!(panes.estado(P), permiso);
        // Contestado el permiso, la pregunta sigue esperando.
        let _ = panes.asking(P, None, at(5));
        assert_eq!(
            panes.estado(P),
            Some((RunState::Blocked, BlockedKind::Question, at(4)))
        );
    }

    #[test]
    fn the_title_of_7501_is_kept() {
        let mut panes = opened(None);
        let mut s = status("claude-code", RunState::Blocked, BlockedKind::Question);
        if let ToPlugin::ProgramStatus { title, .. } = &mut s {
            *title = "¿Fusiono Lados a main?".into();
        }
        let _ = panes.apply(&s, at(1));
        let vista = panes.vista(P).unwrap();
        assert_eq!(vista.agent, Agent::Claude);
        assert_eq!(
            vista.estado,
            (RunState::Blocked, BlockedKind::Question, at(1))
        );
        assert_eq!(vista.title, "¿Fusiono Lados a main?");
        assert_eq!(vista.said, Some("cargo test"));
        let clear = ToPlugin::ProgramStatusClear {
            pane: P.into(),
            id: String::new(),
        };
        let _ = panes.apply(&clear, at(2));
        assert_eq!(panes.get(P).unwrap().title, "");
        // Sin estado no hay nada que avisar; con una pregunta que espera, el título ya no está.
        assert!(panes.vista(P).is_none());
        let _ = panes.preguntando(P, Some(at(3)), at(3));
        assert_eq!(panes.vista(P).unwrap().title, "");
        // Sin agente, tampoco.
        assert!(opened(None).vista(P).is_none());
    }

    #[test]
    fn what_the_agent_said_is_its_message_or_its_notice() {
        let mut panes = opened(None);
        let working = status("claude-code", RunState::Working, BlockedKind::None);
        let _ = panes.apply(&working, at(1));
        assert_eq!(panes.said(P), Some(("cargo test", at(1))));
        // El que llegó después.
        let _ = panes.apply(&notify("Listo para revisar"), at(2));
        assert_eq!(panes.said(P), Some(("Listo para revisar", at(2))));
        let _ = panes.apply(&working, at(3));
        assert_eq!(panes.said(P), Some(("cargo test", at(3))));
        // Mientras espera un permiso, su tarjeta ya dice cuál.
        let waiting = Waiting {
            at: at(4),
            raccoon: false,
        };
        let _ = panes.asking(P, Some(waiting), at(4));
        assert_eq!(panes.said(P), None);
        let _ = panes.asking(P, None, at(5));
        // Un aviso que quedó atrás no vuelve cuando el estado se borra.
        let _ = panes.apply(&notify("Listo para revisar"), at(6));
        let _ = panes.apply(&working, at(7));
        let clear = ToPlugin::ProgramStatusClear {
            pane: P.into(),
            id: String::new(),
        };
        let _ = panes.apply(&clear, at(8));
        assert_eq!(panes.said(P), None);
        // Un aviso sin estado se queda; el que llegó sin agente no es suyo.
        let mut panes = opened(None);
        let _ = panes.apply(&notify("make terminó"), at(1));
        let _ = panes.apply(&foreground(Some("claude")), at(2));
        assert_eq!(panes.said(P), None);
        let _ = panes.apply(&notify("hola"), at(3));
        assert_eq!(panes.said(P), Some(("hola", at(3))));
    }

    #[test]
    fn a_codex_notice_lasts_until_the_next_turn() {
        use CodexEvent::{TaskComplete, TaskStarted};
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let fin = TaskComplete { duration_ms: 900 };
        // El rollout se lee cada segundo: el fin del turno llega después de su aviso, o antes.
        let _ = panes.codex(P, &[TaskStarted], at(2));
        let _ = panes.apply(&notify("Arreglé el pie"), at(3));
        let _ = panes.codex(P, std::slice::from_ref(&fin), at(4));
        assert_eq!(panes.said(P), Some(("Arreglé el pie", at(3))));
        let _ = panes.codex(P, &[TaskStarted], at(5));
        assert_eq!(panes.said(P), None);
        let _ = panes.codex(P, std::slice::from_ref(&fin), at(6));
        let _ = panes.apply(&notify("Arreglé la barra"), at(7));
        assert_eq!(panes.said(P), Some(("Arreglé la barra", at(7))));
        // Otro turno tan corto que se lee entero después de su aviso: no se lo lleva.
        let _ = panes.apply(&notify("Nada que arreglar"), at(8));
        let _ = panes.codex(P, &[TaskStarted, fin.clone()], at(9));
        assert_eq!(panes.said(P), Some(("Nada que arreglar", at(8))));
        // El fin de un turno y el principio del siguiente, leídos juntos, sí.
        let _ = panes.codex(P, &[fin, TaskStarted], at(10));
        assert_eq!(panes.said(P), None);
        // Un turno que se cortó sin decir que terminó: el siguiente también se lo lleva.
        let _ = panes.apply(&notify("¿Corro las pruebas?"), at(11));
        let _ = panes.codex(P, &[TaskStarted], at(12));
        assert_eq!(panes.said(P), None);
        // El aviso que termina el turno lo saca de la espera y se queda: es de después.
        let mut panes = opened(None);
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let espera = status("codex", RunState::Blocked, BlockedKind::Permission);
        let _ = panes.apply(&espera, at(2));
        let _ = panes.apply(&notify("Arreglé el pie"), at(3));
        assert_eq!(panes.run(P), Some(RunState::Done));
        assert_eq!(panes.said(P), Some(("Arreglé el pie", at(3))));
    }

    #[test]
    fn a_claude_notice_lasts_until_the_next_turn() {
        let mut panes = opened(None);
        let callado = |run| {
            let mut s = status("claude-code", run, BlockedKind::None);
            if let ToPlugin::ProgramStatus { message, .. } = &mut s {
                message.clear();
            }
            s
        };
        let _ = panes.apply(&callado(RunState::Working), at(1));
        let _ = panes.apply(&notify("Arreglé el pie"), at(2));
        // Su turno sigue y termina: el aviso se queda.
        for (run, secs) in [(RunState::Working, 3), (RunState::Done, 4)] {
            let _ = panes.apply(&callado(run), at(secs));
            assert_eq!(panes.said(P), Some(("Arreglé el pie", at(2))), "{run:?}");
        }
        // Otro turno se lo lleva.
        let _ = panes.apply(&callado(RunState::Working), at(5));
        assert_eq!(panes.said(P), None);
    }

    #[test]
    fn a_notice_of_a_permission_goes_with_it() {
        let espera = |secs| {
            Some(Waiting {
                at: at(secs),
                raccoon: false,
            })
        };
        // Claude nunca dijo `blocked`: solo se sabe por la pregunta de su hook.
        let mut panes = opened(None);
        let _ = panes.apply(&foreground(Some("claude")), at(1));
        let _ = panes.asking(P, espera(2), at(2));
        let _ = panes.apply(&notify("Claude necesita tu permiso"), at(3));
        // La misma pregunta otra vez no es una respuesta.
        let _ = panes.asking(P, espera(2), at(4));
        let _ = panes.asking(P, None, at(5));
        assert_eq!(panes.said(P), None);
        // Con otra pregunta en su lugar, el aviso de la primera tampoco queda.
        let _ = panes.asking(P, espera(6), at(6));
        let _ = panes.apply(&notify("Claude necesita tu permiso"), at(7));
        let _ = panes.asking(P, espera(8), at(8));
        let _ = panes.asking(P, None, at(9));
        assert_eq!(panes.said(P), None);
        // Uno de antes de que esperara sigue siendo cierto.
        let _ = panes.apply(&notify("Arreglé el pie"), at(10));
        let _ = panes.asking(P, espera(11), at(11));
        let _ = panes.asking(P, None, at(12));
        assert_eq!(panes.said(P), Some(("Arreglé el pie", at(10))));
    }

    #[test]
    fn a_notice_of_a_blocked_claude_goes_with_it() {
        // Claude sí dice `blocked` y no hay hook: solo se sabe por su estado.
        let callado = |run| {
            let mut s = status("claude-code", run, BlockedKind::Permission);
            if let ToPlugin::ProgramStatus { message, .. } = &mut s {
                message.clear();
            }
            s
        };
        let limpio = ToPlugin::ProgramStatusClear {
            pane: P.into(),
            id: String::new(),
        };
        for despues in [
            callado(RunState::Working),
            callado(RunState::Done),
            callado(RunState::Idle),
            limpio,
        ] {
            let mut panes = opened(None);
            let _ = panes.apply(&callado(RunState::Working), at(1));
            let _ = panes.apply(&callado(RunState::Blocked), at(2));
            let _ = panes.apply(&notify("Claude necesita tu permiso"), at(3));
            // Avisar otra vez que espera no es dejar de esperar.
            let _ = panes.apply(&callado(RunState::Blocked), at(4));
            assert!(panes.said(P).is_some());
            let _ = panes.apply(&despues, at(5));
            assert_eq!(panes.said(P), None, "{despues:?}");

            // Uno de antes del permiso es del mismo turno y sigue siendo cierto.
            let mut panes = opened(None);
            let _ = panes.apply(&callado(RunState::Working), at(1));
            let _ = panes.apply(&notify("Arreglé el pie"), at(2));
            let _ = panes.apply(&callado(RunState::Blocked), at(3));
            let _ = panes.apply(&despues, at(4));
            let pie = Some(("Arreglé el pie", at(2)));
            assert_eq!(panes.said(P), pie, "{despues:?}");
        }
        // De un permiso a una pregunta sigue esperando: al salir se van los avisos de toda la espera.
        let mut panes = opened(None);
        let _ = panes.apply(&callado(RunState::Working), at(1));
        let _ = panes.apply(&callado(RunState::Blocked), at(2));
        let _ = panes.apply(&notify("Claude necesita tu permiso"), at(3));
        let mut pregunta = callado(RunState::Blocked);
        if let ToPlugin::ProgramStatus { kind, .. } = &mut pregunta {
            *kind = BlockedKind::Question;
        }
        let _ = panes.apply(&pregunta, at(4));
        let _ = panes.apply(&callado(RunState::Working), at(5));
        assert_eq!(panes.said(P), None);
    }

    #[test]
    fn codex_fields_come_from_its_rollout() {
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let resets = at(1) + Duration::from_secs(2 * 86_400 + 60);
        let out = panes.codex(
            P,
            &[
                CodexEvent::Model("gpt-5-codex".into()),
                CodexEvent::TokenCount {
                    input: 9000,
                    output: 100,
                    last_input: 60_000,
                    last_output: 8_000,
                    context_window: Some(272_000),
                    limits: vec![
                        Limit {
                            used: 3.0,
                            window_minutes: 300,
                            resets_at: None,
                        },
                        Limit {
                            used: 40.0,
                            window_minutes: 10080,
                            resets_at: Some(resets),
                        },
                    ],
                },
            ],
            at(1),
        );
        let fields = out
            .iter()
            .find_map(|m| match m {
                FromPlugin::Status { fields, .. } => Some(fields.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            fields,
            [
                Field::Meter {
                    label: "CTX".into(),
                    ratio: 0.25,
                    text: "25 %".into(),
                    bar: true,
                    tip: String::new(),
                    keep: 6,
                },
                Field::Text {
                    text: "gpt-5-codex".into(),
                    tone: Tone::Ink,
                    pill: true,
                    icon: None,
                    keep: 4,
                },
                Field::Meter {
                    label: "5 h".into(),
                    ratio: 0.03,
                    text: "3 %".into(),
                    bar: false,
                    tip: String::new(),
                    keep: 3,
                },
                // Codex no tiene costo en dinero: sin «$».
                Field::Ring {
                    ratio: 0.4,
                    before: "7 d".into(),
                    after: "40 %".into(),
                    tip: format!("se reinicia {}", cuando(resets, at(1), "es", false)),
                    keep: 2,
                },
            ]
        );
    }

    #[test]
    fn codex_glances_have_no_spend() {
        // Codex no da costo ni id del modelo ni tamaño de la ventana: su vistazo del modelo se presenta como Codex, y no
        // hay vistazo del gasto aunque se haya leído uno.
        let mut panes = opened(Some("/r"));
        let _ = panes.apply(&foreground(Some("codex")), at(1));
        let _ = panes.poner_gasto(P, gasto_leido(), at(1), at(1));
        let out = panes.codex(
            P,
            &[
                CodexEvent::Model("gpt-5-codex".into()),
                CodexEvent::TokenCount {
                    input: 9000,
                    output: 100,
                    last_input: 60_000,
                    last_output: 8_000,
                    context_window: Some(272_000),
                    limits: vec![Limit {
                        used: 3.0,
                        window_minutes: 300,
                        resets_at: None,
                    }],
                },
            ],
            at(2),
        );
        assert_eq!(
            sent(&out),
            [
                format!("status {P}"),
                format!("vistazos {P} [ctx modelo limites]")
            ]
        );
        let Some(FromPlugin::Vistazos { vistazos, .. }) = out.last() else {
            panic!("{out:?}");
        };
        let modelo = vistazos.iter().find(|v| v.id == "modelo").unwrap();
        assert_eq!(
            (modelo.titulo.as_str(), modelo.pista.as_str()),
            ("gpt-5-codex", "Una sesión de Codex en la terminal.")
        );
        assert_eq!(
            modelo.cifras,
            Vec::new(),
            "sin id, ventana ni tiempo de la sesión"
        );
    }
}
