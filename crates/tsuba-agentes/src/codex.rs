//! Codex por su rollout: `~/.codex/sessions/AAAA/MM/DD/rollout-*.jsonl`, una línea JSON por evento.
//! Se leen solo claves y valores de uso: el texto de los mensajes se salta sin guardarse. `~/.codex/auth.json` lo abre
//! ajustes.rs, y solo mira el modo y el plan de la cuenta.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use tsuba_plugin::PaneRef;

/// Las carpetas de día que se revisan: las dos más nuevas (hoy y ayer, si Codex escribió en las dos). Toda la
/// historia, cada segundo, sería leer de más.
const DAYS: usize = 2;

/// Lo más que se lee de la primera línea de un rollout para saber su carpeta. Trae las instrucciones de la sesión: unos
/// KB.
const META_MAX: u64 = 4 << 20;

/// Lo que dice el rollout.
#[derive(Clone, Debug, PartialEq)]
pub enum CodexEvent {
    TaskStarted,
    TaskComplete {
        duration_ms: u64,
    },
    /// `input` y `output` son los de toda la sesión (`total_token_usage`); `last_input` y `last_output`, los de la
    /// última llamada al modelo (`last_token_usage`), que con `context_window` (`model_context_window`) dan el contexto
    /// usado; `limits`, los de la cuenta.
    TokenCount {
        input: u64,
        output: u64,
        last_input: u64,
        last_output: u64,
        context_window: Option<u64>,
        limits: Vec<Limit>,
    },
    Model(String),
}

/// Un límite de uso de la cuenta. `used` va de 0 a 100. Se nombra por su ventana (`window_name`): no siempre es de
/// 5 h y semana.
#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub used: f32,
    pub window_minutes: u32,
    pub resets_at: Option<SystemTime>,
}

/// Lo último que dijo un rollout de su uso. `ctx` es el contexto usado, de 0 a 1.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodexUsage {
    pub model: String,
    pub ctx: Option<f32>,
    pub limits: Vec<Limit>,
}

impl CodexUsage {
    /// Suma un evento del rollout. Lo que el evento no dice se queda como estaba.
    pub fn sumar(&mut self, ev: &CodexEvent) {
        match ev {
            CodexEvent::TokenCount {
                last_input,
                last_output,
                context_window,
                limits,
                ..
            } => {
                if let Some(window) = context_window.filter(|w| *w > 0) {
                    self.ctx = Some(last_input.saturating_add(*last_output) as f32 / window as f32);
                }
                if !limits.is_empty() {
                    self.limits.clone_from(limits);
                }
            }
            CodexEvent::Model(model) => self.model.clone_from(model),
            CodexEvent::TaskStarted | CodexEvent::TaskComplete { .. } => {}
        }
    }
}

/// Los rollouts de las carpetas de día más nuevas y cuándo se escribieron, del más nuevo al más viejo.
pub fn ultimos_rollouts(sessions: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut written: Vec<(PathBuf, SystemTime)> = recent_days(sessions)
        .iter()
        .filter_map(|day| fs::read_dir(day).ok())
        .flatten()
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with("rollout-") && name.ends_with(".jsonl")
        })
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
        .collect();
    written.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    written
}

/// El rollout más nuevo de una sesión en `cwd` escrito desde `since`, entre las carpetas de día más nuevas, sin los de
/// `taken` (los que ya sigue otro panel). «Escrito» y no «creado»: un `codex resume` sigue escribiendo en el suyo, y
/// la fecha de creación no está en todos los sistemas de archivos de Linux.
pub fn newest_rollout(
    sessions: &Path,
    cwd: &Path,
    since: SystemTime,
    taken: &HashSet<PathBuf>,
) -> Option<PathBuf> {
    ultimos_rollouts(sessions)
        .into_iter()
        .filter(|(path, at)| *at >= since && !taken.contains(path))
        .map(|(path, _)| path)
        .find(|path| session_cwd(path).is_some_and(|dir| same_dir(&dir, cwd)))
}

