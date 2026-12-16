//! El consumo, sesión por sesión (⌘⇧U): una hoja al centro con cada sesión de Claude Code y de Codex (proyecto, rama,
//! título, modelo, duración, tokens, «$» y «+/−»), filtradas por Hoy, Semana o Mes. Arriba, el registro (`Ledger`):
//! los totales del rango contra el periodo anterior, el gasto por día (por hora en Hoy), por proyecto y por lado. Un
//! clic en un proyecto filtra solo la tabla.
//!
//! **De dónde sale** (investigacion-mercado.md, «Tablero de consumo por sesión»; investigacion-fuentes.md §2 y §5).
//! Solo claves y valores de uso; el texto de los mensajes se salta sin guardarse (los structs nombran solo estas
//! claves). Los títulos sí: son nombres de la sesión, no mensajes.
//! - **Claude Code**, `<projects>/<carpeta>/<sesión>.jsonl`:
//!   - de cada línea, `type`, `timestamp`, `cwd` (la primera que dijo; el proyecto es su última parte, y hoy.rs la
//!     agrupa por las carpetas de cada proyecto) y `gitBranch` (la última que dijo);
//!   - del asistente, `message.{id, model, usage}`. Los tokens son `input_tokens + output_tokens +
//!     cache_creation_input_tokens`: lo leído del caché (`cache_read_input_tokens`) no se suma porque se repite en cada
//!     llamada y taparía lo demás. Claude Code escribe una respuesta en varias líneas con el mismo `message.id` y el
//!     mismo `usage`: cuenta una vez, o la respuesta pesaría el doble o el triple. `<synthetic>` no es un modelo. El
//!     modelo de la sesión es el de más tokens, con «+N» si hubo otros;
//!   - el título: `custom-title` (el que le diste), si no `agent-name`, si no `ai-title`. La clave de adentro solo
//!     está verificada para `ai-title` (`aiTitle`); `customTitle` y `agentName` siguen ese patrón **[H]**: si no
//!     fueran esas, queda el `aiTitle`;
//!   - el costo y las líneas `+/−`, de la última línea `type:"cost-state"` (`totalCostUSD`, `totalLinesAdded`,
//!     `totalLinesRemoved`). No está documentada: si falta, el costo queda vacío («—», nunca «$0.00») y las líneas
//!     también;
//!   - **los subagentes** (`<carpeta>/<sesión>/subagents/**/agent-*.jsonl`) suman sus tokens a su sesión: los gastó
//!     ella. El costo es el que dice el `cost-state` de la sesión, tal cual;
//!   - empieza en su primer `timestamp`; su duración es el tiempo activo: la suma de los huecos entre líneas
//!     seguidas, sin los de más de `IDLE` (te fuiste). `totalDuration` no se usa: su unidad no está verificada.
//! - **Codex**, `<sessions>/AAAA/MM/DD/rollout-*.jsonl` (los eventos los lee `codex::event`): el proyecto, de
//!   `session_meta.payload.cwd`; empieza en el `timestamp` de esa línea **[H]** (está en los rollouts que imitan las
//!   pruebas de codex.rs; si falta, la hora del archivo); el modelo, del último `turn_context`; los tokens, los
//!   últimos `total_token_usage` (`input + output`; en Codex `input` ya incluye lo leído del caché); la duración, la
//!   suma de los `task_complete.duration_ms` (lo que trabajó el agente). Sin rama, sin título y sin dinero: Codex no
//!   lo calcula.
//!
//! **Cómo se lee.** Cada archivo una vez, de corrido, línea por línea; una línea de más de `MAX_LINE` se salta sin
//! guardarse entera. El índice (`<estado>/agentes/consumo.json`) guarda, por sesión, el tamaño y la hora del archivo
//! (con sus subagentes: la suma de los tamaños y la más nueva de las horas) y lo que se sacó de él: solo se relee lo
//! que cambió. Se escribe de una vez (temporal y `rename`, 0600); uno roto o de otro formato se rehace sin decir nada.
//! Los archivos escritos por última vez hace más de `WINDOW` (61 días: el Mes y su periodo anterior, más uno por la
//! hora local) no se leen: no empezaron dentro de ningún rango ni del periodo con que se compara. Lo lee el plugin en
//! su propio hilo (main.rs), nunca la app.
//!
//! **Rangos**, por la hora local en que empezó la sesión: Hoy desde las 0:00; Semana, los últimos 7 días contando hoy
//! (desde las 0:00 de hace 6 días); Mes, los últimos 30 contando hoy. Días de calendario, no semanas ni meses: así el
//! lunes o el día 1 no dejan la hoja vacía.
//!
//! **La hoja** muestra a lo más `SHOW_ROWS` sesiones, las más nuevas, con celdas cortadas: pesa unos 90 KB en el peor
//! caso, muy por debajo de `MAX_LINE` del protocolo (1 MiB; lo prueba `the_sheet_stays_small`). Los totales cuentan
//! todas las del rango, también las que no se muestran. Las gráficas cuentan dinero; las sesiones sin costo (Codex) van
//! en la nota del pie.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tsuba_plugin::{
    Anchor, Chip, Column, Fit, FromPlugin, LayerId, Ledger, Rest, Row, Share, Sheet, ToPlugin,
    Tone, Total,
};

use crate::codex::{self, CodexEvent};
use crate::estado::{Agent, local};
use crate::idioma::{DIAS_CORTOS, MESES_CORTOS, t};
use crate::panel::span;
use crate::transcripcion::{Clip, MAX_LINE, Num, Obj, cut, one_line, parse_time};

/// El id de la capa.
pub const LAYER: &str = "consumo";
/// El atajo (⌘⇧U).
pub const SHORTCUT: &str = "usage";
/// El índice, dentro de la carpeta de estado.
pub const INDEX: &str = "agentes/consumo.json";
/// Las sesiones que se muestran, las más nuevas.
pub const SHOW_ROWS: usize = 200;
/// Lo más alto de la hoja.
const MAX_H: f32 = 520.0;
/// Un hueco más largo entre dos líneas de una transcripción no cuenta como tiempo de la sesión.
const IDLE: Duration = Duration::from_secs(15 * 60);
/// Un archivo escrito por última vez hace más no se lee: el Mes y los 30 días de antes, con los que se compara (uno
/// más por la hora local).
const WINDOW: Duration = Duration::from_secs(61 * 86_400);
/// Hasta qué profundidad se buscan los subagentes y los rollouts.
pub(crate) const DEPTH: usize = 4;
/// El formato del índice: otro se rehace. La 2 guarda la carpeta de cada sesión (`cwd`).
const VERSION: u32 = 2;
/// La lista de los lados, en la carpeta de estado; la escribe la app (`lados.rs`), en su formato `SIDES_VERSION`.
const SIDES: &str = "lados.json";
const SIDES_VERSION: u32 = 1;
/// Lo más largo de cada celda, en caracteres. La hoja del registro es ancha y la app corta el título a lo que quepa
/// (`Ledger.table`): el título va casi entero, hasta lo más que dibuja la app en una celda (64).
const CELL_PROJECT: usize = 16;
const CELL_BRANCH: usize = 24;
const CELL_TITLE: usize = 64;
/// Cómo va cada columna de la tabla: proyecto, rama, título (el que toma lo que sobra), modelo, y las cifras.
const TABLE: [Fit; 8] = [
    Fit::Text,
    Fit::Text,
    Fit::Wide,
    Fit::Text,
    Fit::Number,
    Fit::Number,
    Fit::Number,
    Fit::Number,
];
const CELL_MODEL: usize = 16;
/// Los botones de los chips: `rango:<nombre>`.
const CHIP: &str = "rango:";
/// El botón de cada proyecto del registro: `proyecto:<nombre>`.
const PROJECT: &str = "proyecto:";
/// El del pie de la tabla filtrada.
const CLEAR: &str = "quitar-filtro";
/// Los proyectos que el registro nombra; los demás van juntos en el resto.
const TOP: usize = 4;
const NONE: &str = "—";

/// Una sesión de Claude Code o de Codex.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub agent: Agent,
    pub project: String,
    pub branch: Option<String>,
    pub title: String,
    pub model: String,
    pub started: SystemTime,
    pub duration: Duration,
    pub tokens: u64,
    pub cost_usd: Option<f64>,
    pub added: u32,
    pub removed: u32,
    /// La carpeta donde corrió; vacía si la transcripción no la dice.
    pub cwd: PathBuf,
    /// El id del lado; `None`, el de omisión. No se guarda en el índice: lo pone `Index::mark_sides`.
    pub side: Option<String>,
}

/// Qué sesiones muestra la hoja, por cuándo empezaron.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    #[default]
    Today,
    Week,
    Month,
}

impl Range {
    /// Cada rango con su chip, su nombre en el botón, el título de la hoja (los dos, claves del catálogo) y cuántos
    /// días cuenta (con hoy).
    const ALL: [(Range, &'static str, &'static str, &'static str, i32); 3] = [
        (Range::Today, "consumo-hoy", "hoy", "consumo-titulo-hoy", 1),
        (
            Range::Week,
            "consumo-semana",
            "semana",
            "consumo-titulo-semana",
            7,
        ),
        (Range::Month, "consumo-mes", "mes", "consumo-titulo-mes", 30),
    ];

    fn row(self) -> (Range, &'static str, &'static str, &'static str, i32) {
        Range::ALL
            .into_iter()
            .find(|r| r.0 == self)
            .unwrap_or(Range::ALL[0])
    }

    /// Cuántos días cuenta, con hoy.
    pub(crate) fn days(self) -> i32 {
        self.row().4
    }

    /// Las 0:00 locales del primer día del rango, visto en `now`.
    pub(crate) fn start(self, now: SystemTime) -> SystemTime {
        let days = self.days();
        midnight(now, days - 1)
            .unwrap_or_else(|| now - Duration::from_secs(u64::from(days.unsigned_abs()) * 86_400))
    }
}

/// Las 0:00 locales de hace `back` días, contando desde el día de `now` (`mktime` resuelve el cambio de horario).
fn midnight(now: SystemTime, back: i32) -> Option<SystemTime> {
    let mut tm = local(now)?;
    tm.tm_hour = 0;
    tm.tm_min = 0;
    tm.tm_sec = 0;
    tm.tm_mday -= back;
    from_local(tm)
}

/// La misma hora local `n` días antes: con un cambio de horario en medio no son `n` veces 24 h.
fn days_before(now: SystemTime, n: i32) -> SystemTime {
    local(now)
        .and_then(|mut tm| {
            tm.tm_mday -= n;
            from_local(tm)
        })
        .unwrap_or_else(|| now - Duration::from_secs(u64::from(n.unsigned_abs()) * 86_400))
}

/// El instante de una hora local; `mktime` decide si había horario de verano.
fn from_local(mut tm: libc::tm) -> Option<SystemTime> {
    tm.tm_isdst = -1;
    // SAFETY: `mktime` solo lee y normaliza `tm`, que vive durante la llamada.
    let secs = unsafe { libc::mktime(&mut tm) };
    if secs == -1 {
        return None;
    }
    match u64::try_from(secs) {
        Ok(after) => UNIX_EPOCH.checked_add(Duration::from_secs(after)),
        Err(_) => UNIX_EPOCH.checked_sub(Duration::from_secs(secs.unsigned_abs())),
    }
}

/// Lo que se compara: el rango visto en `days_before(now, days)`, de su inicio a ese instante. Hoy a las 9:00 se
/// compara con ayer hasta las 9:00, no con el día entero: si no, la mañana siempre parecería un ahorro.
fn previous(range: Range, now: SystemTime) -> (SystemTime, SystemTime) {
    let then = days_before(now, range.days());
    (range.start(then), then)
}

/// Lo que se leyó de cada sesión, por la ruta de su archivo, con el tamaño y la hora que tenía.
#[derive(Default)]
pub struct Index {
    entries: BTreeMap<PathBuf, Entry>,
}

struct Entry {
    size: u64,
    mtime: SystemTime,
    session: Session,
}

/// Una sesión por leer: su archivo (la clave del índice), los archivos que la forman y su huella.
struct Found {
    key: PathBuf,
    agent: Agent,
    files: Vec<PathBuf>,
    size: u64,
    mtime: SystemTime,
}

impl Index {
    /// El índice guardado en `path`. Si no está, está roto o es de otro formato, uno vacío: se rehace al refrescarlo.
    pub fn load(path: &Path) -> Index {
        let Ok(bytes) = fs::read(path) else {
            return Index::default();
        };
        let Ok(saved) = serde_json::from_slice::<Saved>(&bytes) else {
            return Index::default();
        };
        if saved.version != VERSION {
            return Index::default();
        }
        Index {
            entries: saved
                .entries
                .into_iter()
                .filter_map(SavedEntry::entry)
                .collect(),
        }
    }

    /// Lo guarda en `path` de una vez (temporal y `rename`), solo para ti (0600). Si no cambió, no escribe.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let saved = Saved {
            version: VERSION,
            entries: self
                .entries
                .iter()
                .filter_map(|(path, e)| SavedEntry::new(path, e))
                .collect(),
        };
        let bytes = serde_json::to_vec(&saved).map_err(io::Error::other)?;
        if fs::read(path).is_ok_and(|old| old == bytes) {
            return Ok(());
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        let written = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .and_then(|mut f| f.write_all(&bytes))
            .and_then(|()| fs::rename(&tmp, path));
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        written
    }

    /// Busca las sesiones en `claude` (la carpeta `projects` de Claude Code) y `codex` (la carpeta `sessions` de
    /// Codex) y lee las que cambiaron desde la vez anterior. Las que ya no están, o se escribieron hace más de
    /// `WINDOW`, salen del índice. Devuelve cuántas leyó.
    pub fn refresh(&mut self, claude: &Path, codex: &Path) -> usize {
        self.refresh_at(claude, codex, SystemTime::now())
    }

    fn refresh_at(&mut self, claude: &Path, codex: &Path, now: SystemTime) -> usize {
        let since = now.checked_sub(WINDOW).unwrap_or(UNIX_EPOCH);
        let mut old = std::mem::take(&mut self.entries);
        let mut read = 0;
        for f in claude_sessions(claude)
            .into_iter()
            .chain(codex_sessions(codex))
            .filter(|f| f.mtime >= since)
        {
            let entry = match old.remove(&f.key) {
                Some(e) if e.size == f.size && e.mtime == f.mtime => e,
                _ => {
                    read += 1;
                    Entry {
                        size: f.size,
                        mtime: f.mtime,
                        session: match f.agent {
                            Agent::Claude => read_claude(&f.files, f.mtime),
                            Agent::Codex => read_codex(&f.key, f.mtime),
                        },
                    }
                }
            };
            self.entries.insert(f.key, entry);
        }
        read
    }

    /// Las sesiones que gastaron algo, la más nueva primero.
    pub fn sessions(&self) -> Vec<&Session> {
        let mut out: Vec<&Session> = self
            .entries
            .values()
            .map(|e| &e.session)
            .filter(|s| s.tokens > 0 || s.cost_usd.is_some())
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.started));
        out
    }

    /// El lado de cada sesión de Claude Code, por el nombre de su archivo (el `session_id`); las demás, en el de
    /// omisión. Pisa lo de antes: una captura que ya no está deja su sesión en el de omisión.
    pub fn mark_sides(&mut self, sides: &HashMap<String, String>) {
        for (key, e) in &mut self.entries {
            // Codex no cuenta por lado: no da dinero.
            e.session.side = (e.session.agent == Agent::Claude)
                .then(|| key.file_stem()?.to_str())
                .flatten()
                .and_then(|id| sides.get(id).cloned());
        }
    }
}

/// El id del lado de una ruta `…/lados/<id>/claude/…`: el componente tras el último `lados`, si el que le sigue es
/// `claude` y el id es `[a-z0-9-]+` (como los crea Ajustes → Lados).
pub(crate) fn side_of(path: &Path) -> Option<String> {
    use std::path::Component;
    let parts: Vec<Component> = path.components().collect();
    let at = parts
        .iter()
        .rposition(|c| *c == Component::Normal("lados".as_ref()))?;
    let (Some(Component::Normal(id)), Some(Component::Normal(next))) =
        (parts.get(at + 1), parts.get(at + 2))
    else {
        return None;
    };
    let id = id.to_str()?;
    let ok = !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    (ok && *next == "claude").then(|| id.to_owned())
}

