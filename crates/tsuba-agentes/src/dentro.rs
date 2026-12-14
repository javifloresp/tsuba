//! Lo que hacen por dentro los agentes de un plan, contado desde los hooks de Claude Code: una línea de qué hace cada
//! uno, los mensajes cortados y la etiqueta que ata a un subagente con su plan y su tarea.
//!
//! Los campos salen de lo que se vio llegar a los hooks (`claude -p` 2.1.346, la prueba de la Task 1):
//! - De `tool_input` solo se leen las claves de `Entrada`. El texto de lo que se escribe (`content`, `new_string`,
//!   `old_string`…) y la respuesta de las herramientas no se guardan: serde los salta sin copiarlos. De la respuesta
//!   solo se lee la de `Agent`, cuyo texto es el informe del subagente.
//! - De `SendMessage`, `to` y `message`. El `content` que agrega el `PreToolUse` viene recortado y no se usa. `to` es
//!   `"main"` (del subagente al padre), el `agentId` crudo (del padre) o, según la definición de la herramienta, un
//!   nombre con un ` [ref]` al final, que se quita.
//! - `name` en `Agent` y la herramienta `SubagentHandback` no salieron en `claude -p`: se leen si llegan, y nada
//!   depende de ellos.
//! - La etiqueta va en el prompt del `Agent` (`plan: <id> · tarea: <n>`): el `cwd` de los hooks del subagente es
//!   siempre el del padre, aunque haga `cd`, así que la carpeta no dice de qué plan es.
//! - `SubagentStart` no dice qué `Agent` lo lanzó. Lo dice el `toolUseId` de `<sesión>/subagents/agent-<id>.meta.json`,
//!   junto al transcript, que puede no estar todavía en el Start: entonces se busca en el siguiente evento del
//!   subagente. Sin él, el encargo sale de la cola por tipo (los lanzamientos van en serie) y el `agentId` del
//!   resultado de `Agent` corrige un cruce.
//! - Un subagente termina con su `SubagentStop`, y otro Start con el mismo id (una reanudación) lo reabre. En segundo
//!   plano, el modo por omisión, el resultado de `Agent` llega al lanzarlo (`LANZADO`) y no lo cierra; en primer plano
//!   llega al terminar y sí lo cierra.
//! - El `finished` del `meta.json` es `true` al terminar y vuelve a `null` al reanudarse. Un Stop que llega cuando ya
//!   dice `null` es de la vuelta anterior y no cierra al agente. Sin Stop (un agente cortado), lo cierran de respaldo
//!   ese `true` (lo lee la cuadrilla) o que falte en `background_tasks` de un Stop posterior, si corría en segundo plano.
//!
//! Se guarda: el verbo y su argumento, de hasta `MAX_ARG` caracteres; el tipo, el nombre y la descripción de un encargo,
//! y el destino de un mensaje, de hasta `MAX_ARG` bytes; el encargo y el informe, de hasta `MAX_DETALLE` bytes; cada
//! mensaje del hilo, de hasta `MAX_MENSAJE` bytes. Los topes incluyen el «…» del corte. Así ninguna sesión pasa de
//! `MAX_FILE` por un campo enorme.
//!
//! El hook (`tsuba-agentes dentro`) guarda cada sesión en `<carpeta de estado>/DIR/<sesión>.json` (`registrar`), y el
//! plugin lo lee (`Lector`). Los hooks `async` llegan a la vez, cada uno en su proceso: con la carpeta bloqueada van
//! uno tras otro, y cada uno escribe el archivo entero o nada.

use std::collections::BTreeMap;
use std::fs::{self, File, TryLockError};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::avance::{MAX_FILE, VIDA, archivos, epoca};
use crate::lineas::{file_name, read_upto, write_json};
use crate::transcripcion::one_line;

/// La carpeta de las sesiones, en la carpeta de estado de Tsuba.
pub const DIR: &str = "agentes/dentro";
/// Lo más que lee el hook de su stdin; uno más grande se descarta.
pub const MAX_STDIN: u64 = 16 << 20;
/// Lo que dura el archivo de una sesión que ya no cambia.
pub const LIMPIA: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Lo más que lleva un mensaje del hilo, en bytes, con el «…» del corte incluido.
pub const MAX_MENSAJE: usize = tsuba_plugin::MAX_MSG;
/// Lo más que lleva el encargo o el informe de un subagente en su detalle, en bytes.
pub const MAX_DETALLE: usize = 1024;
/// Lo más que lleva el argumento de un verbo, en caracteres.
pub const MAX_ARG: usize = 120;

/// Qué hace un agente, por la herramienta que corre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verbo {
    Corre,
    Lee,
    Escribe,
    Busca,
    Encarga,
    Manda,
    Entrega,
    #[default]
    Usa,
}

/// Lo que se lee de `tool_input`: solo estas claves. Lo demás (`content`, `new_string`…) serde lo salta sin guardarlo.
/// Una clave con otro tipo (la de una herramienta MCP puede ser cualquier cosa) queda en `None` y no tira el evento.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Entrada {
    #[serde(deserialize_with = "texto")]
    pub command: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub file_path: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub notebook_path: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub path: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub pattern: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub url: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub query: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub description: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub prompt: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub subagent_type: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub name: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub to: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub message: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub skill: Option<String>,
    #[serde(deserialize_with = "si_no")]
    pub run_in_background: Option<bool>,
}

/// La cadena, si lo es; cualquier otro valor, `None`.
fn texto<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        _ => None,
    })
}

/// El booleano, si lo es; cualquier otro valor, `None`.
fn si_no<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(Value::deserialize(d)?.as_bool())
}

/// El verbo y su argumento en una línea de hasta MAX_ARG caracteres; una ruta, relativa a `cwd` si está dentro.
pub fn resumen(tool: &str, input: &Entrada, cwd: Option<&Path>) -> (Verbo, String) {
    fn campo(c: &Option<String>) -> &str {
        c.as_deref().unwrap_or("")
    }
    let ruta = |c: &Option<String>| {
        let ruta = campo(c);
        cwd.and_then(|cwd| Path::new(ruta).strip_prefix(cwd).ok())
            .map(|dentro| dentro.to_string_lossy())
            .filter(|dentro| !dentro.is_empty())
            .map_or_else(|| ruta.to_string(), |dentro| dentro.into_owned())
    };
    let (verbo, arg) = match tool {
        "Bash" => {
            let comando = campo(&input.command);
            let renglon = comando.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            (Verbo::Corre, renglon.to_string())
        }
        "Read" => (Verbo::Lee, ruta(&input.file_path)),
        "Edit" | "MultiEdit" | "Write" => (Verbo::Escribe, ruta(&input.file_path)),
        "NotebookEdit" => (Verbo::Escribe, ruta(&input.notebook_path)),
        "Grep" | "Glob" => (Verbo::Busca, campo(&input.pattern).to_string()),
        "WebFetch" => (Verbo::Lee, host(campo(&input.url)).to_string()),
        "WebSearch" => (Verbo::Busca, campo(&input.query).to_string()),
        "Agent" => (Verbo::Encarga, campo(&input.description).to_string()),
        "SendMessage" => (Verbo::Manda, sin_ref(campo(&input.to)).to_string()),
        "SubagentHandback" => (Verbo::Entrega, String::new()),
        "Skill" => (Verbo::Usa, campo(&input.skill).to_string()),
        _ => {
            let mcp = tool.strip_prefix("mcp__").and_then(|t| t.split_once("__"));
            (Verbo::Usa, mcp.map_or(tool, |(_, t)| t).to_string())
        }
    };
    (verbo, one_line(&arg, MAX_ARG))
}

/// El `to` de `SendMessage` sin el ` [<ref>]` final con que la herramienta distingue dos agentes del mismo nombre.
pub fn sin_ref(to: &str) -> &str {
    to.strip_suffix(']')
        .and_then(|t| t.rsplit_once(" ["))
        .filter(|(_, r)| {
            !r.is_empty()
                && r.bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        })
        .map_or(to, |(nombre, _)| nombre)
}

/// El host de `url`, sin usuario, contraseña ni puerto (que pueden llevar secretos o no decir nada).
fn host(url: &str) -> &str {
    let resto = url.split_once("://").map_or(url, |(_, r)| r);
    let autoridad = resto.split(['/', '?', '#']).next().unwrap_or("");
    let autoridad = autoridad.rsplit_once('@').map_or(autoridad, |(_, h)| h);
    match autoridad.find(']') {
        Some(fin) if autoridad.starts_with('[') => &autoridad[..=fin],
        _ => autoridad.split(':').next().unwrap_or(""),
    }
}

/// `texto` en hasta `max` bytes, cortado en un borde de carácter con «…» al final si sobra; sin caracteres de control
/// salvo `\n` y `\t`.
pub fn cortar(texto: &str, max: usize) -> String {
    let mut out = String::new();
    // Hasta dónde se puede quedar el texto si hay que cortar: lo que deja sitio al «…».
    let mut corte = 0;
    for c in texto
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
    {
        if out.len() + c.len_utf8() > max {
            // Con un tope menor que el «…», lo que cupo sin él.
            if max >= '…'.len_utf8() {
                out.truncate(corte);
                out.push('…');
            }
            return out;
        }
        out.push(c);
        if out.len() + '…'.len_utf8() <= max {
            corte = out.len();
        }
    }
    out
}

/// La línea `plan: <id> · tarea: <n>` en cualquier renglón de `prompt` (recortado), con `<id>` válido para `file_name`.
pub fn etiqueta(prompt: &str) -> Option<(String, u32)> {
    prompt.lines().find_map(|renglon| {
        let (id, n) = renglon
            .trim()
            .strip_prefix("plan: ")?
            .split_once(" · tarea: ")?;
        if !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((file_name(id)?.to_string(), n.parse().ok()?))
    })
}

/// Lo más que guarda una sesión: mensajes del hilo, subagentes, encargos y `tool_use_id` que ya terminaron.
const MAX_HILO: usize = 40;
const MAX_SUBAGENTES: usize = 48;
const MAX_ENCARGOS: usize = 16;
const MAX_VISTOS: usize = 128;
/// Lo más que se lee del `meta.json` de un subagente (pesa unos 400 bytes).
const MAX_META: u64 = 64 << 10;

