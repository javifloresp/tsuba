//! El panel del agente (⌘J o el `Event` del pie): una capa que sube desde el pie con los turnos y los pasos del agente
//! del panel con foco (boceto `.agent`).
//!
//! - **Encabezado:** «AGENTE», «claude · <carpeta>», la línea de tiempo (un tick por paso, de `max(4, secs × 1.6)` px)
//!   y los chips Todo, Pasos, Archivos y Errores.
//! - **Lista:** con Todo, cada turno y sus pasos; con los demás filtros, solo los pasos que pasan (Pasos: todos;
//!   Archivos: los que tienen archivo, o un Bash que tocó alguno; Errores: los que fallaron). La cola (`tail`)
//!   va al final con cualquier filtro: lo último que dijo el agente (`Panes::said`) y su permiso (Task 10).
//! - **Clic en un paso o su tick:** lo marca (otro clic lo desmarca) y abre su detalle debajo. Read abre además su vista
//!   previa en la línea donde empezó a leer; un Write sin diff, la del archivo. **En un archivo:** su vista previa.
//!   **En un chip:** filtra. Una vista previa tapa el panel: el plugin lo da por cerrado en ese momento y no manda
//!   nada más de él hasta el siguiente ⌘J (o clic en el pie), que lo abre con el paso marcado.
//!
//! Se muestran los últimos `SHOW_STEPS` pasos (y a lo más `SHOW_TURNS` turnos), con textos de una línea cortados a
//! `MAX_TEXT` caracteres y diffs de `MAX_DIFF` líneas: la hoja más grande (todos sus textos al tope, en caracteres de 4
//! bytes) pesa unos 450 KB, menos de la mitad de `MAX_LINE` (1 MiB). Lo prueba `the_sheet_stays_small`.
//!
//! Codex: su rollout da turnos (`task_started`, `task_complete` con su duración) pero no pasos ni tu mensaje con
//! claves verificadas (investigacion-fuentes.md, §5); el panel muestra solo sus turnos, con la hora en que se leyeron.
//!
//! M4.7: tras un `LayerClosed` (Esc, un clic fuera u otra capa encima) no se manda más la hoja hasta que se vuelva a
//! abrir: la app abriría otra vez una capa que no está arriba.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tsuba_plugin::{
    Anchor, Big, Card, Chip, Field, FromPlugin, LayerId, PaneRef, Row, RunState, Sheet, Tick,
    ToPlugin, Tone,
};

use crate::codex::CodexEvent;
use crate::estado::{Agent, PANEL, Panes, clock};
use crate::idioma;
use crate::transcripcion::{Detail, KEEP_TURNS, MAX_TEXT, Step, Turn, cut};

/// El id de la capa.
pub const LAYER: &str = "agente";
/// Lo más alto que sube (boceto `.agent`).
const MAX_H: f32 = 390.0;
/// Los pasos que se muestran: los últimos.
pub const SHOW_STEPS: usize = 120;
/// Los turnos que se muestran, aunque no tengan pasos.
const SHOW_TURNS: usize = 60;
/// El tick más ancho: el tope de la app (sheet_spec.rs, `TICK_MAX`).
const TICK_MAX: f32 = 120.0;
/// El grabado de la ficha (`Card::art`): un nombre de la app, en minúsculas.
const ART: &str = "estoico";

/// Los botones: `paso:<id>` (un paso o su tick), `archivo:<id>` (su archivo), `tocado:<n>:<id>` (el archivo `n` que
/// tocó un Bash) y `filtro:<nombre>`. `<id>` es el del `tool_use`.
const STEP: &str = "paso:";
const FILE: &str = "archivo:";
const TOUCHED: &str = "tocado:";
const CHIP: &str = "filtro:";

const NO_FOCUS: &str = "Ningún panel tiene el foco.";
const NO_AGENT: &str = "Este panel no corre Claude Code ni Codex.";
const READING: &str = "Leyendo la transcripción…";

/// Qué pasos muestra la lista.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Steps,
    Files,
    Errors,
}

impl Filter {
    /// Cada filtro con su chip y su nombre en el botón.
    const CHIPS: [(Filter, &'static str, &'static str); 4] = [
        (Filter::All, "Todo", "todo"),
        (Filter::Steps, "Pasos", "pasos"),
        (Filter::Files, "Archivos", "archivos"),
        (Filter::Errors, "Errores", "errores"),
    ];

    fn keeps(self, s: &Step) -> bool {
        match self {
            Filter::All | Filter::Steps => true,
            Filter::Files => {
                s.file.is_some()
                    || matches!(&s.detail, Detail::Bash { files, .. } if !files.is_empty())
            }
            Filter::Errors => s.error,
        }
    }

    /// Lo que dice la lista cuando el filtro no deja ningún paso.
    fn empty(self) -> &'static str {
        match self {
            Filter::All | Filter::Steps => "Todavía no hay pasos.",
            Filter::Files => "Ningún paso tocó archivos.",
            Filter::Errors => "Ningún paso falló.",
        }
    }
}

/// La hoja del panel con los turnos `t`: los últimos `SHOW_STEPS` pasos, filtrados, con el detalle del paso `marked`
/// (su índice entre todos los pasos de `t`, en orden) debajo de él, y `tail` al final. El título lo pone quien la
/// llama.
pub fn sheet(t: &[Turn], filter: Filter, marked: Option<usize>, tail: Vec<Row>) -> Sheet {
    let (first, skip) = window(t);
    let before: usize = t[..first].iter().map(|t| t.steps.len()).sum();
    let mut rows = Vec::new();
    if before + skip > 0 {
        rows.push(note(
            format!("{} pasos anteriores no se muestran.", before + skip),
            Tone::Dim,
        ));
    } else if first > 0 {
        rows.push(note(
            format!("{first} turnos anteriores no se muestran."),
            Tone::Dim,
        ));
    }
    let mut ticks = Vec::new();
    let mut shown = 0;
    let mut index = before;
    for (n, turn) in t.iter().enumerate().skip(first) {
        if filter == Filter::All {
            rows.push(turn_row(turn));
        }
        let from = if n == first { skip } else { 0 };
        index += from;
        for step in &turn.steps[from..] {
            let is_marked = marked == Some(index);
            index += 1;
            ticks.push(tick(step, is_marked));
            if filter.keeps(step) {
                shown += 1;
                rows.push(step_row(step, is_marked));
                if is_marked {
                    rows.extend(detail(step));
                }
            }
        }
    }
    if t.is_empty() {
        rows.push(note("Todavía no hay turnos.".into(), Tone::Dim));
    } else if shown == 0 && filter != Filter::All {
        rows.push(note(filter.empty().into(), Tone::Dim));
    }
    rows.extend(tail);
    Sheet {
        label: "AGENTE".into(),
        title: String::new(),
        ticks,
        chips: Filter::CHIPS
            .iter()
            .map(|(f, text, key)| Chip {
                text: (*text).into(),
                pressed: *f == filter,
                button: format!("{CHIP}{key}"),
            })
            .collect(),
        rows,
        max_h: MAX_H,
        split: None,
        card: None,
        ledger: None,
    }
}

/// Lo que se ve de `t`: desde qué turno, y cuántos pasos de ese primer turno no caben.
fn window(t: &[Turn]) -> (usize, usize) {
    let mut first = t.len();
    let mut count = 0;
    while first > 0 && t.len() - first < SHOW_TURNS && count < SHOW_STEPS {
        first -= 1;
        count += t[first].steps.len();
    }
    (first, count.saturating_sub(SHOW_STEPS))
}