/// `session_id → lado`, de las capturas de la línea de estado en `dir` (`agentes/lineas`). La transcripción es
/// compartida entre lados, así que solo la captura dice con qué cuenta corrió. Solo las que dicen un lado; lo que no se
/// lee como captura se salta, y las escritas antes de `now − WINDOW` también.
pub(crate) fn sides(dir: &Path) -> HashMap<String, String> {
    sides_at(dir, SystemTime::now())
}

fn sides_at(dir: &Path, now: SystemTime) -> HashMap<String, String> {
    let since = now.checked_sub(WINDOW).unwrap_or(UNIX_EPOCH);
    let mut out = HashMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let n = name.to_string_lossy();
        // Los temporales del envoltorio (`.…tmp`) y lo que no es `.json`, como `Watcher`.
        if n.starts_with('.') || !n.ends_with(".json") {
            continue;
        }
        // Una sesión del rango escribe su captura dentro de `WINDOW`: las de antes no se releen en cada refresco.
        if e.metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| at < since)
        {
            continue;
        }
        let Some(c) = crate::lineas::read_upto(&e.path(), 64 << 10)
            .and_then(|b| crate::lineas::load(&b, UNIX_EPOCH))
        else {
            continue;
        };
        // El `.claude.json` es el de la cuenta con que corrió: si está, decide, y fuera de `lados/` es el de omisión.
        // La transcripción pasa por la carpeta del lado (hipótesis) y solo sirve a las capturas de antes, sin él.
        let side = match c.config.as_deref() {
            Some(config) => side_of(config),
            None => c.transcript.as_deref().and_then(side_of),
        };
        // El `session_id` como nombre de archivo, como `Watcher`: la captura pudo escribirla otro.
        if let (Some(side), Some(id)) = (side, crate::lineas::file_name(&c.session)) {
            out.insert(id.to_owned(), side);
        }
    }
    out
}

/// Los nombres de los lados, de `<estado>/lados.json` (lo escribe la app): `(None, nombre del de omisión)` y
/// `(Some(id), nombre)` de cada otro. Sin archivo, roto o de otra versión: solo `(None, "")`. Se lee solo lo que hace
/// falta (`version`, `omision.nombre`, `otros[].{id,nombre}`): este crate no depende de la app.
pub(crate) fn side_names(state: &Path) -> Vec<(Option<String>, String)> {
    #[derive(Deserialize)]
    struct Sides {
        version: u32,
        omision: DefaultSide,
        otros: Vec<Other>,
    }
    #[derive(Deserialize)]
    struct DefaultSide {
        nombre: String,
    }
    #[derive(Deserialize)]
    struct Other {
        id: String,
        nombre: String,
    }
    let Some(sides) = crate::lineas::read_upto(&state.join(SIDES), 64 << 10)
        .and_then(|b| serde_json::from_slice::<Sides>(&b).ok())
        .filter(|s| s.version == SIDES_VERSION)
    else {
        return vec![(None, String::new())];
    };
    // Un id que no es `[a-z0-9-]+` se ignora, como en la app y en `side_of`: un archivo editado a mano no pone nombres
    // a ids raros.
    let safe = |id: &str| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    std::iter::once((None, sides.omision.nombre))
        .chain(
            sides
                .otros
                .into_iter()
                .filter(|o| safe(&o.id))
                .map(|o| (Some(o.id), o.nombre)),
        )
        .collect()
}

/// Las sesiones de Claude Code: cada `<carpeta>/<sesión>.jsonl` con sus subagentes.
fn claude_sessions(projects: &Path) -> Vec<Found> {
    let mut out = Vec::new();
    for dir in subdirs(projects) {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.strip_suffix(".jsonl") else {
                continue;
            };
            if !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let mut files = vec![e.path()];
            walk(
                &dir.join(stem).join("subagents"),
                DEPTH,
                &|n| n.starts_with("agent-") && n.ends_with(".jsonl"),
                &mut files,
            );
            if let Some(found) = found(Agent::Claude, files) {
                out.push(found);
            }
        }
    }
    out
}

/// Los rollouts de Codex, en sus carpetas de día.
fn codex_sessions(sessions: &Path) -> Vec<Found> {
    let mut files = Vec::new();
    walk(
        sessions,
        DEPTH,
        &|n| n.starts_with("rollout-") && n.ends_with(".jsonl"),
        &mut files,
    );
    files
        .into_iter()
        .filter_map(|f| found(Agent::Codex, vec![f]))
        .collect()
}

/// Su huella: la suma de los tamaños y la hora más nueva. Sin el primero (se borró al buscarlo), nada.
fn found(agent: Agent, files: Vec<PathBuf>) -> Option<Found> {
    let mut size = 0u64;
    let mut mtime = UNIX_EPOCH;
    for (i, f) in files.iter().enumerate() {
        match fs::metadata(f) {
            Ok(m) => {
                size = size.saturating_add(m.len());
                mtime = mtime.max(m.modified().unwrap_or(UNIX_EPOCH));
            }
            Err(_) if i == 0 => return None,
            Err(_) => {}
        }
    }
    Some(Found {
        key: files.first()?.clone(),
        agent,
        files,
        size,
        mtime,
    })
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect()
}

/// Los archivos de `dir` y sus subcarpetas, hasta `depth` niveles, cuyo nombre pasa `keep`, en orden. Los enlaces no
/// se siguen.
pub(crate) fn walk(dir: &Path, depth: usize, keep: &dyn Fn(&str) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for e in entries {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() && depth > 1 {
            walk(&e.path(), depth - 1, keep, out);
        } else if kind.is_file() && keep(&e.file_name().to_string_lossy()) {
            out.push(e.path());
        }
    }
}

/// Cada línea de `path`, de corrido. Una de más de `MAX_LINE` se salta sin guardarse entera; la última, aunque no
/// tenga su `\n` (si está a medias no se entiende y se salta).
fn each_line(path: &Path, mut f: impl FnMut(&[u8])) {
    let Ok(file) = File::open(path) else {
        return;
    };
    let mut reader = BufReader::with_capacity(64 << 10, file);
    let mut line = Vec::new();
    let mut skipping = false;
    loop {
        let buf = match reader.fill_buf() {
            Ok(buf) if !buf.is_empty() => buf,
            _ => break,
        };
        let (piece, ends) = match buf.iter().position(|&b| b == b'\n') {
            Some(i) => (&buf[..i], true),
            None => (buf, false),
        };
        let used = piece.len() + usize::from(ends);
        if !skipping {
            if line.len() + piece.len() > MAX_LINE {
                skipping = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(piece);
            }
        }
        reader.consume(used);
        if ends {
            if !skipping {
                f(&line);
            }
            line.clear();
            skipping = false;
        }
    }
    if !skipping && !line.is_empty() {
        f(&line);
    }
}

/// Un número de tokens o de líneas: entero, no negativo y acotado.
fn count(n: &Num) -> u64 {
    n.0.filter(|v| v.is_finite() && *v >= 0.0)
        .map_or(0, |v| v.min(u64::MAX as f64) as u64)
}

/// La última parte de una carpeta.
fn project(cwd: &str) -> String {
    Path::new(cwd)
        .file_name()
        .map(|n| one_line(&n.to_string_lossy(), CELL_PROJECT * 4))
        .unwrap_or_default()
}

/// Una sesión de Claude Code: su transcripción (`files[0]`) y sus subagentes. `mtime`, si no trae ninguna hora.
fn read_claude(files: &[PathBuf], mtime: SystemTime) -> Session {
    let mut first: Option<SystemTime> = None;
    let mut last: Option<SystemTime> = None;
    let mut active = Duration::ZERO;
    let (mut cwd, mut branch) = (String::new(), String::new());
    let (mut custom, mut agent_name, mut ai) = (String::new(), String::new(), String::new());
    let mut models: BTreeMap<String, u64> = BTreeMap::new();
    let mut tokens = 0u64;
    let mut cost: Option<(Option<f64>, u32, u32)> = None;
    for (i, path) in files.iter().enumerate() {
        let main = i == 0;
        let mut seen: HashSet<String> = HashSet::new();
        each_line(path, |bytes| {
            let Ok(l) = serde_json::from_slice::<ClaudeLine>(bytes) else {
                return;
            };
            if let Some((n, model)) = tokens_of(&l, &mut seen) {
                tokens = tokens.saturating_add(n);
                if main && !model.is_empty() {
                    let t = models.entry(one_line(model, 64)).or_default();
                    *t = t.saturating_add(n);
                }
            }
            if !main {
                return;
            }
            if let Some(at) = parse_time(&l.timestamp.0) {
                first.get_or_insert(at);
                if let Some(before) = last
                    && let Ok(gap) = at.duration_since(before)
                    && gap <= IDLE
                {
                    active = active.saturating_add(gap);
                }
                last = Some(last.map_or(at, |l| l.max(at)));
            }
            if cwd.is_empty() && !l.cwd.0.is_empty() {
                cwd = l.cwd.0.clone();
            }
            if !l.branch.0.is_empty() {
                branch = l.branch.0.clone();
            }
            match l.kind.0.as_str() {
                "custom-title" if !l.custom_title.0.is_empty() => custom = l.custom_title.0.clone(),
                "agent-name" if !l.agent_name.0.is_empty() => agent_name = l.agent_name.0.clone(),
                "ai-title" if !l.ai_title.0.is_empty() => ai = l.ai_title.0.clone(),
                "cost-state" => {
                    let usd = l.cost.0.filter(|v| v.is_finite() && *v >= 0.0);
                    let lines = |n: &Num| u32::try_from(count(n)).unwrap_or(u32::MAX);
                    cost = Some((usd, lines(&l.added), lines(&l.removed)));
                }
                _ => {}
            }
        });
    }
    let title = [custom, agent_name, ai]
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or_default();
    let (cost_usd, added, removed) = cost.unwrap_or((None, 0, 0));
    Session {
        agent: Agent::Claude,
        project: project(&cwd),
        branch: (!branch.is_empty()).then(|| one_line(&branch, CELL_BRANCH * 4)),
        title: one_line(&title, CELL_TITLE * 4),
        model: main_model(&models),
        started: first.unwrap_or(mtime),
        duration: active,
        tokens,
        cost_usd,
        added,
        removed,
        cwd: PathBuf::from(cwd),
        side: None,
    }
}

/// Los tokens de una línea del asistente y su modelo: `input + output + cache_creation`. Un `message.id` cuenta una vez
/// (`seen`) y `<synthetic>` no cuenta. `None` si la línea no cuenta.
fn tokens_of<'a>(l: &'a ClaudeLine, seen: &mut HashSet<String>) -> Option<(u64, &'a str)> {
    let m = l.message.0.as_ref()?;
    let u = m.usage.0.as_ref()?;
    let (id, model) = (m.id.0.as_str(), m.model.0.as_str());
    if l.kind.0 != "assistant"
        || model == "<synthetic>"
        || !(id.is_empty() || seen.insert(id.to_owned()))
    {
        return None;
    }
    let n = count(&u.input_tokens)
        .saturating_add(count(&u.output_tokens))
        .saturating_add(count(&u.cache_creation_input_tokens));
    Some((n, model))
}

/// Los tokens de una línea de transcript de Claude Code con la regla del consumo (input + output + cache_creation; un
/// `message.id` una vez; `<synthetic>` no cuenta). 0 si no es del asistente.
pub(crate) fn tokens_de_linea(bytes: &[u8], vistos: &mut HashSet<String>) -> u64 {
    serde_json::from_slice::<ClaudeLine>(bytes)
        .ok()
        .and_then(|l| tokens_of(&l, vistos).map(|(n, _)| n))
        .unwrap_or(0)
}

/// El modelo con más tokens, y «+N» si hubo otros.
fn main_model(models: &BTreeMap<String, u64>) -> String {
    let Some((top, _)) = models.iter().max_by_key(|(_, n)| **n) else {
        return String::new();
    };
    match models.len() {
        1 => top.clone(),
        n => format!("{top} +{}", n - 1),
    }
}

/// Una sesión de Codex: su rollout. `mtime`, si `session_meta` no trae la hora.
fn read_codex(path: &Path, mtime: SystemTime) -> Session {
    let mut meta: Option<(String, Option<SystemTime>)> = None;
    let (mut model, mut tokens, mut ms) = (String::new(), 0u64, 0u64);
    each_line(path, |bytes| {
        if meta.is_none()
            && let Ok(m) = serde_json::from_slice::<CodexMeta>(bytes)
            && m.kind.0 == "session_meta"
        {
            let p = m.payload.0.unwrap_or_default();
            let at = parse_time(&m.timestamp.0).or_else(|| parse_time(&p.timestamp.0));
            meta = Some((p.cwd.0, at));
            return;
        }
        match codex::event(bytes) {
            Some(CodexEvent::Model(m)) => model = one_line(&m, 64),
            Some(CodexEvent::TokenCount { input, output, .. }) => {
                // Son los de toda la sesión: el último que trae algo.
                tokens = tokens.max(input.saturating_add(output));
            }
            Some(CodexEvent::TaskComplete { duration_ms }) => ms = ms.saturating_add(duration_ms),
            _ => {}
        }
    });
    let (cwd, at) = meta.unwrap_or_default();
    Session {
        agent: Agent::Codex,
        project: project(&cwd),
        branch: None,
        title: String::new(),
        model,
        started: at.unwrap_or(mtime),
        duration: Duration::from_millis(ms),
        tokens,
        cost_usd: None,
        added: 0,
        removed: 0,
        cwd: PathBuf::from(cwd),
        side: None,
    }
}

// La forma de las líneas: solo las claves que se usan. El resto (el texto de los mensajes) se salta sin guardarse; un
// valor de otro tipo queda vacío (los tipos de transcripcion.rs).