/// Los `status` de un `Agent` que se lanzó en segundo plano: llegan al lanzarlo (con `isAsync`), y al terminar no
/// llega otro `PostToolUse`. En primer plano llega `"completed"` al terminar.
const LANZADO: &[&str] = &["async_launched"];
/// Un subagente en segundo plano que falta en `background_tasks` se cierra solo si lleva esto sin actividad: uno que
/// nació justo después de que se armó la lista tampoco sale en ella.
const FUERA_DE_LA_LISTA: u64 = 60;

/// Lo que se lee de `tool_response`, solo el de `Agent`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Respuesta {
    #[serde(deserialize_with = "texto")]
    pub status: Option<String>,
    #[serde(rename = "agentId", deserialize_with = "texto")]
    pub agent_id: Option<String>,
    pub content: Option<Value>,
}

/// Lo que manda un hook de Claude Code: `PreToolUse`, `PostToolUse`, `SubagentStart` o `SubagentStop`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Evento {
    pub hook_event_name: String,
    pub session_id: String,
    pub transcript_path: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    /// Lo traen los eventos de un subagente (sus herramientas, su Start y su Stop); los de la sesión, no.
    pub agent_id: Option<String>,
    pub agent_type: Option<String>,
    pub tool_name: Option<String>,
    pub tool_use_id: Option<String>,
    pub tool_input: Entrada,
    /// Solo la de `Agent`, que `evento` lee aparte: la de las demás herramientas puede traer un archivo entero.
    #[serde(skip)]
    pub tool_response: Respuesta,
    pub agent_transcript_path: Option<PathBuf>,
    pub last_assistant_message: Option<String>,
    /// Los ids de las tareas en segundo plano que corren, en un `SubagentStop`; `None` si no vino la lista.
    #[serde(deserialize_with = "en_fondo")]
    pub background_tasks: Option<Vec<String>>,
}

/// Los `id` de una lista de tareas; cualquier otra cosa, `None`.
fn en_fondo<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Array(tareas) => Some(
            tareas
                .iter()
                .filter_map(|t| Some(t.get("id")?.as_str()?.to_string()))
                .collect(),
        ),
        _ => None,
    })
}

/// `None` si no es JSON o el `session_id` no sirve de nombre de archivo.
pub fn evento(stdin: &[u8]) -> Option<Evento> {
    let mut ev: Evento = serde_json::from_slice(stdin).ok()?;
    file_name(&ev.session_id)?;
    if ev.tool_name.as_deref() == Some("Agent") {
        #[derive(Deserialize)]
        struct Solo {
            #[serde(default)]
            tool_response: Respuesta,
        }
        // Una respuesta de otra forma (un texto de error) se queda vacía y no tira el evento.
        if let Ok(solo) = serde_json::from_slice::<Solo>(stdin) {
            ev.tool_response = solo.tool_response;
        }
    }
    Some(ev)
}

/// La herramienta que corre (o corrió la última) un agente.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hace {
    pub verbo: Verbo,
    pub arg: String,
    pub tool_use_id: String,
    /// Llegó su `PreToolUse` y todavía no su `PostToolUse`.
    pub abierta: bool,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Subagente {
    pub id: String,
    pub tipo: String,
    /// El `name` de su `Agent`, si lo trajo.
    pub nombre: String,
    pub description: String,
    pub etiqueta: Option<(String, u32)>,
    pub cwd: Option<PathBuf>,
    pub started: u64,
    pub last: u64,
    pub finished: Option<u64>,
    pub hace: Option<Hace>,
    /// El prompt de su `Agent`, de hasta `MAX_DETALLE` bytes.
    pub encargo: String,
    /// Lo que entregó al terminar, de hasta `MAX_DETALLE` bytes.
    pub informe: String,
    pub transcript: Option<PathBuf>,
    /// El `tool_use_id` de su `Agent`, sabido de cierto: de su `meta.json` o del resultado de `Agent`. Mientras sea
    /// `None`, su encargo (si tiene) salió de la cola por tipo, y el `meta.json` se vuelve a buscar en cada evento suyo.
    pub enlace: Option<String>,
    /// Corre en segundo plano: su `Agent` volvió al lanzarlo (`LANZADO`).
    pub fondo: bool,
}

/// Un `Agent` que lanzó la sesión.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Encargo {
    pub tool_use_id: String,
    pub tipo: String,
    pub nombre: String,
    pub description: String,
    /// De hasta `MAX_MENSAJE` bytes.
    pub prompt: String,
    pub at: u64,
    /// El subagente que lo lleva, si ya se sabe.
    pub agente: Option<String>,
}

/// `de` y `para`: "" es la sesión misma; un id de subagente; «tool:<tool_use_id>» mientras no se sabe a quién; o el
/// `to` tal cual si no es de esta sesión.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mensaje {
    pub seq: u64,
    pub at: u64,
    pub de: String,
    pub para: String,
    /// De hasta `MAX_MENSAJE` bytes.
    pub texto: String,
}

/// Una sesión de Claude Code, contada por sus hooks: qué hace, sus subagentes, lo que les encargó y su hilo.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sesion {
    pub session: String,
    pub pane: Option<String>,
    pub transcript: Option<PathBuf>,
    pub inicio: u64,
    pub cwd: Option<PathBuf>,
    pub started: u64,
    pub last: u64,
    pub hace: Option<Hace>,
    pub subagentes: Vec<Subagente>,
    pub hilo: Vec<Mensaje>,
    pub encargos: Vec<Encargo>,
    /// Los `tool_use_id` cuyo `PostToolUse` ya llegó: un `PreToolUse` que llega tarde no los vuelve a abrir.
    pub vistos: Vec<String>,
    /// El `seq` del último mensaje.
    pub seq: u64,
}

impl Sesion {
    pub fn nueva(session: &str, ahora: u64) -> Sesion {
        Sesion {
            session: session.to_string(),
            started: ahora,
            last: ahora,
            ..Sesion::default()
        }
    }

    /// Un evento, venga en el orden que venga (los hooks `async` pueden llegar al revés).
    pub fn aplicar(&mut self, ev: &Evento, pane: Option<&str>, ahora: u64) {
        if let Some(pane) = pane {
            self.pane = Some(pane.to_string());
        }
        if ev.transcript_path.is_some() {
            self.transcript.clone_from(&ev.transcript_path);
        }
        self.last = self.last.max(ahora);
        let agente = ev.agent_id.as_deref().filter(|a| !a.is_empty());
        match agente {
            Some(a) => {
                let s = self.subagente(a, ev.agent_type.as_deref().unwrap_or(""), ahora);
                s.last = s.last.max(ahora);
                if ev.cwd.is_some() {
                    s.cwd.clone_from(&ev.cwd);
                }
                self.enlazar(a, ahora);
            }
            None if ev.cwd.is_some() => self.cwd.clone_from(&ev.cwd),
            None => {}
        }
        let tool = ev.tool_name.as_deref().unwrap_or("");
        let id = ev.tool_use_id.as_deref().unwrap_or("");
        match (ev.hook_event_name.as_str(), agente) {
            ("PreToolUse", _) if !tool.is_empty() => self.pre(ev, agente, tool, id, ahora),
            ("PostToolUse", _) if !tool.is_empty() => self.post(ev, agente, tool, id, ahora),
            ("SubagentStart", Some(a)) => self.start(a, ahora),
            ("SubagentStop", Some(a)) => self.stop(a, ev, ahora),
            _ => {}
        }
        self.topes();
    }

    /// El subagente que se llama `to` (su `nombre` o su id), el más nuevo.
    pub fn quien(&self, to: &str) -> Option<&Subagente> {
        self.subagentes
            .iter()
            .filter(|s| !to.is_empty() && (s.id == to || s.nombre == to))
            .max_by_key(|s| s.started)
    }

    fn pre(&mut self, ev: &Evento, agente: Option<&str>, tool: &str, id: &str, ahora: u64) {
        let input = &ev.tool_input;
        if !self.visto(id) {
            let (verbo, arg) = resumen(tool, input, ev.cwd.as_deref());
            *self.hace_de(agente, ahora) = Some(Hace {
                verbo,
                arg,
                tool_use_id: id.to_string(),
                abierta: true,
                at: ahora,
            });
        }
        // Solo estas tres herramientas guardan su `prompt` o su `message`.
        match (tool, agente) {
            ("Agent", None)
                if !id.is_empty() && !self.encargos.iter().any(|e| e.tool_use_id == id) =>
            {
                let prompt = cortar(input.prompt.as_deref().unwrap_or(""), MAX_MENSAJE);
                if !prompt.trim().is_empty() {
                    self.mensaje("", &format!("tool:{id}"), &prompt, ahora);
                }
                self.encargos.push(Encargo {
                    tool_use_id: id.to_string(),
                    tipo: linea(&input.subagent_type),
                    nombre: linea(&input.name),
                    description: linea(&input.description),
                    prompt,
                    at: ahora,
                    agente: None,
                });
                // Un subagente que nació antes que su lanzamiento y ya sabe cuál es.
                let esperaba = self
                    .subagentes
                    .iter()
                    .find(|s| s.enlace.as_deref() == Some(id));
                if let Some(a) = esperaba.map(|s| s.id.clone()) {
                    self.atar(id, &a, ahora);
                }
            }
            ("SendMessage", _) => {
                // Cortado como el `nombre` del encargo, con el que se compara.
                let to = cortar(sin_ref(input.to.as_deref().unwrap_or("")), MAX_ARG);
                // «main» es como un subagente llama a la sesión que lo lanzó.
                let para = if to == "main" {
                    String::new()
                } else {
                    self.quien(&to)
                        .map_or(to.as_str(), |s| s.id.as_str())
                        .to_string()
                };
                if let Some(texto) = input.message.as_deref().filter(|m| !m.trim().is_empty()) {
                    self.mensaje(agente.unwrap_or(""), &para, texto, ahora);
                }
            }
            ("SubagentHandback", Some(a)) => {
                if let Some(texto) = input.message.as_deref().filter(|m| !m.trim().is_empty()) {
                    self.subagente(a, "", ahora).informe = cortar(texto, MAX_DETALLE);
                    self.mensaje(a, "", texto, ahora);
                }
            }
            _ => {}
        }
    }