/// Los eventos desde el byte `from`, y dónde seguir la próxima vez. Una última línea sin su `\n` está a medias: se
/// deja para la siguiente. Las líneas que no son de un evento conocido, o que no se leen, se saltan.
pub fn read_tail(path: &Path, from: u64) -> (Vec<CodexEvent>, u64) {
    let Ok(mut file) = File::open(path) else {
        return (Vec::new(), from);
    };
    // Más corto que lo leído: es otro archivo. Se lee desde el principio.
    let from = match file.metadata() {
        Ok(m) if m.len() < from => 0,
        _ => from,
    };
    if file.seek(SeekFrom::Start(from)).is_err() {
        return (Vec::new(), from);
    }
    let mut reader = BufReader::new(file);
    let (mut events, mut at, mut line) = (Vec::new(), from, Vec::new());
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(n) if line.last() == Some(&b'\n') => {
                at += n as u64;
                events.extend(event(&line));
            }
            _ => break,
        }
    }
    (events, at)
}

/// El nombre de un límite por su ventana: 300 → «5 h», 10080 → «7 d», 43200 → «30 d».
pub fn window_name(minutes: u32) -> String {
    const HOUR: u32 = 60;
    const DAY: u32 = 24 * HOUR;
    if minutes >= DAY && minutes.is_multiple_of(DAY) {
        format!("{} d", minutes / DAY)
    } else if minutes >= HOUR && minutes.is_multiple_of(HOUR) {
        format!("{} h", minutes / HOUR)
    } else {
        format!("{minutes} min")
    }
}

/// Sigue los rollouts de los paneles con Codex: en cada `tick`, el más nuevo de cada uno, solo lo que se escribió
/// desde la vez anterior.
pub struct Follower {
    sessions: PathBuf,
    each: BTreeMap<PaneRef, Follow>,
}

struct Follow {
    cwd: PathBuf,
    since: SystemTime,
    /// Hasta dónde se leyó cada rollout que siguió el panel: si el más nuevo cambia y vuelve, no se relee, y ningún
    /// otro panel lo toma.
    read: HashMap<PathBuf, u64>,
}

impl Follower {
    pub fn new(sessions: PathBuf) -> Follower {
        Follower {
            sessions,
            each: BTreeMap::new(),
        }
    }

    /// Los paneles a seguir, con su carpeta y desde cuándo (`Panes::codex_panes`). Uno que sigue igual no se relee.
    pub fn set(&mut self, panes: &[(PaneRef, PathBuf, SystemTime)]) {
        self.each.retain(|pane, f| {
            panes
                .iter()
                .any(|(p, cwd, since)| p == pane && *cwd == f.cwd && *since == f.since)
        });
        for (pane, cwd, since) in panes {
            self.each.entry(pane.clone()).or_insert_with(|| Follow {
                cwd: cwd.clone(),
                since: *since,
                read: HashMap::new(),
            });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.each.is_empty()
    }

    /// Lo nuevo de cada panel; los que no tienen nada nuevo no aparecen. Cada vez se vuelve a buscar el más nuevo (un
    /// `/new` de Codex empieza otro rollout), pero sin los que otro panel ya siguió: dos Codex en la misma carpeta no
    /// se mezclan. El que arrancó después busca primero; el de antes ya tiene el suyo.
    pub fn tick(&mut self) -> Vec<(PaneRef, Vec<CodexEvent>)> {
        let mut order: Vec<(SystemTime, PaneRef)> = self
            .each
            .iter()
            .map(|(p, f)| (f.since, p.clone()))
            .collect();
        order.sort_by(|a, b| b.cmp(a));
        let mut out = Vec::new();
        for (_, pane) in order {
            let taken: HashSet<PathBuf> = self
                .each
                .iter()
                .filter(|(p, _)| **p != pane)
                .flat_map(|(_, f)| f.read.keys().cloned())
                .collect();
            let Some(f) = self.each.get_mut(&pane) else {
                continue;
            };
            let Some(path) = newest_rollout(&self.sessions, &f.cwd, f.since, &taken) else {
                continue;
            };
            let from = f.read.get(&path).copied().unwrap_or(0);
            let (events, to) = read_tail(&path, from);
            f.read.insert(path, to);
            if !events.is_empty() {
                out.push((pane, events));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

/// Cada cuánto se revisan los rollouts mientras hay Codex en primer plano.
pub const POLL: Duration = Duration::from_secs(1);

/// Las carpetas `AAAA/MM/DD` más nuevas, por nombre, sin recorrer las demás.
fn recent_days(sessions: &Path) -> Vec<PathBuf> {
    let mut days = Vec::new();
    for year in numbered_dirs(sessions) {
        for month in numbered_dirs(&year) {
            for day in numbered_dirs(&month) {
                days.push(day);
                if days.len() == DAYS {
                    return days;
                }
            }
        }
    }
    days
}

/// Las subcarpetas de nombre numérico, de la mayor a la menor.
fn numbered_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())).then(|| (name, e.path()))
        })
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    dirs.into_iter().map(|(_, path)| path).collect()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// La carpeta de la sesión, del `session_meta` de la primera línea.
fn session_cwd(path: &Path) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Meta {
        cwd: PathBuf,
    }
    let mut line = Vec::new();
    BufReader::new(File::open(path).ok()?.take(META_MAX))
        .read_until(b'\n', &mut line)
        .ok()?;
    let (kind, _) = kinds(&line)?;
    (kind == "session_meta").then_some(())?;
    Some(payload::<Meta>(&line)?.cwd)
}