/// La ficha del agente `who` (boceto `.agente`): su carpeta y su modelo, lo que lleva el último turno de `turns` y su
/// contexto. El modelo y los renglones salen de `fields`, los del pie (`PaneState::fields`), para que la ficha y el
/// pie digan lo mismo: la pastilla es el modelo, el `Meter` «CTX» es «usado», cada límite es su ventana («5 horas», «7
/// días») y el texto que empieza con «$», «costo».
pub fn card(
    who: &str,
    dir: Option<&str>,
    fields: &[Field],
    run: Option<RunState>,
    turns: &[Turn],
    now: SystemTime,
) -> Card {
    let model = fields.iter().find_map(|f| match f {
        Field::Text {
            text, pill: true, ..
        } => Some(text.as_str()),
        _ => None,
    });
    let rows = fields
        .iter()
        .filter_map(|f| {
            let (name, value) = match f {
                Field::Meter { label, text, .. } if label == "CTX" => ("usado".to_owned(), text),
                Field::Meter {
                    label: window,
                    text: used,
                    ..
                }
                | Field::Ring {
                    before: window,
                    after: used,
                    ..
                } => (spelled(window), used),
                Field::Text {
                    text, pill: false, ..
                } if text.starts_with('$') => ("costo".to_owned(), text),
                _ => return None,
            };
            Some((name, value.clone(), Tone::Dim))
        })
        .collect();
    let big = turns.last().map(|turn| {
        let going = matches!(run, Some(RunState::Working | RunState::Blocked));
        let lasted = match turn.duration {
            Some(d) if !going => d,
            _ => now.duration_since(turn.at).unwrap_or_default(),
        };
        let mut note = match turn.steps.len() {
            0 => Vec::new(),
            1 => vec!["1 paso".to_owned()],
            n => vec![format!("{n} pasos")],
        };
        note.push(format!("desde las {}", clock(turn.at)));
        Big {
            label: match run {
                Some(RunState::Working) => "Trabajando",
                Some(RunState::Blocked) => "Espera",
                Some(RunState::Done) => "Terminó",
                Some(RunState::Error) => "Falló",
                Some(RunState::Idle) | None => "En espera",
            }
            .into(),
            value: span(lasted),
            note: note.join(" · "),
        }
    });
    let (first, skip) = window(turns);
    Card {
        kanji: Some('言'),
        label: "言 · Agente".into(),
        title: who.to_owned(),
        sub: cut(
            dir.into_iter().chain(model).collect::<Vec<_>>().join(" · "),
            MAX_TEXT,
        ),
        big,
        section: "Contexto".into(),
        rows,
        since: turns[first..]
            .iter()
            .flat_map(|t| &t.steps)
            .nth(skip)
            .map_or_else(String::new, |s| clock(s.at)),
        art: Some(ART.into()),
    }
}

/// El nombre de una ventana dicho entero: «7 d» es «7 días» y «5 h», «5 horas». Otro queda como está.
fn spelled(window: &str) -> String {
    let Some((n, unit)) = window.split_once(' ') else {
        return window.to_owned();
    };
    let unit = match (n, unit) {
        ("1", "d") => "día",
        (_, "d") => "días",
        ("1", "h") => "hora",
        (_, "h") => "horas",
        _ => return window.to_owned(),
    };
    format!("{n} {unit}")
}

/// «TÚ», tu mensaje y «17:50 · 5 pasos · 2 min».
fn turn_row(turn: &Turn) -> Row {
    let mut meta = vec![clock(turn.at)];
    match turn.steps.len() {
        0 => {}
        1 => meta.push("1 paso".into()),
        n => meta.push(format!("{n} pasos")),
    }
    if let Some(d) = turn.duration {
        meta.push(span(d));
    }
    Row::Turn {
        who: "TÚ".into(),
        text: if turn.you.is_empty() {
            "…".into()
        } else {
            cut(turn.you.clone(), MAX_TEXT)
        },
        meta: meta.join(" · "),
    }
}

fn step_row(step: &Step, marked: bool) -> Row {
    let (mark, tone) = mark(step);
    let when = if step.done {
        format!("{} · {}", clock(step.at), minutes(step.secs))
    } else {
        clock(step.at)
    };
    Row::Step {
        mark: mark.into(),
        tone,
        what: cut(step.what.clone(), MAX_TEXT),
        file: step
            .file
            .as_deref()
            .map(|f| (name(f), format!("{FILE}{}", step.id))),
        note: cut(step.note.clone(), MAX_TEXT),
        when,
        button: Some(format!("{STEP}{}", step.id)),
        marked,
    }
}

/// «✓» en verde, «!» en ámbar si falló, «·» en el acento mientras corre.
fn mark(step: &Step) -> (&'static str, Tone) {
    if !step.done {
        ("·", Tone::Accent)
    } else if step.error {
        ("!", Tone::Amber)
    } else {
        ("✓", Tone::Green)
    }
}

/// El tick del paso: claro si está marcado, ámbar si falló, el acento mientras corre.
fn tick(step: &Step, marked: bool) -> Tick {
    let width = step.secs * 1.6;
    let tone = if marked {
        Tone::Ink
    } else if step.error {
        Tone::Amber
    } else if !step.done {
        Tone::Accent
    } else {
        Tone::Dim
    };
    Tick {
        width: if width.is_finite() {
            width.clamp(4.0, TICK_MAX)
        } else {
            4.0
        },
        tone,
        hollow: false,
        button: Some(format!("{STEP}{}", step.id)),
    }
}

/// Los renglones del detalle de un paso marcado.
fn detail(step: &Step) -> Vec<Row> {
    match &step.detail {
        Detail::Edit { hunks } if hunks.is_empty() => vec![note(
            "El transcript no trae el diff: la vista previa muestra el archivo.".into(),
            Tone::Dim,
        )],
        Detail::Edit { hunks } => vec![Row::Diff {
            lines: hunks.clone(),
        }],
        Detail::Bash { exit, tail, files } => {
            let code = match (exit, step.error) {
                (Some(n), _) => format!("código {n}"),
                (None, true) => "falló".into(),
                (None, false) => "✓".into(),
            };
            let tone = if step.error { Tone::Amber } else { Tone::Green };
            let mut rows = vec![note(format!("{code} · {}", minutes(step.secs)), tone)];
            if !tail.is_empty() {
                rows.push(Row::Diff {
                    lines: tail.iter().map(|l| (' ', l.clone())).collect(),
                });
            }
            rows.extend(files.iter().enumerate().map(|(n, f)| Row::Step {
                mark: "·".into(),
                tone: Tone::Dim,
                what: "Tocó".into(),
                file: Some((name(f), format!("{TOUCHED}{n}:{}", step.id))),
                note: String::new(),
                when: String::new(),
                button: None,
                marked: false,
            }));
            rows
        }
        Detail::Read { .. } | Detail::Other => Vec::new(),
    }
}

fn note(text: String, tone: Tone) -> Row {
    Row::Note { text, tone }
}

/// El nombre de un archivo, sin su carpeta.
fn name(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy());
    cut(name.into_owned(), MAX_TEXT)
}

/// «0:06», «12:41».
fn minutes(secs: f32) -> String {
    let total = if secs.is_finite() {
        secs.max(0.0).round().min(f32::from(u16::MAX) * 60.0) as u64
    } else {
        0
    };
    format!("{}:{:02}", total / 60, total % 60)
}