    fn post(&mut self, ev: &Evento, agente: Option<&str>, tool: &str, id: &str, ahora: u64) {
        if !id.is_empty() && !self.visto(id) {
            self.vistos.push(id.to_string());
        }
        let hace = self.hace_de(agente, ahora);
        match hace {
            Some(h) if h.tool_use_id == id => h.abierta = false,
            // Otra herramienta sigue abierta: lo que hace es esa.
            Some(h) if h.abierta => {}
            _ => {
                let (verbo, arg) = resumen(tool, &ev.tool_input, ev.cwd.as_deref());
                *hace = Some(Hace {
                    verbo,
                    arg,
                    tool_use_id: id.to_string(),
                    abierta: false,
                    at: ahora,
                });
            }
        }
        if tool != "Agent" || agente.is_some() || id.is_empty() {
            return;
        }
        let r = &ev.tool_response;
        let Some(a) = r.agent_id.as_deref().filter(|a| !a.is_empty()) else {
            return;
        };
        self.subagente(a, "", ahora).enlace = Some(id.to_string());
        self.atar(id, a, ahora);
        if LANZADO.contains(&r.status.as_deref().unwrap_or("")) {
            self.subagente(a, "", ahora).fondo = true;
            return;
        }
        let s = self.subagente(a, "", ahora);
        s.finished.get_or_insert(ahora);
        if s.informe.is_empty() {
            let texto = r.content.as_ref().map(texto_de).unwrap_or_default();
            if !texto.trim().is_empty() {
                s.informe = cortar(&texto, MAX_DETALLE);
                self.mensaje(a, "", &texto, ahora);
            }
        }
    }

    fn start(&mut self, a: &str, ahora: u64) {
        let s = self.subagente(a, "", ahora);
        // Una reanudación (un `SendMessage` a uno que había terminado) lo reabre, y su informe será el de esta vuelta.
        if s.finished.take().is_some() {
            s.informe.clear();
        }
        let (tiene, tipo) = (s.enlace.is_some() || !s.encargo.is_empty(), s.tipo.clone());
        if tiene || self.encargos.iter().any(|e| e.agente.as_deref() == Some(a)) {
            return;
        }
        // Sin enlace exacto, la cola: el lanzamiento más viejo de su tipo que nadie tomó.
        let cola = self.encargos.iter().position(|e| {
            e.agente.is_none()
                && (e.tipo == tipo || (e.tipo.is_empty() && tipo == "general-purpose"))
        });
        if let Some(i) = cola {
            self.dar(i, a, ahora);
        }
    }

    fn stop(&mut self, a: &str, ev: &Evento, ahora: u64) {
        if let Some(corren) = &ev.background_tasks {
            self.fuera_de_la_lista(a, corren, ahora);
        }
        let meta = self.transcript.as_deref().and_then(|t| meta(t, a));
        let s = self.subagente(a, "", ahora);
        if ev.agent_transcript_path.is_some() {
            s.transcript.clone_from(&ev.agent_transcript_path);
        }
        let ultimas = ev.last_assistant_message.as_deref().unwrap_or("");
        if meta.and_then(|m| m.finished) == Some(false) {
            // Ya se reanudó (su Start llegó antes que este Stop): lo que dijo va al hilo, y su informe será el de la
            // vuelta que corre.
            if !ultimas.trim().is_empty() {
                self.mensaje(a, "", ultimas, ahora);
            }
            return;
        }
        s.finished.get_or_insert(ahora);
        if let Some(h) = &mut s.hace {
            h.abierta = false;
        }
        if s.informe.is_empty() && !ultimas.trim().is_empty() {
            s.informe = cortar(ultimas, MAX_DETALLE);
            self.mensaje(a, "", ultimas, ahora);
        }
    }

    /// Cierra a los que corrían en segundo plano y faltan en `corren` (sin contar a `a`, que para), si llevan
    /// `FUERA_DE_LA_LISTA` sin actividad: terminaron, aunque su Stop no llegó. Terminaron con su última actividad.
    fn fuera_de_la_lista(&mut self, a: &str, corren: &[String], ahora: u64) {
        for s in &mut self.subagentes {
            let fuera = s.fondo && s.id != a && !corren.contains(&s.id);
            if fuera && s.finished.is_none() && s.last + FUERA_DE_LA_LISTA <= ahora {
                s.finished = Some(s.last);
                if let Some(h) = &mut s.hace {
                    h.abierta = false;
                }
            }
        }
    }

    /// El `tool_use_id` exacto de `a`, de su `meta.json`, si aún no se sabe.
    fn enlazar(&mut self, a: &str, ahora: u64) {
        let s = self.subagente(a, "", ahora);
        if s.enlace.is_some() {
            return;
        }
        let Some(id) = self
            .transcript
            .as_deref()
            .and_then(|t| meta(t, a)?.tool_use_id)
        else {
            return;
        };
        self.subagente(a, "", ahora).enlace = Some(id.clone());
        self.atar(&id, a, ahora);
    }

    /// El encargo de `tool_use_id` pasa a `a`, con su mensaje. Si lo tenía otro, que la cola cruzó con `a`, ese toma el
    /// que tenía `a`.
    fn atar(&mut self, tool_use_id: &str, a: &str, ahora: u64) {
        let Some(i) = self
            .encargos
            .iter()
            .position(|e| e.tool_use_id == tool_use_id)
        else {
            return;
        };
        let otro = self.encargos[i].agente.clone();
        if otro.as_deref() == Some(a) {
            return;
        }
        let suelto = self
            .encargos
            .iter()
            .position(|e| e.agente.as_deref() == Some(a));
        if let Some(j) = suelto {
            self.soltar(j);
        }
        if otro.is_some() {
            self.soltar(i);
        }
        self.dar(i, a, ahora);
        if let (Some(j), Some(b)) = (suelto, otro) {
            let libre = self.encargos[j].tool_use_id.clone();
            let enlace = self
                .subagentes
                .iter()
                .find(|s| s.id == b)
                .and_then(|s| s.enlace.as_ref());
            if enlace.is_none_or(|e| *e == libre) {
                self.dar(j, &b, ahora);
            }
        }
    }

    /// El encargo `i` pasa a `a`: le copia lo que dice y su mensaje va a `a`.
    fn dar(&mut self, i: usize, a: &str, ahora: u64) {
        let e = &mut self.encargos[i];
        e.agente = Some(a.to_string());
        let tool = format!("tool:{}", e.tool_use_id);
        let e = e.clone();
        let s = self.subagente(a, "", ahora);
        if s.tipo.is_empty() {
            s.tipo.clone_from(&e.tipo);
        }
        s.nombre = e.nombre;
        s.description = e.description;
        s.etiqueta = etiqueta(&e.prompt);
        s.encargo = cortar(&e.prompt, MAX_DETALLE);
        for m in self
            .hilo
            .iter_mut()
            .filter(|m| m.de.is_empty() && m.para == tool)
        {
            m.para = a.to_string();
        }
    }

    /// El encargo `i` se queda sin agente: el que lo tenía olvida lo que le copió y el mensaje vuelve a «tool:<id>».
    fn soltar(&mut self, i: usize) {
        let e = &mut self.encargos[i];
        let Some(b) = e.agente.take() else {
            return;
        };
        let e = e.clone();
        if let Some(s) = self.subagentes.iter_mut().find(|s| s.id == b) {
            s.nombre.clear();
            s.description.clear();
            s.etiqueta = None;
            s.encargo.clear();
        }
        let mensaje = self
            .hilo
            .iter_mut()
            .find(|m| m.de.is_empty() && m.para == b && m.at == e.at && m.texto == e.prompt);
        if let Some(m) = mensaje {
            m.para = format!("tool:{}", e.tool_use_id);
        }
    }

    fn subagente(&mut self, id: &str, tipo: &str, ahora: u64) -> &mut Subagente {
        let i = match self.subagentes.iter().position(|s| s.id == id) {
            Some(i) => i,
            None => {
                self.subagentes.push(Subagente {
                    id: id.to_string(),
                    started: ahora,
                    last: ahora,
                    ..Subagente::default()
                });
                self.subagentes.len() - 1
            }
        };
        let s = &mut self.subagentes[i];
        if s.tipo.is_empty() {
            s.tipo = cortar(tipo, MAX_ARG);
        }
        s
    }

    fn hace_de(&mut self, agente: Option<&str>, ahora: u64) -> &mut Option<Hace> {
        match agente {
            Some(a) => &mut self.subagente(a, "", ahora).hace,
            None => &mut self.hace,
        }
    }

    fn visto(&self, id: &str) -> bool {
        !id.is_empty() && self.vistos.iter().any(|v| v == id)
    }

    fn mensaje(&mut self, de: &str, para: &str, texto: &str, ahora: u64) {
        self.seq += 1;
        self.hilo.push(Mensaje {
            seq: self.seq,
            at: ahora,
            de: de.to_string(),
            para: cortar(para, MAX_ARG),
            texto: cortar(texto, MAX_MENSAJE),
        });
    }

    /// Primero los subagentes terminados más viejos (y, si no basta, los que llevan más sin moverse); luego los
    /// mensajes, los encargos y los `vistos` más viejos.
    fn topes(&mut self) {
        fn podar<T>(v: &mut Vec<T>, max: usize) {
            v.drain(..v.len().saturating_sub(max));
        }
        while self.subagentes.len() > MAX_SUBAGENTES {
            let terminado = self
                .subagentes
                .iter()
                .enumerate()
                .filter_map(|(i, s)| Some((s.finished?, i)))
                .min()
                .map(|(_, i)| i);
            let i = terminado.unwrap_or_else(|| {
                let viejo = self
                    .subagentes
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.last);
                viejo.map_or(0, |(i, _)| i)
            });
            self.subagentes.remove(i);
        }
        podar(&mut self.hilo, MAX_HILO);
        podar(&mut self.encargos, MAX_ENCARGOS);
        podar(&mut self.vistos, MAX_VISTOS);
    }
}

/// Un campo corto que escribe el modelo (un nombre, un tipo, una descripción), de hasta `MAX_ARG` bytes: uno enorme no
/// lleva la sesión más allá de `MAX_FILE`.
fn linea(campo: &Option<String>) -> String {
    cortar(campo.as_deref().unwrap_or(""), MAX_ARG)
}

/// Lo que se lee de `<transcript sin .jsonl>/subagents/agent-<agente>.meta.json`, que escribe Claude Code.
#[derive(Debug, Default, Deserialize)]
pub struct Meta {
    /// El `Agent` que lanzó al subagente.
    #[serde(rename = "toolUseId", default, deserialize_with = "texto")]
    pub tool_use_id: Option<String>,
    /// `Some(true)` si terminó; `Some(false)` si sigue (`null`, también después de reanudarse); `None` si no lo dice.
    #[serde(default, deserialize_with = "terminado")]
    pub finished: Option<bool>,
}

/// `true` o `false` tal cual; `null`, que sigue; otra cosa, que no se sabe.
fn terminado<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Bool(b) => Some(b),
        Value::Null => Some(false),
        _ => None,
    })
}

