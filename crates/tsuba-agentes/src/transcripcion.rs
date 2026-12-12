//! La transcripción de Claude Code: `~/.claude/projects/<carpeta>/<sesión>.jsonl`, una línea JSON por mensaje. Su ruta
//! llega en la captura de la línea de estado (`Capture.transcript`). De ella sale lo que muestra el panel del agente
//! (panel.rs): cada turno y sus pasos.
//!
//! **Qué se lee** (investigacion-mercado.md, C.1; solo esas claves):
//! - de cada línea, `type` y `timestamp`;
//! - de tu mensaje (`type: "user"`), solo su texto: `message.content` cuando es texto, o sus bloques `text`;
//! - del asistente, solo los bloques `tool_use` (`id`, `name` y de `input` solo `file_path`, `command` y
//!   `description`): ni su texto ni el resto de las entradas (`old_string`, `content`…);
//! - de cada resultado, el bloque `tool_result` (`tool_use_id`, `is_error` y, de `content`, la primera línea y las
//!   últimas) y de `toolUseResult`: `file.{filePath, startLine, numLines}` (Read), `structuredPatch` y `type` (Edit y
//!   Write), `stdout`, `stderr` y `bashEditDiff` (Bash).
//!
//! El código de salida de un Bash es el «Exit code N» con que empieza el `content` de un resultado `is_error`; la
//! duración de un paso, `timestamp(tool_result) − timestamp(tool_use)` (incluye la espera del permiso).
//!
//! **Cómo se lee.** Solo lo nuevo, desde donde quedó la vez anterior (como `codex::read_tail`). Una última línea sin su
//! `\n` está a medias y espera. Una línea de más de `MAX_LINE` (un Read o un Bash enorme) se salta sin guardarla
//! entera; de su principio se saca su `tool_use_id` para dar el paso por terminado. Un transcript de más de
//! `START_TAIL` se empieza a leer cerca del final. En memoria quedan los últimos `KEEP_TURNS` turnos y `KEEP_STEPS`
//! pasos, con sus textos cortados y su detalle acotado: nada más del contenido de los mensajes.

use std::collections::VecDeque;
use std::fmt;
use std::fs::File;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde::de::value::MapAccessDeserializer;
use serde::de::{DeserializeOwned, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

/// Una línea más larga se salta sin guardarse entera.
pub const MAX_LINE: usize = 8 << 20;
/// Un transcript más grande se empieza a leer a esta distancia del final: el panel muestra lo último.
const START_TAIL: u64 = 16 << 20;
/// Lo que se guarda del principio de una línea saltada, para buscar su `tool_use_id`.
const HEAD: usize = 64 << 10;
/// De a cuánto se lee.
const CHUNK: usize = 64 << 10;
/// Los turnos y los pasos que se guardan en memoria; los más viejos se olvidan.
pub const KEEP_TURNS: usize = 100;
pub const KEEP_STEPS: usize = 300;
/// Lo más largo de un texto (en caracteres): tu turno, lo que hace un paso, su nota y cada línea de su detalle. Es el
/// tope de la app (sheet_spec.rs, `MAX_CHARS`).
pub const MAX_TEXT: usize = 300;
/// Las líneas de un diff: las que dibuja la app (`MAX_DIFF`), contando la que dice cuántas faltan.
pub const MAX_DIFF: usize = 60;
/// Las últimas líneas de la salida de un Bash.
pub const TAIL_LINES: usize = 8;
/// Los archivos de un Bash (`bashEditDiff`).
const MAX_FILES: usize = 12;
/// Lo más que se guarda de un texto al leerlo, antes de cortarlo para mostrarlo.
const KEEP_BYTES: usize = 4 << 10;

/// Un turno: tu mensaje y los pasos que siguieron. `you` puede ir vacío: un turno de Codex, o el que empezó antes de
/// donde se empezó a leer.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub you: String,
    pub at: SystemTime,
    pub steps: Vec<Step>,
    /// Del principio del turno a lo último que se escribió en él.
    pub duration: Option<Duration>,
}

/// Un paso: una herramienta que usó el agente. `id` es el del `tool_use`, que no se repite: los botones del panel lo
/// usan. `what` y `note` ya van listos para mostrarse, en una línea.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub id: String,
    pub tool: String,
    pub what: String,
    pub file: Option<PathBuf>,
    /// La línea donde abrir su vista previa: el inicio de lo leído o del primer cambio.
    pub line: Option<u32>,
    pub note: String,
    pub at: SystemTime,
    pub secs: f32,
    /// Ya llegó su resultado.
    pub done: bool,
    pub error: bool,
    pub detail: Detail,
}

/// Lo que se abre al marcar un paso.
#[derive(Clone, Debug, PartialEq)]
pub enum Detail {
    Read {
        start: u32,
        lines: u32,
    },
    /// Edit y Write: cada línea con su marca, `'+'`, `'-'` o `' '`. Un Write de un archivo nuevo puede no traer
    /// ninguna.
    Edit {
        hunks: Vec<(char, String)>,
    },
    Bash {
        exit: Option<i32>,
        tail: Vec<String>,
        files: Vec<PathBuf>,
    },
    Other,
}

/// Una transcripción que se lee poco a poco.
pub struct Transcript {
    path: PathBuf,
    /// Hasta dónde se leyó; `None` antes de la primera lectura.
    offset: Option<u64>,
    skip: Skip,
    turns: Vec<Turn>,
    /// La última hora que se leyó: la de una línea que no trae la suya.
    last: SystemTime,
}

/// Una línea que se está saltando.
enum Skip {
    No,
    /// El pedazo de línea donde empezó la lectura cerca del final.
    Start,
    /// Una línea demasiado larga, con su principio.
    Long(Vec<u8>),
}