/// «40 s», «2 min», «1 h 5 min».
pub(crate) fn span(d: Duration) -> String {
    match d.as_secs() {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s / 60),
        s if (s / 60) % 60 == 0 => format!("{} h", s / 3600),
        s => format!("{} h {} min", s / 3600, (s / 60) % 60),
    }
}

/// El índice entre todos los pasos de `t` del paso `id`.
fn index(t: &[Turn], id: Option<&str>) -> Option<usize> {
    let id = id?;
    t.iter().flat_map(|t| &t.steps).position(|s| s.id == id)
}

fn find<'a>(t: &'a [Turn], id: &str) -> Option<&'a Step> {
    t.iter().flat_map(|t| &t.steps).find(|s| s.id == id)
}

/// El estado del panel: si está abierto, de qué panel (el que tiene el foco), su filtro y su paso marcado, y lo último
/// que se leyó de cada agente.
#[derive(Debug, Default)]
pub struct Panel {
    focus: Option<PaneRef>,
    open: bool,
    filter: Filter,
    /// El `id` del paso marcado.
    marked: Option<String>,
    /// La última hoja que se mandó: una igual no se vuelve a mandar.
    shown: Option<Sheet>,
    /// Lo último que se leyó de cada transcripción de Claude Code, con su ruta.
    claude: BTreeMap<PaneRef, (PathBuf, Vec<Turn>)>,
    /// Los turnos de Codex de cada panel, de su rollout.
    codex: BTreeMap<PaneRef, Vec<Turn>>,
    /// Lo que va al final de la hoja de cada panel: la tarjeta de su permiso (permisos.rs).
    tails: BTreeMap<PaneRef, Vec<Row>>,
}

impl Panel {
    /// Un mensaje de la app. Devuelve lo que hay que mandar ya (una vista previa, cerrar la capa); la hoja la manda
    /// `refresh`.
    pub fn apply(&mut self, msg: &ToPlugin, panes: &Panes) -> Vec<FromPlugin> {
        match msg {
            ToPlugin::Focus { pane } => {
                if self.focus.as_ref() != Some(pane) {
                    self.focus = Some(pane.clone());
                    self.marked = None;
                }
                Vec::new()
            }
            ToPlugin::Shortcut { name } if name == PANEL => self.toggle(),
            // El Event del pie hace lo mismo que ⌘J: la app no cierra la capa con ese clic (ruling R15 del plan 4).
            ToPlugin::Clicked { layer, button } if layer == "footer" && button == PANEL => {
                self.toggle()
            }
            ToPlugin::Clicked { layer, button } if layer == LAYER && self.open => {
                let out = self.click(button, panes);
                if out.iter().any(|m| matches!(m, FromPlugin::Preview { .. })) {
                    // La vista previa se abre encima y la app cierra el panel. Se da por cerrado ya: un `Layer` después
                    // la volvería a tapar (y la app descartaría su archivo). ⌘J lo trae de vuelta, con lo marcado.
                    self.open = false;
                    self.shown = None;
                }
                out
            }
            ToPlugin::LayerClosed { layer } if layer == LAYER => {
                self.open = false;
                self.shown = None;
                Vec::new()
            }
            ToPlugin::PaneClosed { pane } => {
                self.claude.remove(pane);
                self.codex.remove(pane);
                self.tails.remove(pane);
                if self.focus.as_ref() != Some(pane) {
                    return Vec::new();
                }
                self.focus = None;
                self.marked = None;
                if self.open { self.close() } else { Vec::new() }
            }
            _ => Vec::new(),
        }
    }

    /// Lo que se leyó de la transcripción `path` del panel.
    pub fn claude(&mut self, pane: &str, path: PathBuf, turns: Vec<Turn>) {
        self.claude.insert(pane.to_owned(), (path, turns));
    }

    /// Lo que se leyó del rollout de Codex del panel: un turno por `task_started`, que dura lo que dice su
    /// `task_complete`. `now` es cuándo se leyó.
    pub fn codex(&mut self, pane: &str, events: &[CodexEvent], panes: &Panes, now: SystemTime) {
        if panes.agent(pane) != Some(Agent::Codex) {
            return;
        }
        let turns = self.codex.entry(pane.to_owned()).or_default();
        for ev in events {
            match ev {
                CodexEvent::TaskStarted => turns.push(Turn {
                    you: String::new(),
                    at: now,
                    steps: Vec::new(),
                    duration: None,
                }),
                CodexEvent::TaskComplete { duration_ms } => {
                    if let Some(turn) = turns.last_mut().filter(|t| t.duration.is_none()) {
                        turn.duration = Some(Duration::from_millis(*duration_ms));
                    }
                }
                CodexEvent::TokenCount { .. } | CodexEvent::Model(_) => {}
            }
        }
        if turns.len() > KEEP_TURNS {
            turns.drain(..turns.len() - KEEP_TURNS);
        }
    }

    /// Lo que va al final de la hoja del panel `pane`, con cualquier filtro: la tarjeta de su permiso (permisos.rs).
    pub fn set_tail(&mut self, pane: &str, rows: Vec<Row>) {
        if rows.is_empty() {
            self.tails.remove(pane);
        } else {
            self.tails.insert(pane.to_owned(), rows);
        }
    }

    /// El panel cuya capa está abierta: el que tiene el foco.
    pub fn open_pane(&self) -> Option<&str> {
        self.focus.as_deref().filter(|_| self.open)
    }

    /// La hoja, si la capa está abierta y cambió desde la última que se mandó. `now` cuenta lo que lleva un turno que
    /// sigue y el uso de la ficha.
    pub fn refresh(&mut self, panes: &Panes, now: SystemTime) -> Option<FromPlugin> {
        self.codex
            .retain(|p, _| panes.agent(p) == Some(Agent::Codex));
        if !self.open {
            return None;
        }
        let sheet = self.build(panes, now);
        if self.shown.as_ref() == Some(&sheet) {
            return None;
        }
        self.shown = Some(sheet.clone());
        Some(FromPlugin::Layer {
            id: LAYER.into(),
            anchor: Anchor::Footer,
            sheet,
        })
    }

    /// Las transcripciones que hay que leer: las de los paneles donde Claude Code trabaja y la del panel abierto.
    pub fn follow(&self, panes: &Panes) -> Vec<(PaneRef, PathBuf)> {
        let open = self.open_pane();
        panes
            .claude_transcripts()
            .into_iter()
            .filter(|(pane, _, busy)| *busy || open == Some(pane.as_str()))
            .map(|(pane, path, _)| (pane, path))
            .collect()
    }

    fn toggle(&mut self) -> Vec<FromPlugin> {
        if self.open {
            return self.close();
        }
        self.open = true;
        Vec::new()
    }

    fn close(&mut self) -> Vec<FromPlugin> {
        self.open = false;
        self.shown = None;
        vec![FromPlugin::CloseLayer {
            id: LayerId::from(LAYER),
        }]
    }