/// El `meta.json` de `agente`, junto al `transcript` de su sesión. Solo un archivo regular: abrir un FIFO congelaría a
/// quien lee.
pub fn meta(transcript: &Path, agente: &str) -> Option<Meta> {
    let agente = file_name(agente)?;
    if transcript.extension()? != "jsonl" {
        return None;
    }
    let ruta = transcript
        .with_extension("")
        .join("subagents")
        .join(format!("agent-{agente}.meta.json"));
    if !ruta.is_file() {
        return None;
    }
    let meta: Meta = serde_json::from_slice(&read_upto(&ruta, MAX_META)?).ok()?;
    Some(Meta {
        tool_use_id: meta.tool_use_id.filter(|id| !id.is_empty()),
        ..meta
    })
}

/// El texto de `content`: una cadena, o los `text` de sus bloques, uno por renglón.
fn texto_de(content: &Value) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(bloques) => bloques
            .iter()
            .filter_map(|b| b.get("text")?.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Guarda el evento de `stdin` en `<state_dir>/DIR/<session>.json`, con la carpeta bloqueada (`File::lock`, como
/// avisar.rs) y entero o nada. Al crear la sesión, `inicio` es lo que mide su transcript. Un archivo de más de MAX_FILE
/// no se escribe. No toca el socket.
pub fn registrar(
    stdin: &[u8],
    pane: Option<&str>,
    state_dir: &Path,
    ahora: SystemTime,
) -> Result<(), String> {
    let ev =
        evento(stdin).ok_or("no es un evento de Claude Code con una sesión que sirva de nombre")?;
    let dir = state_dir.join(DIR);
    let guardar = |err: io::Error| format!("no pude guardar en {}: {err}", dir.display());
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(guardar)?;
    let candado = File::open(&dir).map_err(guardar)?;
    candado.lock().map_err(guardar)?;
    let ahora = epoca(ahora);
    let path = dir.join(format!("{}.json", ev.session_id));
    // Un archivo que no se entiende, o de otra sesión, vuelve a empezar.
    let guardada = read_upto(&path, MAX_FILE)
        .and_then(|bytes| serde_json::from_slice::<Sesion>(&bytes).ok())
        .filter(|s| s.session == ev.session_id);
    let mut sesion = guardada.unwrap_or_else(|| {
        let inicio = ev
            .transcript_path
            .as_deref()
            .and_then(|t| fs::metadata(t).ok());
        Sesion {
            inicio: inicio.map_or(0, |m| m.len()),
            ..Sesion::nueva(&ev.session_id, ahora)
        }
    });
    sesion.aplicar(&ev, pane, ahora);
    let bytes = serde_json::to_vec(&sesion).map_err(|e| guardar(e.into()))?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(format!(
            "la sesión {} pasa de 1 MiB, y no se leería",
            ev.session_id
        ));
    }
    write_json(&dir, &ev.session_id, &bytes).map_err(guardar)
}

/// Lee las sesiones que guarda el hook. Un archivo se abre solo si cambió su fecha o su tamaño.
pub struct Lector {
    carpeta: PathBuf,
    leidas: BTreeMap<PathBuf, Leida>,
}

/// Lo último que se leyó de un archivo.
struct Leida {
    /// Su fecha y su tamaño.
    sello: (SystemTime, u64),
    sesion: Option<Sesion>,
}

impl Lector {
    pub fn new(state_dir: &Path) -> Lector {
        Lector {
            carpeta: state_dir.join(DIR),
            leidas: BTreeMap::new(),
        }
    }

    /// Las sesiones que cambiaron en las últimas 24 h (`VIDA`); de cada archivo, solo si cambió. De uno que no se
    /// entiende se queda lo último bueno.
    pub fn vivas(&mut self, ahora: SystemTime) -> BTreeMap<String, Sesion> {
        let mut leidas = BTreeMap::new();
        let mut vivas = BTreeMap::new();
        for (path, sello) in archivos(&self.carpeta) {
            let vieja = ahora.duration_since(sello.0).is_ok_and(|hace| hace > VIDA);
            if vieja || sello.1 > MAX_FILE {
                continue;
            }
            let leida = match self.leidas.remove(&path) {
                Some(antes) if antes.sello == sello => antes,
                antes => match read_upto(&path, MAX_FILE) {
                    Some(bytes) => Leida {
                        sello,
                        sesion: sesion_de(&bytes, &path).or(antes.and_then(|a| a.sesion)),
                    },
                    // No se pudo abrir: con el sello de antes, o sin ninguno, se intenta otra vez.
                    None => match antes {
                        Some(antes) => antes,
                        None => continue,
                    },
                },
            };
            if let Some(s) = &leida.sesion {
                vivas.insert(s.session.clone(), s.clone());
            }
            leidas.insert(path, leida);
        }
        self.leidas = leidas;
        vivas
    }
}

/// La sesión de `bytes`, si es la que dice el nombre de su archivo.
fn sesion_de(bytes: &[u8], path: &Path) -> Option<Sesion> {
    let s: Sesion = serde_json::from_slice(bytes).ok()?;
    (path.file_stem()?.to_str()? == s.session).then_some(s)
}

/// Borra los de más de LIMPIA, también los `.tmp` que dejó un hook que murió a media escritura. Cuántos; `None` si un
/// hook tiene la carpeta: no se le espera, se intenta otra vez después.
pub fn limpiar(state_dir: &Path, ahora: SystemTime) -> Option<usize> {
    let dir = state_dir.join(DIR);
    // Con la carpeta bloqueada: un hook no reescribe una sesión justo antes de que se borre.
    let Ok(candado) = File::open(&dir) else {
        return Some(0);
    };
    match candado.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return None,
        Err(TryLockError::Error(_)) => return Some(0),
    }
    let Ok(dentro) = fs::read_dir(&dir) else {
        return Some(0);
    };
    let viejos = dentro
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|x| x == "json" || x == "tmp"))
        .filter(|path| {
            let m = fs::metadata(path).ok().filter(|m| m.is_file());
            let at = m.and_then(|m| m.modified().ok());
            at.is_some_and(|at| ahora.duration_since(at).is_ok_and(|hace| hace > LIMPIA))
        });
    Some(viejos.filter(|path| fs::remove_file(path).is_ok()).count())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use std::thread;
    use std::time::Instant;

    fn e(v: serde_json::Value) -> Entrada {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn what_it_does_fits_in_one_line() {
        let cwd = Some(Path::new("/r/kiosko"));
        assert_eq!(
            resumen(
                "Bash",
                &e(json!({"command": "cargo test --workspace\necho fin"})),
                cwd
            ),
            (Verbo::Corre, "cargo test --workspace".into())
        );
        assert_eq!(
            resumen(
                "Read",
                &e(json!({"file_path": "/r/kiosko/src/pagos/qr.rs"})),
                cwd
            ),
            (Verbo::Lee, "src/pagos/qr.rs".into())
        );
        assert_eq!(
            resumen(
                "Edit",
                &e(json!({"file_path": "/r/kiosko/src/caja/corte.rs", "new_string": "SECRETO"})),
                cwd
            ),
            (Verbo::Escribe, "src/caja/corte.rs".into())
        );
        assert_eq!(
            resumen(
                "Write",
                &e(json!({"file_path": "/tmp/x.txt", "content": "SECRETO"})),
                cwd
            ),
            (Verbo::Escribe, "/tmp/x.txt".into())
        );
        assert_eq!(
            resumen("Grep", &e(json!({"pattern": "fn corte"})), cwd),
            (Verbo::Busca, "fn corte".into())
        );
        assert_eq!(
            resumen(
                "WebFetch",
                &e(json!({"url": "https://docs.rs/iced/latest"})),
                cwd
            ),
            (Verbo::Lee, "docs.rs".into())
        );
        assert_eq!(
            resumen(
                "Agent",
                &e(json!({"description": "revisa T3", "prompt": "SECRETO"})),
                cwd
            ),
            (Verbo::Encarga, "revisa T3".into())
        );
        assert_eq!(
            resumen(
                "SendMessage",
                &e(json!({"to": "construye", "message": "SECRETO"})),
                cwd
            ),
            (Verbo::Manda, "construye".into())
        );
        assert_eq!(
            resumen("SubagentHandback", &e(json!({"message": "SECRETO"})), cwd),
            (Verbo::Entrega, String::new())
        );
        assert_eq!(
            resumen("mcp__github__list_prs", &e(json!({})), cwd),
            (Verbo::Usa, "list_prs".into())
        );
        let (_, largo) = resumen("Bash", &e(json!({"command": "x".repeat(500)})), None);
        assert_eq!(largo.chars().count(), 120);
        assert!(largo.ends_with('…'));
    }

    #[test]
    fn every_tool_has_its_verb() {
        let cwd = Some(Path::new("/r/kiosko"));
        let casos = [
            (
                "MultiEdit",
                json!({"file_path": "/r/kiosko/a.rs"}),
                Verbo::Escribe,
                "a.rs",
            ),
            (
                "NotebookEdit",
                json!({"notebook_path": "/r/kiosko/n.ipynb"}),
                Verbo::Escribe,
                "n.ipynb",
            ),
            (
                "Glob",
                json!({"pattern": "**/*.rs", "path": "/r"}),
                Verbo::Busca,
                "**/*.rs",
            ),
            (
                "WebSearch",
                json!({"query": "iced float"}),
                Verbo::Busca,
                "iced float",
            ),
            (
                "Skill",
                json!({"skill": "tsuba-avance"}),
                Verbo::Usa,
                "tsuba-avance",
            ),
            (
                "ToolSearch",
                json!({"query": "select:SendMessage"}),
                Verbo::Usa,
                "ToolSearch",
            ),
            // Con un ` [ref]` al final, como lo documenta `SendMessage`, se queda el nombre.
            (
                "SendMessage",
                json!({"to": "worker [3fa9c1]"}),
                Verbo::Manda,
                "worker",
            ),
            // La ruta de una carpeta hermana con el mismo principio no está dentro.
            (
                "Read",
                json!({"file_path": "/r/kiosko2/x.rs"}),
                Verbo::Lee,
                "/r/kiosko2/x.rs",
            ),
            // Ni usuario ni contraseña ni puerto: solo el host.
            (
                "WebFetch",
                json!({"url": "http://ana:clave@localhost:3000/a?b=c"}),
                Verbo::Lee,
                "localhost",
            ),
            (
                "WebFetch",
                json!({"url": "http://[::1]:8080/x"}),
                Verbo::Lee,
                "[::1]",
            ),
            // Un comando que empieza con un renglón en blanco da el primero con algo.
            (
                "Bash",
                json!({"command": "\n  ls   -la\npwd"}),
                Verbo::Corre,
                "ls -la",
            ),
        ];
        for (tool, input, verbo, arg) in casos {
            assert_eq!(
                resumen(tool, &e(input), cwd),
                (verbo, arg.to_string()),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_key_of_another_type_is_left_out() {
        let input = e(
            json!({"name": 1, "path": ["a"], "query": {"x": 1}, "file_path": "/r/kiosko/a",
            "run_in_background": "sí"}),
        );
        assert_eq!(
            resumen("Read", &input, Some(Path::new("/r/kiosko"))),
            (Verbo::Lee, "a".into())
        );
        assert_eq!(
            (input.name, input.path, input.query, input.run_in_background),
            (None, None, None, None)
        );
        assert_eq!(
            e(json!({"run_in_background": true, "to": null})).run_in_background,
            Some(true)
        );
    }

    #[test]
    fn what_is_not_read_is_not_kept() {
        let input = e(
            json!({"file_path": "/a", "content": "SECRETO", "new_string": "SECRETO", "old_string": "SECRETO"}),
        );
        assert!(!format!("{input:?}").contains("SECRETO"));
    }

    #[test]
    fn a_40_kb_message_is_cut_to_4_kb() {
        let c = cortar(&"ñ".repeat(20_000), MAX_MENSAJE); // 40 000 bytes
        assert!(c.len() <= 4096 && c.len() > 4000 && c.ends_with('…'));
        assert_eq!(cortar("corto\n\tok", MAX_MENSAJE), "corto\n\tok");
        assert_eq!(cortar("a\u{7}b\u{1b}c", 100), "abc");
    }

    #[test]
    fn the_cut_counts_the_ellipsis() {
        // «…» pesa 3 bytes y cabe dentro del tope: 4 093 de texto y el «…».
        let c = cortar(&"x".repeat(5_000), MAX_MENSAJE);
        assert_eq!((c.len(), c.ends_with('…')), (MAX_MENSAJE, true));
        // Justo en el tope no se corta.
        assert_eq!(
            cortar(&"x".repeat(MAX_MENSAJE), MAX_MENSAJE).len(),
            MAX_MENSAJE
        );
        // Lo que se quita no cuenta para el tope.
        assert_eq!(cortar("ab\u{7}", 2), "ab");
        assert_eq!(cortar("abc", 2), "ab");
    }

    #[test]
    fn the_label_says_plan_and_task() {
        assert_eq!(
            etiqueta("Haz esto.\nplan: 2026-12-12-corte · tarea: 7\nmás"),
            Some(("2026-12-12-corte".into(), 7))
        );
        assert_eq!(
            etiqueta("  plan: x_1 · tarea: 12  "),
            Some(("x_1".into(), 12))
        );
        for mala in [
            "plan: ../fuera · tarea: 1",
            "el plan: corte, tarea 7",
            "plan: corte · tarea: siete",
            "plan: corte",
            "plan: corte · tarea: +7",
            "plan:  · tarea: 1",
            "plan: corte · tarea: ",
        ] {
            assert_eq!(etiqueta(mala), None, "{mala}");
        }
    }

    const T0: u64 = 1_797_000_000;

    fn ev(v: Value) -> Evento {
        evento(v.to_string().as_bytes()).unwrap()
    }

    fn lanza(s: &mut Sesion, id: &str, input: Value, ahora: u64) {
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Agent",
                "tool_use_id": id, "tool_input": input}),
            ),
            None,
            ahora,
        );
    }

    fn nace(s: &mut Sesion, agente: &str, ahora: u64) {
        s.aplicar(
            &ev(
                json!({"hook_event_name": "SubagentStart", "session_id": "s-1", "agent_id": agente,
                "agent_type": "general-purpose"}),
            ),
            None,
            ahora,
        );
    }

    fn sub<'a>(s: &'a Sesion, id: &str) -> &'a Subagente {
        s.subagentes.iter().find(|a| a.id == id).unwrap()
    }

    fn par(m: &Mensaje) -> (&str, &str, &str) {
        (m.de.as_str(), m.para.as_str(), m.texto.as_str())
    }

    /// Una carpeta propia y vacía, que se borra al terminar aunque la prueba falle: las pruebas corren en paralelo.
    pub(crate) struct Carpeta(PathBuf);

    impl Drop for Carpeta {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Carpeta {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    pub(crate) fn scratch(name: &str) -> Carpeta {
        let dir = std::env::temp_dir().join(format!("tsuba-dentro-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("s-1/subagents")).unwrap();
        Carpeta(dir)
    }

    fn meta_json(dir: &Path, agente: &str, tool_use_id: &str) {
        let ruta = dir.join(format!("s-1/subagents/agent-{agente}.meta.json"));
        let meta =
            json!({"agentType": "general-purpose", "toolUseId": tool_use_id, "finished": null});
        std::fs::write(ruta, meta.to_string()).unwrap();
    }

    #[test]
    fn a_subagent_is_born_with_its_brief() {
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"subagent_type": "general-purpose", "description": "construye",
                "prompt": "plan: corte · tarea: 4\nHaz la 4"}),
            T0,
        );
        assert_eq!(s.hilo[0].para, "tool:t1");
        nace(&mut s, "a1", T0 + 1);
        let a = &s.subagentes[0];
        assert_eq!(
            (a.id.as_str(), a.description.as_str(), a.etiqueta.clone()),
            ("a1", "construye", Some(("corte".into(), 4)))
        );
        assert!(a.encargo.starts_with("plan: corte"));
        assert_eq!((s.hilo[0].de.as_str(), s.hilo[0].para.as_str()), ("", "a1"));
        assert_eq!(s.encargos[0].agente.as_deref(), Some("a1"));
    }

    #[test]
    fn its_tools_say_what_it_does() {
        let mut s = Sesion::nueva("s-1", T0);
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "agent_id": "a1",
                "agent_type": "Explore", "tool_name": "Bash", "tool_use_id": "u1",
                "tool_input": {"command": "cargo test"}}),
            ),
            None,
            T0 + 2,
        );
        let a = sub(&s, "a1");
        let esperado = Hace {
            verbo: Verbo::Corre,
            arg: "cargo test".into(),
            tool_use_id: "u1".into(),
            abierta: true,
            at: T0 + 2,
        };
        assert_eq!(
            (a.hace.clone(), a.last, a.tipo.as_str()),
            (Some(esperado), T0 + 2, "Explore")
        );
        assert_eq!((s.last, s.hace.clone()), (T0 + 2, None));
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "agent_id": "a1",
                "tool_name": "Bash", "tool_use_id": "u1", "tool_input": {"command": "cargo test"}}),
            ),
            None,
            T0 + 3,
        );
        let a = sub(&s, "a1");
        assert!(!a.hace.as_ref().unwrap().abierta);
        assert_eq!(a.last, T0 + 3);
    }

    #[test]
    fn a_late_pre_does_not_reopen_a_finished_tool() {
        let mut s = Sesion::nueva("s-1", T0);
        let read = |hook: &str| {
            ev(
                json!({"hook_event_name": hook, "session_id": "s-1", "agent_id": "a1",
                "tool_name": "Read", "tool_use_id": "u2", "tool_input": {"file_path": "/r/a.rs"}}),
            )
        };
        s.aplicar(&read("PostToolUse"), None, T0 + 1);
        s.aplicar(&read("PreToolUse"), None, T0 + 2);
        let a = sub(&s, "a1");
        let hace = a.hace.as_ref().unwrap();
        assert_eq!(
            (hace.verbo, hace.tool_use_id.as_str(), hace.abierta),
            (Verbo::Lee, "u2", false)
        );
        assert_eq!(a.last, T0 + 2);
    }

    #[test]
    fn the_handback_is_its_report() {
        let mut s = Sesion::nueva("s-1", T0);
        nace(&mut s, "a1", T0 + 1);
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "agent_id": "a1",
                "tool_name": "SubagentHandback", "tool_use_id": "u9",
                "tool_input": {"message": "Aprobado, con dos detalles"}}),
            ),
            None,
            T0 + 4,
        );
        assert_eq!(sub(&s, "a1").informe, "Aprobado, con dos detalles");
        assert_eq!(
            par(s.hilo.last().unwrap()),
            ("a1", "", "Aprobado, con dos detalles")
        );
        s.aplicar(
            &ev(json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": "a1",
                "last_assistant_message": "otra cosa",
                "agent_transcript_path": "/Users/ana/.claude/projects/x/s-1/subagents/agent-a1.jsonl"})),
            None,
            T0 + 5,
        );
        let a = sub(&s, "a1");
        assert_eq!(a.informe, "Aprobado, con dos detalles");
        assert_eq!(s.hilo.len(), 1);
        assert_eq!(a.finished, Some(T0 + 5));
        assert_eq!(
            a.transcript.as_deref(),
            Some(Path::new(
                "/Users/ana/.claude/projects/x/s-1/subagents/agent-a1.jsonl"
            ))
        );
    }

    #[test]
    fn a_stop_without_handback_reports_its_last_words() {
        let mut s = Sesion::nueva("s-1", T0);
        nace(&mut s, "a1", T0 + 1);
        s.aplicar(
            &ev(
                json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": "a1",
                "last_assistant_message": "Listo, sin cambios"}),
            ),
            None,
            T0 + 2,
        );
        assert_eq!(sub(&s, "a1").informe, "Listo, sin cambios");
        assert_eq!(s.hilo.len(), 1);
        assert_eq!(par(&s.hilo[0]), ("a1", "", "Listo, sin cambios"));
    }

    #[test]
    fn a_resumed_agent_reports_again() {
        let mut s = Sesion::nueva("s-1", T0);
        let para = |palabras: &str| {
            ev(
                json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": "a1",
                "last_assistant_message": palabras}),
            )
        };
        nace(&mut s, "a1", T0 + 1);
        s.aplicar(&para("uno"), None, T0 + 2);
        // Un `SendMessage` lo reanuda: otro Start con el mismo id lo reabre.
        nace(&mut s, "a1", T0 + 3);
        assert_eq!((sub(&s, "a1").finished, s.subagentes.len()), (None, 1));
        s.aplicar(&para("dos"), None, T0 + 4);
        let a = sub(&s, "a1");
        assert_eq!((a.informe.as_str(), a.finished), ("dos", Some(T0 + 4)));
        assert_eq!(s.hilo.len(), 2);
    }

    /// El `meta.json` de `agente`, sin enlace y con este `finished`.
    fn meta_fin(dir: &Path, agente: &str, finished: Value) {
        let ruta = dir.join(format!("s-1/subagents/agent-{agente}.meta.json"));
        let meta = json!({"agentType": "general-purpose", "finished": finished});
        std::fs::write(ruta, meta.to_string()).unwrap();
    }

    #[test]
    fn the_meta_file_says_if_it_finished() {
        let dir = scratch("meta-fin");
        let t = dir.join("s-1.jsonl");
        for (fin, dice) in [
            (json!(true), Some(true)),
            (json!(null), Some(false)),
            (json!("raro"), None),
        ] {
            meta_fin(&dir, "a1", fin);
            assert_eq!(meta(&t, "a1").unwrap().finished, dice);
        }
        std::fs::write(dir.join("s-1/subagents/agent-a1.meta.json"), "{}").unwrap();
        assert_eq!(meta(&t, "a1").unwrap().finished, None, "sin la clave");
        assert!(meta(&t, "a9").is_none(), "sin archivo");
    }

    #[test]
    fn a_stop_that_comes_after_the_resume_does_not_close_it() {
        let dir = scratch("reanuda-al-reves");
        let transcript = dir.join("s-1.jsonl");
        let para = |palabras: &str| {
            ev(
                json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": "a1",
                "last_assistant_message": palabras, "transcript_path": transcript}),
            )
        };
        let mut s = Sesion::nueva("s-1", T0);
        nace(&mut s, "a1", T0 + 1);
        // Start(2) llegó antes que Stop(1): cuando corre el hook de Stop(1), el meta.json ya dice `null`.
        nace(&mut s, "a1", T0 + 3);
        meta_fin(&dir, "a1", json!(null));
        s.aplicar(&para("uno"), None, T0 + 4);
        let a = sub(&s, "a1");
        assert_eq!((a.finished, a.informe.as_str()), (None, ""));
        assert_eq!(
            par(&s.hilo[0]),
            ("a1", "", "uno"),
            "lo que dijo sí va al hilo"
        );
        meta_fin(&dir, "a1", json!(true));
        s.aplicar(&para("dos"), None, T0 + 9);
        let a = sub(&s, "a1");
        assert_eq!((a.finished, a.informe.as_str()), (Some(T0 + 9), "dos"));
    }

    #[test]
    fn a_background_agent_missing_from_a_later_stop_is_done() {
        let mut s = Sesion::nueva("s-1", T0);
        let lanzado = |s: &mut Sesion, id: &str, agente: &str, ahora: u64| {
            lanza(
                s,
                id,
                json!({"description": agente, "prompt": "Haz"}),
                ahora,
            );
            s.aplicar(
                &ev(
                    json!({"hook_event_name": "PostToolUse", "session_id": "s-1",
                    "tool_name": "Agent", "tool_use_id": id, "tool_input": {"prompt": "Haz"},
                    "tool_response": {"status": LANZADO[0], "agentId": agente}}),
                ),
                None,
                ahora,
            );
        };
        lanzado(&mut s, "t1", "a1", T0);
        lanzado(&mut s, "t2", "a2", T0);
        lanzado(&mut s, "t4", "a4", T0 + 150);
        // a3, en primer plano: nunca sale en la lista.
        lanza(
            &mut s,
            "t3",
            json!({"description": "a3", "prompt": "Haz"}),
            T0,
        );
        nace(&mut s, "a3", T0);
        assert!(sub(&s, "a1").fondo && !sub(&s, "a3").fondo);
        s.aplicar(
            &ev(
                json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": "a2",
                "background_tasks": [{"id": "a2", "type": "subagent", "status": "running"}]}),
            ),
            None,
            T0 + 200,
        );
        // a1 falta y lleva 200 s quieto: terminó con su última actividad.
        assert_eq!(sub(&s, "a1").finished, Some(T0));
        assert_eq!(sub(&s, "a2").finished, Some(T0 + 200));
        assert_eq!(sub(&s, "a3").finished, None, "el de primer plano sigue");
        assert_eq!(
            sub(&s, "a4").finished,
            None,
            "uno reciente pudo nacer después de la lista"
        );
        // Un Stop sin la lista no cierra a nadie más.
        s.aplicar(
            &ev(json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": "a3"})),
            None,
            T0 + 900,
        );
        assert_eq!(sub(&s, "a4").finished, None);
    }

    #[test]
    fn an_agent_without_stop_is_closed_by_the_agent_result() {
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"subagent_type": "general-purpose", "description": "revisa", "prompt": "Revisa"}),
            T0,
        );
        nace(&mut s, "a1", T0 + 1);
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Agent",
                "tool_use_id": "t1", "tool_input": {"prompt": "Revisa"},
                "tool_response": {"status": "completed", "agentId": "a1",
                    "content": [{"type": "text", "text": "Listo"}]}}),
            ),
            None,
            T0 + 9,
        );
        let a = sub(&s, "a1");
        assert!(a.finished.is_some());
        assert_eq!(a.informe, "Listo");
        assert_eq!(par(s.hilo.last().unwrap()), ("a1", "", "Listo"));
    }

    #[test]
    fn a_background_launch_is_not_the_end() {
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"description": "uno", "prompt": "Uno"}),
            T0,
        );
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Agent",
                "tool_use_id": "t1", "tool_input": {"prompt": "Uno"},
                "tool_response": {"status": LANZADO[0], "isAsync": true, "agentId": "a1"}}),
            ),
            None,
            T0 + 1,
        );
        assert_eq!(s.encargos[0].agente.as_deref(), Some("a1"));
        let a = sub(&s, "a1");
        assert_eq!(
            (a.finished, a.informe.as_str(), a.description.as_str()),
            (None, "", "uno")
        );
    }

    #[test]
    fn two_launches_of_the_same_type_pair_in_order() {
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"description": "uno", "prompt": "Uno"}),
            T0,
        );
        lanza(
            &mut s,
            "t2",
            json!({"description": "dos", "prompt": "Dos"}),
            T0 + 1,
        );
        nace(&mut s, "a1", T0 + 2);
        nace(&mut s, "a2", T0 + 3);
        assert_eq!(sub(&s, "a1").description, "uno");
        assert_eq!(sub(&s, "a2").description, "dos");
    }

    #[test]
    fn the_agent_result_corrects_a_wrong_pairing() {
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"description": "uno", "prompt": "Uno"}),
            T0,
        );
        lanza(
            &mut s,
            "t2",
            json!({"description": "dos", "prompt": "Dos"}),
            T0 + 1,
        );
        nace(&mut s, "a1", T0 + 2);
        nace(&mut s, "a2", T0 + 3);
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Agent",
                "tool_use_id": "t1", "tool_input": {"prompt": "Uno"},
                "tool_response": {"status": "async_launched", "agentId": "a2"}}),
            ),
            None,
            T0 + 4,
        );
        assert_eq!(sub(&s, "a2").description, "uno");
        assert_eq!(par(&s.hilo[0]), ("", "a2", "Uno"));
        // Los dos se cruzaron: el otro encargo pasa al que quedó sin el suyo.
        assert_eq!(sub(&s, "a1").description, "dos");
        assert_eq!(par(&s.hilo[1]), ("", "a1", "Dos"));
    }

    #[test]
    fn the_meta_file_links_exactly() {
        let dir = scratch("exacto");
        meta_json(&dir, "a2", "t2");
        let transcript = dir.join("s-1.jsonl");
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"description": "uno", "prompt": "Uno"}),
            T0,
        );
        lanza(
            &mut s,
            "t2",
            json!({"description": "dos", "prompt": "Dos"}),
            T0 + 1,
        );
        // a2 nace primero: su meta.json dice t2, y la cola le habría dado t1.
        for agente in ["a2", "a1"] {
            s.aplicar(
                &ev(json!({"hook_event_name": "SubagentStart", "session_id": "s-1",
                    "agent_id": agente, "agent_type": "general-purpose", "transcript_path": transcript})),
                None,
                T0 + 2,
            );
        }
        assert_eq!(sub(&s, "a2").description, "dos");
        assert_eq!(sub(&s, "a1").description, "uno");
        assert_eq!(sub(&s, "a2").enlace.as_deref(), Some("t2"));
        assert_eq!(sub(&s, "a1").enlace, None);
    }

    #[test]
    fn a_meta_written_late_is_read_on_its_next_event() {
        let dir = scratch("tarde");
        let transcript = dir.join("s-1.jsonl");
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"description": "uno", "prompt": "Uno"}),
            T0,
        );
        lanza(
            &mut s,
            "t2",
            json!({"description": "dos", "prompt": "Dos"}),
            T0 + 1,
        );
        s.aplicar(
            &ev(
                json!({"hook_event_name": "SubagentStart", "session_id": "s-1", "agent_id": "a1",
                "agent_type": "general-purpose", "transcript_path": transcript}),
            ),
            None,
            T0 + 2,
        );
        assert_eq!(sub(&s, "a1").description, "uno");
        meta_json(&dir, "a1", "t2");
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "agent_id": "a1",
                "tool_name": "Read", "tool_use_id": "u1", "tool_input": {"file_path": "/r/a"},
                "transcript_path": transcript}),
            ),
            None,
            T0 + 3,
        );
        assert_eq!(sub(&s, "a1").description, "dos");
        assert_eq!(par(&s.hilo[1]), ("", "a1", "Dos"));
        // El que soltó vuelve a la cola.
        assert_eq!(par(&s.hilo[0]), ("", "tool:t1", "Uno"));
        nace(&mut s, "a2", T0 + 4);
        assert_eq!(sub(&s, "a2").description, "uno");
    }

    #[test]
    fn a_start_before_its_launch_waits_for_it() {
        let dir = scratch("antes");
        meta_json(&dir, "a1", "t1");
        let mut s = Sesion::nueva("s-1", T0);
        // Un lanzamiento viejo que nadie tomó: la cola se lo daría.
        lanza(
            &mut s,
            "t0",
            json!({"description": "cero", "prompt": "Cero"}),
            T0,
        );
        s.aplicar(
            &ev(
                json!({"hook_event_name": "SubagentStart", "session_id": "s-1", "agent_id": "a1",
                "agent_type": "general-purpose", "transcript_path": dir.join("s-1.jsonl")}),
            ),
            None,
            T0 + 1,
        );
        assert_eq!(sub(&s, "a1").description, "");
        lanza(
            &mut s,
            "t1",
            json!({"description": "uno", "prompt": "Uno"}),
            T0 + 2,
        );
        assert_eq!(sub(&s, "a1").description, "uno");
        assert_eq!(s.encargos[0].agente, None);
    }

    #[test]
    fn messages_go_both_ways() {
        let mut s = Sesion::nueva("s-1", T0);
        lanza(
            &mut s,
            "t1",
            json!({"description": "construye", "name": "construye", "prompt": "Haz la 4"}),
            T0,
        );
        nace(&mut s, "a1", T0 + 1);
        assert_eq!(sub(&s, "a1").nombre, "construye");
        let manda = |agente: Option<&str>, id: &str, input: Value| {
            let mut v = json!({"hook_event_name": "PreToolUse", "session_id": "s-1",
                "tool_name": "SendMessage", "tool_use_id": id, "tool_input": input});
            if let Some(a) = agente {
                v["agent_id"] = json!(a);
            }
            ev(v)
        };
        s.aplicar(
            &manda(None, "m1", json!({"to": "construye", "message": "sigue"})),
            None,
            T0 + 2,
        );
        assert_eq!(par(s.hilo.last().unwrap()), ("", "a1", "sigue"));
        s.aplicar(
            &manda(Some("a1"), "m2", json!({"to": "main", "message": "duda"})),
            None,
            T0 + 3,
        );
        assert_eq!(par(s.hilo.last().unwrap()), ("a1", "", "duda"));
        // Con la ref al final y por su id crudo, el mismo.
        s.aplicar(
            &manda(
                None,
                "m3",
                json!({"to": "construye [3fa9c1]", "message": "otra"}),
            ),
            None,
            T0 + 4,
        );
        assert_eq!(par(s.hilo.last().unwrap()), ("", "a1", "otra"));
        s.aplicar(
            &manda(None, "m4", json!({"to": "a1", "message": "y otra"})),
            None,
            T0 + 5,
        );
        assert_eq!(par(s.hilo.last().unwrap()), ("", "a1", "y otra"));
        // A quien no es de esta sesión, tal cual.
        s.aplicar(
            &manda(None, "m5", json!({"to": "worker", "message": "hola"})),
            None,
            T0 + 6,
        );
        assert_eq!(par(s.hilo.last().unwrap()), ("", "worker", "hola"));
        assert_eq!(
            s.hilo.iter().map(|m| m.seq).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    fn a_message_without_text_is_not_kept() {
        let mut s = Sesion::nueva("s-1", T0);
        s.aplicar(
            &ev(json!({"hook_event_name": "PreToolUse", "session_id": "s-1",
                "tool_name": "SendMessage", "tool_use_id": "m1", "tool_input": {"to": "x"}})),
            None,
            T0 + 1,
        );
        assert!(s.hilo.is_empty());
        let hace = s.hace.as_ref().unwrap();
        assert_eq!((hace.verbo, hace.arg.as_str()), (Verbo::Manda, "x"));
    }

    #[test]
    fn the_session_keeps_its_limits() {
        let mut s = Sesion::nueva("s-1", T0);
        for i in 0..100u64 {
            let (t, a) = (format!("t{i}"), format!("a{i}"));
            lanza(
                &mut s,
                &t,
                json!({"description": "d", "prompt": format!("encargo {i}")}),
                T0 + i,
            );
            nace(&mut s, &a, T0 + i);
            s.aplicar(
                &ev(
                    json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "agent_id": a,
                    "tool_name": "Read", "tool_use_id": format!("u{i}"), "tool_input": {}}),
                ),
                None,
                T0 + i,
            );
            s.aplicar(
                &ev(
                    json!({"hook_event_name": "SubagentStop", "session_id": "s-1", "agent_id": a,
                    "last_assistant_message": "hecho"}),
                ),
                None,
                T0 + i,
            );
            s.aplicar(
                &ev(json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Agent",
                    "tool_use_id": t, "tool_input": {},
                    "tool_response": {"status": "completed", "agentId": a}})),
                None,
                T0 + i,
            );
        }
        for i in 100..103u64 {
            lanza(
                &mut s,
                &format!("t{i}"),
                json!({"description": "d", "prompt": "abierto"}),
                T0 + i,
            );
            nace(&mut s, &format!("a{i}"), T0 + i);
        }
        assert!(s.subagentes.len() <= MAX_SUBAGENTES);
        for i in 100..103 {
            assert!(sub(&s, &format!("a{i}")).finished.is_none());
        }
        assert!(s.hilo.len() <= MAX_HILO);
        assert!(s.encargos.len() <= MAX_ENCARGOS);
        assert!(s.vistos.len() <= MAX_VISTOS);
        // Se quitan los más viejos: queda lo último.
        assert_eq!(s.hilo.last().unwrap().texto, "abierto");
        assert!(s.vistos.contains(&"t99".to_string()));
    }

    #[test]
    fn its_own_tools_are_the_session_s() {
        let mut s = Sesion::nueva("s-1", T0);
        s.aplicar(
            &ev(
                json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Read",
                "tool_use_id": "u1", "tool_input": {"file_path": "/r/kiosko/src/a.rs"},
                "cwd": "/r/kiosko", "transcript_path": "/Users/ana/.claude/projects/x/s-1.jsonl"}),
            ),
            Some("4127-3"),
            T0 + 1,
        );
        let hace = s.hace.as_ref().unwrap();
        assert_eq!((hace.verbo, hace.arg.as_str()), (Verbo::Lee, "src/a.rs"));
        assert_eq!(s.pane.as_deref(), Some("4127-3"));
        assert_eq!(
            s.transcript.as_deref(),
            Some(Path::new("/Users/ana/.claude/projects/x/s-1.jsonl"))
        );
        assert_eq!(s.cwd.as_deref(), Some(Path::new("/r/kiosko")));
        assert!(s.subagentes.is_empty());
        // Lo que se guarda se vuelve a leer igual.
        let otra: Sesion = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(otra, s);
    }

    #[test]
    fn only_briefs_messages_and_reports_are_kept() {
        let mut s = Sesion::nueva("s-1", T0);
        let eventos = [
            json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Write",
                "tool_use_id": "u1", "tool_input": {"file_path": "/r/a", "content": "SECRETO"}}),
            json!({"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Read",
                "tool_use_id": "u2", "tool_input": {"file_path": "/r/a"},
                "tool_response": {"content": "SECRETO", "status": "completed", "agentId": "a9"}}),
            json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "mcp__x__y",
                "tool_use_id": "u3", "tool_input": {"prompt": "SECRETO", "message": "SECRETO", "to": "a"}}),
            json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Skill",
                "tool_use_id": "u4", "tool_input": {"skill": "s", "prompt": "SECRETO"}}),
        ];
        for e in eventos {
            s.aplicar(&ev(e), None, T0 + 1);
        }
        assert!(s.hilo.is_empty() && s.encargos.is_empty() && s.subagentes.is_empty());
        assert!(!serde_json::to_string(&s).unwrap().contains("SECRETO"));
    }

    #[test]
    fn an_event_is_read_or_dropped() {
        assert!(evento(b"no es json").is_none());
        assert!(evento(br#"{"hook_event_name": "PreToolUse", "session_id": "../x"}"#).is_none());
        assert!(evento(br#"{"hook_event_name": "PreToolUse", "session_id": ""}"#).is_none());
        // La respuesta de `Agent` en otra forma no tira el evento; la de otra herramienta no se lee.
        let e = evento(
            br#"{"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Agent",
                "tool_response": "error"}"#,
        )
        .unwrap();
        assert!(e.tool_response.agent_id.is_none());
        let e = evento(
            br#"{"hook_event_name": "PostToolUse", "session_id": "s-1", "tool_name": "Read",
                "tool_response": {"agentId": "a1", "content": "x"}}"#,
        )
        .unwrap();
        assert!(e.tool_response.agent_id.is_none() && e.tool_response.content.is_none());
    }

    /// El stdin de un hook `PreToolUse` de `Bash` en la sesión `session`, de `agente` si es de un subagente.
    fn bash(session: &str, agente: Option<&str>, id: &str) -> Vec<u8> {
        let mut v = json!({"hook_event_name": "PreToolUse", "session_id": session, "tool_name": "Bash",
            "tool_use_id": id, "tool_input": {"command": "cargo test"}});
        if let Some(a) = agente {
            v["agent_id"] = a.into();
            v["agent_type"] = "general-purpose".into();
        }
        v.to_string().into_bytes()
    }

    fn atras(path: &Path, cuanto: Duration) {
        let f = fs::File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - cuanto).unwrap();
    }

    const DIA: Duration = Duration::from_secs(24 * 60 * 60);

    #[test]
    fn the_hook_writes_its_session_file() {
        let estado = scratch("escribe");
        let ahora = SystemTime::now();
        registrar(&bash("s-1", None, "u1"), Some("4127-3"), &estado, ahora).unwrap();
        let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo(&estado.join(DIR).join("s-1.json")), 0o600);
        assert_eq!(modo(&estado.join(DIR)), 0o700);
        let vivas = Lector::new(&estado).vivas(ahora);
        let s = &vivas["s-1"];
        assert_eq!(s.pane.as_deref(), Some("4127-3"));
        assert_eq!(s.session, "s-1");
        let hace = s.hace.as_ref().unwrap();
        assert_eq!(
            (hace.verbo, hace.arg.as_str()),
            (Verbo::Corre, "cargo test")
        );
        // Lo que no deja el escribir a medias.
        let sobras: Vec<_> = fs::read_dir(estado.join(DIR)).unwrap().collect();
        assert_eq!(sobras.len(), 1, "{sobras:?}");
    }

    #[test]
    fn the_session_starts_where_its_transcript_was() {
        let estado = scratch("inicio");
        let transcript = estado.join("s-1.jsonl");
        fs::write(&transcript, [b'x'; 123]).unwrap();
        let evento = |id: &str| {
            json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Read",
                "tool_use_id": id, "transcript_path": transcript, "tool_input": {"file_path": "/a"}})
            .to_string()
        };
        let ahora = SystemTime::now();
        registrar(evento("u1").as_bytes(), Some("4127-3"), &estado, ahora).unwrap();
        fs::write(&transcript, [b'x'; 500]).unwrap();
        registrar(evento("u2").as_bytes(), Some("4127-3"), &estado, ahora).unwrap();
        let s = &Lector::new(&estado).vivas(ahora)["s-1"];
        assert_eq!(s.inicio, 123);
        assert_eq!(s.transcript.as_deref(), Some(transcript.as_path()));
    }

    #[test]
    fn a_bad_session_id_writes_nothing() {
        let estado = scratch("mala");
        let malo = br#"{"hook_event_name": "PreToolUse", "session_id": "../x", "tool_name": "Bash",
            "tool_use_id": "u1", "tool_input": {"command": "ls"}}"#;
        assert!(registrar(malo, Some("4127-3"), &estado, SystemTime::now()).is_err());
        assert!(registrar(b"{roto", Some("4127-3"), &estado, SystemTime::now()).is_err());
        let dir = estado.join(DIR);
        assert!(fs::read_dir(&dir).map_or(true, |mut d| d.next().is_none()));
        assert!(!estado.join("agentes/x.json").exists());
    }

    #[test]
    fn a_file_of_another_session_starts_again() {
        let estado = scratch("otra");
        let mut otra = Sesion::nueva("s-2", T0);
        otra.aplicar(
            &ev(serde_json::from_slice(&bash("s-2", Some("a9"), "u9")).unwrap()),
            None,
            T0,
        );
        fs::create_dir_all(estado.join(DIR)).unwrap();
        fs::write(
            estado.join(DIR).join("s-1.json"),
            serde_json::to_vec(&otra).unwrap(),
        )
        .unwrap();
        let ahora = SystemTime::now();
        registrar(&bash("s-1", None, "u1"), Some("4127-3"), &estado, ahora).unwrap();
        let s = &Lector::new(&estado).vivas(ahora)["s-1"];
        assert_eq!(s.session, "s-1");
        assert!(s.subagentes.is_empty(), "{:?}", s.subagentes);
    }

    #[test]
    fn two_hooks_at_once_both_count() {
        let estado = scratch("a-la-vez");
        let hilos: Vec<_> = (0..8)
            .map(|i| {
                let estado = estado.to_path_buf();
                thread::spawn(move || {
                    let stdin = bash("s-1", Some(&format!("a{i}")), &format!("u{i}"));
                    registrar(&stdin, Some("4127-3"), &estado, SystemTime::now()).unwrap();
                })
            })
            .collect();
        for hilo in hilos {
            hilo.join().unwrap();
        }
        let vivas = Lector::new(&estado).vivas(SystemTime::now());
        let mut ids: Vec<_> = vivas["s-1"]
            .subagentes
            .iter()
            .map(|s| s.id.clone())
            .collect();
        ids.sort();
        assert_eq!(ids, (0..8).map(|i| format!("a{i}")).collect::<Vec<_>>());
    }

    #[test]
    fn the_hook_writes_even_without_the_plugin() {
        let estado = scratch("sin-plugin");
        let t = Instant::now();
        registrar(
            &bash("s-1", None, "u1"),
            Some("4127-3"),
            &estado,
            SystemTime::now(),
        )
        .unwrap();
        crate::avisar::tocar(&estado.join(crate::avisar::SOCK));
        assert!(
            t.elapsed() < Duration::from_millis(400),
            "{:?}",
            t.elapsed()
        );
        assert!(estado.join(DIR).join("s-1.json").exists());
    }

    #[test]
    fn a_huge_write_still_says_what_it_writes() {
        let estado = scratch("enorme");
        let content = format!("SECRETO{}", "x".repeat(2 << 20));
        let stdin = json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "cwd": "/r/kiosko",
            "tool_name": "Write", "tool_use_id": "u1",
            "tool_input": {"file_path": "/r/kiosko/src/x.rs", "content": content}});
        let ahora = SystemTime::now();
        registrar(stdin.to_string().as_bytes(), Some("4127-3"), &estado, ahora).unwrap();
        let s = &Lector::new(&estado).vivas(ahora)["s-1"];
        let hace = s.hace.as_ref().unwrap();
        assert_eq!(
            (hace.verbo, hace.arg.as_str()),
            (Verbo::Escribe, "src/x.rs")
        );
        let guardado = fs::read_to_string(estado.join(DIR).join("s-1.json")).unwrap();
        assert!(!guardado.contains("SECRETO"));
    }

    #[test]
    fn the_file_never_passes_a_mib() {
        let estado = scratch("mib");
        let ahora = SystemTime::now();
        for i in 0..200 {
            let stdin = json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "agent_id": "a1",
                "agent_type": "general-purpose", "tool_name": "SendMessage", "tool_use_id": format!("m{i}"),
                "tool_input": {"to": "main", "message": "\"".repeat(4096)}});
            registrar(stdin.to_string().as_bytes(), Some("4127-3"), &estado, ahora).unwrap();
        }
        let largo = fs::metadata(estado.join(DIR).join("s-1.json"))
            .unwrap()
            .len();
        assert!(largo <= MAX_FILE, "{largo}");
        let s = &Lector::new(&estado).vivas(ahora)["s-1"];
        assert_eq!(s.hilo.len(), MAX_HILO);
        assert_eq!(s.hilo.last().unwrap().seq, 200);
    }

    #[test]
    fn a_file_is_read_again_only_when_it_changes() {
        let estado = scratch("sello");
        let path = estado.join(DIR).join("s-1.json");
        let ahora = SystemTime::now();
        registrar(&bash("s-1", None, "u1"), Some("4127-3"), &estado, ahora).unwrap();
        let mut lector = Lector::new(&estado);
        assert_eq!(lector.vivas(ahora)["s-1"].pane.as_deref(), Some("4127-3"));
        // Otro texto del mismo largo y con la misma fecha: no se vuelve a abrir.
        let fecha = fs::metadata(&path).unwrap().modified().unwrap();
        let otro = fs::read_to_string(&path)
            .unwrap()
            .replace("4127-3", "4127-4");
        fs::write(&path, &otro).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(fecha)
            .unwrap();
        assert_eq!(lector.vivas(ahora)["s-1"].pane.as_deref(), Some("4127-3"));
        // Con otra fecha, sí.
        atras(&path, Duration::from_secs(60));
        assert_eq!(lector.vivas(ahora)["s-1"].pane.as_deref(), Some("4127-4"));
        // Uno que ya no se entiende se queda con lo último bueno.
        fs::write(&path, b"{roto").unwrap();
        assert_eq!(lector.vivas(ahora)["s-1"].pane.as_deref(), Some("4127-4"));
    }

    #[test]
    fn old_sessions_are_not_read_and_are_cleaned() {
        let estado = scratch("viejas");
        let ahora = SystemTime::now();
        registrar(&bash("s-1", None, "u1"), Some("4127-3"), &estado, ahora).unwrap();
        registrar(&bash("s-2", None, "u1"), Some("4127-3"), &estado, ahora).unwrap();
        let vieja = estado.join(DIR).join("s-1.json");
        atras(&vieja, 2 * DIA);
        let vivas = Lector::new(&estado).vivas(SystemTime::now());
        assert_eq!(vivas.keys().collect::<Vec<_>>(), ["s-2"]);
        assert_eq!(limpiar(&estado, SystemTime::now()), Some(0));
        atras(&vieja, 8 * DIA);
        assert_eq!(limpiar(&estado, SystemTime::now()), Some(1));
        assert!(!vieja.exists());
        assert!(estado.join(DIR).join("s-2.json").exists());
        // Sin carpeta, nada.
        assert_eq!(limpiar(&estado.join("no-hay"), SystemTime::now()), Some(0));
    }

    #[test]
    fn a_huge_field_does_not_freeze_the_session() {
        let estado = scratch("campo-enorme");
        let ahora = SystemTime::now();
        let enorme = "d".repeat(2 << 20);
        let lanza = json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Agent",
            "tool_use_id": "t1", "tool_input": {"description": enorme, "name": enorme,
            "subagent_type": enorme, "prompt": "Uno"}});
        registrar(lanza.to_string().as_bytes(), Some("4127-3"), &estado, ahora).unwrap();
        let manda = json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "SendMessage",
            "tool_use_id": "m1", "tool_input": {"to": enorme, "message": "hola"}});
        registrar(manda.to_string().as_bytes(), Some("4127-3"), &estado, ahora).unwrap();
        registrar(&bash("s-1", None, "u1"), Some("4127-3"), &estado, ahora).unwrap();
        let path = estado.join(DIR).join("s-1.json");
        assert!(fs::metadata(&path).unwrap().len() < 64 << 10);
        let s = &Lector::new(&estado).vivas(ahora)["s-1"];
        // El archivo sigue al día: el último evento llegó.
        assert_eq!(s.hace.as_ref().unwrap().arg, "cargo test");
        let e = &s.encargos[0];
        for campo in [
            &e.description,
            &e.nombre,
            &e.tipo,
            &s.hilo.last().unwrap().para,
        ] {
            assert!(
                campo.len() <= MAX_ARG && campo.ends_with('…'),
                "{}",
                campo.len()
            );
        }
    }

    #[test]
    fn an_orphan_tmp_is_cleaned_too() {
        let estado = scratch("tmp");
        registrar(
            &bash("s-1", None, "u1"),
            Some("4127-3"),
            &estado,
            SystemTime::now(),
        )
        .unwrap();
        let dir = estado.join(DIR);
        let (viejo, nuevo) = (dir.join(".s-2.999.tmp"), dir.join(".s-3.998.tmp"));
        fs::write(&viejo, b"{a medias").unwrap();
        fs::write(&nuevo, b"{a medias").unwrap();
        atras(&viejo, 8 * DIA);
        assert_eq!(limpiar(&estado, SystemTime::now()), Some(1));
        assert!(!viejo.exists());
        assert!(nuevo.exists() && dir.join("s-1.json").exists());
    }

    #[test]
    fn cleaning_does_not_wait_for_a_hook() {
        let estado = scratch("limpia-ocupada");
        registrar(
            &bash("s-1", None, "u1"),
            Some("4127-3"),
            &estado,
            SystemTime::now(),
        )
        .unwrap();
        let vieja = estado.join(DIR).join("s-1.json");
        atras(&vieja, 8 * DIA);
        // Un hook la tiene: no se espera, y no se borra nada.
        let hook = File::open(estado.join(DIR)).unwrap();
        hook.lock().unwrap();
        let t = Instant::now();
        assert_eq!(limpiar(&estado, SystemTime::now()), None);
        assert!(t.elapsed() < Duration::from_secs(1) && vieja.exists());
        // La soltó: la siguiente vez, sí.
        drop(hook);
        assert_eq!(limpiar(&estado, SystemTime::now()), Some(1));
        assert!(!vieja.exists());
    }
}