/// Una línea del rollout: `{"type": …, "payload": {…}}`. Solo se nombran las claves que se usan.
#[derive(Deserialize)]
struct Line<P> {
    payload: P,
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "type")]
    kind: String,
    payload: Option<Kind>,
}

#[derive(Deserialize)]
struct Kind {
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// El `type` de la línea y el de su `payload`.
fn kinds(line: &[u8]) -> Option<(String, Option<String>)> {
    let head: Head = serde_json::from_slice(line).ok()?;
    Some((head.kind, head.payload.and_then(|p| p.kind)))
}

fn payload<P: DeserializeOwned>(line: &[u8]) -> Option<P> {
    serde_json::from_slice::<Line<P>>(line)
        .ok()
        .map(|l| l.payload)
}

/// El evento de una línea, si es uno que se usa.
pub(crate) fn event(line: &[u8]) -> Option<CodexEvent> {
    #[derive(Deserialize)]
    struct Turn {
        model: String,
    }
    #[derive(Deserialize)]
    struct Complete {
        duration_ms: Option<f64>,
    }
    #[derive(Deserialize)]
    struct Tokens {
        info: Option<Info>,
        rate_limits: Option<RateLimits>,
    }
    #[derive(Deserialize)]
    struct Info {
        total_token_usage: Option<Usage>,
        last_token_usage: Option<Usage>,
        model_context_window: Option<u64>,
    }
    #[derive(Deserialize)]
    struct Usage {
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
    }
    #[derive(Deserialize)]
    struct RateLimits {
        primary: Option<RawLimit>,
        secondary: Option<RawLimit>,
    }
    #[derive(Deserialize)]
    struct RawLimit {
        used_percent: Option<f64>,
        window_minutes: Option<u64>,
        /// Segundos desde 1970. Como `Value`: si una versión lo manda de otra forma, solo se pierde la hora.
        resets_at: Option<serde_json::Value>,
    }
    impl RawLimit {
        fn limit(self) -> Option<Limit> {
            let resets_at = self
                .resets_at
                .and_then(|v| v.as_f64())
                .filter(|s| s.is_finite() && *s >= 0.0)
                .and_then(|s| {
                    SystemTime::UNIX_EPOCH.checked_add(Duration::try_from_secs_f64(s).ok()?)
                });
            Some(Limit {
                used: self.used_percent.unwrap_or(0.0) as f32,
                window_minutes: u32::try_from(self.window_minutes?).ok()?,
                resets_at,
            })
        }
    }

    match kinds(line)? {
        (k, _) if k == "turn_context" => Some(CodexEvent::Model(payload::<Turn>(line)?.model)),
        (k, Some(e)) if k == "event_msg" => match e.as_str() {
            "task_started" => Some(CodexEvent::TaskStarted),
            "task_complete" => {
                let ms = payload::<Complete>(line)?.duration_ms.unwrap_or(0.0);
                Some(CodexEvent::TaskComplete {
                    duration_ms: ms.max(0.0) as u64,
                })
            }
            "token_count" => {
                let t = payload::<Tokens>(line)?;
                let (usage, last, context_window) = match t.info {
                    Some(i) => (
                        i.total_token_usage,
                        i.last_token_usage,
                        i.model_context_window,
                    ),
                    None => (None, None, None),
                };
                let limits = t
                    .rate_limits
                    .map(|r| [r.primary, r.secondary])
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(RawLimit::limit)
                    .collect();
                Some(CodexEvent::TokenCount {
                    input: usage.as_ref().and_then(|u| u.input_tokens).unwrap_or(0),
                    output: usage.as_ref().and_then(|u| u.output_tokens).unwrap_or(0),
                    last_input: last.as_ref().and_then(|u| u.input_tokens).unwrap_or(0),
                    last_output: last.as_ref().and_then(|u| u.output_tokens).unwrap_or(0),
                    context_window,
                    limits,
                })
            }
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File, OpenOptions};
    use std::io::Write;
    use std::time::Duration;

    use tsuba_plugin::ToPlugin;

    use super::*;
    use crate::estado::Panes;

    /// Una carpeta propia y vacía: las pruebas corren en paralelo.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-agentes-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn meta(cwd: &str) -> String {
        format!(
            r#"{{"timestamp":"2026-12-10T10:00:00.000Z","type":"session_meta","payload":{{"id":"x","cwd":"{cwd}","cli_version":"0.160.1","model_provider":"openai"}}}}"#
        )
    }

    /// Un rollout en `sessions/día` con la carpeta `cwd`, escrito por última vez en `mtime`.
    fn rollout(sessions: &Path, day: &str, name: &str, cwd: &str, mtime: SystemTime) -> PathBuf {
        let dir = sessions.join(day);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("rollout-{name}.jsonl"));
        fs::write(&path, meta(cwd) + "\n").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        path
    }