    fn build(&self, panes: &Panes, now: SystemTime) -> Sheet {
        let Some(pane) = self.focus.as_deref() else {
            return note_sheet(String::new(), NO_FOCUS, Vec::new());
        };
        let mut tail: Vec<Row> = panes
            .said(pane)
            .map(|(text, at)| note(cut(format!("{} · {text}", clock(at)), MAX_TEXT), Tone::Dim))
            .into_iter()
            .collect();
        tail.extend(self.tails.get(pane).into_iter().flatten().cloned());
        let dir = panes
            .dir(pane)
            .and_then(Path::file_name)
            .map(|d| d.to_string_lossy().into_owned());
        let title = |who: &str| match &dir {
            Some(d) => cut(format!("{who} · {d}"), MAX_TEXT),
            None => who.to_owned(),
        };
        let (who, turns) = match panes.agent(pane) {
            None => return note_sheet(dir.clone().unwrap_or_default(), NO_AGENT, tail),
            Some(Agent::Claude) => {
                let Some(path) = panes.transcript(pane) else {
                    return note_sheet(
                        title("claude"),
                        idioma::t(panes.lang, "sin-transcripcion"),
                        tail,
                    );
                };
                match self.claude.get(pane) {
                    Some((read, turns)) if read == path => ("claude", turns.as_slice()),
                    _ => return note_sheet(title("claude"), READING, tail),
                }
            }
            Some(Agent::Codex) => ("codex", self.codex.get(pane).map_or(&[][..], Vec::as_slice)),
        };
        let marked = index(turns, self.marked.as_deref());
        let mut s = sheet(turns, self.filter, marked, tail);
        s.title = title(who);
        if !turns.is_empty() {
            let fields = panes.fields(pane, now);
            s.card = Some(Box::new(card(
                who,
                dir.as_deref(),
                &fields,
                panes.run(pane),
                turns,
                now,
            )));
        }
        s
    }

    /// Los turnos del agente del panel, si ya se leyeron.
    fn turns<'a>(&'a self, pane: &str, panes: &Panes) -> &'a [Turn] {
        match panes.agent(pane) {
            Some(Agent::Claude) => match (panes.transcript(pane), self.claude.get(pane)) {
                (Some(path), Some((read, turns))) if read == path => turns,
                _ => &[],
            },
            Some(Agent::Codex) => self.codex.get(pane).map_or(&[], Vec::as_slice),
            None => &[],
        }
    }

    fn click(&mut self, button: &str, panes: &Panes) -> Vec<FromPlugin> {
        if let Some(key) = button.strip_prefix(CHIP) {
            if let Some((f, _, _)) = Filter::CHIPS.iter().find(|(_, _, k)| *k == key) {
                self.filter = *f;
            }
            return Vec::new();
        }
        let Some(pane) = self.focus.clone() else {
            return Vec::new();
        };
        let dir = panes.dir(&pane).map(Path::to_path_buf);
        let turns = self.turns(&pane, panes);
        let preview = |file: Option<&Path>, line: Option<u32>| match file {
            Some(f) => vec![FromPlugin::Preview {
                path: match &dir {
                    Some(dir) if f.is_relative() => dir.join(f),
                    _ => f.to_path_buf(),
                },
                line,
            }],
            None => Vec::new(),
        };
        if let Some(id) = button.strip_prefix(STEP) {
            let Some(step) = find(turns, id) else {
                return Vec::new();
            };
            let was = self.marked.as_deref() == Some(id);
            let out = match &step.detail {
                Detail::Read { .. } => preview(step.file.as_deref(), step.line),
                Detail::Edit { hunks } if hunks.is_empty() && !was => {
                    preview(step.file.as_deref(), Some(1))
                }
                _ => Vec::new(),
            };
            self.marked = if was { None } else { Some(id.to_owned()) };
            return out;
        }
        if let Some(id) = button.strip_prefix(FILE) {
            return find(turns, id)
                .map(|s| preview(s.file.as_deref(), s.line))
                .unwrap_or_default();
        }
        if let Some((n, id)) = button
            .strip_prefix(TOUCHED)
            .and_then(|rest| rest.split_once(':'))
        {
            let file = find(turns, id).and_then(|s| match &s.detail {
                Detail::Bash { files, .. } => files.get(n.parse::<usize>().ok()?),
                _ => None,
            });
            return preview(file.map(PathBuf::as_path), None);
        }
        Vec::new()
    }
}