#[derive(Default, Deserialize)]
#[serde(default)]
struct ClaudeLine {
    #[serde(rename = "type")]
    kind: Clip,
    timestamp: Clip,
    cwd: Clip,
    #[serde(rename = "gitBranch")]
    branch: Clip,
    message: Obj<Message>,
    #[serde(rename = "aiTitle")]
    ai_title: Clip,
    #[serde(rename = "customTitle")]
    custom_title: Clip,
    #[serde(rename = "agentName")]
    agent_name: Clip,
    #[serde(rename = "totalCostUSD")]
    cost: Num,
    #[serde(rename = "totalLinesAdded")]
    added: Num,
    #[serde(rename = "totalLinesRemoved")]
    removed: Num,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Message {
    id: Clip,
    model: Clip,
    usage: Obj<Tokens>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tokens {
    input_tokens: Num,
    output_tokens: Num,
    cache_creation_input_tokens: Num,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct CodexMeta {
    #[serde(rename = "type")]
    kind: Clip,
    timestamp: Clip,
    payload: Obj<MetaPayload>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct MetaPayload {
    cwd: Clip,
    timestamp: Clip,
}

/// El índice en disco. Sin el contenido de ningún mensaje: solo lo que lleva `Session`.
#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    entries: Vec<SavedEntry>,
}

#[derive(Serialize, Deserialize)]
struct SavedEntry {
    path: String,
    size: u64,
    /// Segundos y nanosegundos desde 1970: la hora del archivo, exacta.
    mtime: (u64, u32),
    agent: String,
    project: String,
    branch: Option<String>,
    title: String,
    model: String,
    /// Milisegundos desde 1970.
    started: u64,
    duration_ms: u64,
    tokens: u64,
    cost_usd: Option<f64>,
    added: u32,
    removed: u32,
    cwd: String,
}

impl SavedEntry {
    /// Una ruta que no es UTF-8 no se guarda: se vuelve a leer la próxima vez.
    fn new(path: &Path, e: &Entry) -> Option<SavedEntry> {
        let mtime = e.mtime.duration_since(UNIX_EPOCH).unwrap_or_default();
        let s = &e.session;
        Some(SavedEntry {
            path: path.to_str()?.to_owned(),
            size: e.size,
            mtime: (mtime.as_secs(), mtime.subsec_nanos()),
            agent: match s.agent {
                Agent::Claude => "claude",
                Agent::Codex => "codex",
            }
            .into(),
            project: s.project.clone(),
            branch: s.branch.clone(),
            title: s.title.clone(),
            model: s.model.clone(),
            started: millis(s.started),
            duration_ms: u64::try_from(s.duration.as_millis()).unwrap_or(u64::MAX),
            tokens: s.tokens,
            cost_usd: s.cost_usd,
            added: s.added,
            removed: s.removed,
            cwd: s.cwd.to_string_lossy().into_owned(),
        })
    }

    fn entry(self) -> Option<(PathBuf, Entry)> {
        let agent = match self.agent.as_str() {
            "claude" => Agent::Claude,
            "codex" => Agent::Codex,
            _ => return None,
        };
        let mtime =
            UNIX_EPOCH.checked_add(Duration::new(self.mtime.0, self.mtime.1.min(999_999_999)))?;
        let started = UNIX_EPOCH.checked_add(Duration::from_millis(self.started))?;
        Some((
            PathBuf::from(self.path),
            Entry {
                size: self.size,
                mtime,
                session: Session {
                    agent,
                    project: self.project,
                    branch: self.branch,
                    title: self.title,
                    model: self.model,
                    started,
                    duration: Duration::from_millis(self.duration_ms),
                    tokens: self.tokens,
                    cost_usd: self.cost_usd.filter(|v| v.is_finite() && *v >= 0.0),
                    added: self.added,
                    removed: self.removed,
                    cwd: PathBuf::from(self.cwd),
                    side: None,
                },
            },
        ))
    }
}

fn millis(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// La hoja con las sesiones de `sessions` que empezaron dentro de `range`, la más nueva primero, en `lang`. Con
/// `project`, la tabla muestra solo las suyas si está entre los cuatro del registro; si no, el filtro no vale y la
/// tabla va entera (`Ledger.selected` lo dice). `names` son los nombres de los lados, `(id, nombre)`.
fn sheet_at(
    sessions: &[&Session],
    range: Range,
    project: Option<&str>,
    names: &[(Option<String>, String)],
    lang: &str,
    now: SystemTime,
) -> Sheet {
    // Las del rango, una sola vez para la tabla y el registro: `[inicio, now)`. Así el pie, la columna «$» y los
    // totales cuadran aunque un reloj desfasado diga que una sesión empieza después de `now`.
    let from = range.start(now);
    let mut chosen: Vec<&Session> = sessions
        .iter()
        .copied()
        .filter(|s| s.started >= from && s.started < now)
        .collect();
    chosen.sort_by_key(|s| std::cmp::Reverse(s.started));
    let ledger = ledger(sessions, &chosen, range, project, names, lang, now);
    if let Some(i) = ledger.selected {
        let only = &ledger.projects[i].name;
        chosen.retain(|s| s.project == *only);
    }
    let only = ledger.selected.map(|i| ledger.projects[i].name.as_str());
    let mut rows = Vec::new();
    if chosen.is_empty() {
        rows.push(Row::Note {
            text: t(lang, "consumo-ninguna").into(),
            tone: Tone::Dim,
        });
        return frame(range, lang, rows, ledger);
    }
    let header = [
        "consumo-col-proyecto",
        "consumo-col-rama",
        "consumo-col-titulo",
        "consumo-col-modelo",
        "consumo-col-duracion",
        "consumo-col-tokens",
    ];
    rows.push(Row::Cells {
        cells: header
            .iter()
            .map(|k| t(lang, k))
            .chain(["$", "+/−"])
            .map(|n| (n.to_owned(), Tone::Dim))
            .collect(),
    });
    rows.extend(chosen.iter().take(SHOW_ROWS).map(|s| cells(s)));
    rows.push(foot(&chosen, only, lang));
    if chosen.len() > SHOW_ROWS {
        rows.push(Row::Note {
            text: t(lang, "consumo-no-se-muestran")
                .replace("{n}", &(chosen.len() - SHOW_ROWS).to_string()),
            tone: Tone::Dim,
        });
    }
    frame(range, lang, rows, ledger)
}

/// La hoja mientras se leen las sesiones por primera vez: con el registro sin datos, que aún no hay qué contar.
pub fn reading_sheet(range: Range, lang: &str) -> Sheet {
    frame(
        range,
        lang,
        vec![Row::Note {
            text: t(lang, "consumo-leyendo").into(),
            tone: Tone::Dim,
        }],
        bare_ledger(range, lang),
    )
}

fn frame(range: Range, lang: &str, rows: Vec<Row>, ledger: Ledger) -> Sheet {
    Sheet {
        label: t(lang, "consumo-rotulo").into(),
        title: t(lang, range.row().3).into(),
        ticks: Vec::new(),
        chips: Range::ALL
            .iter()
            .map(|(r, text, key, _, _)| Chip {
                text: t(lang, text).into(),
                pressed: *r == range,
                button: format!("{CHIP}{key}"),
            })
            .collect(),
        rows,
        max_h: MAX_H,
        split: None,
        card: None,
        ledger: Some(Box::new(ledger)),
    }
}

/// El pie de la tabla: «152 sesiones · $246.70 · 19 sin costo»; con filtro, «64 sesiones de kandy · $118.40» y el
/// botón que lo quita. El gasto va también aquí: una app de antes no dibuja el registro y solo ve la tabla.
fn foot(chosen: &[&Session], only: Option<&str>, lang: &str) -> Row {
    let n = chosen.len();
    let count = |one, many| {
        if n == 1 { t(lang, one) } else { t(lang, many) }.replace("{n}", &n.to_string())
    };
    // Sumado en el orden de `chosen`, como `totals` y `by_project`: el mismo dinero que el asiento, al centavo.
    let priced: Vec<f64> = chosen.iter().filter_map(|s| s.cost_usd).collect();
    let spent = if priced.is_empty() {
        format!("$ {NONE}")
    } else {
        money(priced.iter().sum())
    };
    if let Some(p) = only {
        return Row::Item {
            icon: String::new(),
            text: count("consumo-sesion-de", "consumo-sesiones-de").replace("{p}", p)
                + " · "
                + &spent,
            note: t(lang, "consumo-quitar-filtro").into(),
            tone: Tone::Dim,
            button: Some(CLEAR.into()),
        };
    }
    let mut text = count("consumo-sesion", "consumo-sesiones") + " · " + &spent;
    let unpriced = chosen.iter().filter(|s| s.cost_usd.is_none()).count();
    if unpriced > 0 {
        text += " · ";
        text += &t(lang, "consumo-sin-costo").replace("{n}", &unpriced.to_string());
    }
    Row::Note {
        text,
        tone: Tone::Dim,
    }
}

/// El registro de `range` en `now`, de `chosen` (lo que empezó en `[inicio, now)`); `sessions`, todas, para el periodo
/// anterior. Los proyectos son los `TOP` primeros con gasto; `project` es el elegido, si está entre ellos.
fn ledger(
    sessions: &[&Session],
    chosen: &[&Session],
    range: Range,
    project: Option<&str>,
    names: &[(Option<String>, String)],
    lang: &str,
    now: SystemTime,
) -> Ledger {
    let from = range.start(now);
    let total = totals(chosen, from, now);
    let (since, until) = previous(range, now);
    let before = totals(sessions, since, until);
    // Sin ninguna sesión con costo el gasto no se sabe: «$ —», como en la tabla, y ni cambio ni promedio.
    let unknown = total.sessions > 0 && total.unpriced == total.sessions;
    let projects: Vec<(String, f64, usize)> = by_project(chosen)
        .into_iter()
        .filter(|p| p.1 > 0.0)
        .collect();
    let top = &projects[..projects.len().min(TOP)];
    let groups: Vec<String> = top.iter().map(|p| p.0.clone()).collect();
    let columns = buckets(chosen, range, now, &groups);
    let first = top.first().map_or(0.0, |p| p.1);
    let shares: Vec<Share> = top
        .iter()
        .map(|(name, usd, _)| Share {
            name: name.clone(),
            value: money(*usd),
            pct: pct(*usd, total.usd, lang),
            ratio: frac(*usd, first) as f32,
            button: Some(format!("{PROJECT}{name}")),
        })
        .collect();
    let rest = projects.get(TOP..).filter(|r| !r.is_empty()).map(|r| {
        let usd: f64 = r.iter().map(|p| p.1).sum();
        let names: Vec<&str> = r.iter().map(|p| p.0.as_str()).collect();
        Rest {
            text: t(lang, "consumo-mas").replace("{n}", &r.len().to_string()),
            names: cut(names.join(", "), 80),
            value: money(usd),
            pct: pct(usd, total.usd, lang),
        }
    });
    let selected = project.and_then(|p| shares.iter().position(|s| s.name == p));
    let versus = match range {
        Range::Today => "consumo-vs-ayer",
        Range::Week => "consumo-vs-semana",
        Range::Month => "consumo-vs-mes",
    };
    let spent = if unknown {
        String::new()
    } else {
        change_text(change(total.usd, before.usd), lang)
    };
    let totals = vec![
        Total {
            label: t(lang, "consumo-gasto").into(),
            value: if unknown {
                format!("$ {NONE}")
            } else {
                money(total.usd)
            },
            // «vs. ayer» sin cifra no dice nada.
            note: if spent.is_empty() {
                String::new()
            } else {
                t(lang, versus).into()
            },
            change: spent,
        },
        Total {
            label: t(lang, "consumo-tokens").into(),
            value: tokens_text(total.tokens),
            change: change_text(change(total.tokens as f64, before.tokens as f64), lang),
            note: String::new(),
        },
        Total {
            label: t(lang, "consumo-con-agente").into(),
            value: span(total.active),
            change: change_text(
                change(total.active.as_secs_f64(), before.active.as_secs_f64()),
                lang,
            ),
            note: String::new(),
        },
        Total {
            label: t(lang, "consumo-sesiones-rotulo").into(),
            value: total.sessions.to_string(),
            change: change_text(change(total.sessions as f64, before.sessions as f64), lang),
            note: String::new(),
        },
    ];
    let dates = match range {
        Range::Today => date(lang, "consumo-fecha", now),
        Range::Week => {
            // En español el mes va una vez si es el mismo («mar 8 – lun 14 dic»); en inglés, en las dos («Tue Dec 8 –
            // Mon Dec 14»). El catálogo no puede decirlo: sus dos idiomas llevan las mismas llaves.
            let same = local(from)
                .zip(local(now))
                .is_some_and(|(a, b)| a.tm_mon == b.tm_mon);
            let start = if same && lang == "es" {
                "consumo-dia-n"
            } else {
                "consumo-fecha"
            };
            format!(
                "{} – {}",
                date(lang, start, from),
                date(lang, "consumo-fecha", now)
            )
        }
        Range::Month => format!(
            "{} – {}",
            date(lang, "consumo-n-mes", from),
            date(lang, "consumo-n-mes", now)
        ),
    };
    let per = match range {
        Range::Today => "consumo-prom-hora",
        _ => "consumo-prom-dia",
    };
    Ledger {
        dates,
        totals,
        average: if unknown {
            String::new()
        } else {
            t(lang, per).replace("{usd}", &money(average(&total, range, now)))
        },
        columns: columns_of(&columns, range, lang),
        projects: shares,
        rest,
        sides: sides_of(chosen, names, lang),
        selected,
        ..bare_ledger(range, lang)
    }
}

/// El registro sin datos: sus rótulos, el atajo y el grabado. Lo lleva también «Leyendo…», para que la hoja ya sea la
/// alta y no salte cuando llegan las sesiones.
fn bare_ledger(range: Range, lang: &str) -> Ledger {
    let (kanji, axis) = match range {
        Range::Today => ('時', "consumo-por-hora"),
        _ => ('日', "consumo-por-dia"),
    };
    Ledger {
        kanji: Some('費'),
        hint: if cfg!(target_os = "macos") {
            "⌘⇧U"
        } else {
            "Ctrl+Shift+U"
        }
        .into(),
        axis: format!("{kanji} · {}", t(lang, axis)),
        projects_label: format!("陣 · {}", t(lang, "consumo-por-proyecto")),
        sides_label: format!("側 · {}", t(lang, "consumo-por-lado")),
        rows_label: format!("録 · {}", t(lang, "consumo-sesiones-rotulo")),
        art: Some("taisho".into()),
        table: TABLE.to_vec(),
        ..Ledger::default()
    }
}

/// Las columnas del registro: rótulo bajo el eje, lo que dicen al pasar, su alto contra el pico y sus partes.
fn columns_of(buckets: &[Bucket], range: Range, lang: &str) -> Vec<Column> {
    let top = peak(buckets);
    let high = top.map_or(0.0, |i| buckets[i].usd());
    buckets
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (label, when) = match range {
                // En Hoy, la columna `i` es la hora `i`.
                Range::Today => (
                    if i % 6 == 0 {
                        t(lang, "consumo-hora").replace("{n}", &i.to_string())
                    } else {
                        String::new()
                    },
                    format!("{i}:00"),
                ),
                Range::Week => (
                    date(lang, "consumo-dia-n", b.start),
                    date(lang, "consumo-fecha", b.start),
                ),
                Range::Month => (
                    if local(b.start).is_some_and(|tm| tm.tm_wday == 1) {
                        date(lang, "consumo-n-mes", b.start)
                    } else {
                        String::new()
                    },
                    date(lang, "consumo-fecha", b.start),
                ),
            };
            let usd = b.usd();
            let value = match (b.future, usd > 0.0) {
                (true, _) => String::new(),
                (false, true) => money(usd),
                (false, false) => t(lang, "consumo-sin-uso").into(),
            };
            let mark = if top == Some(i) {
                t(lang, "consumo-pico")
                    .replace("{t}", &when)
                    .replace("{usd}", &value)
            } else {
                String::new()
            };
            Column {
                label,
                when,
                value,
                height: frac(usd, high) as f32,
                parts: b.parts.iter().map(|p| frac(*p, usd) as f32).collect(),
                mark,
                future: b.future,
            }
        })
        .collect()
}

/// El gasto por lado, de más a menos; vacío si gastó uno solo (la barra no diría nada). El de omisión sin nombre
/// propio es «Trabajo», como en la app; un id que ya no está en `names` se muestra tal cual.
fn sides_of(chosen: &[&Session], names: &[(Option<String>, String)], lang: &str) -> Vec<Share> {
    let mut by_side: BTreeMap<Option<&str>, f64> = BTreeMap::new();
    for s in chosen {
        if let Some(usd) = s.cost_usd {
            *by_side.entry(s.side.as_deref()).or_default() += usd;
        }
    }
    let mut spent: Vec<(Option<&str>, f64)> =
        by_side.into_iter().filter(|(_, usd)| *usd > 0.0).collect();
    if spent.len() < 2 {
        return Vec::new();
    }
    spent.sort_by(|a, b| b.1.total_cmp(&a.1));
    let all: f64 = spent.iter().map(|s| s.1).sum();
    spent
        .into_iter()
        .map(|(id, usd)| {
            let named = names
                .iter()
                .find(|(n, name)| n.as_deref() == id && !name.is_empty())
                .map(|(_, name)| name.clone());
            Share {
                name: named.unwrap_or_else(|| match id {
                    None => t(lang, "consumo-lado-omision").into(),
                    Some(id) => id.into(),
                }),
                value: money(usd),
                pct: pct(usd, all, lang),
                ratio: frac(usd, all) as f32,
                button: None,
            }
        })
        .collect()
}

/// `part / whole` entre 0 y 1; 0 si no hay entero o no da un número (un `NaN` o un infinito saldrían como `null` y
/// tirarían la capa).
fn frac(part: f64, whole: f64) -> f64 {
    let r = part / whole;
    if whole > 0.0 && r.is_finite() {
        r.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// «48 %» («48%» en inglés): la parte de `whole`, redondeada.
fn pct(part: f64, whole: f64, lang: &str) -> String {
    let n = (frac(part, whole) * 100.0).round() as i64;
    t(lang, "por-ciento").replace("{n}", &n.to_string())
}

/// «+21 %», «−6 %» (con el signo menos tipográfico) o «0 %»; vacío si no hay con qué comparar.
fn change_text(c: Option<i64>, lang: &str) -> String {
    let Some(n) = c else {
        return String::new();
    };
    let n = match n {
        n if n > 0 => format!("+{n}"),
        n if n < 0 => format!("−{}", n.unsigned_abs()),
        _ => "0".into(),
    };
    t(lang, "por-ciento").replace("{n}", &n)
}

/// La fecha local de `at` con el patrón `key` del catálogo («{dia} {n} {mes}»), con días y meses cortos.
fn date(lang: &str, key: &'static str, at: SystemTime) -> String {
    let Some(tm) = local(at) else {
        return String::new();
    };
    let name = |keys: &[&'static str], i: i32| {
        usize::try_from(i)
            .ok()
            .and_then(|i| keys.get(i))
            .map_or("", |k| t(lang, k))
    };
    t(lang, key)
        .replace("{dia}", name(&DIAS_CORTOS, tm.tm_wday))
        .replace("{mes}", name(&MESES_CORTOS, tm.tm_mon))
        .replace("{n}", &tm.tm_mday.to_string())
}

/// Lo que suman las sesiones de un periodo. `usd` solo de las que tienen costo; `unpriced` cuenta las demás.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Totals {
    pub usd: f64,
    pub unpriced: usize,
    pub tokens: u64,
    pub active: Duration,
    pub sessions: usize,
}

/// Lo de las sesiones que empezaron en `[from, to)`.
fn totals(sessions: &[&Session], from: SystemTime, to: SystemTime) -> Totals {
    sessions
        .iter()
        .filter(|s| s.started >= from && s.started < to)
        .fold(Totals::default(), |mut t, s| {
            match s.cost_usd {
                Some(usd) => t.usd += usd,
                None => t.unpriced += 1,
            }
            t.tokens = t.tokens.saturating_add(s.tokens);
            t.active = t.active.saturating_add(s.duration);
            t.sessions += 1;
            t
        })
}

/// El cambio en por ciento, redondeado; `None` si antes fue 0 (no se dice «+∞»).
fn change(now: f64, before: f64) -> Option<i64> {
    (before != 0.0).then(|| ((now - before) / before * 100.0).round() as i64)
}

/// Cuánto gastó cada proyecto en el rango, de más a menos (empate: por nombre). `(proyecto, usd, sesiones)`.
fn by_project(chosen: &[&Session]) -> Vec<(String, f64, usize)> {
    let mut sum: BTreeMap<&str, (f64, usize)> = BTreeMap::new();
    for s in chosen {
        let p = sum.entry(&s.project).or_default();
        p.0 += s.cost_usd.unwrap_or(0.0);
        p.1 += 1;
    }
    let mut out: Vec<(String, f64, usize)> = sum
        .into_iter()
        .map(|(name, (usd, n))| (name.to_owned(), usd, n))
        .collect();
    // El orden por nombre viene del mapa; el `sort` estable lo guarda en los empates.
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

/// Una columna: su inicio (0:00 del día, o la hora en Hoy), lo de cada grupo y si aún no llega.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bucket {
    pub start: SystemTime,
    pub parts: Vec<f64>,
    pub future: bool,
}

impl Bucket {
    /// La suma de `parts`.
    pub(crate) fn usd(&self) -> f64 {
        self.parts.iter().sum()
    }
}

/// Las columnas de `range` en `now`: 24 por hora en Hoy (`future` las que empiezan después de la hora actual), 7 o
/// 30 por día. `groups` son los nombres de los cuatro primeros de `by_project`; `parts` lleva uno por grupo y, al
/// final, el resto.
fn buckets(chosen: &[&Session], range: Range, now: SystemTime, groups: &[String]) -> Vec<Bucket> {
    let first = range.start(now);
    let empty = |start, future| Bucket {
        start,
        parts: vec![0.0; groups.len() + 1],
        future,
    };
    let mut out: Vec<Bucket> = if range == Range::Today {
        let current = local(now).map_or(23, |tm| tm.tm_hour);
        (0..24)
            .map(|h| {
                // Horas de reloj a propósito, cada una por `mktime`: el día que se adelanta, la hora que no existe
                // queda vacía; el que se atrasa, la repetida se junta en una. El promedio de Hoy cuenta las mismas.
                let start = local(first)
                    .and_then(|mut tm| {
                        tm.tm_hour = h;
                        from_local(tm)
                    })
                    .unwrap_or_else(|| {
                        first + Duration::from_secs(u64::from(h.unsigned_abs()) * 3_600)
                    });
                empty(start, h > current)
            })
            .collect()
    } else {
        (0..range.days())
            .rev()
            .map(|back| empty(midnight(now, back).unwrap_or(first), false))
            .collect()
    };
    for s in chosen {
        let (Some(usd), Some(tm)) = (s.cost_usd, local(s.started)) else {
            continue;
        };
        // Un reloj desfasado no pinta el futuro: `totals` también corta en `now`.
        if s.started >= now {
            continue;
        }
        // El día de la sesión por su hora local, como `Range::start`; en Hoy, además, su hora.
        let day = midnight(s.started, 0);
        let at = if range == Range::Today {
            (day == Some(first))
                .then(|| usize::try_from(tm.tm_hour).ok())
                .flatten()
        } else {
            out.iter().position(|b| Some(b.start) == day)
        };
        let Some(column) = at.and_then(|i| out.get_mut(i)) else {
            continue;
        };
        let group = groups
            .iter()
            .position(|g| *g == s.project)
            .unwrap_or(groups.len());
        column.parts[group] += usd;
    }
    out
}

/// La primera columna con más gasto, si alguna gastó algo.
fn peak(buckets: &[Bucket]) -> Option<usize> {
    buckets
        .iter()
        .enumerate()
        .fold(None, |best: Option<(usize, f64)>, (i, b)| match best {
            Some((_, top)) if b.usd() <= top => best,
            _ if b.usd() > 0.0 => Some((i, b.usd())),
            _ => best,
        })
        .map(|(i, _)| i)
}

/// El promedio: el gasto entre los días del rango; en Hoy, entre las horas que van (la actual cuenta).
fn average(t: &Totals, range: Range, now: SystemTime) -> f64 {
    let parts = if range == Range::Today {
        local(now).map_or(24, |tm| tm.tm_hour + 1)
    } else {
        range.days()
    };
    t.usd / f64::from(parts.max(1))
}

/// Las líneas `+/−` se saben si hubo `cost-state` (Claude Code); Codex no las da.
fn has_lines(s: &Session) -> bool {
    s.cost_usd.is_some() || s.added > 0 || s.removed > 0
}

/// La fila de una sesión: proyecto, rama, título, modelo, duración, tokens, «$» y «+/−».
fn cells(s: &Session) -> Row {
    let or_none = |t: &str, max: usize| {
        if t.is_empty() {
            NONE.to_owned()
        } else {
            cut(t.to_owned(), max)
        }
    };
    let model = s.model.strip_prefix("claude-").unwrap_or(&s.model);
    let lines = if has_lines(s) {
        format!("+{} −{}", s.added, s.removed)
    } else {
        NONE.into()
    };
    Row::Cells {
        cells: vec![
            (or_none(&s.project, CELL_PROJECT), Tone::Ink),
            (
                or_none(s.branch.as_deref().unwrap_or_default(), CELL_BRANCH),
                Tone::Dim,
            ),
            (or_none(&s.title, CELL_TITLE), Tone::Ink),
            (or_none(model, CELL_MODEL), Tone::Dim),
            (span(s.duration), Tone::Dim),
            (tokens_text(s.tokens), Tone::Ink),
            (s.cost_usd.map_or_else(|| NONE.into(), money), Tone::Ink),
            (lines, Tone::Dim),
        ],
    }
}

/// «$1.23», «$1,204.85».
pub(crate) fn money(usd: f64) -> String {
    if !usd.is_finite() || usd >= 1e9 {
        return "$ ≥ 1e9".into();
    }
    let signo = if usd < 0.0 { "-" } else { "" };
    let mut s = format!("{:.2}", usd.abs());
    // Una coma cada tres cifras, del punto hacia la izquierda.
    let mut at = s.len() - 3;
    while at > 3 {
        at -= 3;
        s.insert(at, ',');
    }
    format!("{signo}${s}")
}

/// «950», «12.3 k», «4.5 M».
pub(crate) fn tokens_text(n: u64) -> String {
    match n {
        n if n < 1_000 => n.to_string(),
        n if n < 1_000_000 => format!("{:.1} k", n as f64 / 1e3),
        n => format!("{:.1} M", n as f64 / 1e6),
    }
}

/// La capa del consumo en el plugin: se abre y se cierra con ⌘⇧U, sus chips cambian el rango y sus proyectos filtran
/// la tabla. Las sesiones las lee otro hilo (main.rs): al abrirla se piden de nuevo y, mientras llegan, se muestran las
/// de la vez anterior (la primera vez, «Leyendo…»). Ningún clic vuelve a leerlas.
///
/// M4.7: tras un `LayerClosed` (Esc, un clic fuera u otra capa encima) no se manda más la hoja hasta que se vuelva a
/// abrir.
pub struct Usage {
    open: bool,
    range: Range,
    /// El proyecto elegido: filtra la tabla.
    project: Option<String>,
    lang: &'static str,
    /// Los nombres de los lados, `(id, nombre)`.
    names: Vec<(Option<String>, String)>,
    sessions: Option<Vec<Session>>,
    /// La última hoja que se mandó: una igual no se vuelve a mandar.
    shown: Option<Sheet>,
}

impl Default for Usage {
    /// En español hasta que el `hello` diga el idioma, como el resto del plugin.
    fn default() -> Usage {
        Usage {
            open: false,
            range: Range::default(),
            project: None,
            lang: "es",
            names: Vec::new(),
            sessions: None,
            shown: None,
        }
    }
}

impl Usage {
    /// El idioma del `hello` (`idioma::del_hello`).
    pub fn set_lang(&mut self, lang: &'static str) {
        self.lang = lang;
    }

    /// Los nombres de los lados, `(id, nombre)`; el de omisión va con `None`.
    pub fn sides_named(&mut self, names: Vec<(Option<String>, String)>) {
        self.names = names;
    }

    /// Un mensaje de la app. Devuelve lo que hay que mandar ya (cerrar la capa) y si hay que volver a leer las
    /// sesiones.
    pub fn apply(&mut self, msg: &ToPlugin) -> (Vec<FromPlugin>, bool) {
        match msg {
            ToPlugin::Shortcut { name } if name == SHORTCUT => {
                if self.open {
                    self.open = false;
                    self.shown = None;
                    return (
                        vec![FromPlugin::CloseLayer {
                            id: LayerId::from(LAYER),
                        }],
                        false,
                    );
                }
                self.open = true;
                (Vec::new(), true)
            }
            ToPlugin::Clicked { layer, button } if layer == LAYER && self.open => {
                if let Some(key) = button.strip_prefix(CHIP)
                    && let Some((r, ..)) = Range::ALL.iter().find(|r| r.2 == key)
                {
                    // Si el proyecto elegido no está entre los cuatro del rango nuevo, `refresh` lo quita.
                    self.range = *r;
                } else if let Some(name) = button.strip_prefix(PROJECT) {
                    // Otro clic en el mismo lo quita.
                    self.project = (self.project.as_deref() != Some(name)).then(|| name.to_owned());
                } else if button == CLEAR {
                    self.project = None;
                }
                (Vec::new(), false)
            }
            ToPlugin::LayerClosed { layer } if layer == LAYER => {
                self.open = false;
                self.shown = None;
                (Vec::new(), false)
            }
            _ => (Vec::new(), false),
        }
    }

    /// Lo que leyó el otro hilo.
    pub fn loaded(&mut self, sessions: Vec<Session>) {
        self.sessions = Some(sessions);
    }

    /// La hoja vista en `now`, si la capa está abierta y cambió desde la última que se mandó.
    pub fn refresh_at(&mut self, now: SystemTime) -> Option<FromPlugin> {
        if !self.open {
            return None;
        }
        let sheet = match &self.sessions {
            Some(s) => sheet_at(
                &s.iter().collect::<Vec<_>>(),
                self.range,
                self.project.as_deref(),
                &self.names,
                self.lang,
                now,
            ),
            None => reading_sheet(self.range, self.lang),
        };
        // Un proyecto que ya no está entre los cuatro (otro rango, otras sesiones) deja de filtrar, y no vuelve solo.
        if sheet.ledger.as_ref().is_some_and(|l| l.selected.is_none()) {
            self.project = None;
        }
        if self.shown.as_ref() == Some(&sheet) {
            return None;
        }
        self.shown = Some(sheet.clone());
        Some(FromPlugin::Layer {
            id: LAYER.into(),
            anchor: Anchor::Center,
            sheet,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    use tsuba_plugin::{Ledger, Row};

    use super::*;
    use crate::idioma::t;
    use crate::transcripcion::tests::scratch;

    const DAY: Duration = Duration::from_secs(86_400);
    const HOUR: Duration = Duration::from_secs(3_600);

    /// El jueves 10 de diciembre de 2026 a mediodía local: las pruebas no dependen del día ni de la hora a la que
    /// corren, y ninguna puede fallar cerca de la medianoche.
    fn noon() -> SystemTime {
        let mut tm = local(UNIX_EPOCH).unwrap();
        (tm.tm_year, tm.tm_mon, tm.tm_mday) = (126, 11, 10);
        (tm.tm_hour, tm.tm_min, tm.tm_sec) = (12, 0, 0);
        from_local(tm).unwrap()
    }

    /// Las claves imitan las de un transcript real (investigacion-mercado.md, «Tablero de consumo por sesión» y §0.2;
    /// investigacion-fuentes.md §2). El texto de los mensajes dice SECRETO: nunca debe llegar al índice ni a la hoja.
    fn claude_lines(cost_state: bool) -> Vec<String> {
        let mut lines = vec![
            r#"{"type":"permission-mode","permissionMode":"default","sessionId":"s1"}"#.to_owned(),
            r#"{"parentUuid":null,"isSidechain":false,"type":"user","message":{"role":"user","content":"SECRETO del turno"},"uuid":"u1","timestamp":"2026-12-10T10:00:00.000Z","cwd":"/r/tsuba","sessionId":"s1","gitBranch":"main"}"#.to_owned(),
            // Una respuesta en dos líneas con el mismo `message.id` y el mismo `usage`: cuenta una vez.
            r#"{"type":"assistant","message":{"id":"msg_1","model":"claude-opus-5-5","role":"assistant","content":[{"type":"text","text":"SECRETO de la respuesta"}],"usage":{"input_tokens":100,"output_tokens":20,"cache_creation_input_tokens":1000,"cache_read_input_tokens":5000}},"uuid":"a1","timestamp":"2026-12-10T10:00:05.000Z","cwd":"/r/tsuba","gitBranch":"v1/plan-4"}"#.to_owned(),
            r#"{"type":"assistant","message":{"id":"msg_1","model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"SECRETO"}}],"usage":{"input_tokens":100,"output_tokens":20,"cache_creation_input_tokens":1000,"cache_read_input_tokens":5000}},"uuid":"a2","timestamp":"2026-12-10T10:00:06.000Z","cwd":"/r/tsuba","gitBranch":"v1/plan-4"}"#.to_owned(),
            // Una hora después: la pausa no cuenta como tiempo de la sesión.
            r#"{"type":"assistant","message":{"id":"msg_2","model":"claude-opus-5-5","role":"assistant","content":[],"usage":{"input_tokens":50,"output_tokens":10}},"uuid":"a3","timestamp":"2026-12-10T11:00:06.000Z","cwd":"/r/tsuba","gitBranch":"v1/plan-4"}"#.to_owned(),
            r#"{"type":"assistant","message":{"id":"msg_3","model":"<synthetic>","role":"assistant","content":[],"usage":{"input_tokens":0,"output_tokens":0}},"uuid":"a4","timestamp":"2026-12-10T11:00:10.000Z"}"#.to_owned(),
            r#"{"type":"ai-title","aiTitle":"El consumo por sesión","sessionId":"s1"}"#.to_owned(),
        ];
        if cost_state {
            lines.push(r#"{"type":"cost-state","totalCostUSD":1.2345,"modelUsage":{"claude-opus-5-5":{"costUSD":1.2345,"inputTokens":150,"outputTokens":30}},"totalDuration":3610000,"totalAPIDuration":9000,"totalToolDuration":100,"totalLinesAdded":120,"totalLinesRemoved":30,"startTime":1796896800000}"#.to_owned());
        }
        lines
    }

    /// Un subagente: sus tokens cuentan para su sesión.
    fn subagent_lines() -> Vec<String> {
        vec![
            r#"{"type":"assistant","isSidechain":true,"message":{"id":"msg_s1","model":"claude-haiku-5","role":"assistant","content":[{"type":"text","text":"SECRETO del subagente"}],"usage":{"input_tokens":7,"output_tokens":3}},"timestamp":"2026-12-10T10:00:07.000Z","cwd":"/r/tsuba"}"#.to_owned(),
        ]
    }

    /// Las claves imitan las de un rollout real (investigacion-fuentes.md §5; codex.rs).
    fn codex_lines() -> Vec<String> {
        vec![
            r#"{"timestamp":"2026-12-10T09:00:00.000Z","type":"session_meta","payload":{"id":"x","cwd":"/r/notas","cli_version":"0.160.1","model_provider":"openai"}}"#.to_owned(),
            r#"{"type":"turn_context","payload":{"model":"gpt-5-codex","approval_policy":"on-request","cwd":"/r/notas"}}"#.to_owned(),
            r#"{"type":"event_msg","payload":{"type":"task_started","model_context_window":272000}}"#.to_owned(),
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"SECRETO de codex"}]}}"#.to_owned(),
            r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1200,"cached_input_tokens":800,"output_tokens":340,"total_tokens":1540},"last_token_usage":{"input_tokens":10,"output_tokens":2},"model_context_window":272000},"rate_limits":null}}"#.to_owned(),
            r#"{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":null}}"#.to_owned(),
            r#"{"type":"event_msg","payload":{"type":"task_complete","last_agent_message":"SECRETO","duration_ms":4521}}"#.to_owned(),
        ]
    }

    fn write(path: &Path, lines: &[String]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, lines.join("\n") + "\n").unwrap();
    }

    /// `claude` (la carpeta `projects`) y `codex` (la carpeta `sessions`) con una sesión cada una, en `dir`.
    fn both(dir: &Path, cost_state: bool) -> (PathBuf, PathBuf) {
        let claude = dir.join("claude/projects");
        let codex = dir.join("codex/sessions");
        write(&claude.join("-r-tsuba/s1.jsonl"), &claude_lines(cost_state));
        write(
            &claude.join("-r-tsuba/s1/subagents/agent-a1.jsonl"),
            &subagent_lines(),
        );
        // El diario de un workflow no es un subagente.
        write(
            &claude.join("-r-tsuba/s1/subagents/workflows/w1/journal.jsonl"),
            &subagent_lines(),
        );
        write(
            &codex.join("2026/12/10/rollout-2026-12-10T09-00-00-x.jsonl"),
            &codex_lines(),
        );
        (claude, codex)
    }

    fn session(agent: Agent, started: SystemTime, tokens: u64, cost: Option<f64>) -> Session {
        Session {
            agent,
            project: "tsuba".into(),
            branch: Some("main".into()),
            title: "una sesión".into(),
            model: "claude-opus-5-5".into(),
            started,
            duration: Duration::from_secs(600),
            tokens,
            cost_usd: cost,
            // Codex no dice las líneas (read_codex).
            added: if agent == Agent::Claude { 10 } else { 0 },
            removed: if agent == Agent::Claude { 2 } else { 0 },
            cwd: PathBuf::from("/r/tsuba"),
            side: None,
        }
    }

    fn cells(s: &Sheet) -> Vec<Vec<String>> {
        s.rows
            .iter()
            .filter_map(|r| match r {
                Row::Cells { cells } => Some(cells.iter().map(|(t, _)| t.clone()).collect()),
                _ => None,
            })
            .collect()
    }

    fn notes(s: &Sheet) -> Vec<String> {
        s.rows
            .iter()
            .filter_map(|r| match r {
                Row::Note { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    /// La hoja en español, sin filtro ni nombres de lados.
    fn es(sessions: &[&Session], range: Range, now: SystemTime) -> Sheet {
        sheet_at(sessions, range, None, &[], "es", now)
    }

    fn ledger_of(s: &Sheet) -> &Ledger {
        s.ledger.as_deref().expect("con registro")
    }

    #[test]
    fn a_line_counts_like_the_usage_sheet() {
        let l = br#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","usage":{"input_tokens":100,"output_tokens":20,"cache_creation_input_tokens":1000,"cache_read_input_tokens":5000}}}"#;
        let mut v = HashSet::new();
        assert_eq!(tokens_de_linea(l, &mut v), 1120);
        assert_eq!(tokens_de_linea(l, &mut v), 0);
        assert_eq!(
            tokens_de_linea(
                br#"{"type":"assistant","message":{"id":"m2","model":"<synthetic>","usage":{"input_tokens":9}}}"#,
                &mut v
            ),
            0
        );
        assert_eq!(
            tokens_de_linea(
                br#"{"type":"user","message":{"content":"SECRETO"}}"#,
                &mut v
            ),
            0
        );
    }

    #[test]
    fn money_has_thousands_separators() {
        for (usd, dice) in [
            (0.0, "$0.00"),
            (4.5, "$4.50"),
            (999.99, "$999.99"),
            // Redondea antes de separar.
            (999.999, "$1,000.00"),
            (1204.85, "$1,204.85"),
            (1_234_567.8, "$1,234,567.80"),
            (1e9, "$ ≥ 1e9"),
            (-100.0, "-$100.00"),
            (-1204.85, "-$1,204.85"),
        ] {
            assert_eq!(money(usd), dice);
        }
    }

    #[test]
    fn sessions_from_both_agents() {
        let dir = scratch("consumo-ambos");
        let (claude, codex) = both(&dir, true);
        let mut index = Index::default();
        assert_eq!(index.refresh(&claude, &codex), 2);
        let sessions = index.sessions();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        // La más nueva primero.
        let (c, x) = (sessions[0], sessions[1]);
        assert_eq!(c.agent, Agent::Claude);
        assert_eq!(c.project, "tsuba");
        assert_eq!(c.cwd, Path::new("/r/tsuba"));
        assert_eq!(c.branch.as_deref(), Some("v1/plan-4"));
        assert_eq!(c.title, "El consumo por sesión");
        assert_eq!(c.model, "claude-opus-5-5");
        assert_eq!(
            c.started,
            crate::transcripcion::parse_time("2026-12-10T10:00:00.000Z").unwrap()
        );
        // 10:00:00 → 10:00:06 y 11:00:06 → 11:00:10; la hora de pausa no cuenta.
        assert_eq!(c.duration, Duration::from_secs(10));
        // msg_1 una vez (100 + 20 + 1000, sin lo leído del caché), msg_2 (50 + 10) y el subagente (7 + 3).
        assert_eq!(c.tokens, 1120 + 60 + 10);
        assert_eq!(c.cost_usd, Some(1.2345));
        assert_eq!((c.added, c.removed), (120, 30));

        assert_eq!(x.agent, Agent::Codex);
        assert_eq!(x.project, "notas");
        assert_eq!(x.cwd, Path::new("/r/notas"));
        assert_eq!(x.branch, None);
        assert_eq!(x.model, "gpt-5-codex");
        assert_eq!(
            x.started,
            crate::transcripcion::parse_time("2026-12-10T09:00:00.000Z").unwrap()
        );
        assert_eq!(x.duration, Duration::from_millis(4521));
        assert_eq!(x.tokens, 1540);
        assert_eq!(x.cost_usd, None);

        // La hoja: Codex nunca lleva «$».
        let at = c.started + Duration::from_secs(3600);
        let s = es(&sessions, Range::Today, at);
        let rows = cells(&s);
        let codex_row = rows.iter().find(|r| r[0] == "notas").unwrap();
        assert_eq!(codex_row[6], "—");
        let claude_row = rows.iter().find(|r| r[0] == "tsuba").unwrap();
        assert_eq!(claude_row[6], "$1.23");
        assert_eq!(claude_row[7], "+120 −30");
    }

    #[test]
    fn a_long_title_goes_whole_and_the_table_says_how_its_columns_fit() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let title = "Claude Code con cuenta incorrecta en el lado de trabajo";
        let s = Session {
            title: title.into(),
            branch: Some("consumo-grafico-arreglos".into()),
            ..session(
                Agent::Claude,
                now - Duration::from_secs(60),
                1000,
                Some(1.0),
            )
        };
        let sheet = es(&[&s], Range::Today, now);
        let rows = cells(&sheet);
        // La app corta lo que no quepa en su hoja, que es ancha: el plugin ya no lo corta a 28.
        assert_eq!(rows[1][2], title);
        assert_eq!(rows[1][1], "consumo-grafico-arreglos");
        // El título toma el ancho que sobra; duración, tokens, «$» y «+/−» son cifras, a la derecha.
        use tsuba_plugin::Fit::{Number, Text, Wide};
        assert_eq!(
            ledger_of(&sheet).table,
            [Text, Text, Wide, Text, Number, Number, Number, Number]
        );
    }

    #[test]
    fn the_index_keeps_no_message_text() {
        let dir = scratch("consumo-privado");
        let (claude, codex) = both(&dir, true);
        let mut index = Index::default();
        index.refresh(&claude, &codex);
        let file = dir.join("estado/agentes/consumo.json");
        index.save(&file).unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains("El consumo por sesión"), "{saved}");
        assert!(!saved.contains("SECRETO"), "{saved}");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let s = es(&index.sessions(), Range::Month, noon());
        assert!(!format!("{s:?}").contains("SECRETO"));
    }

    #[test]
    fn the_index_rereads_only_what_changed() {
        let dir = scratch("consumo-releer");
        let (claude, codex) = both(&dir, true);
        let file = dir.join("estado/agentes/consumo.json");
        let mut index = Index::load(&file);
        assert_eq!(index.refresh(&claude, &codex), 2);
        assert_eq!(index.refresh(&claude, &codex), 0);
        // Guardado y vuelto a leer (otro arranque del plugin): tampoco relee.
        index.save(&file).unwrap();
        let mut index = Index::load(&file);
        assert_eq!(index.sessions().len(), 2);
        assert_eq!(index.refresh(&claude, &codex), 0);
        // Una línea más en la transcripción: solo esa sesión.
        OpenOptions::new()
            .append(true)
            .open(claude.join("-r-tsuba/s1.jsonl"))
            .unwrap()
            .write_all(br#"{"type":"custom-title","customTitle":"Mi nombre","sessionId":"s1"}"#)
            .unwrap();
        assert_eq!(index.refresh(&claude, &codex), 1);
        assert_eq!(index.sessions()[0].title, "Mi nombre");
        // Un subagente nuevo también es un cambio de su sesión.
        write(
            &claude.join("-r-tsuba/s1/subagents/agent-a2.jsonl"),
            &subagent_lines(),
        );
        assert_eq!(index.refresh(&claude, &codex), 1);
        assert_eq!(index.sessions()[0].tokens, 1120 + 60 + 10 + 10);
        // Un archivo que ya no está sale del índice.
        fs::remove_file(codex.join("2026/12/10/rollout-2026-12-10T09-00-00-x.jsonl")).unwrap();
        assert_eq!(index.refresh(&claude, &codex), 0);
        assert_eq!(index.sessions().len(), 1);
    }

    #[test]
    fn a_broken_or_old_index_is_rebuilt() {
        let dir = scratch("consumo-roto");
        let (claude, codex) = both(&dir, true);
        let file = dir.join("consumo.json");
        for bad in ["{roto", r#"{"version":0,"entries":[]}"#, "[]"] {
            fs::write(&file, bad).unwrap();
            let mut index = Index::load(&file);
            assert!(index.sessions().is_empty());
            assert_eq!(index.refresh(&claude, &codex), 2);
        }
    }

    #[test]
    fn an_old_index_is_rebuilt() {
        // Uno de la versión 1 (sin `cwd`), escrito por el código de antes: se rehace para que cada sesión tenga su
        // carpeta (hoy.rs agrupa por ella).
        let dir = scratch("consumo-version-1");
        let (claude, codex) = both(&dir, true);
        let file = dir.join("consumo.json");
        let old = format!(
            r#"{{"version":1,"entries":[{{"path":"{}","size":1,"mtime":[1,0],"agent":"claude","project":"tsuba","branch":null,"title":"t","model":"m","started":1000,"duration_ms":0,"tokens":5,"cost_usd":null,"added":0,"removed":0}}]}}"#,
            claude.join("-r-tsuba/s1.jsonl").display()
        );
        fs::write(&file, old).unwrap();
        let mut index = Index::load(&file);
        assert!(index.sessions().is_empty());
        assert_eq!(index.refresh(&claude, &codex), 2);
        // Y la carpeta sobrevive a guardarlo y volverlo a leer.
        index.save(&file).unwrap();
        let again = Index::load(&file);
        let mut cwds: Vec<&Path> = again.sessions().iter().map(|s| s.cwd.as_path()).collect();
        cwds.sort();
        assert_eq!(cwds, [Path::new("/r/notas"), Path::new("/r/tsuba")]);
    }

    #[test]
    fn side_of_reads_the_folder_of_a_side() {
        assert_eq!(
            side_of(Path::new(
                "/Users/ana/.local/share/tsuba/lados/personal/claude/.claude.json"
            )),
            Some("personal".into())
        );
        for other in [
            "/Users/ana/.claude.json",
            "/Users/ana/.claude/projects/-r/s1.jsonl",
            "/x/lados/../claude/a",
            "/x/lados/Mal/claude/a",
        ] {
            assert_eq!(side_of(Path::new(other)), None, "{other}");
        }
    }

    /// La captura de la línea de estado de `session`, con su transcripción, en `dir`.
    fn capture(dir: &Path, session: &str, transcript: &str) {
        capture_with_config(dir, session, transcript, None);
    }

    /// Lo mismo, con el `.claude.json` de la sesión.
    fn capture_with_config(dir: &Path, session: &str, transcript: &str, config: Option<&str>) {
        let c = crate::lineas::Capture {
            session: session.into(),
            pane: None,
            model: "Opus".into(),
            model_id: String::new(),
            ctx_used: None,
            ctx_size: None,
            cost_usd: Some(0.5),
            duration: None,
            five_hour: None,
            seven_day: None,
            transcript: Some(PathBuf::from(transcript)),
            cwd: Some(PathBuf::from("/r/tsuba")),
            config: config.map(PathBuf::from),
            version: String::new(),
            at: SystemTime::now(),
        };
        assert!(crate::lineas::save(&c, dir).unwrap());
    }

    #[test]
    fn the_config_wins_over_the_transcript() {
        let dir = scratch("consumo-lados-config");
        let lineas = dir.join(crate::lineas::DIR);
        let trabajo = "/Users/ana/.local/share/tsuba/lados/trabajo/claude/.claude.json";
        capture_with_config(
            &lineas,
            "s4",
            "/Users/ana/.claude/projects/-r-tsuba/s4.jsonl",
            Some(trabajo),
        );
        // Aunque la transcripción diga otro lado, manda la cuenta con que corrió.
        capture_with_config(
            &lineas,
            "s5",
            "/Users/ana/.local/share/tsuba/lados/personal/claude/projects/-r-tsuba/s5.jsonl",
            Some(trabajo),
        );
        // El `.claude.json` de siempre es el lado de omisión: decide aunque la transcripción pase por un lado.
        capture_with_config(
            &lineas,
            "s6",
            "/Users/ana/.local/share/tsuba/lados/personal/claude/projects/-r-tsuba/s6.jsonl",
            Some("/Users/ana/.claude.json"),
        );
        assert_eq!(
            sides(&lineas),
            HashMap::from([
                ("s4".to_owned(), "trabajo".to_owned()),
                ("s5".to_owned(), "trabajo".to_owned()),
            ])
        );
    }

    #[test]
    fn old_captures_are_not_read() {
        // Una captura escrita antes de `WINDOW` no puede ser de una sesión del rango: ni se lee.
        let dir = scratch("consumo-lados-viejas");
        let lineas = dir.join(crate::lineas::DIR);
        let personal = "/Users/ana/.local/share/tsuba/lados/personal/claude/projects/-r-kandy";
        capture(&lineas, "s7", &format!("{personal}/s7.jsonl"));
        capture(&lineas, "s8", &format!("{personal}/s8.jsonl"));
        let now = SystemTime::now();
        File::options()
            .write(true)
            .open(lineas.join("s8.json"))
            .unwrap()
            .set_modified(now - WINDOW - DAY)
            .unwrap();
        assert_eq!(
            sides_at(&lineas, now),
            HashMap::from([("s7".to_owned(), "personal".to_owned())])
        );
    }

    #[test]
    fn side_names_read_the_list_of_the_app() {
        let state = scratch("consumo-lados-nombres");
        let only_default = vec![(None, String::new())];
        assert_eq!(side_names(&state), only_default, "sin archivo");

        // El id que no cabe en una carpeta se salta, como en la app.
        let file = state.join("lados.json");
        fs::write(
            &file,
            r#"{"version":1,"omision":{"nombre":"Personal","kanji":"家"},"otros":[
                {"id":"trabajo","nombre":"Trabajo","kanji":"職"},
                {"id":"../Mal","nombre":"Raro","kanji":"変"}]}"#,
        )
        .unwrap();
        assert_eq!(
            side_names(&state),
            vec![
                (None, "Personal".to_owned()),
                (Some("trabajo".to_owned()), "Trabajo".to_owned()),
            ]
        );

        for bad in [
            "{roto",
            r#"{"version":2,"omision":{"nombre":"Personal","kanji":"家"},"otros":[]}"#,
        ] {
            fs::write(&file, bad).unwrap();
            assert_eq!(side_names(&state), only_default, "{bad}");
        }
    }

    /// Dos sesiones de Claude Code: `s1` del lado «personal» y `s2` del de omisión.
    fn two_sides(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let (claude, codex) = both(dir, true);
        write(&claude.join("-r-notas/s2.jsonl"), &claude_lines(true));
        let lineas = dir.join("estado").join(crate::lineas::DIR);
        capture(
            &lineas,
            "s1",
            "/Users/ana/.local/share/tsuba/lados/personal/claude/projects/-r-tsuba/s1.jsonl",
        );
        capture(
            &lineas,
            "s2",
            "/Users/ana/.claude/projects/-r-notas/s2.jsonl",
        );
        // Un archivo roto se salta.
        fs::write(lineas.join("roto.json"), "{roto").unwrap();
        (claude, codex, lineas)
    }

    fn side_by_key(index: &Index, key: &Path) -> Option<String> {
        index.entries[key].session.side.clone()
    }

    #[test]
    fn sessions_take_their_side_from_the_captures() {
        let dir = scratch("consumo-lados");
        let (claude, codex, lineas) = two_sides(&dir);
        let found = sides(&lineas);
        assert_eq!(
            found,
            HashMap::from([("s1".to_owned(), "personal".to_owned())])
        );
        let mut index = Index::default();
        index.refresh(&claude, &codex);
        index.mark_sides(&found);
        assert_eq!(
            side_by_key(&index, &claude.join("-r-tsuba/s1.jsonl")),
            Some("personal".into())
        );
        assert_eq!(side_by_key(&index, &claude.join("-r-notas/s2.jsonl")), None);
    }

    #[test]
    fn a_session_that_is_not_a_file_name_has_no_side() {
        let dir = scratch("consumo-lados-nombre");
        let lineas = dir.join(crate::lineas::DIR);
        capture(
            &lineas,
            "s3",
            "/Users/ana/.local/share/tsuba/lados/personal/claude/projects/-r-tsuba/s3.jsonl",
        );
        // `save` no escribe un `session_id` así; otro programa sí podría.
        let good = fs::read_to_string(lineas.join("s3.json")).unwrap();
        let bad = good.replace(r#""session":"s3""#, r#""session":"../s3""#);
        assert_ne!(good, bad);
        fs::write(lineas.join("malo.json"), bad).unwrap();
        fs::remove_file(lineas.join("s3.json")).unwrap();
        assert!(sides(&lineas).is_empty());
    }

    #[test]
    fn codex_has_no_side_even_with_a_capture_of_its_name() {
        let dir = scratch("consumo-lados-codex");
        let (claude, codex, lineas) = two_sides(&dir);
        let rollout = "rollout-2026-12-10T09-00-00-x";
        capture(
            &lineas,
            rollout,
            "/Users/ana/.local/share/tsuba/lados/personal/claude/projects/-r-notas/x.jsonl",
        );
        let found = sides(&lineas);
        assert_eq!(found.get(rollout).map(String::as_str), Some("personal"));
        let mut index = Index::default();
        index.refresh(&claude, &codex);
        index.mark_sides(&found);
        let key = codex.join(format!("2026/12/10/{rollout}.jsonl"));
        assert_eq!(index.entries[&key].session.agent, Agent::Codex);
        assert_eq!(side_by_key(&index, &key), None);
    }

    #[test]
    fn a_side_goes_away_with_its_capture() {
        let dir = scratch("consumo-lados-quitado");
        let (claude, codex, lineas) = two_sides(&dir);
        let mut index = Index::default();
        index.refresh(&claude, &codex);
        index.mark_sides(&sides(&lineas));
        let s1 = claude.join("-r-tsuba/s1.jsonl");
        assert_eq!(side_by_key(&index, &s1), Some("personal".into()));
        fs::remove_file(lineas.join("s1.json")).unwrap();
        index.mark_sides(&sides(&lineas));
        assert_eq!(side_by_key(&index, &s1), None);
    }

    #[test]
    fn the_index_does_not_keep_sides() {
        let dir = scratch("consumo-lados-indice");
        let (claude, codex, lineas) = two_sides(&dir);
        let mut index = Index::default();
        index.refresh(&claude, &codex);
        index.mark_sides(&sides(&lineas));
        let file = dir.join("estado/agentes/consumo.json");
        index.save(&file).unwrap();
        assert!(!fs::read_to_string(&file).unwrap().contains("personal"));
        let mut again = Index::load(&file);
        let s1 = claude.join("-r-tsuba/s1.jsonl");
        assert_eq!(side_by_key(&again, &s1), None);
        again.mark_sides(&sides(&lineas));
        assert_eq!(side_by_key(&again, &s1), Some("personal".into()));
    }

    #[test]
    fn ranges_and_total() {
        let now = noon();
        let all = [
            // Un segundo antes: los totales cuentan lo que empezó antes de `now`.
            session(
                Agent::Claude,
                now - Duration::from_secs(1),
                1_000,
                Some(1.0),
            ),
            session(Agent::Claude, now - 3 * DAY, 2_000, Some(2.0)),
            session(Agent::Codex, now - 20 * DAY, 4_000, None),
            session(Agent::Claude, now - 40 * DAY, 8_000, Some(8.0)),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        // El renglón de totales de arriba se fue: lo dice el registro, y al pie queda la nota de la tabla.
        let shown = |range| {
            let s = es(&refs, range, now);
            assert!(matches!(s.rows.first(), Some(Row::Cells { .. })), "{s:?}");
            let values: Vec<String> = ledger_of(&s)
                .totals
                .iter()
                .map(|t| t.value.clone())
                .collect();
            (cells(&s).len() - 1, values, notes(&s)[0].clone())
        };
        let (n, values, foot) = shown(Range::Today);
        assert_eq!(n, 1);
        assert_eq!(values, ["$1.00", "1.0 k", "10 min", "1"]);
        assert_eq!(foot, "1 sesión · $1.00");
        let (n, values, foot) = shown(Range::Week);
        assert_eq!(n, 2);
        assert_eq!(values, ["$3.00", "3.0 k", "20 min", "2"]);
        assert_eq!(foot, "2 sesiones · $3.00");
        let (n, values, foot) = shown(Range::Month);
        assert_eq!(n, 3);
        assert_eq!(values, ["$3.00", "7.0 k", "30 min", "3"]);
        assert_eq!(foot, "3 sesiones · $3.00 · 1 sin costo");
        // Los chips dicen cuál está puesto.
        let s = es(&refs, Range::Week, now);
        let pressed: Vec<&str> = s
            .chips
            .iter()
            .filter(|c| c.pressed)
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(pressed, ["Semana"]);
        // La más nueva primero, después de los nombres de las columnas.
        let rows = cells(&es(&refs, Range::Month, now));
        assert_eq!(rows[0][7], "+/−");
        assert_eq!(
            rows.iter()
                .skip(1)
                .map(|r| r[5].as_str())
                .collect::<Vec<_>>(),
            ["1.0 k", "2.0 k", "4.0 k"]
        );
    }

    #[test]
    fn missing_cost_state_is_empty_not_zero() {
        let dir = scratch("consumo-sin-costo");
        let (claude, codex) = both(&dir, false);
        let mut index = Index::default();
        index.refresh(&claude, &codex);
        let c = index
            .sessions()
            .into_iter()
            .find(|s| s.agent == Agent::Claude)
            .unwrap()
            .clone();
        assert_eq!(c.cost_usd, None);
        assert_eq!(c.tokens, 1190);
        // Un segundo después de empezar: los totales cuentan lo que empezó antes de `now`.
        let s = es(&[&c], Range::Today, c.started + Duration::from_secs(1));
        let row = &cells(&s)[1];
        assert_eq!(row[6], "—");
        assert_eq!(row[7], "—");
        assert!(!format!("{s:?}").contains("$0.00"));
        // Sin ningún costo, el gasto no se sabe: ni «$0.00» ni promedio ni cambio.
        let spent = &ledger_of(&s).totals[0];
        assert_eq!((spent.value.as_str(), spent.change.as_str()), ("$ —", ""));
        assert_eq!(ledger_of(&s).average, "");
        assert_eq!(notes(&s), ["1 sesión · $ — · 1 sin costo"]);
    }

    #[test]
    fn the_sheet_stays_small() {
        // Más sesiones que las que se muestran, con todos sus textos al tope en caracteres de 4 bytes.
        let now = noon();
        let long = "𝔸".repeat(400);
        let all: Vec<Session> = (0..SHOW_ROWS as u64 + 50)
            .map(|i| Session {
                project: long.clone(),
                branch: Some(long.clone()),
                title: long.clone(),
                model: long.clone(),
                // Desde un segundo antes: lo que empieza en `now` aún no cuenta.
                ..session(
                    Agent::Claude,
                    now - Duration::from_secs(i + 1),
                    u64::MAX,
                    Some(f64::MAX),
                )
            })
            .collect();
        let refs: Vec<&Session> = all.iter().collect();
        let s = es(&refs, Range::Today, now);
        assert_eq!(cells(&s).len(), SHOW_ROWS + 1);
        assert_eq!(
            notes(&s).last().unwrap(),
            "50 sesiones más no se muestran; el total las cuenta."
        );
        let line = tsuba_plugin::encode(&tsuba_plugin::FromPlugin::Layer {
            id: LAYER.into(),
            anchor: tsuba_plugin::Anchor::Center,
            sheet: s,
        });
        assert!(
            line.len() < tsuba_plugin::MAX_LINE / 2,
            "{} bytes",
            line.len()
        );
    }

    #[test]
    fn the_layer_opens_reads_and_closes() {
        let shortcut = ToPlugin::Shortcut {
            name: SHORTCUT.into(),
        };
        let now = noon();
        let mut u = Usage::default();
        // Cerrada no manda nada, aunque lleguen sesiones.
        assert_eq!(u.refresh_at(now), None);
        // ⌘⇧U: se piden las sesiones y, mientras llegan, «Leyendo…» al centro.
        assert_eq!(u.apply(&shortcut), (Vec::new(), true));
        let Some(FromPlugin::Layer { id, anchor, sheet }) = u.refresh_at(now) else {
            panic!("sin hoja");
        };
        assert_eq!((id.as_str(), anchor), (LAYER, Anchor::Center));
        assert_eq!(notes(&sheet), [t("es", "consumo-leyendo")]);
        assert_eq!(
            u.refresh_at(now),
            None,
            "una hoja igual no se vuelve a mandar"
        );
        // Un segundo antes: la hoja cuenta lo que empezó antes de su `now`.
        u.loaded(vec![
            session(Agent::Claude, now - Duration::from_secs(1), 1_000, None),
            session(Agent::Claude, now - 3 * DAY, 1_000, None),
        ]);
        let Some(FromPlugin::Layer { sheet, .. }) = u.refresh_at(now) else {
            panic!("sin hoja");
        };
        assert_eq!(cells(&sheet).len(), 2);
        // Un chip cambia el rango sin volver a leer.
        let click = |button: &str| ToPlugin::Clicked {
            layer: LAYER.into(),
            button: button.into(),
        };
        assert_eq!(u.apply(&click("rango:semana")), (Vec::new(), false));
        let Some(FromPlugin::Layer { sheet, .. }) = u.refresh_at(now) else {
            panic!("sin hoja");
        };
        assert_eq!(cells(&sheet).len(), 3);
        // Esc (la app la cerró): no se manda más hasta que se vuelva a abrir (M4.7).
        let _ = u.apply(&ToPlugin::LayerClosed {
            layer: LAYER.into(),
        });
        u.loaded(Vec::new());
        assert_eq!(u.refresh_at(now), None);
        let _ = u.apply(&click("rango:mes"));
        // Se vuelve a abrir con lo que ya se leyó (y se lee otra vez); ⌘⇧U con ella abierta la cierra.
        assert_eq!(u.apply(&shortcut), (Vec::new(), true));
        let Some(FromPlugin::Layer { sheet, .. }) = u.refresh_at(now) else {
            panic!("sin hoja");
        };
        assert_eq!(notes(&sheet), ["Ninguna sesión en este rango."]);
        assert_eq!(
            sheet.chips.iter().find(|c| c.pressed).unwrap().text,
            "Semana"
        );
        assert_eq!(
            u.apply(&shortcut),
            (vec![FromPlugin::CloseLayer { id: LAYER.into() }], false)
        );
        assert_eq!(u.refresh_at(now), None);
    }

    #[test]
    fn files_older_than_the_window_are_not_read() {
        // Escrito por última vez antes de `WINDOW`: no empezó dentro de ningún rango ni de su periodo anterior.
        let dir = scratch("consumo-viejo");
        let (claude, codex) = both(&dir, true);
        let old = SystemTime::now() - WINDOW - DAY;
        let rollout = codex.join("2026/12/10/rollout-2026-12-10T09-00-00-x.jsonl");
        File::options()
            .write(true)
            .open(&rollout)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let mut index = Index::default();
        assert_eq!(index.refresh(&claude, &codex), 1);
        assert!(index.sessions().iter().all(|s| s.agent == Agent::Claude));
    }

    #[test]
    fn the_previous_period_stops_at_the_same_hour() {
        let now = noon() - 3 * HOUR;
        let yesterday = days_before(now - HOUR, 1);
        let all = [
            session(Agent::Claude, now - HOUR, 1_000, Some(2.0)),
            session(Agent::Claude, yesterday, 1_000, Some(1.0)),
            // Ayer a las 20:00, después de la hora de hoy: no se compara.
            session(Agent::Claude, yesterday + 12 * HOUR, 1_000, Some(5.0)),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let (from, to) = previous(Range::Today, now);
        assert_eq!(from, midnight(now, 1).unwrap());
        assert_eq!(totals(&refs, from, to).usd, 1.0);
        let today = totals(&refs, Range::Today.start(now), now).usd;
        assert_eq!(today, 2.0);
        assert_eq!(change(today, 1.0), Some(100));
        for r in [Range::Week, Range::Month] {
            let then = days_before(now, r.days());
            assert_eq!(previous(r, now), (r.start(then), then), "{r:?}");
        }
        assert_eq!(
            [Range::Today, Range::Week, Range::Month].map(Range::days),
            [1, 7, 30]
        );
    }

    #[test]
    fn a_month_reads_sixty_days_back() {
        assert!(WINDOW >= Duration::from_secs(60 * 86_400));
        // Lo más viejo que se compara cabe en lo que se lee.
        let now = noon();
        let (from, _) = previous(Range::Month, now);
        assert!(from >= now - WINDOW);
    }

    #[test]
    fn days_before_keeps_the_hour_of_the_clock() {
        let now = noon();
        let at = local(now).unwrap();
        for n in [1, 7, 30] {
            let back = days_before(now, n);
            let tm = local(back).unwrap();
            assert_eq!(
                (tm.tm_hour, tm.tm_min, tm.tm_sec),
                (at.tm_hour, at.tm_min, at.tm_sec),
                "{n}"
            );
            // El día de hace `n`, no uno más ni uno menos.
            assert!(back >= midnight(now, n).unwrap(), "{n}");
            assert!(back < midnight(now, n - 1).unwrap(), "{n}");
        }
    }

    #[test]
    fn change_rounds_and_refuses_zero() {
        assert_eq!(change(121.0, 100.0), Some(21));
        assert_eq!(change(94.0, 100.0), Some(-6));
        assert_eq!(change(5.0, 0.0), None);
        assert_eq!(change(0.0, 0.0), None);
    }

    #[test]
    fn totals_count_what_has_no_cost() {
        let now = noon();
        let all = [
            Session {
                cwd: PathBuf::from("/Users/ana/kiosko-api"),
                project: "kiosko-api".into(),
                ..session(Agent::Claude, now - HOUR, 1_000, Some(1.5))
            },
            Session {
                duration: Duration::from_secs(300),
                ..session(Agent::Codex, now - 2 * HOUR, 4_000, None)
            },
        ];
        let refs: Vec<&Session> = all.iter().collect();
        assert_eq!(
            totals(&refs, Range::Today.start(now), now),
            Totals {
                usd: 1.5,
                unpriced: 1,
                tokens: 5_000,
                active: Duration::from_secs(900),
                sessions: 2,
            }
        );
        // Lo de `to` en adelante no cuenta: el periodo es [from, to).
        assert_eq!(
            totals(&refs, Range::Today.start(now), now - HOUR).sessions,
            1
        );
    }

    /// Una sesión de Claude Code en `project`, con su costo.
    fn spent(project: &str, started: SystemTime, cost: Option<f64>) -> Session {
        Session {
            project: project.into(),
            cwd: PathBuf::from("/Users/ana").join(project),
            ..session(Agent::Claude, started, 1_000, cost)
        }
    }

    /// Hoy a la hora local `h:m`, sin sumar horas: un cambio de horario no la mueve.
    fn today_at(h: i32, m: i32) -> SystemTime {
        let mut tm = local(noon()).unwrap();
        tm.tm_hour = h;
        tm.tm_min = m;
        tm.tm_sec = 0;
        from_local(tm).unwrap()
    }

    /// Lo que dice la columna «$» de las filas de la hoja, sin el encabezado ni las que no tienen costo.
    fn dollars(s: &Sheet) -> f64 {
        cells(s)
            .iter()
            .skip(1)
            .map(|row| row[6].as_str())
            .filter(|usd| *usd != NONE)
            .map(|usd| {
                usd.trim_start_matches('$')
                    .replace(',', "")
                    .parse::<f64>()
                    .unwrap()
            })
            .sum()
    }

    #[test]
    fn columns_projects_and_total_agree() {
        let now = noon();
        let all = [
            spent("kiosko-api", now - HOUR, Some(3.25)),
            spent("kiosko-api", now - DAY, Some(1.10)),
            spent("kiosko-api", now - 12 * DAY, Some(7.40)),
            spent("kandy", now - 2 * HOUR, Some(0.35)),
            spent("kandy", now - 3 * DAY, None),
            spent("kandy", now - 29 * DAY, Some(2.05)),
            spent("dojo-web", now - 5 * DAY, Some(11.80)),
            spent("dojo-web", now - 6 * DAY, Some(0.01)),
            spent("notas", now - 9 * DAY, Some(4.44)),
            spent("notas", now - 20 * DAY, None),
            spent("cartas", now - 15 * DAY, Some(1_204.85)),
            spent("cartas", now - 28 * DAY, Some(0.99)),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let t = totals(&refs, Range::Month.start(now), now);
        assert_eq!((t.sessions, t.unpriced), (12, 2));
        let projects = by_project(&refs);
        assert_eq!(projects.len(), 5);
        assert_eq!(projects[0].0, "cartas");
        let groups: Vec<String> = projects.iter().take(4).map(|p| p.0.clone()).collect();
        let columns = buckets(&refs, Range::Month, now, &groups);
        assert_eq!(columns.len(), 30);
        assert!(columns.iter().all(|b| !b.future));
        let by_column: f64 = columns.iter().map(Bucket::usd).sum();
        assert!((by_column - t.usd).abs() < 1e-9, "{by_column} != {}", t.usd);
        let by_name: f64 = projects.iter().map(|p| p.1).sum();
        assert!((by_name - t.usd).abs() < 1e-9, "{by_name} != {}", t.usd);
        assert_eq!(projects.iter().map(|p| p.2).sum::<usize>(), 12);
        let sheet = es(&refs, Range::Month, now);
        assert_eq!(money(t.usd), money(dollars(&sheet)));
        // La columna de hoy es la última, y lo de hace 29 días cae en la primera.
        assert!((columns[29].usd() - 3.60).abs() < 1e-9);
        assert!((columns[0].usd() - 2.05).abs() < 1e-9);
        assert_eq!(columns[0].start, Range::Month.start(now));
        assert_eq!(peak(&columns), Some(14));
    }

    #[test]
    fn today_is_by_hour_and_the_future_is_empty() {
        let now = today_at(9, 30);
        let all = [
            spent("kiosko-api", today_at(9, 5), Some(1.5)),
            spent("kandy", today_at(0, 10), Some(0.5)),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let groups = vec!["kiosko-api".to_owned()];
        let hours = buckets(&refs, Range::Today, now, &groups);
        assert_eq!(hours.len(), 24);
        assert_eq!(hours[0].start, Range::Today.start(now));
        assert_eq!(hours[9].start, today_at(9, 0));
        for (h, b) in hours.iter().enumerate() {
            assert_eq!(b.future, h >= 10, "{h}");
            if b.future {
                assert_eq!(b.usd(), 0.0, "{h}");
            }
        }
        assert_eq!(hours[9].parts, vec![1.5, 0.0]);
        assert_eq!(hours[0].parts, vec![0.0, 0.5]);
        assert_eq!(peak(&hours), Some(9));
    }

    #[test]
    fn what_starts_after_now_is_not_drawn() {
        let now = today_at(9, 30);
        // Un reloj desfasado: la sesión dice empezar a las 15:00.
        let all = [spent("kiosko-api", today_at(15, 0), Some(2.0))];
        let refs: Vec<&Session> = all.iter().collect();
        let hours = buckets(&refs, Range::Today, now, &[]);
        assert!(hours.iter().all(|b| b.usd() == 0.0));
        assert!(hours.iter().filter(|b| b.future).all(|b| b.usd() == 0.0));
        // Cuadra con `totals`, que corta en `now`.
        assert_eq!(totals(&refs, Range::Today.start(now), now).usd, 0.0);
    }

    /// Seis proyectos en la semana: los cuatro primeros y dos en el resto.
    fn six(now: SystemTime) -> [Session; 7] {
        [
            spent("cartas", now - HOUR, Some(60.0)),
            spent("kiosko-api", now - DAY, Some(50.0)),
            spent("dojo-web", now - 2 * DAY, Some(40.0)),
            spent("kandy", now - 3 * DAY, Some(30.0)),
            spent("notas", now - 4 * DAY, Some(2.0)),
            spent("tsuba", now - 4 * DAY, Some(1.0)),
            spent("tsuba", now - 6 * DAY, Some(0.5)),
        ]
    }

    #[test]
    fn the_rest_is_the_last_part() {
        let now = noon();
        let all = six(now);
        let refs: Vec<&Session> = all.iter().collect();
        let projects = by_project(&refs);
        assert_eq!(projects.len(), 6);
        let groups: Vec<String> = projects.iter().take(4).map(|p| p.0.clone()).collect();
        assert_eq!(groups.len(), 4);
        assert_eq!(groups, ["cartas", "kiosko-api", "dojo-web", "kandy"]);
        assert_eq!(projects[5], ("tsuba".to_owned(), 1.5, 2));
        let days = buckets(&refs, Range::Week, now, &groups);
        assert_eq!(days.len(), 7);
        assert!(days.iter().all(|b| b.parts.len() == 5));
        let rest: f64 = days.iter().map(|b| b.parts[4]).sum();
        assert!((rest - 3.5).abs() < 1e-9, "{rest}");
        assert_eq!(days[6].parts, vec![60.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(days[2].parts, vec![0.0, 0.0, 0.0, 0.0, 3.0]);
    }

    #[test]
    fn projects_tie_by_name() {
        let now = noon();
        let all = [
            spent("notas", now - HOUR, Some(2.0)),
            spent("cartas", now - HOUR, Some(2.0)),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let names: Vec<String> = by_project(&refs).into_iter().map(|p| p.0).collect();
        assert_eq!(names, ["cartas", "notas"]);
    }

    #[test]
    fn a_range_without_money_draws_nothing_odd() {
        let now = noon();
        let all = [
            Session {
                project: "notas".into(),
                ..session(Agent::Codex, now - HOUR, 4_000, None)
            },
            Session {
                project: "kandy".into(),
                ..session(Agent::Codex, now - 3 * DAY, 2_000, None)
            },
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let projects = by_project(&refs);
        assert_eq!(projects.len(), 2);
        assert!(projects.iter().all(|p| p.1 == 0.0));
        let groups: Vec<String> = projects.iter().take(4).map(|p| p.0.clone()).collect();
        for range in [Range::Today, Range::Week, Range::Month] {
            let columns = buckets(&refs, range, now, &groups);
            assert!(columns.iter().all(|b| b.usd() == 0.0), "{range:?}");
            assert_eq!(peak(&columns), None, "{range:?}");
            let t = totals(&refs, range.start(now), now);
            assert_eq!(t.usd, 0.0);
            let avg = average(&t, range, now);
            assert!(!avg.is_nan(), "{range:?}");
            assert_eq!(avg, 0.0, "{range:?}");
        }
    }

    #[test]
    fn average_counts_hours_so_far_today() {
        let now = today_at(9, 30);
        let all = [spent("kiosko-api", today_at(8, 0), Some(4.30))];
        let refs: Vec<&Session> = all.iter().collect();
        let t = totals(&refs, Range::Today.start(now), now);
        let avg = average(&t, Range::Today, now);
        assert!((avg - 0.43).abs() < 1e-9, "{avg}");
        // Semana y Mes: entre sus días.
        let week = Totals {
            usd: 70.0,
            ..Totals::default()
        };
        assert!((average(&week, Range::Week, now) - 10.0).abs() < 1e-9);
        assert!((average(&week, Range::Month, now) - 70.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn the_sheet_carries_its_ledger() {
        let now = noon();
        let all = six(now);
        let refs: Vec<&Session> = all.iter().collect();
        let s = es(&refs, Range::Month, now);
        let l = ledger_of(&s);
        let labels: Vec<&str> = l.totals.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Gasto", "Tokens", "Con agente", "Sesiones"]);
        assert_eq!(l.totals[0].value, "$183.50");
        assert_eq!(l.totals[3].value, "7");
        // Nada en el mes previo: sin cambio, y sin la nota que lo acompaña.
        assert!(
            l.totals
                .iter()
                .all(|t| t.change.is_empty() && t.note.is_empty())
        );
        assert_eq!(l.axis, "日 · Por día");
        assert_eq!(l.average, "prom. $6.12 al día");
        // 30 columnas; el pico (hoy, $60) con su marca y las demás sin.
        assert_eq!(l.columns.len(), 30);
        let marked: Vec<usize> = (0..30).filter(|&i| !l.columns[i].mark.is_empty()).collect();
        assert_eq!(marked, [29]);
        let top = &l.columns[29];
        assert_eq!(top.mark, format!("pico · {} · $60.00", top.when));
        assert_eq!((top.value.as_str(), top.height), ("$60.00", 1.0));
        assert!((l.columns[28].height - 50.0 / 60.0).abs() < 1e-6);
        for c in &l.columns {
            assert_eq!(c.parts.len(), 5, "{c:?}");
            let sum: f32 = c.parts.iter().sum();
            if c.height == 0.0 {
                assert!(c.parts.iter().all(|p| *p == 0.0), "{c:?}");
                assert_eq!(c.value, "sin uso");
            } else {
                assert!((sum - 1.0).abs() < 1e-5, "{c:?}");
            }
        }
        // Los cuatro primeros, con botón, y el resto con los dos últimos.
        let names: Vec<&str> = l.projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["cartas", "kiosko-api", "dojo-web", "kandy"]);
        let buttons: Vec<&str> = l
            .projects
            .iter()
            .filter_map(|p| p.button.as_deref())
            .collect();
        assert_eq!(
            buttons,
            [
                "proyecto:cartas",
                "proyecto:kiosko-api",
                "proyecto:dojo-web",
                "proyecto:kandy"
            ]
        );
        let pcts: Vec<&str> = l.projects.iter().map(|p| p.pct.as_str()).collect();
        assert_eq!(pcts, ["33 %", "27 %", "22 %", "16 %"]);
        assert_eq!(l.projects[0].ratio, 1.0);
        assert!((l.projects[3].ratio - 0.5).abs() < 1e-6);
        assert_eq!(
            l.rest,
            Some(Rest {
                text: "+2 más".into(),
                names: "notas, tsuba".into(),
                value: "$3.50".into(),
                pct: "2 %".into(),
            })
        );
        assert_eq!(l.projects_label, "陣 · Por proyecto");
        // Todo en el lado de omisión: no hay barra de lados.
        assert!(l.sides.is_empty());
        assert_eq!(l.selected, None);
        assert_eq!(l.kanji, Some('費'));
        assert_eq!(l.art.as_deref(), Some("taisho"));
        assert_eq!(l.rows_label, "録 · Sesiones");
        assert_eq!(
            l.hint,
            if cfg!(target_os = "macos") {
                "⌘⇧U"
            } else {
                "Ctrl+Shift+U"
            }
        );
        // La tabla, igual que antes, con su nota al pie.
        assert_eq!(cells(&s).len(), 8);
        assert_eq!(notes(&s), ["7 sesiones · $183.50"]);
    }

    /// El lunes 14 de diciembre de 2026 a mediodía, hora local: el día del boceto.
    fn dec_14() -> SystemTime {
        let mut tm = local(noon()).unwrap();
        (tm.tm_year, tm.tm_mon, tm.tm_mday) = (126, 11, 14);
        (tm.tm_hour, tm.tm_min, tm.tm_sec) = (12, 0, 0);
        from_local(tm).unwrap()
    }

    #[test]
    fn the_ledger_says_its_dates_and_changes() {
        let now = dec_14();
        // Hoy $1.21 contra $1.00 ayer a esta hora, y menos tokens. Una en la semana previa y otra en el mes previo.
        let all = [
            spent("kandy", now - HOUR, Some(1.21)),
            Session {
                tokens: 1_064,
                ..spent("kandy", days_before(now - HOUR, 1), Some(1.0))
            },
            spent("notas", now - 10 * DAY, Some(0.40)),
            spent("notas", now - 40 * DAY, Some(1.0)),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        let sheet = |range, lang| sheet_at(&refs, range, None, &[], lang, now);
        let es_hoy = sheet(Range::Today, "es");
        let l = ledger_of(&es_hoy);
        assert_eq!(l.dates, "lun 14 dic");
        let changes: Vec<&str> = l.totals.iter().map(|t| t.change.as_str()).collect();
        assert_eq!(changes, ["+21 %", "−6 %", "0 %", "0 %"]);
        assert_eq!(l.totals[0].note, "vs. ayer");
        assert_eq!(l.axis, "時 · Por hora");
        assert_eq!(l.average, "prom. $0.09 por hora");
        // Por hora: rótulo cada 6 horas, «13:00» al pasar, y lo que aún no llega sin valor.
        let labels: Vec<&str> = l.columns.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(&labels[..7], ["0 h", "", "", "", "", "", "6 h"]);
        assert_eq!((labels[12], labels[18]), ("12 h", "18 h"));
        assert_eq!(l.columns[13].when, "13:00");
        assert!(l.columns[13].future && l.columns[13].value.is_empty());
        assert_eq!(l.columns[11].mark, "pico · 11:00 · $1.21");
        assert_eq!(l.columns[10].value, "sin uso");
        let en_hoy = sheet(Range::Today, "en");
        let l = ledger_of(&en_hoy);
        assert_eq!(l.dates, "Mon Dec 14");
        let changes: Vec<&str> = l.totals.iter().map(|t| t.change.as_str()).collect();
        assert_eq!(changes, ["+21%", "−6%", "0%", "0%"]);
        assert_eq!(l.totals[0].note, "vs. yesterday");
        assert_eq!(l.columns[11].mark, "peak · 11:00 · $1.21");

        let es_semana = sheet(Range::Week, "es");
        let l = ledger_of(&es_semana);
        assert_eq!(l.dates, "mar 8 – lun 14 dic");
        assert_eq!(l.totals[0].note, "vs. semana previa");
        let labels: Vec<&str> = l.columns.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "mar 8", "mié 9", "jue 10", "vie 11", "sáb 12", "dom 13", "lun 14"
            ]
        );
        assert_eq!(l.columns[2].when, "jue 10 dic");
        let en_semana = sheet(Range::Week, "en");
        let l = ledger_of(&en_semana);
        assert_eq!(l.dates, "Tue Dec 8 – Mon Dec 14");
        assert_eq!(l.columns[2].when, "Thu Dec 10");
        assert_eq!(l.columns[2].label, "Thu 10");

        let es_mes = sheet(Range::Month, "es");
        let l = ledger_of(&es_mes);
        assert_eq!(l.dates, "15 nov – 14 dic");
        assert_eq!(l.totals[0].note, "vs. mes previo");
        // Solo los lunes llevan rótulo.
        let labels: Vec<&str> = l
            .columns
            .iter()
            .map(|c| c.label.as_str())
            .filter(|t| !t.is_empty())
            .collect();
        assert_eq!(labels, ["16 nov", "23 nov", "30 nov", "7 dic", "14 dic"]);
        let en_mes = sheet(Range::Month, "en");
        let l = ledger_of(&en_mes);
        assert_eq!(l.dates, "Nov 15 – Dec 14");
        assert_eq!(l.columns[1].label, "Nov 16");
        assert_eq!(l.totals[0].note, "vs. previous month");
        assert_eq!(l.average, "avg. $0.09 a day");
    }

    #[test]
    fn a_week_across_two_months_says_both() {
        // El sábado 6 de diciembre de 2025 a mediodía: la semana empieza el domingo 30 de noviembre.
        let mut tm = local(noon()).unwrap();
        (tm.tm_year, tm.tm_mon, tm.tm_mday) = (125, 11, 6);
        (tm.tm_hour, tm.tm_min, tm.tm_sec) = (12, 0, 0);
        let now = from_local(tm).unwrap();
        let dates = |lang| {
            ledger_of(&sheet_at(&[], Range::Week, None, &[], lang, now))
                .dates
                .clone()
        };
        assert_eq!(dates("es"), "dom 30 nov – sáb 6 dic");
        assert_eq!(dates("en"), "Sun Nov 30 – Sat Dec 6");
    }

    /// Para los clics: en el mes, kandy es el segundo y dojo-web el tercero; hoy solo gastaron tsuba y kandy.
    fn month_and_today(now: SystemTime) -> Vec<Session> {
        vec![
            spent("tsuba", now - HOUR, Some(4.20)),
            spent("tsuba", now - 3 * DAY, Some(6.80)),
            spent("kandy", now - 2 * HOUR, Some(1.60)),
            spent("kandy", now - 3 * DAY, Some(0.90)),
            spent("kandy", now - 10 * DAY, Some(5.0)),
            spent("kiosko-api", now - DAY, Some(2.40)),
            Session {
                project: "kiosko-api".into(),
                ..session(Agent::Codex, now - 2 * DAY, 4_000, None)
            },
            spent("dojo-web", now - 4 * DAY, Some(4.10)),
            spent("notas", now - 9 * DAY, Some(1.70)),
            spent("cartas", now - 12 * DAY, Some(0.30)),
        ]
    }

    fn click(button: &str) -> ToPlugin {
        ToPlugin::Clicked {
            layer: LAYER.into(),
            button: button.into(),
        }
    }

    /// La capa abierta en `lang`, con las sesiones de `month_and_today` y en el mes.
    fn opened(lang: &'static str, now: SystemTime) -> Usage {
        let mut u = Usage::default();
        u.set_lang(lang);
        let _ = u.apply(&ToPlugin::Shortcut {
            name: SHORTCUT.into(),
        });
        u.loaded(month_and_today(now));
        assert_eq!(u.apply(&click("rango:mes")), (Vec::new(), false));
        u
    }

    fn sent(u: &mut Usage, now: SystemTime) -> Sheet {
        match u.refresh_at(now) {
            Some(FromPlugin::Layer { sheet, .. }) => sheet,
            other => panic!("sin hoja: {other:?}"),
        }
    }

    #[test]
    fn a_click_on_a_project_filters_only_the_table() {
        let now = noon();
        let mut u = opened("es", now);
        let before = sent(&mut u, now);
        assert_eq!(cells(&before).len(), 11);
        assert_eq!(ledger_of(&before).projects[1].name, "kandy");
        // Elegir kandy: el clic no vuelve a leer.
        assert_eq!(u.apply(&click("proyecto:kandy")), (Vec::new(), false));
        let after = sent(&mut u, now);
        let (a, b) = (ledger_of(&before), ledger_of(&after));
        assert_eq!(b.selected, Some(1));
        assert_eq!(
            (&a.totals, &a.projects, &a.rest, &a.sides, &a.columns),
            (&b.totals, &b.projects, &b.rest, &b.sides, &b.columns)
        );
        let rows = cells(&after);
        assert_eq!(rows.len(), 4);
        assert!(rows[1..].iter().all(|r| r[0] == "kandy"), "{rows:?}");
        // Al pie, cuántas son y el botón para quitar el filtro.
        assert_eq!(
            after.rows.last(),
            Some(&Row::Item {
                icon: String::new(),
                text: "3 sesiones de kandy · $7.50".into(),
                note: "quitar filtro ×".into(),
                tone: Tone::Dim,
                button: Some(CLEAR.into()),
            })
        );
        // Otro clic igual lo quita.
        let _ = u.apply(&click("proyecto:kandy"));
        let again = sent(&mut u, now);
        assert_eq!(again, before);
        // Y «quitar filtro», también.
        let _ = u.apply(&click("proyecto:kandy"));
        assert_eq!(ledger_of(&sent(&mut u, now)).selected, Some(1));
        let _ = u.apply(&click(CLEAR));
        assert_eq!(sent(&mut u, now), before);
    }

    #[test]
    fn the_foot_says_the_money_of_the_seat() {
        // Una app de antes no dibuja el registro: el pie le dice el gasto, el mismo que el asiento.
        let now = noon();
        for (lang, all, kandy) in [
            (
                "es",
                "10 sesiones · $27.00 · 1 sin costo",
                "3 sesiones de kandy · $7.50",
            ),
            (
                "en",
                "10 sessions · $27.00 · 1 unpriced",
                "3 sessions in kandy · $7.50",
            ),
        ] {
            let mut u = opened(lang, now);
            let s = sent(&mut u, now);
            assert_eq!(notes(&s), [all], "{lang}");
            assert!(all.contains(&ledger_of(&s).totals[0].value), "{lang}");
            let _ = u.apply(&click("proyecto:kandy"));
            let s = sent(&mut u, now);
            let l = ledger_of(&s);
            let Some(Row::Item { text, .. }) = s.rows.last() else {
                panic!("sin pie: {s:?}");
            };
            assert_eq!(text, kandy, "{lang}");
            assert!(
                text.contains(&l.projects[l.selected.unwrap()].value),
                "{lang}"
            );
        }
    }

    #[test]
    fn a_filter_that_leaves_the_top_four_is_dropped() {
        let now = noon();
        let mut u = opened("es", now);
        let _ = u.apply(&click("proyecto:dojo-web"));
        let month = sent(&mut u, now);
        assert_eq!(ledger_of(&month).selected, Some(2));
        assert_eq!(cells(&month).len(), 2);
        // Hoy dojo-web no gastó: el filtro se va y la tabla vuelve entera.
        let _ = u.apply(&click("rango:hoy"));
        let today = sent(&mut u, now);
        assert_eq!(ledger_of(&today).selected, None);
        assert_eq!(cells(&today).len(), 3);
        assert_eq!(notes(&today), ["2 sesiones · $5.80"]);
        // Y no vuelve al regresar al mes.
        let _ = u.apply(&click("rango:mes"));
        let month = sent(&mut u, now);
        assert_eq!(ledger_of(&month).selected, None);
        assert_eq!(cells(&month).len(), 11);
        // Uno que sí sigue entre los cuatro se queda.
        let _ = u.apply(&click("proyecto:kandy"));
        let _ = sent(&mut u, now);
        let _ = u.apply(&click("rango:hoy"));
        assert_eq!(ledger_of(&sent(&mut u, now)).selected, Some(1));
    }

    #[test]
    fn sides_show_only_when_two_spent() {
        let now = noon();
        let on = |side: Option<&str>, s: Session| Session {
            side: side.map(str::to_owned),
            ..s
        };
        // Todo en un lado, aunque no sea el de omisión: sin barra.
        let one = [
            on(Some("personal"), spent("kandy", now - HOUR, Some(3.0))),
            on(Some("personal"), spent("notas", now - DAY, Some(1.0))),
        ];
        let refs: Vec<&Session> = one.iter().collect();
        assert!(ledger_of(&es(&refs, Range::Week, now)).sides.is_empty());
        // Dos que gastaron (Codex no cuenta: no da dinero), de más a menos.
        let two = [
            on(Some("personal"), spent("kandy", now - HOUR, Some(1.0))),
            spent("notas", now - DAY, Some(3.0)),
            on(Some("ido"), session(Agent::Codex, now - DAY, 1_000, None)),
        ];
        let refs: Vec<&Session> = two.iter().collect();
        let s = es(&refs, Range::Week, now);
        let l = ledger_of(&s);
        assert_eq!(l.sides_label, "側 · Por lado");
        let said: Vec<(&str, &str, &str, f32)> = l
            .sides
            .iter()
            .map(|s| (s.name.as_str(), s.value.as_str(), s.pct.as_str(), s.ratio))
            .collect();
        // Sin nombres: el de omisión es «Trabajo», como en la app, y los demás, su id.
        assert_eq!(
            said,
            [
                ("Trabajo", "$3.00", "75 %", 0.75),
                ("personal", "$1.00", "25 %", 0.25)
            ]
        );
        assert!(l.sides.iter().all(|s| s.button.is_none()));
        // Con nombres; un id que no está en la lista se muestra tal cual.
        let names = [(Some("personal".to_owned()), "Personal".to_owned())];
        let s = sheet_at(&refs, Range::Week, None, &names, "en", now);
        let said: Vec<&str> = ledger_of(&s)
            .sides
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(said, ["Work", "Personal"]);
        let names = [
            (None, "Casa".to_owned()),
            (Some("otro".to_owned()), "Otro".to_owned()),
        ];
        let s = sheet_at(&refs, Range::Week, None, &names, "es", now);
        let said: Vec<&str> = ledger_of(&s)
            .sides
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(said, ["Casa", "personal"]);
        // Y por la capa: `sides_named` los pone.
        let mut u = Usage::default();
        let _ = u.apply(&ToPlugin::Shortcut {
            name: SHORTCUT.into(),
        });
        u.loaded(two.to_vec());
        let _ = u.apply(&click("rango:semana"));
        u.sides_named(vec![(Some("personal".into()), "Personal".into())]);
        let said: Vec<String> = ledger_of(&sent(&mut u, now))
            .sides
            .iter()
            .map(|s| s.name.clone())
            .collect();
        assert_eq!(said, ["Trabajo", "Personal"]);
    }

    #[test]
    fn the_sheet_speaks_english() {
        let now = noon();
        let mut u = opened("en", now);
        let s = sent(&mut u, now);
        let l = ledger_of(&s);
        assert_eq!(
            (s.label.as_str(), s.title.as_str()),
            ("USAGE", "the last 30 days")
        );
        let chips: Vec<&str> = s.chips.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(chips, ["Today", "Week", "Month"]);
        let labels: Vec<&str> = l.totals.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Spent", "Tokens", "With agent", "Sessions"]);
        assert_eq!(l.axis, "日 · By day");
        assert_eq!(l.projects_label, "陣 · By project");
        assert_eq!(l.rows_label, "録 · Sessions");
        assert_eq!(l.rest.as_ref().unwrap().text, "+2 more");
        assert_eq!(
            cells(&s)[0][..6],
            ["project", "branch", "title", "model", "duration", "tokens"]
        );
        assert_eq!(notes(&s), ["10 sessions · $27.00 · 1 unpriced"]);
        let _ = u.apply(&click("proyecto:kandy"));
        let filtered = sent(&mut u, now);
        let Some(Row::Item { text, note, .. }) = filtered.rows.last() else {
            panic!("sin pie");
        };
        assert_eq!(
            (text.as_str(), note.as_str()),
            ("3 sessions in kandy · $7.50", "clear filter ×")
        );
        // Ninguna clave cruda: una que faltara saldría tal cual, con su prefijo.
        for sheet in [s, filtered] {
            let line = tsuba_plugin::encode(&FromPlugin::Layer {
                id: LAYER.into(),
                anchor: Anchor::Center,
                sheet,
            });
            assert!(!line.contains("consumo-"), "{line}");
        }
        // Mientras lee, también.
        let mut u = Usage::default();
        u.set_lang("en");
        let _ = u.apply(&ToPlugin::Shortcut {
            name: SHORTCUT.into(),
        });
        let reading = sent(&mut u, now);
        assert_eq!(notes(&reading), ["Reading the sessions…"]);
        let empty = sheet_at(&[], Range::Week, None, &[], "en", now);
        assert_eq!(notes(&empty), ["No sessions in this range."]);
    }

    #[test]
    fn the_reading_sheet_is_already_tall() {
        // «Leyendo…» lleva el registro sin datos: la app la dibuja alta y no salta cuando llegan las sesiones.
        let now = noon();
        let all = month_and_today(now);
        let refs: Vec<&Session> = all.iter().collect();
        for range in [Range::Today, Range::Week, Range::Month] {
            for lang in ["es", "en"] {
                let reading = reading_sheet(range, lang);
                assert_eq!(notes(&reading), [t(lang, "consumo-leyendo")]);
                let read = sheet_at(&refs, range, None, &[], lang, now);
                assert_eq!((&reading.label, &reading.title), (&read.label, &read.title));
                let (e, l) = (ledger_of(&reading), ledger_of(&read));
                let labels = |l: &Ledger| {
                    (
                        l.kanji,
                        l.hint.clone(),
                        l.art.clone(),
                        l.axis.clone(),
                        l.projects_label.clone(),
                        l.sides_label.clone(),
                        l.rows_label.clone(),
                    )
                };
                assert_eq!(labels(e), labels(l), "{range:?} {lang}");
                // Sin nada que aún no se sabe.
                assert!(
                    e.totals.is_empty()
                        && e.columns.is_empty()
                        && e.projects.is_empty()
                        && e.rest.is_none()
                        && e.sides.is_empty()
                        && e.dates.is_empty()
                        && e.average.is_empty()
                        && e.selected.is_none(),
                    "{e:?}"
                );
            }
        }
    }

    #[test]
    fn the_ledger_has_only_finite_numbers() {
        // serde_json escribe un f32 no finito como `null`, y un `null` descarta la capa entera.
        let now = noon();
        let codex = [
            Session {
                project: "notas".into(),
                ..session(Agent::Codex, now - HOUR, 4_000, None)
            },
            Session {
                project: "kandy".into(),
                ..session(Agent::Codex, now - 3 * DAY, 2_000, None)
            },
        ];
        let huge = [
            spent("kandy", now - HOUR, Some(f64::MAX)),
            spent("notas", now - HOUR, Some(f64::MAX)),
        ];
        let cases: [Vec<&Session>; 3] = [codex.iter().collect(), Vec::new(), huge.iter().collect()];
        for refs in &cases {
            for range in [Range::Today, Range::Week, Range::Month] {
                let s = es(refs, range, now);
                let l = ledger_of(&s);
                let numbers = l
                    .columns
                    .iter()
                    .flat_map(|c| c.parts.iter().copied().chain([c.height]))
                    .chain(l.projects.iter().chain(&l.sides).map(|p| p.ratio));
                for n in numbers {
                    assert!(n.is_finite(), "{range:?}: {l:?}");
                }
                let m = FromPlugin::Layer {
                    id: LAYER.into(),
                    anchor: Anchor::Center,
                    sheet: s,
                };
                assert_eq!(
                    tsuba_plugin::decode::<FromPlugin>(&tsuba_plugin::encode(&m)),
                    Ok(m),
                    "{range:?}"
                );
            }
        }
    }

    #[test]
    fn the_table_and_the_ledger_count_the_same_sessions() {
        // Un reloj desfasado: una sesión dice empezar a las 15:00 cuando son las 12:00. No entra en nada.
        let now = noon();
        let all = [
            spent("kandy", now - HOUR, Some(1.25)),
            spent("notas", now - 2 * HOUR, Some(0.50)),
            Session {
                project: "notas".into(),
                ..session(Agent::Codex, now - 3 * HOUR, 2_000, None)
            },
            spent("kandy", now + 3 * HOUR, Some(9.0)),
        ];
        let refs: Vec<&Session> = all.iter().collect();
        for range in [Range::Today, Range::Week, Range::Month] {
            let s = es(&refs, range, now);
            let l = ledger_of(&s);
            assert_eq!(l.totals[3].value, "3", "{range:?}");
            assert_eq!(cells(&s).len() - 1, 3, "{range:?}");
            assert_eq!(notes(&s), ["3 sesiones · $1.75 · 1 sin costo"], "{range:?}");
            assert_eq!(l.totals[0].value, money(dollars(&s)), "{range:?}");
            // Filtrada, también: el pie cuenta lo mismo que la tabla.
            let s = sheet_at(&refs, range, Some("kandy"), &[], "es", now);
            assert_eq!(cells(&s).len() - 1, 1, "{range:?}");
            let Some(Row::Item { text, .. }) = s.rows.last() else {
                panic!("sin pie: {s:?}");
            };
            assert_eq!(text, "1 sesión de kandy · $1.25", "{range:?}");
        }
    }
}