    #[test]
    fn codex_is_found_by_foreground_and_cwd() {
        let sessions = scratch("found");
        let now = SystemTime::now();
        let ago = |s: u64| now - Duration::from_secs(s);

        // El panel: Codex en primer plano en /r.
        let mut panes = Panes::default();
        let pane = "4127-3".to_owned();
        let _ = panes.apply(
            &ToPlugin::PaneOpened {
                pane: pane.clone(),
                cwd: Some("/r".into()),
            },
            ago(60),
        );
        let _ = panes.apply(
            &ToPlugin::Foreground {
                pane: pane.clone(),
                program: Some("codex".into()),
            },
            ago(60),
        );
        let [(p, cwd, since)] = &panes.codex_panes()[..] else {
            panic!("Codex en primer plano: {:?}", panes.codex_panes());
        };
        assert_eq!((p, cwd.as_path()), (&pane, Path::new("/r")));

        // El de otra carpeta es el más nuevo; de /r hay uno de antes de `since`, uno viejo y uno nuevo.
        rollout(&sessions, "2026/12/10", "otro", "/otro", ago(1));
        rollout(&sessions, "2026/12/10", "antes", "/r", ago(3600));
        let old = rollout(&sessions, "2026/12/09", "viejo", "/r", ago(30));
        let new = rollout(&sessions, "2026/12/10", "nuevo", "/r", ago(5));
        // Una carpeta de hace un año no se revisa, aunque su archivo sea el más nuevo.
        rollout(&sessions, "2025/12/10", "historia", "/r", ago(0));
        assert_eq!(
            newest_rollout(&sessions, cwd, *since, &HashSet::new()),
            Some(new.clone())
        );
        // El que sigue otro panel no se toma.
        assert_eq!(
            newest_rollout(&sessions, cwd, *since, &HashSet::from([new])),
            Some(old)
        );

        // Nada escrito desde `since`, o ninguno en esa carpeta.
        assert_eq!(
            newest_rollout(
                &sessions,
                cwd,
                now + Duration::from_secs(60),
                &HashSet::new()
            ),
            None
        );
        assert_eq!(
            newest_rollout(&sessions, Path::new("/nada"), *since, &HashSet::new()),
            None
        );
        assert_eq!(
            newest_rollout(&sessions.join("no-existe"), cwd, *since, &HashSet::new()),
            None
        );
    }