/// Una hoja con un solo aviso, sin línea de tiempo ni chips.
fn note_sheet(title: String, text: &str, tail: Vec<Row>) -> Sheet {
    let mut rows = vec![note(text.into(), Tone::Dim)];
    rows.extend(tail);
    Sheet {
        label: "AGENTE".into(),
        title,
        rows,
        max_h: MAX_H,
        ..Sheet::default()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tsuba_plugin::{BlockedKind, encode};

    use super::*;
    use crate::lineas::Capture;
    use crate::transcripcion::tests::{scratch, three_steps, write};
    use crate::transcripcion::{KEEP_STEPS, MAX_DIFF, Transcript};

    const P: &str = "4127-3";

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + secs)
    }

    /// Cuándo se arma la hoja en las pruebas: después de todo lo que llega en `claude_pane`.
    fn now() -> SystemTime {
        at(9)
    }

    /// Hoy (el día de `at(0)`) a las `h:m`, hora local: `clock` la dice tal cual.
    fn local_at(h: i32, m: i32) -> SystemTime {
        let mut tm = crate::estado::local(at(0)).unwrap();
        tm.tm_hour = h;
        tm.tm_min = m;
        tm.tm_sec = 0;
        tm.tm_isdst = -1;
        // SAFETY: `mktime` solo lee y normaliza `tm`, que vive durante la llamada.
        let secs = unsafe { libc::mktime(&mut tm) };
        SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(secs).unwrap())
    }

    /// Un turno que empezó en `start` con `n` pasos, uno cada 10 s.
    fn turn_with(start: SystemTime, n: usize, duration: Option<Duration>) -> Turn {
        Turn {
            you: "la × no tiene espacio".into(),
            at: start,
            steps: (0..n)
                .map(|i| Step {
                    id: format!("toolu_{i}"),
                    tool: "Read".into(),
                    what: "Leyó".into(),
                    file: None,
                    line: None,
                    note: String::new(),
                    at: start + Duration::from_secs(10 * i as u64),
                    secs: 2.0,
                    done: true,
                    error: false,
                    detail: Detail::Other,
                })
                .collect(),
            duration,
        }
    }

    /// Los campos que escribe el pie (`usage_fields`) con el contexto al 55 %, las ventanas de 5 h y 7 días y el costo.
    fn usage(now: SystemTime) -> Vec<Field> {
        let window = |used, window_minutes| crate::codex::Limit {
            used,
            window_minutes,
            resets_at: Some(now + Duration::from_secs(3600)),
        };
        crate::lineas::usage_fields(
            "Opus 5.5",
            Some(0.55),
            Some("$9.90".into()),
            &[window(30.0, 300), window(62.0, 7 * 24 * 60)],
            now,
            "es",
        )
    }

    #[test]
    fn the_card_reads_like_the_mock() {
        let start = local_at(17, 50);
        // Sigue trabajando: lo que lleva se cuenta hasta ahora, no hasta lo último que escribió.
        let t = [turn_with(start, 5, Some(Duration::from_secs(70)))];
        let now = start + Duration::from_secs(150);
        let c = card(
            "claude",
            Some("notas"),
            &usage(now),
            Some(RunState::Working),
            &t,
            now,
        );
        assert_eq!(c.kanji, Some('言'));
        assert_eq!(c.label, "言 · Agente");
        assert_eq!(c.title, "claude");
        assert_eq!(c.sub, "notas · Opus 5.5");
        assert_eq!(
            c.big,
            Some(Big {
                label: "Trabajando".into(),
                value: "2 min".into(),
                note: "5 pasos · desde las 17:50".into(),
            })
        );
        assert_eq!(c.section, "Contexto");
        assert_eq!(c.since, "17:50");
        assert_eq!(c.art.as_deref(), Some(ART));
        // Las otras ventanas, dichas enteras.
        let names: Vec<String> = ["5 h", "1 h", "1 d", "90 min"]
            .into_iter()
            .map(spelled)
            .collect();
        assert_eq!(names, ["5 horas", "1 hora", "1 día", "90 min"]);
    }

    #[test]
    fn the_agent_card_keeps_its_numbers() {
        // C3: el contexto, los dos límites y el costo, cada uno en su renglón. Son cuatro: los que caben en la ficha.
        let start = local_at(17, 50);
        let t = [turn_with(start, 2, None)];
        let c = card(
            "claude",
            Some("notas"),
            &usage(start),
            Some(RunState::Working),
            &t,
            start,
        );
        assert_eq!(c.sub, "notas · Opus 5.5");
        assert_eq!(
            c.rows,
            [
                ("usado".into(), "55 %".into(), Tone::Dim),
                ("5 horas".into(), "30 %".into(), Tone::Dim),
                ("7 días".into(), "62 %".into(), Tone::Dim),
                ("costo".into(), "$9.90".into(), Tone::Dim),
            ]
        );
    }

    #[test]
    fn what_the_agent_said_stays_in_its_panel() {
        // C2: el mensaje de su estado y sus avisos salieron del pie; aquí van al final de la lista, con su hora.
        let (path, t) = turns("dijo");
        let mut panes = claude_pane(&path);
        let mut panel = Panel::default();
        // También mientras se lee la transcripción.
        let dice = |text: &str, at| Row::Note {
            text: format!("{} · {text}", clock(at)),
            tone: Tone::Dim,
        };
        let aviso = |body: String| ToPlugin::Notify {
            pane: P.into(),
            title: String::new(),
            body,
        };
        let _ = panes.apply(&aviso("Listo para revisar".into()), at(5));
        let listo = dice("Listo para revisar", at(5));
        assert_eq!(open(&mut panel, &panes).rows.last(), Some(&listo));
        panel.claude(P, path, t);
        assert_eq!(
            layer(panel.refresh(&panes, now())).rows.last(),
            Some(&listo)
        );
        // Uno enorme se corta.
        let _ = panes.apply(&aviso("x".repeat(5_000)), at(6));
        let rows = layer(panel.refresh(&panes, now())).rows;
        assert!(
            matches!(rows.last(), Some(Row::Note { text, .. }) if text.chars().count() == MAX_TEXT),
            "{rows:?}"
        );
        // La tarjeta de un permiso va después: la app la deja fija abajo.
        let ask = Row::Ask {
            text: "¿Permito Bash?".into(),
            buttons: Vec::new(),
            done: None,
            detail: Vec::new(),
        };
        panel.set_tail(P, vec![ask.clone()]);
        assert_eq!(layer(panel.refresh(&panes, now())).rows.last(), Some(&ask));
    }

    #[test]
    fn the_card_follows_the_state() {
        let start = local_at(17, 50);
        let t = [turn_with(start, 1, Some(Duration::from_secs(70)))];
        let now = start + Duration::from_secs(600);
        let big = |run| card("claude", None, &[], Some(run), &t, now).big.unwrap();
        let labels: Vec<String> = [
            RunState::Working,
            RunState::Blocked,
            RunState::Done,
            RunState::Error,
            RunState::Idle,
        ]
        .into_iter()
        .map(|run| big(run).label)
        .collect();
        assert_eq!(
            labels,
            ["Trabajando", "Espera", "Terminó", "Falló", "En espera"]
        );
        // Mientras espera, el turno sigue; terminado, dura lo que dice su transcripción.
        assert_eq!(big(RunState::Blocked).value, "10 min");
        assert_eq!(big(RunState::Done).value, "1 min");
        assert_eq!(big(RunState::Done).note, "1 paso · desde las 17:50");
    }

    #[test]
    fn a_card_without_windows_shows_the_cost() {
        // Sin ventanas (una clave de API), el pie dice el costo solo: la ficha también, en su renglón.
        let start = local_at(17, 50);
        let t = [turn_with(start, 2, None)];
        let fields = crate::lineas::usage_fields(
            "Opus 5.5",
            Some(0.55),
            Some("$9.90".into()),
            &[],
            start,
            "es",
        );
        let c = card(
            "claude",
            Some("notas"),
            &fields,
            Some(RunState::Working),
            &t,
            start,
        );
        assert_eq!(c.sub, "notas · Opus 5.5");
        assert_eq!(
            c.rows,
            [
                ("usado".into(), "55 %".into(), Tone::Dim),
                ("costo".into(), "$9.90".into(), Tone::Dim),
            ]
        );
    }

    #[test]
    fn a_card_without_usage_has_no_rows() {
        let start = local_at(17, 50);
        let t = [turn_with(start, 2, None)];
        let c = card(
            "claude",
            Some("notas"),
            &[],
            Some(RunState::Working),
            &t,
            start,
        );
        assert!(c.rows.is_empty(), "{:?}", c.rows);
        assert_eq!(c.sub, "notas");
        // Lo que no es uso (el evento del pie, un aviso en DIM) tampoco hace renglón ni modelo.
        let other = [
            Field::Text {
                text: "Raccoon también pregunta".into(),
                tone: Tone::Dim,
                pill: false,
                icon: None,
                keep: 0,
            },
            Field::Event {
                state: Some(RunState::Working),
                text: "Trabajando".into(),
                time: "17:50".into(),
                button: "agent-panel".into(),
                agent: String::new(),
                since: None,
                kind: BlockedKind::None,
            },
        ];
        let c = card("claude", None, &other, Some(RunState::Working), &t, start);
        assert!(c.rows.is_empty(), "{:?}", c.rows);
        assert_eq!(c.sub, "");
    }

    #[test]
    fn codex_has_a_card_too() {
        let mut panes = Panes::default();
        let _ = panes.apply(
            &ToPlugin::PaneOpened {
                pane: P.into(),
                cwd: Some("/r/notas".into()),
            },
            at(0),
        );
        let _ = panes.apply(
            &ToPlugin::Foreground {
                pane: P.into(),
                program: Some("codex".into()),
            },
            at(1),
        );
        let mut panel = Panel::default();
        // Sin turnos todavía, no hay ficha.
        assert_eq!(open(&mut panel, &panes).card, None);
        let start = local_at(17, 50);
        panel.codex(P, &[CodexEvent::TaskStarted], &panes, start);
        let c = layer(panel.refresh(&panes, start + Duration::from_secs(90)))
            .card
            .expect("la hoja de Codex con un turno lleva su ficha");
        assert_eq!((c.title.as_str(), c.sub.as_str()), ("codex", "notas"));
        let big = c.big.unwrap();
        // Codex no tiene pasos: solo desde cuándo.
        assert_eq!(big.note, "desde las 17:50");
        assert_eq!(big.value, "1 min");
        assert_eq!(c.since, "");
        assert!(c.rows.is_empty());
    }

    /// Los turnos del transcript de prueba: un turno con Read, Edit y un Bash que falla.
    fn turns(name: &str) -> (PathBuf, Vec<Turn>) {
        let path = scratch(name).join("s.jsonl");
        write(&path, &three_steps());
        let mut t = Transcript::new(path.clone());
        assert!(t.read_more());
        (path, t.turns().to_vec())
    }

    fn capture(transcript: &Path, at: SystemTime) -> Capture {
        Capture {
            session: "s".into(),
            pane: Some(P.into()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: None,
            ctx_size: None,
            cost_usd: None,
            duration: None,
            five_hour: None,
            seven_day: None,
            transcript: Some(transcript.to_path_buf()),
            cwd: Some("/r/notas".into()),
            config: None,
            version: String::new(),
            at,
        }
    }

    /// Un panel con Claude Code trabajando y su transcripción conocida.
    fn claude_pane(transcript: &Path) -> Panes {
        let mut panes = Panes::default();
        let _ = panes.apply(
            &ToPlugin::PaneOpened {
                pane: P.into(),
                cwd: Some("/r".into()),
            },
            at(0),
        );
        let _ = panes.apply(
            &ToPlugin::ProgramStatus {
                pane: P.into(),
                id: "s1".into(),
                app: "claude-code".into(),
                state: RunState::Working,
                kind: BlockedKind::None,
                progress: None,
                title: String::new(),
                message: String::new(),
            },
            at(1),
        );
        let _ = panes.capture(capture(transcript, at(2)), at(2));
        panes
    }

    fn open(panel: &mut Panel, panes: &Panes) -> Sheet {
        assert!(
            panel
                .apply(&ToPlugin::Focus { pane: P.into() }, panes)
                .is_empty()
        );
        let shortcut = ToPlugin::Shortcut {
            name: "agent-panel".into(),
        };
        assert!(panel.apply(&shortcut, panes).is_empty());
        layer(panel.refresh(panes, now()))
    }

    fn layer(msg: Option<FromPlugin>) -> Sheet {
        match msg {
            Some(FromPlugin::Layer { id, anchor, sheet }) => {
                assert_eq!((id.as_str(), anchor), (LAYER, Anchor::Footer));
                sheet
            }
            other => panic!("{other:?}"),
        }
    }

    fn click(button: &str) -> ToPlugin {
        ToPlugin::Clicked {
            layer: LAYER.into(),
            button: button.into(),
        }
    }

    fn steps(rows: &[Row]) -> Vec<&str> {
        rows.iter()
            .filter_map(|r| match r {
                Row::Step {
                    button: Some(b), ..
                } => Some(b.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn filters_and_ticks() {
        let (_, t) = turns("filters");
        let ask = Row::Note {
            text: "la cola de la Task 10".into(),
            tone: Tone::Amber,
        };
        let all = sheet(&t, Filter::All, None, vec![ask.clone()]);
        assert_eq!(all.label, "AGENTE");
        assert_eq!(all.max_h, 390.0);
        assert!(
            matches!(&all.rows[0], Row::Turn { who, text, .. } if who == "TÚ" && text == "la × no tiene espacio")
        );
        assert_eq!(
            steps(&all.rows),
            ["paso:toolu_read", "paso:toolu_edit", "paso:toolu_bash"]
        );
        // La cola va al final, con cualquier filtro.
        assert_eq!(all.rows.last(), Some(&ask));

        let errors = sheet(&t, Filter::Errors, None, Vec::new());
        let [
            Row::Step {
                mark,
                tone,
                what,
                note,
                button,
                ..
            },
        ] = &errors.rows[..]
        else {
            panic!("{:?}", errors.rows);
        };
        assert_eq!(
            (mark.as_str(), tone, what.as_str(), button.as_deref()),
            (
                "!",
                &Tone::Amber,
                "cargo clippy --workspace",
                Some("paso:toolu_bash")
            )
        );
        assert_eq!(note, "código 1 · error: aborting");

        let files = sheet(&t, Filter::Files, None, Vec::new());
        assert_eq!(steps(&files.rows), ["paso:toolu_read", "paso:toolu_edit"]);
        assert!(files.rows.iter().all(|r| !matches!(r, Row::Turn { .. })));
        let only_steps = sheet(&t, Filter::Steps, None, Vec::new());
        assert_eq!(only_steps.rows.len(), 3);

        // Un tick por paso, de max(4, secs × 1.6); el del error en ámbar. Los ticks no dependen del filtro.
        let widths: Vec<f32> = errors.ticks.iter().map(|t| t.width).collect();
        assert_eq!(widths, [4.0, 6.0 * 1.6, 12.0 * 1.6]);
        let tones: Vec<&Tone> = errors.ticks.iter().map(|t| &t.tone).collect();
        assert_eq!(tones, [&Tone::Dim, &Tone::Dim, &Tone::Amber]);
        assert_eq!(errors.ticks[0].button.as_deref(), Some("paso:toolu_read"));
        // Los chips, con el filtro oprimido.
        let chips: Vec<(&str, bool, &str)> = errors
            .chips
            .iter()
            .map(|c| (c.text.as_str(), c.pressed, c.button.as_str()))
            .collect();
        assert_eq!(
            chips,
            [
                ("Todo", false, "filtro:todo"),
                ("Pasos", false, "filtro:pasos"),
                ("Archivos", false, "filtro:archivos"),
                ("Errores", true, "filtro:errores"),
            ]
        );
    }

    #[test]
    fn a_running_step_wears_the_accent() {
        let mut turn = turn_with(at(0), 2, None);
        turn.steps[1].done = false;
        let s = sheet(&[turn], Filter::All, None, Vec::new());
        let marks: Vec<(&str, &Tone)> = s
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Step { mark, tone, .. } => Some((mark.as_str(), tone)),
                _ => None,
            })
            .collect();
        assert_eq!(marks, [("✓", &Tone::Green), ("·", &Tone::Accent)]);
        let ticks: Vec<&Tone> = s.ticks.iter().map(|t| &t.tone).collect();
        assert_eq!(ticks, [&Tone::Dim, &Tone::Accent]);
    }

    #[test]
    fn clicking_a_step_opens_its_detail() {
        let (path, t) = turns("click");
        let panes = claude_pane(&path);
        let mut panel = Panel::default();
        panel.claude(P, path.clone(), t);
        let first = open(&mut panel, &panes);
        assert_eq!(first.title, "claude · notas");
        assert!(
            first
                .rows
                .iter()
                .all(|r| !matches!(r, Row::Step { marked: true, .. }))
        );

        // Read → su vista previa en la línea donde empezó a leer; el paso queda marcado.
        assert_eq!(
            panel.apply(&click("paso:toolu_read"), &panes),
            [FromPlugin::Preview {
                path: "/r/src/tabs.rs".into(),
                line: Some(10)
            }]
        );
        // La vista previa tapa el panel: se da por cerrado y no se manda nada de él (Fix 1).
        assert!(panel.refresh(&panes, now()).is_none());
        assert_eq!(panel.open_pane(), None);
        // Un solo ⌘J lo trae de vuelta, con el paso marcado.
        let shortcut = ToPlugin::Shortcut {
            name: "agent-panel".into(),
        };
        assert!(panel.apply(&shortcut, &panes).is_empty());
        let s = layer(panel.refresh(&panes, now()));
        assert!(matches!(&s.rows[1], Row::Step { marked: true, .. }));
        assert_eq!(s.ticks[0].tone, Tone::Ink, "el tick del paso marcado");

        // Edit → un Row::Diff justo debajo del paso marcado.
        assert!(panel.apply(&click("paso:toolu_edit"), &panes).is_empty());
        let s = layer(panel.refresh(&panes, now()));
        let at = s
            .rows
            .iter()
            .position(|r| matches!(r, Row::Step { button: Some(b), marked: true, .. } if b == "paso:toolu_edit"))
            .unwrap();
        assert_eq!(
            s.rows[at + 1],
            Row::Diff {
                lines: vec![
                    (' ', "fn fit_label() {".into()),
                    ('-', "    let a = 1;".into()),
                    ('+', "    let a = 2;".into()),
                    (' ', "}".into()),
                ]
            }
        );
        // Otro clic en el mismo paso lo cierra.
        assert!(panel.apply(&click("paso:toolu_edit"), &panes).is_empty());
        let s = layer(panel.refresh(&panes, now()));
        assert!(s.rows.iter().all(|r| !matches!(r, Row::Diff { .. })));

        // Bash → código y duración, y sus últimas líneas.
        assert!(panel.apply(&click("paso:toolu_bash"), &panes).is_empty());
        let s = layer(panel.refresh(&panes, now()));
        let at = s
            .rows
            .iter()
            .position(|r| matches!(r, Row::Step { marked: true, .. }))
            .unwrap();
        assert_eq!(
            s.rows[at + 1],
            Row::Note {
                text: "código 1 · 0:12".into(),
                tone: Tone::Amber
            }
        );
        assert_eq!(
            s.rows[at + 2],
            Row::Diff {
                lines: vec![
                    (' ', "warning: unused variable".into()),
                    (' ', "error: aborting".into())
                ]
            }
        );

        // Un archivo → su vista previa, sin cambiar lo marcado; también tapa el panel.
        assert_eq!(
            panel.apply(&click("archivo:toolu_edit"), &panes),
            [FromPlugin::Preview {
                path: "/r/src/tabs.rs".into(),
                line: Some(12)
            }]
        );
        assert!(panel.refresh(&panes, now()).is_none());
        assert!(panel.apply(&shortcut, &panes).is_empty());
        let s = layer(panel.refresh(&panes, now()));
        assert!(s.rows.iter().any(|r| matches!(r, Row::Step { button: Some(b), marked: true, .. } if b == "paso:toolu_bash")));
        // Un chip filtra.
        assert!(panel.apply(&click("filtro:errores"), &panes).is_empty());
        let s = layer(panel.refresh(&panes, now()));
        assert_eq!(steps(&s.rows), ["paso:toolu_bash"]);
        // Un botón que no existe no hace nada.
        assert!(panel.apply(&click("paso:otro"), &panes).is_empty());
        assert!(panel.apply(&click("archivo:otro"), &panes).is_empty());
        assert!(panel.refresh(&panes, now()).is_none());
    }

    #[test]
    fn the_shortcut_toggles_and_esc_stops_the_sheet() {
        let (path, t) = turns("toggle");
        let panes = claude_pane(&path);
        let mut panel = Panel::default();
        panel.claude(P, path.clone(), t.clone());
        let _ = open(&mut panel, &panes);
        assert_eq!(panel.open_pane(), Some(P));
        // La misma hoja no se manda dos veces.
        assert!(panel.refresh(&panes, now()).is_none());
        // ⌘J otra vez la cierra.
        let shortcut = ToPlugin::Shortcut {
            name: "agent-panel".into(),
        };
        assert_eq!(
            panel.apply(&shortcut, &panes),
            [FromPlugin::CloseLayer { id: LAYER.into() }]
        );
        assert!(panel.refresh(&panes, now()).is_none());
        assert_eq!(panel.open_pane(), None);

        // M4.7: tras Esc (LayerClosed) ya no se manda la hoja aunque llegue algo nuevo: la app la volvería a abrir.
        let _ = open(&mut panel, &panes);
        let closed = ToPlugin::LayerClosed {
            layer: LAYER.into(),
        };
        assert!(panel.apply(&closed, &panes).is_empty());
        let mut more = t.clone();
        more[0].you = "otra cosa".into();
        panel.claude(P, path.clone(), more);
        assert!(panel.refresh(&panes, now()).is_none());
        // El LayerClosed de otra capa no la cierra.
        let _ = open(&mut panel, &panes);
        let other = ToPlugin::LayerClosed {
            layer: "otra".into(),
        };
        assert!(panel.apply(&other, &panes).is_empty());
        assert_eq!(panel.open_pane(), Some(P));
        // Abierta otra vez, la hoja vuelve a mandarse aunque sea la misma de antes.
        let _ = panel.apply(&closed, &panes);
        let _ = open(&mut panel, &panes);
    }

    #[test]
    fn the_footer_event_toggles_it_like_the_shortcut() {
        let (path, t) = turns("footer");
        let panes = claude_pane(&path);
        let mut panel = Panel::default();
        panel.claude(P, path, t);
        let _ = panel.apply(&ToPlugin::Focus { pane: P.into() }, &panes);
        let ev = ToPlugin::Clicked {
            layer: "footer".into(),
            button: crate::estado::PANEL.into(),
        };
        assert!(panel.apply(&ev, &panes).is_empty());
        let _ = layer(panel.refresh(&panes, now()));
        // Otra vez la cierra, como ⌘J.
        assert_eq!(
            panel.apply(&ev, &panes),
            [FromPlugin::CloseLayer { id: LAYER.into() }]
        );
        assert!(panel.refresh(&panes, now()).is_none());
        assert_eq!(panel.open_pane(), None);
        // Y una tercera la vuelve a abrir: la hoja se manda otra vez aunque sea la misma.
        assert!(panel.apply(&ev, &panes).is_empty());
        let _ = layer(panel.refresh(&panes, now()));
        assert_eq!(panel.open_pane(), Some(P));
        // Otro botón del pie no la abre.
        let mut panel = Panel::default();
        let _ = panel.apply(&ToPlugin::Focus { pane: P.into() }, &panes);
        let other = ToPlugin::Clicked {
            layer: "footer".into(),
            button: "otro".into(),
        };
        let _ = panel.apply(&other, &panes);
        assert!(panel.refresh(&panes, now()).is_none());
    }

    #[test]
    fn without_an_agent_it_says_so() {
        let mut panes = Panes::default();
        let _ = panes.apply(
            &ToPlugin::PaneOpened {
                pane: P.into(),
                cwd: Some("/r/notas".into()),
            },
            at(0),
        );
        let mut panel = Panel::default();
        let s = open(&mut panel, &panes);
        assert_eq!(
            s.rows,
            [Row::Note {
                text: "Este panel no corre Claude Code ni Codex.".into(),
                tone: Tone::Dim
            }]
        );
        assert!(s.ticks.is_empty() && s.chips.is_empty());
        assert_eq!(s.card, None);
        // Claude Code sin captura de su línea de estado: no se sabe dónde está su transcripción.
        let _ = panes.apply(
            &ToPlugin::Foreground {
                pane: P.into(),
                program: Some("claude".into()),
            },
            at(1),
        );
        let s = layer(panel.refresh(&panes, now()));
        assert_eq!(s.title, "claude · notas");
        let dice = |s: &Sheet, que: &str| matches!(&s.rows[..], [Row::Note { text, .. }] if text.contains(que));
        assert!(
            dice(&s, "con `claude` en un panel de Tsuba"),
            "{:?}",
            s.rows
        );
        // En el idioma de la app.
        panes.lang = "en";
        let s = layer(panel.refresh(&panes, now()));
        assert!(dice(&s, "with `claude` in a Tsuba pane"), "{:?}", s.rows);
        panes.lang = "es";
        // Sin panel con foco.
        let mut panel = Panel::default();
        let _ = panel.apply(
            &ToPlugin::Shortcut {
                name: "agent-panel".into(),
            },
            &panes,
        );
        let s = layer(panel.refresh(&panes, now()));
        assert!(matches!(&s.rows[..], [Row::Note { .. }]));
    }

    #[test]
    fn the_panel_follows_the_focus_and_closes_with_its_pane() {
        let (path, t) = turns("focus");
        let panes = claude_pane(&path);
        let mut panel = Panel::default();
        panel.claude(P, path, t);
        let _ = open(&mut panel, &panes);
        let _ = panel.apply(&click("paso:toolu_edit"), &panes);
        let _ = panel.refresh(&panes, now());
        // El foco va a otro panel: la capa muestra el suyo, sin nada marcado.
        let _ = panel.apply(
            &ToPlugin::Focus {
                pane: "otro".into(),
            },
            &panes,
        );
        assert_eq!(panel.open_pane(), Some("otro"));
        let s = layer(panel.refresh(&panes, now()));
        assert!(matches!(&s.rows[..], [Row::Note { .. }]));
        let _ = panel.apply(&ToPlugin::Focus { pane: P.into() }, &panes);
        let s = layer(panel.refresh(&panes, now()));
        assert!(s.rows.iter().all(|r| !matches!(r, Row::Diff { .. })));
        // Su panel se cierra: la capa también.
        assert_eq!(
            panel.apply(&ToPlugin::PaneClosed { pane: P.into() }, &panes),
            [FromPlugin::CloseLayer { id: LAYER.into() }]
        );
        assert_eq!(panel.open_pane(), None);
    }

    #[test]
    fn what_is_read_and_when() {
        let (path, t) = turns("follow");
        let mut panes = claude_pane(&path);
        let mut panel = Panel::default();
        // Claude Code trabaja: se sigue aunque el panel esté cerrado.
        assert_eq!(panel.follow(&panes), [(P.to_owned(), path.clone())]);
        let _ = panes.apply(
            &ToPlugin::ProgramStatus {
                pane: P.into(),
                id: "s1".into(),
                app: "claude-code".into(),
                state: RunState::Done,
                kind: BlockedKind::None,
                progress: None,
                title: String::new(),
                message: String::new(),
            },
            at(5),
        );
        assert!(panel.follow(&panes).is_empty());
        // Terminó, pero el panel está abierto: se sigue.
        panel.claude(P, path.clone(), t);
        let c = open(&mut panel, &panes).card.expect("con turnos, la ficha");
        // La carpeta y el modelo, de la captura de su línea de estado: los mismos del pie.
        assert_eq!(
            (c.title.as_str(), c.sub.as_str()),
            ("claude", "notas · Opus 5.5")
        );
        assert_eq!(c.big.map(|b| b.label), Some("Terminó".into()));
        assert_eq!(panel.follow(&panes), [(P.to_owned(), path.clone())]);
        // Mientras llega la primera lectura de otra transcripción (otra sesión en el mismo panel), lo dice.
        let other = path.with_file_name("otra.jsonl");
        let _ = panes.capture(capture(&other, at(6)), at(6));
        let s = layer(panel.refresh(&panes, now()));
        assert!(
            matches!(&s.rows[..], [Row::Note { text, .. }] if text.starts_with("Leyendo")),
            "{:?}",
            s.rows
        );
        assert_eq!(s.card, None);
    }

    #[test]
    fn codex_shows_its_turns() {
        let mut panes = Panes::default();
        let _ = panes.apply(
            &ToPlugin::PaneOpened {
                pane: P.into(),
                cwd: Some("/r/notas".into()),
            },
            at(0),
        );
        let _ = panes.apply(
            &ToPlugin::Foreground {
                pane: P.into(),
                program: Some("codex".into()),
            },
            at(1),
        );
        let mut panel = Panel::default();
        panel.codex(
            P,
            &[
                CodexEvent::TaskStarted,
                CodexEvent::TaskComplete {
                    duration_ms: 125_000,
                },
                CodexEvent::TaskStarted,
            ],
            &panes,
            at(2),
        );
        let s = open(&mut panel, &panes);
        assert_eq!(s.title, "codex · notas");
        let turns: Vec<&str> = s
            .rows
            .iter()
            .filter_map(|r| match r {
                Row::Turn { meta, .. } => Some(meta.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(turns.len(), 2);
        assert!(turns[0].ends_with("2 min"), "{turns:?}");
        assert!(s.ticks.is_empty());
        // De un panel que no corre Codex, nada.
        let mut panel = Panel::default();
        panel.codex("otro", &[CodexEvent::TaskStarted], &panes, at(2));
        assert!(panel.codex.is_empty());
    }

    #[test]
    fn the_tail_goes_last() {
        // La interfaz de la Task 10: su `Row::Ask` va al final de la hoja de su panel, con cualquier filtro.
        let (path, t) = turns("tail");
        let panes = claude_pane(&path);
        let mut panel = Panel::default();
        panel.claude(P, path, t);
        let _ = open(&mut panel, &panes);
        let ask = Row::Ask {
            text: "¿Permito editar app.rs?".into(),
            buttons: vec![("Sí".into(), "si".into())],
            done: None,
            detail: vec!["/r/src/app.rs".into()],
        };
        panel.set_tail(P, vec![ask.clone()]);
        assert_eq!(layer(panel.refresh(&panes, now())).rows.last(), Some(&ask));
        let _ = panel.apply(&click("filtro:errores"), &panes);
        assert_eq!(layer(panel.refresh(&panes, now())).rows.last(), Some(&ask));
        // La de otro panel no aparece aquí.
        panel.set_tail(
            "otro",
            vec![Row::Note {
                text: "x".into(),
                tone: Tone::Dim,
            }],
        );
        assert!(panel.refresh(&panes, now()).is_none());
        panel.set_tail(P, Vec::new());
        assert!(!layer(panel.refresh(&panes, now())).rows.contains(&ask));
    }

    #[test]
    fn the_sheet_stays_small() {
        // Lo peor: los pasos que caben en memoria, con textos del largo máximo en caracteres de 4 bytes, y el marcado
        // con un diff entero.
        let long = "𝄞".repeat(MAX_TEXT);
        let step = |i: usize| Step {
            id: format!("toolu_{i:024}"),
            tool: "Edit".into(),
            what: long.clone(),
            file: Some(PathBuf::from(format!("/{long}/{i}.rs"))),
            line: Some(1),
            note: long.clone(),
            at: at(0),
            secs: 1e9,
            done: true,
            error: false,
            detail: Detail::Edit {
                hunks: vec![('+', long.clone()); MAX_DIFF],
            },
        };
        let turns: Vec<Turn> = (0..KEEP_TURNS)
            .map(|n| Turn {
                you: long.clone(),
                at: at(0),
                steps: (0..KEEP_STEPS / KEEP_TURNS)
                    .map(|i| step(n * 10 + i))
                    .collect(),
                duration: Some(Duration::from_secs(9999)),
            })
            .collect();
        let s = sheet(&turns, Filter::All, Some(KEEP_STEPS - 1), Vec::new());
        let bytes = encode(&FromPlugin::Layer {
            id: LAYER.into(),
            anchor: Anchor::Footer,
            sheet: s.clone(),
        })
        .len();
        assert!(bytes < tsuba_plugin::MAX_LINE * 3 / 4, "{bytes}");
        assert!(s.ticks.iter().all(|t| t.width <= 120.0));
        let shown = s
            .rows
            .iter()
            .filter(|r| matches!(r, Row::Step { .. }))
            .count();
        assert_eq!(shown, SHOW_STEPS);
        assert!(
            matches!(&s.rows[0], Row::Note { .. }),
            "dice que hay más arriba"
        );
        assert!(s.rows.iter().any(|r| matches!(r, Row::Diff { .. })));
    }
}