impl Transcript {
    pub fn new(path: PathBuf) -> Transcript {
        Transcript {
            path,
            offset: None,
            skip: Skip::No,
            turns: Vec::new(),
            last: SystemTime::UNIX_EPOCH,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Lee lo que se escribió desde la vez anterior. Devuelve si cambió algo; la primera lectura siempre cuenta, aunque
    /// no haya nada. Un archivo más corto que lo leído es otro: se lee desde el principio.
    pub fn read_more(&mut self) -> bool {
        let first = self.offset.is_none();
        let Ok(mut file) = File::open(&self.path) else {
            self.offset.get_or_insert(0);
            return first;
        };
        let len = file.metadata().map_or(0, |m| m.len());
        let mut changed = first;
        let mut pos = match self.offset {
            None if len > START_TAIL => {
                self.skip = Skip::Start;
                len - START_TAIL
            }
            None => 0,
            Some(at) if len < at => {
                self.turns.clear();
                self.skip = Skip::No;
                changed = true;
                0
            }
            Some(at) => at,
        };
        self.offset = Some(pos);
        if file.seek(SeekFrom::Start(pos)).is_err() {
            return changed;
        }
        let mut reader = BufReader::with_capacity(CHUNK, file);
        let mut line = Vec::new();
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
            match &mut self.skip {
                Skip::No if line.len() + piece.len() > MAX_LINE => {
                    let mut head = std::mem::take(&mut line);
                    head.truncate(HEAD);
                    let room = HEAD.saturating_sub(head.len()).min(piece.len());
                    head.extend_from_slice(&piece[..room]);
                    self.skip = Skip::Long(head);
                }
                Skip::No => line.extend_from_slice(piece),
                Skip::Start => {}
                Skip::Long(head) => {
                    let room = HEAD.saturating_sub(head.len()).min(piece.len());
                    head.extend_from_slice(&piece[..room]);
                }
            }
            reader.consume(used);
            pos += used as u64;
            if ends {
                match std::mem::replace(&mut self.skip, Skip::No) {
                    Skip::No => {
                        changed |= self.line(&line);
                        line.clear();
                    }
                    Skip::Start => {}
                    Skip::Long(head) => changed |= self.skipped(&head),
                }
                self.offset = Some(pos);
            } else if !matches!(self.skip, Skip::No) {
                // Lo saltado no se vuelve a leer; una línea normal a medias sí, desde su principio.
                self.offset = Some(pos);
            }
        }
        if changed {
            self.prune();
        }
        changed
    }

    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    /// Una línea entera. Devuelve si cambió algo.
    fn line(&mut self, bytes: &[u8]) -> bool {
        let Ok(head) = serde_json::from_slice::<Head>(bytes) else {
            return false;
        };
        let at = parse_time(&head.timestamp.0);
        if let Some(at) = at {
            self.last = at;
        }
        match head.kind.0.as_str() {
            "user" => serde_json::from_slice::<UserLine>(bytes).is_ok_and(|u| self.user(u, at)),
            "assistant" => {
                serde_json::from_slice::<AssistantLine>(bytes).is_ok_and(|a| self.assistant(a, at))
            }
            _ => false,
        }
    }

    /// Tu mensaje, o los resultados de las herramientas (que llegan como mensajes tuyos).
    fn user(&mut self, u: UserLine, at: Option<SystemTime>) -> bool {
        let Some(message) = u.message.0 else {
            return false;
        };
        let UserContent { text, blocks } = message.content;
        let results: Vec<UserBlock> = blocks
            .iter()
            .filter(|b| b.kind.0 == "tool_result")
            .cloned()
            .collect();
        if !results.is_empty() {
            // `toolUseResult` es de la línea: solo se sabe de qué resultado es si hay uno.
            let mut rich = if results.len() == 1 { u.result.0 } else { None };
            let mut changed = false;
            for r in results {
                changed |= self.result(&r.tool_use_id.0, &r.content, r.is_error.0, at, rich.take());
            }
            return self.touch(at) | changed;
        }
        let you = text.unwrap_or_else(|| {
            blocks
                .iter()
                .filter(|b| b.kind.0 == "text")
                .map(|b| b.text.0.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        });
        self.turns.push(Turn {
            you: one_line(&you, MAX_TEXT),
            at: at.unwrap_or(self.last),
            steps: Vec::new(),
            duration: None,
        });
        true
    }

    /// Los `tool_use` del asistente: un paso cada uno.
    fn assistant(&mut self, a: AssistantLine, at: Option<SystemTime>) -> bool {
        let Some(message) = a.message.0 else {
            return false;
        };
        let at_or_last = at.unwrap_or(self.last);
        let mut changed = false;
        for block in message.content.0.into_iter().filter_map(|b| b.0) {
            if block.kind.0 != "tool_use" || block.id.0.is_empty() {
                continue;
            }
            let step = Step::new(block, at_or_last);
            if self.turns.is_empty() {
                // Empezó antes de donde se empezó a leer.
                self.turns.push(Turn {
                    you: String::new(),
                    at: at_or_last,
                    steps: Vec::new(),
                    duration: None,
                });
            }
            if let Some(turn) = self.turns.last_mut() {
                turn.steps.push(step);
                changed = true;
            }
        }
        self.touch(at) | changed
    }

    /// El resultado del paso `id`. Devuelve si había un paso que lo esperaba.
    fn result(
        &mut self,
        id: &str,
        content: &Lines,
        error: bool,
        at: Option<SystemTime>,
        rich: Option<ToolResult>,
    ) -> bool {
        let Some(step) = self.pending(id) else {
            return false;
        };
        step.done = true;
        step.error = error;
        if let Some(at) = at {
            step.secs = at.duration_since(step.at).map_or(0.0, |d| d.as_secs_f32());
        }
        let has_rich = rich.is_some();
        let rich = rich.unwrap_or_default();
        match step.tool.as_str() {
            "Read" => {
                if let Some(file) = rich.file.0 {
                    let start = whole(file.start).unwrap_or(1).max(1);
                    let lines = whole(file.lines).unwrap_or(0);
                    step.detail = Detail::Read { start, lines };
                    step.line = Some(start);
                    if lines > 0 {
                        step.note = format!("líneas {start}–{}", start.saturating_add(lines - 1));
                    }
                    if step.file.is_none() && !file.path.0.is_empty() {
                        step.file = Some(PathBuf::from(&file.path.0));
                    }
                }
            }
            "Edit" | "Write" => {
                let (hunks, added, removed, first) = patch(&rich.patch);
                let created = step.tool == "Write" && rich.kind.0 == "create";
                if created {
                    step.what = "Crear".into();
                }
                step.note = match (added + removed, created) {
                    (0, true) => "nuevo".into(),
                    (0, false) => String::new(),
                    _ => format!("+{added} −{removed}"),
                };
                step.line = first;
                step.detail = Detail::Edit { hunks };
            }
            "Bash" => {
                let exit = error
                    .then(|| content.first.as_deref().and_then(exit_code))
                    .flatten();
                let mut tail: Vec<String> = rich
                    .stdout
                    .tail
                    .iter()
                    .chain(rich.stderr.tail.iter())
                    .cloned()
                    .collect();
                if tail.is_empty() && (!has_rich || error) {
                    // Un fallo trae su salida en el `content`, después de «Exit code N».
                    tail = content.tail.iter().cloned().collect();
                    if exit.is_some() && tail.first() == content.first.as_ref() {
                        tail.remove(0);
                    }
                }
                if tail.len() > TAIL_LINES {
                    tail.drain(..tail.len() - TAIL_LINES);
                }
                let files = bash_files(rich.edits.0.unwrap_or_default());
                let last = tail.iter().rev().find(|l| !l.trim().is_empty()).cloned();
                let code = exit.map(|n| format!("código {n}"));
                step.note = match (code, last) {
                    (Some(code), Some(last)) => cut(format!("{code} · {last}"), MAX_TEXT),
                    (Some(code), None) => code,
                    (None, Some(last)) => last,
                    (None, None) => std::mem::take(&mut step.note),
                };
                step.detail = Detail::Bash { exit, tail, files };
            }
            _ => {}
        }
        if error
            && step.tool != "Bash"
            && let Some(first) = &content.first
        {
            step.note = one_line(first, MAX_TEXT);
        }
        true
    }

    /// Una línea demasiado larga, por su principio: si es el resultado de un paso, el paso terminó.
    fn skipped(&mut self, head: &[u8]) -> bool {
        let Some(id) = tool_use_id(head) else {
            return false;
        };
        let Some(step) = self.pending(&id) else {
            return false;
        };
        step.done = true;
        step.note = "el resultado es demasiado grande para leerlo".into();
        true
    }

    /// El paso `id` que espera su resultado, buscado desde el final.
    fn pending(&mut self, id: &str) -> Option<&mut Step> {
        if id.is_empty() {
            return None;
        }
        self.turns
            .iter_mut()
            .rev()
            .flat_map(|t| t.steps.iter_mut().rev())
            .find(|s| s.id == id && !s.done)
    }

    /// El turno en curso dura hasta `at`. Devuelve si cambió.
    fn touch(&mut self, at: Option<SystemTime>) -> bool {
        let (Some(at), Some(turn)) = (at, self.turns.last_mut()) else {
            return false;
        };
        let Ok(d) = at.duration_since(turn.at) else {
            return false;
        };
        let changed = turn.duration != Some(d);
        turn.duration = Some(d);
        changed
    }

    /// Olvida los turnos y pasos más viejos que no caben.
    fn prune(&mut self) {
        let mut steps: usize = self.turns.iter().map(|t| t.steps.len()).sum();
        let mut drop = 0;
        while self.turns.len() - drop > 1
            && (self.turns.len() - drop > KEEP_TURNS || steps > KEEP_STEPS)
        {
            steps -= self.turns[drop].steps.len();
            drop += 1;
        }
        self.turns.drain(..drop);
        if let Some(last) = self.turns.last_mut()
            && last.steps.len() > KEEP_STEPS
        {
            last.steps.drain(..last.steps.len() - KEEP_STEPS);
        }
    }
}

impl Step {
    fn new(block: AssistantBlock, at: SystemTime) -> Step {
        let input = block.input.0.unwrap_or_default();
        let tool = one_line(&block.name.0, 64);
        let file = (!input.file_path.0.is_empty()).then(|| PathBuf::from(&input.file_path.0));
        let description = one_line(&input.description.0, MAX_TEXT);
        let (what, note) = match tool.as_str() {
            "Read" => ("Leer".to_owned(), String::new()),
            "Edit" => ("Editar".to_owned(), String::new()),
            "Write" => ("Escribir".to_owned(), String::new()),
            "Bash" if !input.command.0.is_empty() => {
                (one_line(&input.command.0, MAX_TEXT), description)
            }
            _ => (tool.clone(), description),
        };
        Step {
            id: block.id.0,
            tool,
            what,
            file,
            line: None,
            note,
            at,
            secs: 0.0,
            done: false,
            error: false,
            detail: Detail::Other,
        }
    }
}

/// Las líneas de `structuredPatch`, cuántas se agregaron y quitaron y dónde empieza el primer cambio. Con varios
/// trozos, cada uno empieza con «⋯ línea N». Más de `MAX_DIFF` se cortan con una línea que dice cuántas faltan.
fn patch(patch: &Many<Obj<Hunk>>) -> (Vec<(char, String)>, usize, usize, Option<u32>) {
    let hunks: Vec<&Hunk> = patch.0.iter().filter_map(|h| h.0.as_ref()).collect();
    let first = hunks.first().and_then(|h| whole(h.new_start));
    let (mut out, mut total, mut added, mut removed) = (Vec::new(), 0, 0, 0);
    for h in &hunks {
        if hunks.len() > 1 {
            total += 1;
            if out.len() < MAX_DIFF {
                let at = whole(h.new_start).unwrap_or(0);
                out.push((' ', format!("⋯ línea {at}")));
            }
        }
        for l in &h.lines.0 {
            let mut chars = l.0.chars();
            let (mark, text) = match chars.next() {
                Some(c @ ('+' | '-' | ' ')) => (c, chars.as_str()),
                _ => (' ', l.0.as_str()),
            };
            match mark {
                '+' => added += 1,
                '-' => removed += 1,
                _ => {}
            }
            total += 1;
            if out.len() < MAX_DIFF {
                out.push((mark, plain(text, MAX_TEXT)));
            }
        }
    }
    if total > MAX_DIFF {
        let more = total - (MAX_DIFF - 1);
        out.truncate(MAX_DIFF - 1);
        out.push((' ', format!("… {more} líneas más")));
    }
    (out, added, removed, first)
}

/// Los archivos que tocó un Bash, sin repetir: los que cambió, creó y borró, y los de `files` que son rutas.
fn bash_files(d: EditDiff) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for f in [d.changed, d.created, d.deleted, d.files]
        .into_iter()
        .flat_map(|m| m.0)
    {
        let f = PathBuf::from(f.0);
        if !f.as_os_str().is_empty() && !out.contains(&f) && out.len() < MAX_FILES {
            out.push(f);
        }
    }
    out
}

/// «Exit code 1» → 1.
fn exit_code(line: &str) -> Option<i32> {
    line.strip_prefix("Exit code ")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// El `tool_use_id` del principio de una línea JSON compacta: `"tool_use_id":"…"`.
fn tool_use_id(head: &[u8]) -> Option<String> {
    const KEY: &[u8] = b"\"tool_use_id\"";
    let at = head.windows(KEY.len()).position(|w| w == KEY)? + KEY.len();
    let rest = &head[at..];
    let rest = rest
        .trim_ascii_start()
        .strip_prefix(b":")?
        .trim_ascii_start();
    let rest = rest.strip_prefix(b"\"")?;
    let end = rest.iter().position(|&b| b == b'"')?;
    let id = std::str::from_utf8(&rest[..end]).ok()?;
    (!id.is_empty() && id.len() <= 256).then(|| id.to_owned())
}

/// Un número entero no negativo, acotado a `u32`.
fn whole(n: Num) -> Option<u32> {
    n.0.filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v.min(f64::from(u32::MAX)) as u32)
}

/// El texto en una línea: los espacios y saltos se juntan en uno, sin caracteres de control, y cortado a `max`
/// caracteres con «…».
pub fn one_line(s: &str, max: usize) -> String {
    let joined: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    cut(joined, max)
}

/// Una línea de un diff o de una salida: el tabulador vale cuatro espacios, sin otros caracteres de control, cortada a
/// `max` caracteres.
fn plain(s: &str, max: usize) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\t' => out.push_str("    "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    cut(out, max)
}