    #[test]
    fn codex_rollout_is_read_incrementally() {
        let dir = scratch("tail");
        let path = dir.join("rollout.jsonl");
        let lines = [
            meta("/r"),
            r#"{"type":"turn_context","payload":{"model":"gpt-5-codex","approval_policy":"on-request","cwd":"/r"}}"#.into(),
            r#"{"type":"event_msg","payload":{"type":"task_started","model_context_window":272000}}"#.into(),
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"task_started secreto"}]}}"#.into(),
            r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1200,"cached_input_tokens":800,"output_tokens":340,"total_tokens":1540},"last_token_usage":{"input_tokens":10,"output_tokens":2},"model_context_window":272000},"rate_limits":{"primary":{"used_percent":12.5,"window_minutes":43200,"resets_at":1767225600},"secondary":null,"plan_type":"plus"}}}"#.into(),
            r#"{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":3.0,"window_minutes":300},"secondary":{"used_percent":40,"window_minutes":10080,"resets_at":1767225600}}}}"#.into(),
            "no es json".into(),
        ];
        fs::write(&path, lines.join("\n") + "\n").unwrap();
        // Una línea a medias al final.
        let done = r#"{"type":"event_msg","payload":{"type":"task_complete","last_agent_message":"hola","duration_ms":4521}}"#;
        let (head, rest) = done.split_at(30);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(head.as_bytes()).unwrap();

        let (events, offset) = read_tail(&path, 0);
        let resets = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_767_225_600));
        assert_eq!(
            events,
            [
                CodexEvent::Model("gpt-5-codex".into()),
                CodexEvent::TaskStarted,
                CodexEvent::TokenCount {
                    input: 1200,
                    output: 340,
                    last_input: 10,
                    last_output: 2,
                    context_window: Some(272_000),
                    limits: vec![Limit {
                        used: 12.5,
                        window_minutes: 43200,
                        resets_at: resets,
                    }],
                },
                CodexEvent::TokenCount {
                    input: 0,
                    output: 0,
                    last_input: 0,
                    last_output: 0,
                    context_window: None,
                    limits: vec![
                        Limit {
                            used: 3.0,
                            window_minutes: 300,
                            resets_at: None,
                        },
                        Limit {
                            used: 40.0,
                            window_minutes: 10080,
                            resets_at: resets,
                        },
                    ],
                },
            ]
        );
        let whole = fs::metadata(&path).unwrap().len();
        assert_eq!(
            offset,
            whole - head.len() as u64,
            "la línea a medias espera"
        );

        // Lo mismo otra vez: nada nuevo.
        assert_eq!(read_tail(&path, offset), (Vec::new(), offset));
        // Se termina de escribir: llega solo ella.
        file.write_all(rest.as_bytes()).unwrap();
        file.write_all(b"\n").unwrap();
        let (events, end) = read_tail(&path, offset);
        assert_eq!(events, [CodexEvent::TaskComplete { duration_ms: 4521 }]);
        assert_eq!(end, fs::metadata(&path).unwrap().len());
        // Un archivo que no está no tiene eventos.
        assert_eq!(read_tail(&dir.join("no"), 0), (Vec::new(), 0));
    }

    #[test]
    fn the_follower_reads_only_whats_new() {
        let sessions = scratch("follower");
        let since = SystemTime::now() - Duration::from_secs(60);
        let path = rollout(&sessions, "2026/12/10", "a", "/r", SystemTime::now());
        let started = r#"{"type":"event_msg","payload":{"type":"task_started"}}"#;
        let complete = r#"{"type":"event_msg","payload":{"type":"task_complete","duration_ms":7}}"#;
        let append = |line: &str| {
            let mut f = OpenOptions::new().append(true).open(&path).unwrap();
            writeln!(f, "{line}").unwrap();
        };
        append(started);

        let mut follower = Follower::new(sessions.clone());
        assert!(follower.is_empty() && follower.tick().is_empty());
        let pane = "4127-3".to_owned();
        let watched = [(pane.clone(), PathBuf::from("/r"), since)];
        follower.set(&watched);
        assert_eq!(
            follower.tick(),
            [(pane.clone(), vec![CodexEvent::TaskStarted])]
        );
        assert!(follower.tick().is_empty());
        // La misma lista otra vez no vuelve a leer desde el principio.
        follower.set(&watched);
        assert!(follower.tick().is_empty());
        append(complete);
        assert_eq!(
            follower.tick(),
            [(pane, vec![CodexEvent::TaskComplete { duration_ms: 7 }])]
        );
        follower.set(&[]);
        assert!(follower.is_empty());
    }

    #[test]
    fn two_codex_in_one_folder_follow_their_own() {
        let sessions = scratch("two");
        let now = SystemTime::now();
        let since = now - Duration::from_secs(60);
        let append = |path: &Path, line: &str| {
            let mut f = OpenOptions::new().append(true).open(path).unwrap();
            writeln!(f, "{line}").unwrap();
        };
        let started = r#"{"type":"event_msg","payload":{"type":"task_started"}}"#;
        let done = |ms: u64| {
            format!(
                r#"{{"type":"event_msg","payload":{{"type":"task_complete","duration_ms":{ms}}}}}"#
            )
        };
        let (a, b) = ("1-1".to_owned(), "1-2".to_owned());
        let r = PathBuf::from("/r");

        // Codex en A.
        let ra = rollout(
            &sessions,
            "2026/12/10",
            "a",
            "/r",
            now - Duration::from_secs(5),
        );
        append(&ra, started);
        let mut follower = Follower::new(sessions.clone());
        follower.set(&[(a.clone(), r.clone(), since)]);
        assert_eq!(
            follower.tick(),
            [(a.clone(), vec![CodexEvent::TaskStarted])]
        );

        // Después, otro Codex en B, en la misma carpeta: su rollout es el más nuevo, y el de A se sigue escribiendo.
        let rb = rollout(&sessions, "2026/12/10", "b", "/r", now);
        append(&rb, &done(5));
        let both = [
            (a.clone(), r.clone(), since),
            (b.clone(), r.clone(), since + Duration::from_secs(30)),
        ];
        follower.set(&both);
        assert_eq!(
            follower.tick(),
            [(b.clone(), vec![CodexEvent::TaskComplete { duration_ms: 5 }])]
        );
        append(&ra, &done(1));
        assert_eq!(
            follower.tick(),
            [(a.clone(), vec![CodexEvent::TaskComplete { duration_ms: 1 }])]
        );
        append(&rb, started);
        assert_eq!(follower.tick(), [(b, vec![CodexEvent::TaskStarted])]);

        // `/new` en A, solo: un rollout nuevo, y A lo sigue.
        follower.set(&both[..1]);
        let ra2 = rollout(&sessions, "2026/12/10", "a2", "/r", SystemTime::now());
        append(&ra2, started);
        // El más nuevo de verdad: escrito en el mismo tic del kernel que el de B, llevaría su misma fecha.
        File::options()
            .write(true)
            .open(&ra2)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(1))
            .unwrap();
        assert_eq!(follower.tick(), [(a, vec![CodexEvent::TaskStarted])]);
    }

    #[test]
    fn numbers_out_of_range_in_a_rollout() {
        // Una hora de reinicio que no cabe en un `SystemTime` se pierde, sin tumbar al plugin.
        let line = br#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":18446744073709551615,"output_tokens":5},"model_context_window":1},"rate_limits":{"primary":{"used_percent":5,"window_minutes":300,"resets_at":1e19},"secondary":{"used_percent":5,"window_minutes":10080,"resets_at":1.7e308}}}}"#;
        let Some(CodexEvent::TokenCount { limits, .. }) = event(line) else {
            panic!("un token_count");
        };
        assert!(limits.iter().all(|l| l.resets_at.is_none()), "{limits:?}");
    }

    #[test]
    fn limits_are_named_by_window() {
        assert_eq!(window_name(300), "5 h");
        assert_eq!(window_name(10080), "7 d");
        assert_eq!(window_name(43200), "30 d");
        assert_eq!(window_name(1440), "1 d");
        assert_eq!(window_name(60), "1 h");
        assert_eq!(window_name(90), "90 min");
    }
}