/// `s` con a lo más `max` caracteres; si sobra, el último es «…».
pub fn cut(s: String, max: usize) -> String {
    if s.chars().count() <= max {
        return s;
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Lo primero de `s`, en un límite de carácter.
fn clip(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Una hora RFC 3339, como la de `timestamp`: «2026-12-10T17:50:00.250Z» o con «+01:00».
pub fn parse_time(s: &str) -> Option<SystemTime> {
    let b = s.as_bytes();
    if b.len() < 20
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b't' | b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |from: usize, to: usize| -> Option<i64> {
        let t = s.get(from..to)?;
        if t.bytes().all(|c| c.is_ascii_digit()) {
            t.parse().ok()
        } else {
            None
        }
    };
    let (year, month, day) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (hour, min, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let mut rest = &s[19..];
    let mut nanos = 0u32;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        for (i, c) in frac.bytes().take(digits.min(9)).enumerate() {
            nanos += u32::from(c - b'0') * 10u32.pow(8 - i as u32);
        }
        rest = &frac[digits..];
    }
    let offset = match rest.as_bytes() {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let digit = |c: &u8| c.is_ascii_digit().then(|| i64::from(c - b'0'));
            let minutes = (digit(h1)? * 10 + digit(h2)?) * 60 + digit(m1)? * 10 + digit(m2)?;
            if *sign == b'-' {
                -minutes * 60
            } else {
                minutes * 60
            }
        }
        _ => return None,
    };
    let secs = days_from_civil(year, month, day) * 86_400 + hour * 3600 + min * 60 + sec - offset;
    let secs = u64::try_from(secs).ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
}

/// Los días desde 1970-01-01 de una fecha del calendario gregoriano (el algoritmo `days_from_civil` de Howard
/// Hinnant).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

// La forma de las líneas. Solo se nombran las claves que se usan; las demás se saltan sin guardarse. Cada valor acepta
// cualquier tipo JSON: uno que no es el esperado queda vacío en vez de tirar la línea entera.

#[derive(Default, Deserialize)]
#[serde(default)]
struct Head {
    #[serde(rename = "type")]
    kind: Clip,
    timestamp: Clip,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UserLine {
    message: Obj<UserMessage>,
    #[serde(rename = "toolUseResult")]
    result: Obj<ToolResult>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct UserMessage {
    content: UserContent,
}

/// `message.content` de un mensaje tuyo: texto, o bloques.
#[derive(Default)]
struct UserContent {
    text: Option<String>,
    blocks: Vec<UserBlock>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct UserBlock {
    #[serde(rename = "type")]
    kind: Clip,
    text: Clip,
    tool_use_id: Clip,
    content: Lines,
    is_error: Flag,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AssistantLine {
    message: Obj<AssistantMessage>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AssistantMessage {
    content: Many<Obj<AssistantBlock>>,
}

/// Un bloque del asistente. Solo se nombran las claves de `tool_use`: el texto de los demás bloques se salta.
#[derive(Default, Deserialize)]
#[serde(default)]
struct AssistantBlock {
    #[serde(rename = "type")]
    kind: Clip,
    id: Clip,
    name: Clip,
    input: Obj<Input>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Input {
    file_path: Clip,
    command: Clip,
    description: Clip,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ToolResult {
    #[serde(rename = "type")]
    kind: Clip,
    file: Obj<FileRead>,
    #[serde(rename = "structuredPatch")]
    patch: Many<Obj<Hunk>>,
    stdout: Lines,
    stderr: Lines,
    #[serde(rename = "bashEditDiff")]
    edits: Obj<EditDiff>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct FileRead {
    #[serde(rename = "filePath")]
    path: Clip,
    #[serde(rename = "startLine")]
    start: Num,
    #[serde(rename = "numLines")]
    lines: Num,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Hunk {
    #[serde(rename = "newStart")]
    new_start: Num,
    lines: Many<Clip>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EditDiff {
    #[serde(rename = "changedFiles")]
    changed: Many<Clip>,
    #[serde(rename = "createdFiles")]
    created: Many<Clip>,
    #[serde(rename = "deletedFiles")]
    deleted: Many<Clip>,
    files: Many<Clip>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct TextBlock {
    text: Lines,
}

/// Un valor JSON de cualquier tipo, leído según lo que se espera de él; lo demás deja el valor vacío.
trait Shape: Default {
    fn text(_: &str) -> Self {
        Self::default()
    }
    fn number(_: f64) -> Self {
        Self::default()
    }
    fn flag(_: bool) -> Self {
        Self::default()
    }
    fn list<'de, A: SeqAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        while a.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Self::default())
    }
    fn map<'de, A: MapAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Self::default())
    }
}

struct Shaped<T>(PhantomData<T>);

impl<'de, T: Shape> Visitor<'de> for Shaped<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("cualquier valor JSON")
    }
    fn visit_bool<E>(self, v: bool) -> Result<T, E> {
        Ok(T::flag(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<T, E> {
        Ok(T::number(v as f64))
    }
    fn visit_u64<E>(self, v: u64) -> Result<T, E> {
        Ok(T::number(v as f64))
    }
    fn visit_f64<E>(self, v: f64) -> Result<T, E> {
        Ok(T::number(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<T, E> {
        Ok(T::text(v))
    }
    fn visit_unit<E>(self) -> Result<T, E> {
        Ok(T::default())
    }
    fn visit_none<E>(self) -> Result<T, E> {
        Ok(T::default())
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<T, D::Error> {
        d.deserialize_any(self)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, a: A) -> Result<T, A::Error> {
        T::list(a)
    }
    fn visit_map<A: MapAccess<'de>>(self, a: A) -> Result<T, A::Error> {
        T::map(a)
    }
}

macro_rules! shaped {
    ($($t:ty),*) => {$(
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                d.deserialize_any(Shaped::<$t>(PhantomData))
            }
        }
    )*};
}

shaped!(Clip, Num, Flag, Lines, UserContent);

/// Un texto, guardado hasta `KEEP_BYTES`.
#[derive(Clone, Default)]
pub(crate) struct Clip(pub(crate) String);

impl Shape for Clip {
    fn text(s: &str) -> Self {
        Clip(clip(s, KEEP_BYTES).to_owned())
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Num(pub(crate) Option<f64>);

impl Shape for Num {
    fn number(n: f64) -> Self {
        Num(Some(n))
    }
}

#[derive(Clone, Copy, Default)]
struct Flag(bool);

impl Shape for Flag {
    fn flag(b: bool) -> Self {
        Flag(b)
    }
}

/// De un texto largo (una salida), solo la primera línea y las últimas `TAIL_LINES`, cortadas. Un arreglo de bloques
/// `{type: "text", text}` cuenta como su texto seguido.
#[derive(Clone, Default)]
struct Lines {
    first: Option<String>,
    tail: VecDeque<String>,
}

impl Lines {
    fn push(&mut self, s: &str) {
        for line in s.trim_end().lines() {
            let line = plain(clip(line, KEEP_BYTES), MAX_TEXT);
            if self.first.is_none() {
                self.first = Some(line.clone());
            }
            self.tail.push_back(line);
            if self.tail.len() > TAIL_LINES {
                self.tail.pop_front();
            }
        }
    }
}

impl Shape for Lines {
    fn text(s: &str) -> Self {
        let mut l = Lines::default();
        l.push(s);
        l
    }
    fn list<'de, A: SeqAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        let mut l = Lines::default();
        while let Some(block) = a.next_element::<Obj<TextBlock>>()? {
            let Some(block) = block.0 else { continue };
            if l.first.is_none() {
                l.first = block.text.first;
            }
            l.tail.extend(block.text.tail);
            while l.tail.len() > TAIL_LINES {
                l.tail.pop_front();
            }
        }
        Ok(l)
    }
}

impl Shape for UserContent {
    fn text(s: &str) -> Self {
        UserContent {
            text: Some(clip(s, KEEP_BYTES).to_owned()),
            blocks: Vec::new(),
        }
    }
    fn list<'de, A: SeqAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        let mut blocks = Vec::new();
        while let Some(block) = a.next_element::<Obj<UserBlock>>()? {
            blocks.extend(block.0);
        }
        Ok(UserContent { text: None, blocks })
    }
}

/// Un arreglo; cualquier otro valor es uno vacío.
struct Many<T>(Vec<T>);

impl<T> Default for Many<T> {
    fn default() -> Self {
        Many(Vec::new())
    }
}

impl<T: DeserializeOwned> Shape for Many<T> {
    fn list<'de, A: SeqAccess<'de>>(mut a: A) -> Result<Self, A::Error> {
        let mut out = Vec::new();
        while let Some(x) = a.next_element::<T>()? {
            out.push(x);
        }
        Ok(Many(out))
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Many<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Shaped::<Self>(PhantomData))
    }
}

/// Un objeto; cualquier otro valor es `None`.
pub(crate) struct Obj<T>(pub(crate) Option<T>);

impl<T> Default for Obj<T> {
    fn default() -> Self {
        Obj(None)
    }
}

impl<T: DeserializeOwned> Shape for Obj<T> {
    fn map<'de, A: MapAccess<'de>>(a: A) -> Result<Self, A::Error> {
        T::deserialize(MapAccessDeserializer::new(a)).map(|t| Obj(Some(t)))
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Obj<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(Shaped::<Self>(PhantomData))
    }
}

#[cfg(test)]
pub mod tests {
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    use super::*;

    /// Una carpeta propia y vacía: las pruebas corren en paralelo. Nunca `~/.claude`.
    pub fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tsuba-agentes-transcripcion-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn ts(secs: u32) -> String {
        format!("2026-12-10T17:{:02}:{:02}.250Z", 50 + secs / 60, secs % 60)
    }

    pub fn time(secs: u32) -> SystemTime {
        // 2026-12-10T17:50:00Z
        SystemTime::UNIX_EPOCH
            + Duration::from_millis(1_796_925_000_000 + u64::from(secs) * 1000 + 250)
    }

    /// Las claves imitan las de un transcript real (investigacion-mercado.md, C.1).
    pub fn you(secs: u32, text: &str) -> String {
        format!(
            r#"{{"parentUuid":null,"isSidechain":false,"type":"user","message":{{"role":"user","content":"{text}"}},"uuid":"u{secs}","timestamp":"{}"}}"#,
            ts(secs)
        )
    }

    pub fn tool_use(secs: u32, id: &str, name: &str, input: &str) -> String {
        format!(
            r#"{{"type":"assistant","message":{{"model":"claude-opus-5-5","role":"assistant","content":[{{"type":"text","text":"Voy a mirar el archivo SECRETO"}},{{"type":"tool_use","id":"{id}","name":"{name}","input":{input}}}],"usage":{{"input_tokens":3,"output_tokens":9}}}},"uuid":"a{secs}","timestamp":"{}"}}"#,
            ts(secs)
        )
    }

    pub fn tool_result(secs: u32, id: &str, content: &str, error: bool, result: &str) -> String {
        format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"tool_use_id":"{id}","type":"tool_result","content":{content},"is_error":{error}}}]}},"uuid":"r{secs}","timestamp":"{}","toolUseResult":{result},"sourceToolAssistantUUID":"a"}}"#,
            ts(secs)
        )
    }

    /// Un turno con Read (2 s), Edit (6 s) y un Bash que falla (12 s).
    pub fn three_steps() -> Vec<String> {
        vec![
            you(0, "la × no tiene espacio"),
            tool_use(
                1,
                "toolu_read",
                "Read",
                r#"{"file_path":"/r/src/tabs.rs","offset":10,"limit":30}"#,
            ),
            tool_result(
                3,
                "toolu_read",
                r#""    10\tfn fit_label() {}""#,
                false,
                r#"{"type":"text","file":{"filePath":"/r/src/tabs.rs","content":"fn fit_label() {} CONTENIDO","numLines":30,"startLine":10,"totalLines":200}}"#,
            ),
            tool_use(
                4,
                "toolu_edit",
                "Edit",
                r#"{"file_path":"/r/src/tabs.rs","old_string":"VIEJO_SECRETO","new_string":"NUEVO_SECRETO","replace_all":false}"#,
            ),
            tool_result(
                10,
                "toolu_edit",
                r#""The file has been updated""#,
                false,
                r#"{"filePath":"/r/src/tabs.rs","oldString":"VIEJO_SECRETO","newString":"NUEVO_SECRETO","originalFile":"ORIGINAL_SECRETO","structuredPatch":[{"oldStart":12,"oldLines":3,"newStart":12,"newLines":3,"lines":[" fn fit_label() {","-    let a = 1;","+    let a = 2;"," }"]}],"userModified":false,"replaceAll":false}"#,
            ),
            tool_use(
                11,
                "toolu_bash",
                "Bash",
                r#"{"command":"cargo clippy --workspace","description":"Revisa los avisos","timeout":120000}"#,
            ),
            tool_result(
                23,
                "toolu_bash",
                r#""Exit code 1\nwarning: unused variable\nerror: aborting""#,
                true,
                r#""Error: Exit code 1\nwarning: unused variable\nerror: aborting""#,
            ),
        ]
    }

    pub fn write(path: &Path, lines: &[String]) {
        fs::write(path, lines.join("\n") + "\n").unwrap();
    }

    fn append(path: &Path, text: &str) {
        OpenOptions::new()
            .append(true)
            .open(path)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    #[test]
    fn turns_and_steps_from_the_transcript() {
        let dir = scratch("turns");
        let path = dir.join("s.jsonl");
        write(&path, &three_steps());
        let mut t = Transcript::new(path);
        assert!(t.read_more());
        let [turn] = t.turns() else {
            panic!("{:?}", t.turns());
        };
        assert_eq!(turn.you, "la × no tiene espacio");
        assert_eq!(turn.at, time(0));
        assert_eq!(turn.duration, Some(Duration::from_secs(23)));
        let [read, edit, bash] = &turn.steps[..] else {
            panic!("{:?}", turn.steps);
        };

        assert_eq!(
            (read.tool.as_str(), read.id.as_str()),
            ("Read", "toolu_read")
        );
        assert_eq!(read.file.as_deref(), Some(Path::new("/r/src/tabs.rs")));
        assert_eq!(
            read.detail,
            Detail::Read {
                start: 10,
                lines: 30
            }
        );
        assert_eq!(read.line, Some(10));
        assert_eq!(
            (read.at, read.secs, read.done, read.error),
            (time(1), 2.0, true, false)
        );

        assert_eq!(edit.tool, "Edit");
        assert_eq!(
            edit.detail,
            Detail::Edit {
                hunks: vec![
                    (' ', "fn fit_label() {".into()),
                    ('-', "    let a = 1;".into()),
                    ('+', "    let a = 2;".into()),
                    (' ', "}".into()),
                ]
            }
        );
        assert_eq!(edit.note, "+1 −1");
        assert_eq!(edit.line, Some(12));
        assert_eq!(edit.secs, 6.0);

        assert_eq!(bash.tool, "Bash");
        assert_eq!(bash.what, "cargo clippy --workspace");
        assert!(bash.error && bash.done);
        assert_eq!(bash.secs, 12.0);
        assert_eq!(
            bash.detail,
            Detail::Bash {
                exit: Some(1),
                tail: vec!["warning: unused variable".into(), "error: aborting".into()],
                files: Vec::new(),
            }
        );

        // Privacidad: ni el texto del asistente ni las entradas de las herramientas (más allá de file_path, command y
        // description) ni el contenido de los archivos.
        let all = format!("{:?}", t.turns());
        for secret in ["SECRETO", "CONTENIDO"] {
            assert!(!all.contains(secret), "{secret} en {all}");
        }
    }

    #[test]
    fn bash_output_write_and_other_tools() {
        let dir = scratch("bash");
        let path = dir.join("s.jsonl");
        let out: Vec<String> = (1..=12).map(|i| format!("línea {i}")).collect();
        let stdout = out.join("\\n");
        write(
            &path,
            &[
                you(0, "corre las pruebas"),
                tool_use(
                    1,
                    "toolu_b",
                    "Bash",
                    r#"{"command":"cargo test\n  -p tsuba","description":"Corre las pruebas"}"#,
                ),
                tool_result(
                    42,
                    "toolu_b",
                    r#""ok""#,
                    false,
                    &format!(
                        r#"{{"stdout":"{stdout}\n","stderr":"aviso","interrupted":false,"isImage":false,"bashEditDiff":{{"changedFiles":["/r/a.rs"],"createdFiles":["b.rs"],"deletedFiles":[],"files":[{{"x":1}},"/r/a.rs"]}}}}"#
                    ),
                ),
                tool_use(
                    43,
                    "toolu_w",
                    "Write",
                    r#"{"file_path":"/r/nuevo.rs","content":"CONTENIDO_NUEVO"}"#,
                ),
                tool_result(
                    44,
                    "toolu_w",
                    r#""File created""#,
                    false,
                    r#"{"type":"create","filePath":"/r/nuevo.rs","content":"CONTENIDO_NUEVO","structuredPatch":[],"originalFile":null}"#,
                ),
                tool_use(
                    45,
                    "toolu_g",
                    "Grep",
                    r#"{"pattern":"PATRON_SECRETO","path":"/r","description":"Busca"}"#,
                ),
                tool_result(
                    46,
                    "toolu_g",
                    r#"[{"type":"text","text":"No such file"}]"#,
                    true,
                    r#""Error""#,
                ),
                // Sin resultado todavía: corre.
                tool_use(47, "toolu_p", "Bash", r#"{"command":"sleep 100"}"#),
            ],
        );
        let mut t = Transcript::new(path);
        assert!(t.read_more());
        let steps = &t.turns()[0].steps;
        let [bash, write_new, grep, pending] = &steps[..] else {
            panic!("{steps:?}");
        };
        // Una línea: el comando de varias líneas se junta.
        assert_eq!(bash.what, "cargo test -p tsuba");
        assert_eq!(bash.secs, 41.0);
        let Detail::Bash { exit, tail, files } = &bash.detail else {
            panic!("{bash:?}");
        };
        assert_eq!(*exit, None);
        // Las últimas 8 líneas de stdout y stderr juntos.
        assert_eq!(tail.len(), 8);
        assert_eq!(tail.first().map(String::as_str), Some("línea 6"));
        assert_eq!(tail.last().map(String::as_str), Some("aviso"));
        // Las rutas relativas quedan como vienen (el panel las une a la carpeta); sin repetir.
        assert_eq!(files, &[PathBuf::from("/r/a.rs"), PathBuf::from("b.rs")]);
        assert!(!bash.error);

        assert_eq!(
            (write_new.tool.as_str(), write_new.what.as_str()),
            ("Write", "Crear")
        );
        assert_eq!(write_new.detail, Detail::Edit { hunks: Vec::new() });
        assert_eq!(write_new.note, "nuevo");

        assert_eq!(
            (grep.what.as_str(), grep.note.as_str()),
            ("Grep", "No such file")
        );
        assert!(grep.error);
        assert_eq!(grep.detail, Detail::Other);

        assert!(!pending.done);
        assert_eq!(pending.secs, 0.0);
        assert!(!format!("{:?}", t.turns()).contains("SECRETO"));
        assert!(!format!("{:?}", t.turns()).contains("CONTENIDO"));
    }

    #[test]
    fn the_transcript_is_read_incrementally() {
        let dir = scratch("incremental");
        let path = dir.join("s.jsonl");
        let lines = three_steps();
        write(&path, &lines[..3]);
        let mut t = Transcript::new(path.clone());
        assert!(t.read_more(), "la primera lectura siempre cuenta");
        assert_eq!(t.turns()[0].steps.len(), 1);
        // Nada nuevo: no cambia ni duplica.
        assert!(!t.read_more());
        assert_eq!(t.turns().len(), 1);
        assert_eq!(t.turns()[0].steps.len(), 1);
        // Una línea a medias espera.
        let (head, rest) = lines[3].split_at(40);
        append(&path, head);
        assert!(!t.read_more());
        assert_eq!(t.turns()[0].steps.len(), 1);
        append(&path, &format!("{rest}\n"));
        assert!(t.read_more());
        assert_eq!(t.turns()[0].steps.len(), 2);
        assert!(!t.turns()[0].steps[1].done);
        append(&path, &(lines[4..].join("\n") + "\n"));
        assert!(t.read_more());
        let steps = &t.turns()[0].steps;
        assert_eq!(steps.len(), 3);
        assert!(steps.iter().all(|s| s.done));
        // Otro turno.
        append(&path, &(you(30, "otra cosa") + "\n"));
        assert!(t.read_more());
        assert_eq!(t.turns().len(), 2);
        assert_eq!(t.turns()[1].you, "otra cosa");
    }

    #[test]
    fn a_huge_line_is_skipped_and_its_step_still_ends() {
        let dir = scratch("huge");
        let path = dir.join("s.jsonl");
        let big = "x".repeat(MAX_LINE + 10);
        write(
            &path,
            &[
                you(0, "lee el log"),
                tool_use(1, "toolu_big", "Read", r#"{"file_path":"/r/log.txt"}"#),
                tool_result(5, "toolu_big", &format!("\"{big}\""), false, "{}"),
                tool_use(6, "toolu_next", "Bash", r#"{"command":"ls"}"#),
            ],
        );
        let mut t = Transcript::new(path);
        assert!(t.read_more());
        let steps = &t.turns()[0].steps;
        assert_eq!(steps.len(), 2, "{steps:?}");
        assert!(
            steps[0].done,
            "el resultado gigante se saltó, pero el paso terminó"
        );
        assert_eq!(steps[1].tool, "Bash");
    }

    #[test]
    fn a_huge_line_being_written_is_skipped_across_reads() {
        let dir = scratch("huge-partial");
        let path = dir.join("s.jsonl");
        write(&path, &[you(0, "uno")]);
        let mut t = Transcript::new(path.clone());
        assert!(t.read_more());
        append(&path, &"y".repeat(MAX_LINE + 1));
        assert!(!t.read_more());
        append(&path, &"y".repeat(1000));
        assert!(!t.read_more());
        append(&path, &format!("\n{}\n", you(9, "dos")));
        assert!(t.read_more());
        let you: Vec<&str> = t.turns().iter().map(|t| t.you.as_str()).collect();
        assert_eq!(you, ["uno", "dos"]);
    }

    #[test]
    fn a_long_transcript_starts_near_its_end_and_keeps_little() {
        let dir = scratch("long");
        let path = dir.join("s.jsonl");
        let mut lines = Vec::new();
        for i in 0..(KEEP_STEPS as u32 + 50) {
            let id = format!("toolu_{i}");
            lines.push(you(0, &format!("turno {i}")));
            lines.push(tool_use(1, &id, "Bash", r#"{"command":"ls"}"#));
            lines.push(tool_result(
                2,
                &id,
                r#""ok""#,
                false,
                r#"{"stdout":"a","stderr":""}"#,
            ));
        }
        write(&path, &lines);
        let mut t = Transcript::new(path.clone());
        assert!(t.read_more());
        let steps: usize = t.turns().iter().map(|t| t.steps.len()).sum();
        assert!(
            steps <= KEEP_STEPS && t.turns().len() <= KEEP_TURNS,
            "{steps}"
        );
        assert_eq!(
            t.turns().last().unwrap().you,
            format!("turno {}", KEEP_STEPS + 49)
        );
        // Un archivo más corto que lo leído es otro: se lee desde el principio.
        write(&path, &[you(0, "de nuevo")]);
        assert!(t.read_more());
        assert_eq!(t.turns().len(), 1);
        assert_eq!(t.turns()[0].you, "de nuevo");
    }

    #[test]
    fn a_long_patch_is_cut_and_hunks_say_where() {
        let dir = scratch("patch");
        let path = dir.join("s.jsonl");
        let many: Vec<String> = (0..100).map(|i| format!("\"+l{i}\"")).collect();
        let result = format!(
            r#"{{"structuredPatch":[{{"oldStart":1,"oldLines":1,"newStart":3,"newLines":1,"lines":["-a\tb","+c"]}},{{"oldStart":50,"oldLines":0,"newStart":51,"newLines":100,"lines":[{}]}}]}}"#,
            many.join(",")
        );
        write(
            &path,
            &[
                you(0, "edita"),
                tool_use(1, "toolu_e", "Edit", r#"{"file_path":"/r/a.rs"}"#),
                tool_result(2, "toolu_e", r#""ok""#, false, &result),
            ],
        );
        let mut t = Transcript::new(path);
        assert!(t.read_more());
        let step = &t.turns()[0].steps[0];
        assert_eq!(step.note, "+101 −1");
        assert_eq!(step.line, Some(3));
        let Detail::Edit { hunks } = &step.detail else {
            panic!("{step:?}");
        };
        assert_eq!(hunks.len(), MAX_DIFF);
        assert_eq!(hunks[0], (' ', "⋯ línea 3".into()));
        // El tabulador, como espacios.
        assert_eq!(hunks[1], ('-', "a    b".into()));
        assert_eq!(hunks[3], (' ', "⋯ línea 51".into()));
        // 104 líneas: se ven 59 y la que dice cuántas faltan.
        assert_eq!(hunks[MAX_DIFF - 1], (' ', "… 45 líneas más".into()));
    }

    #[test]
    fn timestamps() {
        assert_eq!(parse_time("2026-12-10T17:50:00.250Z"), Some(time(0)));
        assert_eq!(parse_time("2026-12-10T18:50:00.250+01:00"), Some(time(0)));
        assert_eq!(
            parse_time("1970-01-01T00:00:00Z"),
            Some(SystemTime::UNIX_EPOCH)
        );
        assert_eq!(parse_time("2026-13-10T17:50:00Z"), None);
        assert_eq!(parse_time("ayer"), None);
    }
}
