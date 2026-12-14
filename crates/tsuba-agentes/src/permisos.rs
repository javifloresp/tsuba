//! Los permisos de Claude Code, contestados desde el panel del agente (investigacion-mercado.md B.1-B.7;
//! investigacion-fuentes.md §3).
//!
//! **El hook** (`tsuba-agentes pide`, el `PermissionRequest` que pone instalar.rs) lee el JSON de Claude Code por stdin.
//! Fuera de Tsuba (sin `TSUBA_PANE`) pasa al instante, sin conectarse. Dentro, se conecta a `agentes/pide.sock` de la
//! carpeta de estado en a lo más `CONNECT`, manda la pregunta (una línea JSON: un `Ask`) y espera la respuesta (otra:
//! `"yes"`, `"always"` o `"no"`) hasta el `[avisos] esperar` de la app más `MARGEN` (`espera`). Sin socket,
//! con la conexión cerrada por el plugin o sin respuesta a tiempo, sale 0 sin imprimir nada: pasa, y la pregunta queda en
//! la terminal. Con respuesta imprime la decisión (`decision`). Nunca sale con otro código ni imprime otra cosa: exit 2
//! no es una decisión en `PermissionRequest`, y una salida rota confundiría a Claude Code.
//!
//! **El plugin** escucha en el socket (`bind` y `listen`, en su propio hilo). Cada pregunta va al panel de su
//! `TSUBA_PANE`: un `Row::Ask` al final del panel del agente, y en el pie «Pide permiso». Las reglas (`Asks`):
//! - La tarjeta es una sola fila (Ruling R32): la pregunta, lo que «Sí» aprueba entero (`detail`) y los botones. La app
//!   solo deja contestar si la fila se ve entera y no cortó ninguna línea; si no, pide desplazar o contestar en la
//!   terminal.
//! - «Siempre» solo aparece si Claude Code sugirió reglas `addRules` con `allow`. Guarda esas, en `session` (nunca una
//!   `deny`, una `ask` ni un `setMode`), y la última línea de la tarjeta dice cuáles: «Bash(npm test:*) en esta
//!   sesión». No va en el botón porque la app corta su texto a 24 caracteres (sheet_spec.rs, `MAX_CHIP`).
//! - Contestada aquí: la respuesta va por el socket y la fila queda «Permitido» o «Negado», en verde, hasta que el turno
//!   termina (`done`, `idle`, `error` o sin estado), el panel termina su comando o se cierra, o llega otra pregunta.
//! - Contestada en la terminal: Claude Code sale de `blocked` (a `working`, o termina) y la tarjeta se retira; su
//!   conexión se cierra y el hook pasa. Un `working` la retira solo si antes se vio el `blocked`: el hook puede llegar
//!   antes que el OSC 7501.
//! - Una pregunta nueva en el mismo panel reemplaza a la anterior, que pasa: su hook sale sin decidir y esa pregunta
//!   sigue en la terminal. Contestar una nunca toca la de otro panel.
//! - Soltada desde el aviso (`permiso:soltar:<id>`: venció `[avisos] esperar` o se escondió con «–»): su conexión se
//!   cierra, el hook pasa y Claude Code pregunta en la terminal. La tarjeta se queda suelta, sin botones ni fila en el
//!   panel del agente, para que el aviso la recuerde; se retira como una contestada en la terminal.
//! - Si el hook se va (Claude Code lo mató), su tarjeta se retira. Si el plugin se va, todas las conexiones se cierran.
//! - La pregunta de un panel que el plugin no conoce pasa al instante.
//!
//! Ruling R7: si el `settings.json` de Claude Code también tiene el hook de Raccoon (`mask agent-ask`), el pie dice que
//! Raccoon también va a preguntar (B.4: no se sabe aún si Claude Code espera a los dos). Solo se lee su texto, en el hilo
//! del socket, y otra vez solo si cambió su fecha.
//!
//! Las reglas que «Siempre» concede se recuerdan por sesión, con su proyecto, para la sección Agentes de los ajustes
//! (`Concedidas`), hasta que ese Claude Code se va de su panel.
//!
//! El resumen es la herramienta y lo corto de su comando, archivo o sitio, nada más de lo que muestra el diálogo de
//! Claude Code. Nada de esto se registra.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
pub use tsuba_plugin::socket::bind;
use tsuba_plugin::socket::read_line;
use tsuba_plugin::{PaneRef, Row, RunState, ToPlugin};

use crate::estado::Waiting;
use crate::transcripcion::cut;

/// Lo más que el hook espera a conectarse y a mandar su pregunta (y el plugin a recibirla): sin Tsuba, pasa ya.
pub const CONNECT: Duration = Duration::from_millis(1500);
/// Lo que el hook espera después de `[avisos] esperar`: a esos segundos la app suelta la pregunta y el aviso la
/// recuerda; si no pudo (se colgó), el hook pasa solo poco después. Con `tsuba_plugin::ESPERAR_RANGO`, nunca llega a
/// los 600 s del `timeout` de la instalación (Ruling R6).
pub const MARGEN: Duration = Duration::from_secs(10);
/// El socket, en la carpeta de estado. Fijo (no por arranque): un Claude Code de antes le pregunta al Tsuba de ahora.
pub const SOCK: &str = "agentes/pide.sock";

/// La línea más larga de una pregunta: sus textos ya van cortados y caben de sobra.
const MAX_ASK: usize = 16 * 1024;
/// La línea más larga de una respuesta.
const MAX_ANSWER: usize = 64;
/// El resumen, en caracteres.
const SUMMARY: usize = 80;
/// Lo más largo de cada renglón de lo que se aprueba, en caracteres (Ruling R26). La app corta un renglón a lo que cabe
/// en el ancho del panel, que el plugin no sabe, lo dice con «…» y entonces no deja contestar (sheet_spec.rs, Ruling
/// R32): 100 caracteres de 12 px (unos 720 px) caben en el panel de una ventana normal; en una angosta, la pregunta se
/// contesta en la terminal.
const LINE_MAX: usize = 100;
/// Los renglones de lo que se aprueba (la app muestra hasta 60 de un `diff`; 12 se leen de un vistazo).
const MAX_LINES: usize = 12;
/// Lo que tiene que llevar una tarjeta para que un clic la conteste: una pregunta nueva toma el lugar de la anterior con
/// los botones en el mismo sitio, y un clic que ya venía contestaría la que no se leyó.
pub const GUARD: Duration = Duration::from_millis(400);
/// Los botones de la tarjeta: `permiso:si:<id>`, `permiso:siempre:<id>` y `permiso:no:<id>`.
const BUTTON: &str = "permiso:";
/// El del aviso que la suelta a la terminal: `permiso:soltar:<id>`.
const SOLTAR: &str = "permiso:soltar:";
/// Lo que lleva el comando del hook de Raccoon (investigacion-mercado.md B.1).
const RACCOON: &str = "mask agent-ask";
/// El `message` de un «No»: Claude lo lee como la razón.
const DENIED: &str = "La persona lo negó desde Tsuba.";

/// Una pregunta. `id` lo pone el plugin; `lines` es lo que «Sí» aprueba, entero (Ruling R26); `always` es lo que guarda
/// «Siempre», si se ofrece.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    #[serde(default)]
    pub id: u64,
    pub pane: String,
    pub tool: String,
    pub summary: String,
    #[serde(default)]
    pub lines: Vec<String>,
    pub always: Option<String>,
    /// La sesión de Claude Code, las reglas de `always` por separado y el nombre de su carpeta, para la lista de los
    /// ajustes. Un `pide` de antes no los manda, y uno raro no pierde la pregunta: lo que no se entiende va vacío.
    #[serde(default, deserialize_with = "o_vacio")]
    pub session: String,
    #[serde(default, deserialize_with = "o_vacio")]
    pub rules: Vec<String>,
    #[serde(default, deserialize_with = "o_vacio")]
    pub project: String,
    /// Para el aviso: lo que Claude dice que hace un Bash (su `description`), y las líneas que entran y salen de un Edit
    /// o un Write. Se muestran, no se aprueban; lo mismo: un `pide` de antes no los manda y uno raro va vacío.
    #[serde(default, deserialize_with = "o_vacio")]
    pub descripcion: String,
    #[serde(default, deserialize_with = "o_vacio")]
    pub cambio: Option<(u32, u32)>,
}

/// El valor si es de su tipo; si no, vacío.
fn o_vacio<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}

/// Lo más que el hook espera la respuesta: el `[avisos] esperar` que usa la app, más `MARGEN`. Es el mayor entre el que
/// la app le puso al panel (`env`, `tsuba_plugin::ESPERAR_ENV`) y el del texto de `tsuba.toml` (`config`), o el de
/// fábrica si el archivo no sirve (no está, no es un número o no está en `tsuba_plugin::ESPERAR_RANGO`): un panel que
/// sobrevivió a un reinicio de la app guarda el de antes, y esperar de más no daña, porque la app suelta con `vence`.
pub fn espera(env: Option<&str>, config: Option<&str>) -> Duration {
    let sirve = |s: &f32| tsuba_plugin::ESPERAR_RANGO.contains(s);
    let del_panel = env.and_then(|v| v.trim().parse::<f32>().ok()).filter(sirve);
    let del_archivo = || {
        let t = config?.parse::<toml::Table>().ok()?;
        match t.get("avisos")?.get("esperar")? {
            toml::Value::Integer(i) => Some(*i as f32),
            toml::Value::Float(f) => Some(*f as f32),
            _ => None,
        }
        .filter(sirve)
    };
    let esperar = del_archivo()
        .unwrap_or(tsuba_plugin::ESPERAR)
        .max(del_panel.unwrap_or(0.0));
    Duration::from_secs_f32(esperar) + MARGEN
}

/// La respuesta. En el socket: `"yes"`, `"always"` o `"no"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    Always,
    No,
}

/// El hook: `Some(json de la decisión)` para imprimir, o `None` para salir 0 sin imprimir (pasa).
pub fn ask(stdin: &[u8], env_pane: Option<&str>, sock: &Path, wait: Duration) -> Option<String> {
    let pane = env_pane.filter(|p| !p.is_empty())?;
    let input: Value = serde_json::from_slice(stdin).ok()?;
    let question = question(&input, pane)?;
    let mut stream = connect(sock, CONNECT)?;
    stream.set_write_timeout(Some(CONNECT)).ok()?;
    let mut line = serde_json::to_vec(&question).ok()?;
    line.push(b'\n');
    stream.write_all(&line).ok()?;
    let deadline = Instant::now().checked_add(wait)?;
    let answer = serde_json::from_slice(&read_line(&mut stream, MAX_ANSWER, deadline)?).ok()?;
    let suggestions = input.get("permission_suggestions").unwrap_or(&Value::Null);
    Some(decision(answer, suggestions))
}

/// La salida del hook para la respuesta `a`, con las `permission_suggestions` de Claude Code
/// (investigacion-fuentes.md §3). «Siempre» sin una sugerencia que permita solo permite esta vez.
pub fn decision(a: Answer, suggestions: &Value) -> String {
    let decision = match a {
        Answer::Yes => json!({"behavior": "allow"}),
        Answer::Always => match kept(suggestions) {
            keep if keep.is_empty() => json!({"behavior": "allow"}),
            keep => json!({"behavior": "allow", "updatedPermissions": keep}),
        },
        Answer::No => json!({"behavior": "deny", "message": DENIED}),
    };
    json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}})
        .to_string()
}

/// La pregunta del JSON de `PermissionRequest`, para el panel `pane`. Sin `tool_name`, de otro evento, o sin poder
/// mostrar entero lo que se aprueba (`approved`), no hay: la terminal pregunta.
fn question(input: &Value, pane: &str) -> Option<Ask> {
    let event = input.get("hook_event_name").and_then(Value::as_str);
    if event.is_some_and(|e| e != "PermissionRequest") {
        return None;
    }
    let tool = input.get("tool_name")?.as_str()?;
    let lines = approved(tool, input.get("tool_input")?)?;
    // Para el pie: la primera línea del comando (con «…» si hay más) o el nombre del archivo.
    let what = match tool {
        "Bash" if lines.len() > 1 => format!("{} …", lines[0].trim()),
        "Bash" => lines[0].trim().to_owned(),
        _ => Path::new(&lines[0])
            .file_name()
            .map_or_else(|| lines[0].clone(), |n| n.to_string_lossy().into_owned()),
    };
    let rules = rules(input.get("permission_suggestions").unwrap_or(&Value::Null));
    // Lo que guarda «Siempre» tampoco se corta: si no se ve entero, no se ofrece.
    let always = Some(format!("{} en esta sesión", rules.join(", ")))
        .filter(|a| !rules.is_empty() && whole(a));
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    let project = Path::new(text("cwd")).file_name().unwrap_or_default();
    let input = input.get("tool_input").unwrap_or(&Value::Null);
    let descripcion = match tool {
        "Bash" => descripcion(
            input
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ),
        _ => String::new(),
    };
    Some(Ask {
        id: 0,
        pane: pane.to_owned(),
        tool: tool.to_owned(),
        summary: cut(format!("{tool}: {what}"), SUMMARY),
        lines,
        session: cut(text("session_id").to_owned(), LINE_MAX),
        // Sin «Siempre» no se concede ninguna, y podrían pasar de `MAX_ASK`.
        rules: if always.is_some() { rules } else { Vec::new() },
        project: cut(project.to_string_lossy().into_owned(), LINE_MAX),
        always,
        descripcion,
        cambio: cambio(tool, input),
    })
}

/// La descripción de un Bash, cortada a `SUMMARY`; vacía si no se ve entera (`whole`).
fn descripcion(s: &str) -> String {
    Some(cut(s.trim().to_owned(), SUMMARY))
        .filter(|d| whole(d))
        .unwrap_or_default()
}

/// Las líneas que entran y salen: Edit, las de `new_string` y las de `old_string`; Write, las de `content` y 0. Sin esos
/// campos, si no son texto o en otra herramienta, `None`. Un texto vacío no tiene líneas, y una línea final vacía no cuenta.
fn cambio(tool: &str, input: &Value) -> Option<(u32, u32)> {
    let lines = |key: &str| {
        let s = input.get(key)?.as_str()?;
        Some(u32::try_from(s.lines().count()).unwrap_or(u32::MAX))
    };
    match tool {
        "Edit" => Some((lines("new_string")?, lines("old_string")?)),
        "Write" => Some((lines("content")?, 0)),
        _ => None,
    }
}

/// Las herramientas con tarjeta (Ruling R30): las que `approved` sabe mostrar.
const TOOLS: [&str; 4] = ["Bash", "Write", "Edit", "Read"];

/// Lo que «Sí» aprueba, un renglón por línea, solo de las herramientas cuya entrada verificó la investigación
/// (investigacion-mercado.md C.1): Bash, las líneas de su `command` (las tabulaciones como cuatro espacios); Write, Edit
/// y Read, su `file_path` entero (el contenido de un Write o un Edit no se muestra). Cualquier otra herramienta (las de
/// MCP, Grep, Glob, WebFetch…) no tiene tarjeta aunque traiga un `command` o un `path`: no se sabe qué más aprueba. Más
/// de `MAX_LINES` renglones, uno de más de `LINE_MAX` caracteres o algo que no es `plain`: `None`.
fn approved(tool: &str, input: &Value) -> Option<Vec<String>> {
    let text = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    // Ruling R31: la tarjeta no muestra estas banderas; un Bash con alguna (fuera de la caja de arena, en segundo plano)
    // lo pregunta la terminal. Cualquier valor que no sea `false` cuenta.
    let flag = |key: &str| {
        !matches!(
            input.get(key),
            None | Some(Value::Null | Value::Bool(false))
        )
    };
    let lines: Vec<String> = match tool {
        "Bash" if flag("dangerouslyDisableSandbox") || flag("run_in_background") => return None,
        "Bash" => text("command")?
            .trim()
            .split('\n')
            .map(|l| l.replace('\t', "    "))
            .collect(),
        "Write" | "Edit" | "Read" => vec![text("file_path")?.to_owned()],
        _ => return None,
    };
    shows_whole(&lines).then_some(lines)
}

/// Si los renglones de lo que se aprueba se ven enteros: hay alguno, no más de `MAX_LINES`, y cada uno es `whole`.
fn shows_whole(lines: &[String]) -> bool {
    !lines.is_empty() && lines.len() <= MAX_LINES && lines.iter().all(|l| whole(l))
}

/// Si `s` se ve entero y tal cual en un renglón: hasta `LINE_MAX` caracteres, todos `plain`.
fn whole(s: &str) -> bool {
    s.chars().count() <= LINE_MAX && s.chars().all(plain)
}

/// Una lista de lo permitido, no de lo prohibido (Ruling R26): solo lo que se ve tal cual y mide una celda, así que
/// contar letras es contar celdas. ASCII imprimible, las letras latinas de U+00C0 a U+017F (Latin-1 y Latín extendido
/// A: á, ñ, ü, ç, ő…) y unos signos del español y de uso común: « » ¿ ¡ — – … · ° º ª €. Todo lo demás (controles,
/// separadores de línea o de párrafo, caracteres de formato o de dirección del texto, letras anchas o de derecha a
/// izquierda, emoji, y el Latín extendido B, que la letra de la rejilla puede no tener) deja la pregunta a la terminal.
fn plain(c: char) -> bool {
    matches!(c, ' '..='~')
        || (('\u{C0}'..='\u{17F}').contains(&c) && c.is_alphabetic())
        || "«»¿¡—–…·°ºª€".contains(c)
}

/// Si una pregunta que llegó por el socket se ve entera: lo mismo que pide `question`. Un `pide` de antes (sin `lines`)
/// u otro programa no pasa de aquí.
fn valid(ask: &Ask) -> bool {
    !ask.pane.is_empty()
        && TOOLS.contains(&ask.tool.as_str())
        && whole(&ask.tool)
        && whole(&ask.summary)
        && shows_whole(&ask.lines)
        && ask.always.as_deref().is_none_or(whole)
}

/// Deja solo lo que se puede mostrar de lo que una pregunta trae para la lista de los ajustes: las reglas que se ven
/// enteras, y la sesión y el proyecto sin lo que no es `plain`; y la descripción, como la deja `question`. Nada de esto
/// invalida la pregunta.
fn clean(ask: &mut Ask) {
    let plano = |s: &str| {
        let s: String = s.chars().filter(|c| plain(*c)).collect();
        cut(s.trim().to_owned(), LINE_MAX)
    };
    ask.session = plano(&ask.session);
    ask.project = plano(&ask.project);
    ask.rules.retain(|r| !r.trim().is_empty() && whole(r));
    ask.rules.truncate(MAX_LINES);
    ask.descripcion = descripcion(&ask.descripcion);
}

/// Las sugerencias que «Siempre» guarda: `addRules` con `allow` y reglas con nombre, en `session` (B.3). Nunca una que
/// niegue o pregunte, ni otro tipo.
fn kept(suggestions: &Value) -> Vec<Value> {
    let named = |rules: &Vec<Value>| {
        !rules.is_empty()
            && rules
                .iter()
                .all(|r| r.get("toolName").and_then(Value::as_str).is_some())
    };
    suggestions
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| {
            s.get("type").and_then(Value::as_str) == Some("addRules")
                && s.get("behavior").and_then(Value::as_str) == Some("allow")
                && s.get("rules").and_then(Value::as_array).is_some_and(named)
        })
        .map(|s| {
            let mut s = s.clone();
            s["destination"] = json!("session");
            s
        })
        .collect()
}

/// Las reglas que guarda «Siempre», como las escribe Claude Code: `Bash(npm test:*)`, o solo la herramienta.
fn rules(suggestions: &Value) -> Vec<String> {
    kept(suggestions)
        .iter()
        .filter_map(|s| s.get("rules")?.as_array().cloned())
        .flatten()
        .filter_map(|r| {
            let tool = r.get("toolName")?.as_str()?;
            Some(match r.get("ruleContent").and_then(Value::as_str) {
                Some(content) => format!("{tool}({content})"),
                None => tool.to_owned(),
            })
        })
        .collect()
}

/// Se conecta al socket en a lo más `within`. Uno sin nadie que escuche falla al instante; el hilo cubre el caso raro de
/// un `connect` que se queda esperando (la cola del socket llena, en Linux).
pub(crate) fn connect(sock: &Path, within: Duration) -> Option<UnixStream> {
    let (tx, rx) = mpsc::channel();
    let sock = sock.to_path_buf();
    thread::spawn(move || {
        let _ = tx.send(UnixStream::connect(sock));
    });
    rx.recv_timeout(within).ok()?.ok()
}

/// Si el texto de un `settings.json` tiene el hook de Raccoon en `PermissionRequest`.
pub fn raccoon_asks(settings: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(settings) else {
        return false;
    };
    v.pointer("/hooks/PermissionRequest")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("hooks")?.as_array())
        .flatten()
        .filter_map(|h| h.get("command")?.as_str())
        // Raccoon escribe su ruta entre comillas: `'/…/mask' agent-ask`. Uno que se salta Tsuba no pregunta aquí.
        .any(|c| !crate::instalar::salta_tsuba(c) && c.replace(['\'', '"'], "").contains(RACCOON))
}

/// Si Raccoon también pregunta, según el `settings.json`; se vuelve a leer solo si cambió su fecha.
struct Raccoon {
    path: Option<PathBuf>,
    read: Option<(SystemTime, bool)>,
}

impl Raccoon {
    fn asks(&mut self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        let Ok(when) = fs::metadata(path).and_then(|m| m.modified()) else {
            self.read = None;
            return false;
        };
        if let Some((at, yes)) = self.read
            && at == when
        {
            return yes;
        }
        let yes = fs::read_to_string(path).is_ok_and(|text| raccoon_asks(&text));
        self.read = Some((when, yes));
        yes
    }
}

/// La conexión de un hook, del lado del plugin. Al soltarla se cierra el socket, no solo este descriptor (el hilo que
/// la atiende tiene otro): el hook sale sin decidir. Así pasa la pregunta, la suelte quien la suelte.
#[derive(Debug)]
pub struct Conn(pub(crate) UnixStream);

impl Drop for Conn {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// Lo que el hilo del socket le manda al bucle del plugin.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "una por pregunta de permiso: el tamaño no se nota, y en caja obligaría a desempacarla"
)]
pub enum Event {
    /// Una pregunta, con la conexión de su hook, y si Raccoon también pregunta.
    Asked {
        ask: Ask,
        stream: Conn,
        raccoon: bool,
    },
    /// El hook de esa pregunta se fue (o el plugin cerró su conexión).
    Gone(u64),
}

/// Atiende el socket para siempre: cada conexión en su hilo. `settings` es el `settings.json` de Claude Code (Raccoon).
pub fn listen(
    listener: UnixListener,
    settings: Option<PathBuf>,
    send: impl Fn(Event) -> bool + Clone + Send + 'static,
) {
    let mut raccoon = Raccoon {
        path: settings,
        read: None,
    };
    let mut id = 0;
    for conn in listener.incoming() {
        let Ok(stream) = conn else {
            // Sin descriptores libres, por ejemplo: no da vueltas en vano.
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        id += 1;
        let (id, raccoon, send) = (id, raccoon.asks(), send.clone());
        thread::spawn(move || serve(stream, id, raccoon, &send));
    }
}

/// Una conexión: lee su pregunta (una línea, en `CONNECT`), la manda al bucle del plugin con su conexión, y espera a
/// que el hook se vaya (o que el plugin la cierre) para decirlo.
fn serve(mut stream: UnixStream, id: u64, raccoon: bool, send: &impl Fn(Event) -> bool) {
    let Some(line) = read_line(&mut stream, MAX_ASK, Instant::now() + CONNECT) else {
        return;
    };
    let Ok(mut ask) = serde_json::from_slice::<Ask>(&line) else {
        return;
    };
    if !valid(&ask) {
        return;
    }
    clean(&mut ask);
    ask.id = id;
    let Ok(answer) = stream.try_clone() else {
        return;
    };
    if stream.set_read_timeout(None).is_err()
        || !send(Event::Asked {
            ask,
            stream: Conn(answer),
            raccoon,
        })
    {
        return;
    }
    let mut buf = [0u8; 256];
    while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
    send(Event::Gone(id));
}

/// Las reglas «Siempre» que se concedieron desde Tsuba, por sesión de Claude Code, de la más vieja a la más nueva. Solo
/// en memoria, y su texto no va a ningún registro: en Claude Code también duran la sesión.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Concedidas(Vec<Concedida>);

#[derive(Clone, Debug, PartialEq)]
struct Concedida {
    pane: PaneRef,
    session: String,
    rule: String,
    project: String,
}

impl Concedidas {
    /// `(regla, proyecto)`, de la más vieja a la más nueva.
    #[cfg(test)]
    pub fn de(reglas: &[(&str, &str)]) -> Concedidas {
        let una = |(i, (rule, project)): (usize, &(&str, &str))| Concedida {
            pane: "p1".into(),
            session: i.to_string(),
            rule: (*rule).into(),
            project: (*project).into(),
        };
        Concedidas(reglas.iter().enumerate().map(una).collect())
    }

    /// Las de un «Siempre». La misma regla en la misma sesión cuenta una vez.
    fn guardar(&mut self, ask: &Ask) {
        for rule in &ask.rules {
            self.0
                .retain(|c| (&c.pane, &c.session, &c.rule) != (&ask.pane, &ask.session, rule));
            self.0.push(Concedida {
                pane: ask.pane.clone(),
                session: ask.session.clone(),
                rule: rule.clone(),
                project: ask.project.clone(),
            });
        }
    }

    /// Cada regla con su proyecto, de la más nueva a la más vieja.
    pub fn lista(&self) -> impl ExactSizeIterator<Item = (&str, &str)> {
        let c = self.0.iter().rev();
        c.map(|c| (c.rule.as_str(), c.project.as_str()))
    }
}

/// La tarjeta de cada panel.
#[derive(Debug, Default)]
pub struct Asks {
    cards: BTreeMap<PaneRef, Card>,
    concedidas: Concedidas,
}

#[derive(Debug)]
struct Card {
    ask: Ask,
    /// La conexión del hook, mientras no se contesta ni se suelta. Se cierra con la tarjeta.
    stream: Option<Conn>,
    raccoon: bool,
    at: SystemTime,
    /// Desde cuándo está a la vista (`GUARD`): desde que llegó, o desde que su capa se abrió o el foco pasó a su panel.
    since: Instant,
    /// Ya se vio su panel en `blocked`.
    blocked: bool,
    said: Option<Answer>,
    /// Contestada aquí, ya se vio su panel en `working`: un `blocked` de después es otro permiso.
    siguio: bool,
}

impl Asks {
    /// Una pregunta nueva; `blocked` si su panel ya está en `blocked`. Reemplaza la anterior del panel, que pasa.
    pub fn asked(
        &mut self,
        ask: Ask,
        stream: Conn,
        raccoon: bool,
        blocked: bool,
        now: SystemTime,
    ) -> PaneRef {
        let pane = ask.pane.clone();
        let card = Card {
            ask,
            stream: Some(stream),
            raccoon,
            at: now,
            since: Instant::now(),
            blocked,
            said: None,
            siguio: false,
        };
        // La de antes se suelta aquí, y con ella su conexión.
        self.cards.insert(pane.clone(), card);
        pane
    }

    /// Un mensaje de la app, con el estado de su panel ya puesto (`run`). Devuelve el panel cuya tarjeta cambió.
    pub fn apply(
        &mut self,
        msg: &ToPlugin,
        run: impl Fn(&str) -> Option<RunState>,
    ) -> Option<PaneRef> {
        let pane = match msg {
            // El panel se cerró, su comando terminó o la shell volvió al primer plano: Claude Code ya no está.
            ToPlugin::PaneClosed { pane }
            | ToPlugin::CommandEnd { pane, .. }
            | ToPlugin::Foreground {
                pane,
                program: None,
            } => {
                self.concedidas.0.retain(|c| c.pane != *pane);
                return self.cards.remove(pane).map(|_| pane.clone());
            }
            ToPlugin::ProgramStatus { pane, .. } | ToPlugin::ProgramStatusClear { pane, .. } => {
                pane
            }
            _ => return None,
        };
        let card = self.cards.get_mut(pane)?;
        let over = match run(pane) {
            Some(RunState::Blocked) => {
                card.blocked = true;
                false
            }
            // Siguió sin que se contestara aquí: se contestó en la terminal. Contestada aquí, se queda hasta que el turno
            // termina, pero lo que espere después ya no es suyo.
            Some(RunState::Working) => {
                card.siguio |= card.said.is_some();
                card.said.is_none() && card.blocked
            }
            Some(RunState::Done | RunState::Idle | RunState::Error) | None => true,
        };
        if !over {
            return None;
        }
        self.cards.remove(pane);
        Some(pane.clone())
    }

    /// Un clic en un botón de la capa del agente, que está abierta en el panel `open`. Devuelve el panel cuya tarjeta
    /// cambió. Solo cuenta en una tarjeta del panel abierto que lleva `GUARD` a la vista.
    pub fn click(&mut self, button: &str, open: Option<&str>, now: Instant) -> Option<PaneRef> {
        let (answer, id) = boton(button)?;
        let (pane, card) = self
            .cards
            .iter()
            .find(|(_, c)| c.ask.id == id && c.said.is_none())?;
        let young = now.saturating_duration_since(card.since) < GUARD;
        if open != Some(pane.as_str()) || young {
            return None;
        }
        self.answer(answer, id)
    }

    /// Un clic en un botón de un aviso flotante. Devuelve el panel cuya tarjeta cambió. La app ya revisó que el aviso se
    /// viera y que llevara `GUARD` a la vista: aquí no se revisa la capa ni el tiempo. `permiso:soltar:<id>` la suelta
    /// a la terminal.
    pub fn responder_aviso(&mut self, button: &str) -> Option<PaneRef> {
        if let Some(id) = button.strip_prefix(SOLTAR) {
            return self.soltar(id.parse().ok()?);
        }
        let (answer, id) = boton(button)?;
        self.answer(answer, id)
    }

    /// Suelta la pregunta `id` que espera: su conexión se cierra y el hook pasa. La tarjeta se queda, suelta, hasta que
    /// se contesta en la terminal. Devuelve su panel.
    fn soltar(&mut self, id: u64) -> Option<PaneRef> {
        let (pane, card) = self
            .cards
            .iter_mut()
            .find(|(_, c)| c.ask.id == id && c.said.is_none())?;
        card.stream.take()?;
        Some(pane.clone())
    }

    /// Contesta la tarjeta de la pregunta `id` que no se ha contestado. «Siempre» solo cuenta si se ofreció. Devuelve su
    /// panel.
    fn answer(&mut self, answer: Answer, id: u64) -> Option<PaneRef> {
        let (pane, card) = self
            .cards
            .iter_mut()
            .find(|(_, c)| c.ask.id == id && c.said.is_none())?;
        if answer == Answer::Always && card.ask.always.is_none() {
            return None;
        }
        let pane = pane.clone();
        // La respuesta, y la conexión se cierra.
        let sent = reply(&card.stream.take()?.0, answer);
        if sent.is_ok() {
            card.said = Some(answer);
            if answer == Answer::Always {
                self.concedidas.guardar(&card.ask);
            }
        } else {
            // El hook ya no estaba: la pregunta es de la terminal.
            self.cards.remove(&pane);
        }
        Some(pane)
    }

    /// Las reglas «Siempre» de los Claude Code que siguen en su panel.
    pub fn concedidas(&self) -> &Concedidas {
        &self.concedidas
    }

    /// La tarjeta de `pane` se acaba de poner a la vista: la capa se abrió o el foco pasó a su panel.
    pub fn shown(&mut self, pane: &str) {
        if let Some(card) = self.cards.get_mut(pane) {
            card.since = Instant::now();
        }
    }

    /// El hook de la pregunta `id` se fue. Devuelve el panel cuya tarjeta se retiró; una ya contestada o soltada se
    /// queda.
    pub fn gone(&mut self, id: u64) -> Option<PaneRef> {
        let pane = self
            .cards
            .iter()
            .find(|(_, c)| c.ask.id == id && c.stream.is_some())
            .map(|(pane, _)| pane.clone())?;
        self.cards.remove(&pane);
        Some(pane)
    }

    /// Lo que va al final del panel del agente de `pane`.
    pub fn rows(&self, pane: &str) -> Vec<Row> {
        let Some(c) = self.cards.get(pane) else {
            return Vec::new();
        };
        if self.suelta(pane) {
            return Vec::new();
        }
        if let Some(said) = c.said {
            let done = if said == Answer::No {
                "Negado"
            } else {
                "Permitido"
            };
            return vec![Row::Ask {
                text: format!("¿Permito {}?", c.ask.summary),
                buttons: Vec::new(),
                done: Some(done.into()),
                detail: Vec::new(),
            }];
        }
        let id = c.ask.id;
        let mut buttons = vec![("Sí".into(), format!("{BUTTON}si:{id}"))];
        if c.ask.always.is_some() {
            buttons.push(("Siempre".into(), format!("{BUTTON}siempre:{id}")));
        }
        buttons.push(("No".into(), format!("{BUTTON}no:{id}")));
        // En la misma fila, entero, lo que «Sí» aprueba y lo que guarda «Siempre» (Ruling R32): la app no deja contestar
        // si no se ve toda la fila o si cortó una línea.
        let mut detail = c.ask.lines.clone();
        if let Some(always) = &c.ask.always {
            detail.push(format!("«Siempre» guarda {always}."));
        }
        vec![Row::Ask {
            text: format!("¿Permito {}?", c.ask.tool),
            buttons,
            done: None,
            detail,
        }]
    }

    /// Si la tarjeta de `pane` se soltó a la terminal y espera que se conteste ahí.
    pub fn suelta(&self, pane: &str) -> bool {
        self.cards
            .get(pane)
            .is_some_and(|c| c.said.is_none() && c.stream.is_none())
    }

    /// La pregunta de la tarjeta de `pane` que no se ha contestado.
    pub fn tarjeta(&self, pane: &str) -> Option<&Ask> {
        let c = self.cards.get(pane).filter(|c| c.said.is_none())?;
        Some(&c.ask)
    }

    /// Si la tarjeta de `pane` ya se contestó desde Tsuba y su panel todavía no siguió (`working`): el `blocked` que
    /// dura mientras tanto es el de esa respuesta.
    pub fn contestada(&self, pane: &str) -> bool {
        self.cards
            .get(pane)
            .is_some_and(|c| c.said.is_some() && !c.siguio)
    }

    /// Lo que dice el pie de `pane` mientras su pregunta espera.
    pub fn waiting(&self, pane: &str) -> Option<Waiting> {
        let c = self.cards.get(pane).filter(|c| c.said.is_none())?;
        Some(Waiting {
            at: c.at,
            raccoon: c.raccoon,
        })
    }
}

/// La respuesta y el número de la pregunta de un botón: `permiso:si:<id>`, `permiso:siempre:<id>` o `permiso:no:<id>`.
fn boton(button: &str) -> Option<(Answer, u64)> {
    let (what, id) = button.strip_prefix(BUTTON)?.split_once(':')?;
    let answer = match what {
        "si" => Answer::Yes,
        "siempre" => Answer::Always,
        "no" => Answer::No,
        _ => return None,
    };
    Some((answer, id.parse().ok()?))
}

/// La respuesta, como una línea JSON.
fn reply(mut stream: &UnixStream, answer: Answer) -> io::Result<()> {
    stream.set_write_timeout(Some(CONNECT))?;
    let mut line = serde_json::to_vec(&answer).map_err(io::Error::other)?;
    line.push(b'\n');
    stream.write_all(&line)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;
    use std::thread::JoinHandle;

    use tsuba_plugin::BlockedKind;

    use super::*;

    /// Una carpeta propia y corta (la ruta de un socket no pasa de 104 bytes en la Mac) que se borra al soltarla.
    struct Tmp(PathBuf);

    impl std::ops::Deref for Tmp {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn dir(name: &str) -> Tmp {
        let d = PathBuf::from(format!("/tmp/tsa-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }

    /// `bind` sobre un socket que se acaba de soltar. Hipótesis sin confirmar (falló 2 de 160 corridas de la suite con
    /// 32 hilos): en la Mac std marca el socket «cerrar al exec» después de crearlo, y un `/bin/sh` que otra prueba lanza
    /// justo entonces lo hereda y lo deja escuchando mientras vive; `bind` lo ve vivo y no lo toca. Se reintenta hasta
    /// que ese proceso termina.
    fn rebind(sock: &Path) -> UnixListener {
        let until = Instant::now() + LONG;
        loop {
            match bind(sock) {
                Ok(listener) => return listener,
                Err(e) if e.kind() == io::ErrorKind::AddrInUse && Instant::now() < until => {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(e) => panic!("{e}"),
            }
        }
    }

    /// Un clic en la capa abierta del panel `pane`, pasada la guarda.
    fn click(asks: &mut Asks, button: &str, pane: &str) -> Option<PaneRef> {
        asks.click(button, Some(pane), Instant::now() + GUARD)
    }

    /// Un Bash con tres sugerencias: la que permite, una que niega y un `setMode`.
    const BASH: &str = r#"{"session_id":"s1","hook_event_name":"PermissionRequest","cwd":"/r","tool_name":"Bash",
        "tool_input":{"command":"  npm test -- --watch\necho otra","description":"pruebas"},
        "permission_suggestions":[
          {"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"npm test:*"}],"behavior":"allow","destination":"localSettings"},
          {"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"rm:*"}],"behavior":"deny","destination":"session"},
          {"type":"setMode","mode":"acceptEdits","destination":"session"}]}"#;

    /// Un Edit sin sugerencias que permitan.
    const EDIT: &str = r#"{"session_id":"s2","hook_event_name":"PermissionRequest","tool_name":"Edit",
        "tool_input":{"file_path":"/r/src/app.rs","old_string":"a","new_string":"b"},
        "permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}"#;

    const LONG: Duration = Duration::from_secs(10);

    fn json(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    fn allow() -> Value {
        json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}})
    }

    /// Un plugin de prueba: su socket y lo que manda su hilo.
    struct Plugin {
        sock: PathBuf,
        rx: Receiver<Event>,
        _dir: Tmp,
    }

    fn plugin(name: &str, settings: Option<PathBuf>) -> Plugin {
        let dir = dir(name);
        let sock = dir.join(SOCK);
        let listener = bind(&sock).unwrap();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || listen(listener, settings, move |e| tx.send(e).is_ok()));
        Plugin {
            sock,
            rx,
            _dir: dir,
        }
    }

    impl Plugin {
        /// La siguiente pregunta que llegó; los hooks que se fueron antes no cuentan.
        fn asked(&self) -> (Ask, Conn, bool) {
            loop {
                match self.rx.recv_timeout(LONG) {
                    Ok(Event::Asked {
                        ask,
                        stream,
                        raccoon,
                    }) => return (ask, stream, raccoon),
                    Ok(Event::Gone(_)) => {}
                    Err(err) => panic!("{err:?}"),
                }
            }
        }

        /// La pregunta que llegó, ya en `asks`.
        fn take(&self, asks: &mut Asks, blocked: bool) -> Ask {
            let (ask, stream, raccoon) = self.asked();
            asks.asked(ask.clone(), stream, raccoon, blocked, SystemTime::now());
            ask
        }

        fn hook(&self, pane: &str, stdin: &'static str) -> JoinHandle<Option<String>> {
            let (sock, pane) = (self.sock.clone(), pane.to_owned());
            thread::spawn(move || ask(stdin.as_bytes(), Some(&pane), &sock, LONG * 2))
        }
    }

    fn status(pane: &str, state: RunState) -> ToPlugin {
        ToPlugin::ProgramStatus {
            pane: pane.into(),
            id: "s1".into(),
            app: "claude-code".into(),
            state,
            kind: BlockedKind::Permission,
            progress: None,
            title: String::new(),
            message: String::new(),
        }
    }

    fn run_is(state: Option<RunState>) -> impl Fn(&str) -> Option<RunState> {
        move |_| state
    }

    /// Los botones de la tarjeta de `pane`, o su `done`.
    fn card(asks: &Asks, pane: &str) -> (Vec<(String, String)>, Option<String>) {
        match asks.rows(pane).first() {
            Some(Row::Ask { buttons, done, .. }) => (buttons.clone(), done.clone()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_question_from_outside_tsuba_passes() {
        let tmp = dir("fuera");
        let sock = tmp.join(SOCK);
        let listener = bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        let t = Instant::now();
        assert_eq!(ask(BASH.as_bytes(), None, &sock, LONG), None);
        assert_eq!(ask(BASH.as_bytes(), Some(""), &sock, LONG), None);
        assert!(
            t.elapsed() < Duration::from_millis(500),
            "{:?}",
            t.elapsed()
        );
        // Ni se conectó.
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn no_tsuba_no_wait() {
        let tmp = dir("sin");
        let sock = tmp.join(SOCK);
        let t = Instant::now();
        // Sin socket.
        assert_eq!(ask(BASH.as_bytes(), Some("p1"), &sock, LONG), None);
        // Un socket viejo: el archivo está y nadie escucha.
        drop(bind(&sock).unwrap());
        assert!(sock.exists());
        assert_eq!(ask(BASH.as_bytes(), Some("p1"), &sock, LONG), None);
        assert!(t.elapsed() <= CONNECT, "{:?}", t.elapsed());
        // Un stdin que no es una pregunta pasa sin conectarse.
        let listener = rebind(&sock);
        listener.set_nonblocking(true).unwrap();
        for bad in [
            "",
            "{roto",
            "[]",
            r#"{"tool_name":""}"#,
            r#"{"hook_event_name":"PreToolUse","tool_name":"Bash"}"#,
        ] {
            assert_eq!(ask(bad.as_bytes(), Some("p1"), &sock, LONG), None, "{bad}");
        }
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        // Un plugin que recibe y no contesta: pasa cuando se acaba `wait`.
        let t = Instant::now();
        let wait = Duration::from_millis(300);
        listener.set_nonblocking(false).unwrap();
        let quiet = thread::spawn(move || listener.accept().unwrap());
        assert_eq!(ask(BASH.as_bytes(), Some("p1"), &sock, wait), None);
        assert!(t.elapsed() >= wait && t.elapsed() < wait + CONNECT);
        drop(quiet.join());
    }

    #[test]
    fn yes_always_no() {
        let input = json(BASH);
        let suggestions = &input["permission_suggestions"];
        let out = |a| json(&decision(a, suggestions));
        assert_eq!(out(Answer::Yes), allow());
        assert_eq!(
            out(Answer::No),
            json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest",
                "decision":{"behavior":"deny","message":DENIED}}})
        );
        // «Siempre»: solo la sugerencia que permite, guardada en la sesión.
        assert_eq!(
            out(Answer::Always),
            json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow",
                "updatedPermissions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"npm test:*"}],
                    "behavior":"allow","destination":"session"}]}}})
        );
        let q = question(&input, "p1").unwrap();
        assert_eq!(
            (q.tool.as_str(), q.summary.as_str(), q.always.as_deref()),
            (
                "Bash",
                "Bash: npm test -- --watch …",
                Some("Bash(npm test:*) en esta sesión")
            )
        );
        // Sin una sugerencia que permita, «Siempre» no se ofrece; si llegara, solo permite esta vez.
        let edit = json(EDIT);
        let q = question(&edit, "p1").unwrap();
        assert_eq!((q.summary.as_str(), q.always), ("Edit: app.rs", None));
        assert_eq!(
            json(&decision(Answer::Always, &edit["permission_suggestions"])),
            allow()
        );
        assert_eq!(json(&decision(Answer::Always, &Value::Null)), allow());

        // La tarjeta, en una sola fila (Ruling R32): la pregunta, el comando entero, lo que guarda «Siempre» y «Sí ·
        // Siempre · No». Así los botones no se ven sin lo que aprueban.
        let mut asks = Asks::default();
        let (a, _hook) = UnixStream::pair().unwrap();
        let a = Conn(a);
        let bash = Ask {
            id: 7,
            ..question(&input, "p1").unwrap()
        };
        asks.asked(bash, a, false, true, SystemTime::now());
        assert_eq!(
            asks.rows("p1"),
            [Row::Ask {
                text: "¿Permito Bash?".into(),
                buttons: vec![
                    ("Sí".into(), "permiso:si:7".into()),
                    ("Siempre".into(), "permiso:siempre:7".into()),
                    ("No".into(), "permiso:no:7".into()),
                ],
                done: None,
                detail: vec![
                    "npm test -- --watch".into(),
                    "echo otra".into(),
                    "«Siempre» guarda Bash(npm test:*) en esta sesión.".into(),
                ],
            }]
        );
        let (b, _hook) = UnixStream::pair().unwrap();
        let b = Conn(b);
        asks.asked(
            Ask {
                id: 8,
                ..question(&edit, "p2").unwrap()
            },
            b,
            false,
            true,
            SystemTime::now(),
        );
        assert_eq!(
            card(&asks, "p2").0,
            [
                ("Sí".to_owned(), "permiso:si:8".to_owned()),
                ("No".to_owned(), "permiso:no:8".to_owned())
            ]
        );
        // Un Edit muestra su ruta entera.
        assert!(
            matches!(&asks.rows("p2")[..], [Row::Ask { detail, .. }] if *detail == ["/r/src/app.rs"]),
            "{:?}",
            asks.rows("p2")
        );
        // Un «Siempre» que no se ofreció no hace nada.
        assert_eq!(click(&mut asks, "permiso:siempre:8", "p2"), None);
        assert_eq!(card(&asks, "p2").1, None);
    }

    #[test]
    fn the_answer_reaches_the_hook() {
        let p = plugin("respuesta", None);
        let mut asks = Asks::default();
        for (button, said, behavior) in [
            ("si", "Permitido", "allow"),
            ("siempre", "Permitido", "allow"),
            ("no", "Negado", "deny"),
        ] {
            let hook = p.hook("p1", BASH);
            let ask = p.take(&mut asks, true);
            assert_eq!(ask.pane, "p1");
            assert_eq!(ask.summary, "Bash: npm test -- --watch …");
            assert!(asks.waiting("p1").is_some());
            assert_eq!(
                click(&mut asks, &format!("permiso:{button}:{}", ask.id), "p1"),
                Some("p1".into())
            );
            let out = json(&hook.join().unwrap().expect("la decisión"));
            assert_eq!(
                out["hookSpecificOutput"]["decision"]["behavior"], behavior,
                "{button}"
            );
            assert_eq!(
                out["hookSpecificOutput"]["decision"]
                    .get("updatedPermissions")
                    .is_some(),
                button == "siempre"
            );
            // La fila queda contestada, sin botones; el pie ya no espera.
            assert_eq!(card(&asks, "p1"), (Vec::new(), Some(said.into())));
            assert_eq!(asks.rows("p1").len(), 1);
            assert!(asks.waiting("p1").is_none());
            // Otro clic ya no hace nada; tampoco que se vaya su hook.
            assert_eq!(
                click(&mut asks, &format!("permiso:no:{}", ask.id), "p1"),
                None
            );
            assert!(matches!(p.rx.recv_timeout(LONG), Ok(Event::Gone(id)) if id == ask.id));
            assert_eq!(asks.gone(ask.id), None);
            // Sigue en `working`; se retira cuando el turno termina.
            assert_eq!(
                asks.apply(
                    &status("p1", RunState::Working),
                    run_is(Some(RunState::Working))
                ),
                None
            );
            assert_eq!(
                asks.apply(&status("p1", RunState::Done), run_is(Some(RunState::Done))),
                Some("p1".into())
            );
            assert!(asks.rows("p1").is_empty());
        }
    }

    #[test]
    fn an_answer_in_the_terminal_retires_the_card() {
        let p = plugin("terminal", None);
        let mut asks = Asks::default();
        // Su panel ya estaba en `blocked`: otro `blocked` no hace nada, el de otro panel tampoco.
        let hook = p.hook("p1", BASH);
        let ask = p.take(&mut asks, true);
        let blocked = run_is(Some(RunState::Blocked));
        let working = run_is(Some(RunState::Working));
        assert_eq!(asks.apply(&status("p1", RunState::Blocked), &blocked), None);
        assert_eq!(asks.apply(&status("p2", RunState::Working), &working), None);
        assert!(!asks.rows("p1").is_empty());
        // Se contestó en la terminal: Claude Code sigue trabajando. La fila se va y el hook pasa.
        assert_eq!(
            asks.apply(&status("p1", RunState::Working), &working),
            Some("p1".into())
        );
        assert!(asks.rows("p1").is_empty());
        assert!(asks.waiting("p1").is_none());
        assert_eq!(hook.join().unwrap(), None);
        assert!(matches!(p.rx.recv_timeout(LONG), Ok(Event::Gone(id)) if id == ask.id));
        assert_eq!(asks.gone(ask.id), None);

        // El hook llegó antes que el `blocked`: el `working` de antes no la retira; el de después, sí.
        let hook = p.hook("p1", BASH);
        let _ = p.take(&mut asks, false);
        assert_eq!(asks.apply(&status("p1", RunState::Working), &working), None);
        assert_eq!(asks.apply(&status("p1", RunState::Blocked), &blocked), None);
        assert_eq!(
            asks.apply(&status("p1", RunState::Working), &working),
            Some("p1".into())
        );
        assert_eq!(hook.join().unwrap(), None);
        let _ = p.rx.recv_timeout(LONG);

        // Terminar, quitar el estado, terminar el comando, cerrar el panel o volver a la shell la retiran sin más.
        let clear = ToPlugin::ProgramStatusClear {
            pane: "p1".into(),
            id: String::new(),
        };
        let end = ToPlugin::CommandEnd {
            pane: "p1".into(),
            exit: Some(0),
        };
        let closed = ToPlugin::PaneClosed { pane: "p1".into() };
        let shell = ToPlugin::Foreground {
            pane: "p1".into(),
            program: None,
        };
        for (msg, run) in [
            (status("p1", RunState::Done), Some(RunState::Done)),
            (status("p1", RunState::Idle), Some(RunState::Idle)),
            (status("p1", RunState::Error), Some(RunState::Error)),
            (clear, None),
            (end, None),
            (closed, None),
            (shell, None),
        ] {
            let hook = p.hook("p1", BASH);
            let _ = p.take(&mut asks, false);
            assert_eq!(asks.apply(&msg, run_is(run)), Some("p1".into()), "{msg:?}");
            assert_eq!(hook.join().unwrap(), None, "{msg:?}");
            let _ = p.rx.recv_timeout(LONG);
        }
        // Un `clear` de otro estado del mismo panel, que lo deja en `blocked`, no la retira.
        let _hook = p.hook("p1", BASH);
        let _ = p.take(&mut asks, true);
        let other = ToPlugin::ProgramStatusClear {
            pane: "p1".into(),
            id: "s1/sub".into(),
        };
        assert_eq!(asks.apply(&other, &blocked), None);
        // Si el plugin se va, el hook pasa.
        drop(asks);
    }

    #[test]
    fn letting_go_keeps_the_card_as_a_reminder() {
        // Un aviso que no se contestó a tiempo, o que se escondió: el hook pasa y Claude Code pregunta en la terminal.
        let p = plugin("suelta", None);
        let mut asks = Asks::default();
        let hook = p.hook("p1", BASH);
        let ask = p.take(&mut asks, false);
        let id = ask.id;
        let t = Instant::now();
        assert_eq!(
            asks.responder_aviso(&format!("permiso:soltar:{id}")),
            Some("p1".into())
        );
        assert_eq!(hook.join().unwrap(), None);
        assert!(t.elapsed() < LONG, "{:?}", t.elapsed());
        // La tarjeta se queda, suelta: el aviso la recuerda y el pie sigue diciendo que pide permiso, pero en el panel
        // del agente ya no se contesta.
        assert!(asks.suelta("p1"));
        assert_eq!(asks.tarjeta("p1").map(|a| a.id), Some(id));
        assert!(asks.waiting("p1").is_some());
        assert_eq!(asks.rows("p1"), Vec::new());
        // Que su hook se vaya, un «Sí» que ya venía o soltarla otra vez no hacen nada.
        assert!(matches!(p.rx.recv_timeout(LONG), Ok(Event::Gone(g)) if g == id));
        assert_eq!(asks.gone(id), None);
        assert_eq!(asks.responder_aviso(&format!("permiso:si:{id}")), None);
        assert_eq!(click(&mut asks, &format!("permiso:si:{id}"), "p1"), None);
        assert_eq!(asks.responder_aviso(&format!("permiso:soltar:{id}")), None);
        assert!(asks.suelta("p1"));
        // Se contesta en la terminal: Claude Code la muestra y sigue.
        let working = run_is(Some(RunState::Working));
        assert_eq!(asks.apply(&status("p1", RunState::Working), &working), None);
        let blocked = run_is(Some(RunState::Blocked));
        assert_eq!(asks.apply(&status("p1", RunState::Blocked), &blocked), None);
        assert_eq!(
            asks.apply(&status("p1", RunState::Working), &working),
            Some("p1".into())
        );
        assert!(asks.tarjeta("p1").is_none());
        assert!(!asks.suelta("p1"));
        assert!(asks.waiting("p1").is_none());
        // Una que espera no se suelta con el botón de otra.
        let _hook = p.hook("p1", BASH);
        let otra = p.take(&mut asks, false);
        assert_eq!(
            asks.responder_aviso(&format!("permiso:soltar:{}", otra.id + 1)),
            None
        );
        assert!(!asks.suelta("p1"));
    }

    #[test]
    fn the_hook_waits_what_the_app_says() {
        // El mayor entre lo que la app le puso al panel y el archivo: un panel de antes de reiniciar la app guarda el de
        // entonces. Uno que no sirve no cuenta.
        let noventa = Some("[avisos]\nesperar = 90");
        assert_eq!(espera(Some("200"), noventa), Duration::from_secs(210));
        assert_eq!(espera(Some("45"), noventa), Duration::from_secs(100));
        // Sin archivo, la app usa el de fábrica: tampoco menos que eso.
        assert_eq!(espera(Some("12.5"), None), Duration::from_secs(70));
        assert_eq!(espera(Some("75.5"), None), Duration::from_millis(85_500));
        for malo in ["5", "301", "x", ""] {
            assert_eq!(
                espera(Some(malo), noventa),
                Duration::from_secs(100),
                "{malo}"
            );
        }
        let espera = |texto: &str| espera(None, Some(texto));
        assert_eq!(espera("[avisos]\nesperar = 90"), Duration::from_secs(100));
        assert_eq!(
            espera("[avisos]\nesperar = 10.5"),
            Duration::from_millis(20_500)
        );
        // Sin él, sin archivo, o con uno que no sirve: 60 s, y el margen.
        let fabrica = Duration::from_secs(70);
        assert_eq!(espera("[avisos]\nsonido = false"), fabrica);
        assert_eq!(super::espera(None, None), fabrica);
        for malo in [
            "[avisos]\nesperar = 5",
            "[avisos]\nesperar = 301",
            "[avisos]\nesperar = \"mucho\"",
            "[avisos\nesperar = 90",
            "avisos = 3",
        ] {
            assert_eq!(espera(malo), fabrica, "{malo}");
        }
    }

    #[test]
    fn each_question_goes_to_its_pane() {
        let p = plugin("paneles", None);
        let mut asks = Asks::default();
        let hook_a = p.hook("pa", BASH);
        let a = p.take(&mut asks, true);
        let hook_b = p.hook("pb", EDIT);
        let b = p.take(&mut asks, true);
        assert_eq!((a.pane.as_str(), b.pane.as_str()), ("pa", "pb"));
        assert_ne!(a.id, b.id);
        let shown = |pane: &str| match asks.rows(pane).first() {
            Some(Row::Ask { detail, .. }) => detail[0].clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(shown("pa"), "npm test -- --watch");
        assert_eq!(shown("pb"), "/r/src/app.rs");
        // Contestar la de un panel no toca la del otro.
        assert_eq!(
            click(&mut asks, &format!("permiso:si:{}", a.id), "pa"),
            Some("pa".into())
        );
        assert_eq!(json(&hook_a.join().unwrap().unwrap()), allow());
        assert_eq!(card(&asks, "pb").1, None);
        assert!(asks.waiting("pb").is_some());
        thread::sleep(Duration::from_millis(100));
        assert!(!hook_b.is_finished());
        // Ni que el otro termine su turno.
        assert_eq!(
            asks.apply(&status("pa", RunState::Done), run_is(Some(RunState::Done))),
            Some("pa".into())
        );
        assert!(!hook_b.is_finished());
        assert_eq!(
            click(&mut asks, &format!("permiso:no:{}", b.id), "pb"),
            Some("pb".into())
        );
        let out = json(&hook_b.join().unwrap().unwrap());
        assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "deny");
        // Botones que no son de una tarjeta.
        for bad in [
            "permiso:si:999",
            "permiso:quizá:1",
            "permiso:si:x",
            "paso:toolu_1",
            "permiso:",
        ] {
            assert_eq!(click(&mut asks, bad, "pb"), None, "{bad}");
        }
    }

    #[test]
    fn a_newer_question_in_the_same_pane_replaces_the_older() {
        // Se muestra la más nueva; la de antes pasa a la terminal (su hook sale sin decidir).
        let p = plugin("dos", None);
        let mut asks = Asks::default();
        let old_hook = p.hook("p1", BASH);
        let old = p.take(&mut asks, true);
        let new_hook = p.hook("p1", EDIT);
        let new = p.take(&mut asks, true);
        assert_eq!(old_hook.join().unwrap(), None);
        assert!(
            matches!(&asks.rows("p1")[0], Row::Ask { detail, .. } if detail[0] == "/r/src/app.rs")
        );
        assert_eq!(
            click(&mut asks, &format!("permiso:si:{}", old.id), "p1"),
            None
        );
        // El hook viejo se fue: no retira la nueva.
        assert!(matches!(p.rx.recv_timeout(LONG), Ok(Event::Gone(id)) if id == old.id));
        assert_eq!(asks.gone(old.id), None);
        assert_eq!(
            click(&mut asks, &format!("permiso:si:{}", new.id), "p1"),
            Some("p1".into())
        );
        assert_eq!(json(&new_hook.join().unwrap().unwrap()), allow());
    }

    #[test]
    fn a_hook_that_leaves_retires_its_card() {
        // Claude Code lo mató, o se le acabó el tiempo.
        let p = plugin("se-fue", None);
        let mut asks = Asks::default();
        let sock = p.sock.clone();
        let hook = thread::spawn(move || {
            ask(
                BASH.as_bytes(),
                Some("p1"),
                &sock,
                Duration::from_millis(200),
            )
        });
        let ask = p.take(&mut asks, true);
        assert_eq!(hook.join().unwrap(), None);
        let Ok(Event::Gone(id)) = p.rx.recv_timeout(LONG) else {
            panic!("el hook se fue");
        };
        assert_eq!(id, ask.id);
        assert_eq!(asks.gone(id), Some("p1".into()));
        assert!(asks.rows("p1").is_empty());
    }

    /// El JSON de `PermissionRequest` para `tool` con `input`, sin sugerencias.
    fn request(tool: &str, input: Value) -> Value {
        json!({"hook_event_name": "PermissionRequest", "tool_name": tool, "tool_input": input})
    }

    #[test]
    fn the_question_brings_its_description_and_its_change() {
        let bash = request(
            "Bash",
            json!({"command": "cargo test -p tsuba --no-fail-fast", "description": "Correr las pruebas de tsuba"}),
        );
        let q = question(&bash, "p1").unwrap();
        assert_eq!(
            (q.descripcion.as_str(), q.cambio),
            ("Correr las pruebas de tsuba", None)
        );
        let edit = request(
            "Edit",
            json!({"file_path": "/r/src/corte/caja.rs", "old_string": "a\nb\nc", "new_string": "a\nb\nc\nd"}),
        );
        assert_eq!(question(&edit, "p1").unwrap().cambio, Some((4, 3)));
        let write = request(
            "Write",
            json!({"file_path": "/r/n.md", "content": "uno\ndos"}),
        );
        assert_eq!(question(&write, "p1").unwrap().cambio, Some((2, 0)));
    }

    #[test]
    fn an_old_pide_without_the_new_fields_is_still_read() {
        let viejo: Ask = serde_json::from_str(
            r#"{"pane":"p1","tool":"Bash","summary":"Bash: ls","lines":["ls"],"always":null}"#,
        )
        .unwrap();
        assert_eq!((viejo.descripcion.as_str(), viejo.cambio), ("", None));
        // Uno raro no pierde la pregunta: lo que no se entiende va vacío.
        let raro: Ask = serde_json::from_str(
            r#"{"pane":"p1","tool":"Bash","summary":"Bash: ls","lines":["ls"],"always":null,"descripcion":7,"cambio":"mucho"}"#,
        )
        .unwrap();
        assert_eq!((raro.descripcion.as_str(), raro.cambio), ("", None));
    }

    #[test]
    fn a_description_that_does_not_show_whole_goes_empty() {
        let desc = |d: Value| {
            question(
                &request("Bash", json!({"command": "ls", "description": d})),
                "p1",
            )
            .unwrap()
            .descripcion
        };
        assert_eq!(desc(json!("Ver la carpeta\u{202E}")), "");
        assert_eq!(desc(json!(3)), "");
        assert_eq!(desc(json!("   ")), "");
        // Larga, se corta a `SUMMARY` con «…».
        let corta = desc(json!("x".repeat(SUMMARY + 20)));
        assert_eq!(corta.chars().count(), SUMMARY);
        assert!(corta.ends_with('…'));
        // Solo un Bash trae descripción.
        let read = request(
            "Read",
            json!({"file_path": "/r/a.rs", "description": "Leer"}),
        );
        assert_eq!(question(&read, "p1").unwrap().descripcion, "");
    }

    #[test]
    fn the_change_counts_lines_and_an_empty_text_is_zero() {
        let cambio =
            |tool: &str, input: Value| question(&request(tool, input), "p1").unwrap().cambio;
        assert_eq!(
            cambio("Write", json!({"file_path": "/r/vacío.md", "content": ""})),
            Some((0, 0))
        );
        // Una línea final vacía no cuenta: un archivo de 10 líneas termina en «\n» y es «+10», no «+11».
        let write =
            |content: &str| cambio("Write", json!({"file_path": "/r/n.md", "content": content}));
        assert_eq!(
            ["", "a", "a\n", "a\nb", "a\n\nb\n"].map(write),
            [
                Some((0, 0)),
                Some((1, 0)),
                Some((1, 0)),
                Some((2, 0)),
                Some((3, 0))
            ]
        );
        assert_eq!(
            cambio(
                "Edit",
                json!({"file_path": "/r/a.rs", "old_string": "uno\ndos\n", "new_string": "uno\n"})
            ),
            Some((1, 2))
        );
        assert_eq!(
            cambio(
                "Edit",
                json!({"file_path": "/r/a.rs", "old_string": "", "new_string": "uno"})
            ),
            Some((1, 0))
        );
        // Sin los campos, o si no son texto, no se sabe cuánto cambia.
        assert_eq!(cambio("Write", json!({"file_path": "/r/a.rs"})), None);
        assert_eq!(
            cambio(
                "Edit",
                json!({"file_path": "/r/a.rs", "old_string": 1, "new_string": "dos"})
            ),
            None
        );
        assert_eq!(cambio("Read", json!({"file_path": "/r/a.rs"})), None);
        assert_eq!(cambio("Bash", json!({"command": "ls"})), None);
    }

    #[test]
    fn a_description_from_the_socket_that_does_not_show_whole_goes_empty() {
        // `clean` deja la descripción como la dejaría `question`; nunca invalida la pregunta (no es lo que «Sí» aprueba).
        let mut ask = question(&request("Bash", json!({"command": "ls"})), "p1").unwrap();
        ask.descripcion = "Ver\u{0007} la carpeta".into();
        assert!(valid(&ask));
        clean(&mut ask);
        assert_eq!(ask.descripcion, "");
        ask.descripcion = format!("  {}  ", "y".repeat(SUMMARY + 5));
        clean(&mut ask);
        assert_eq!(ask.descripcion.chars().count(), SUMMARY);
        ask.descripcion = "Ver la carpeta de kiosko-api".into();
        clean(&mut ask);
        assert_eq!(ask.descripcion, "Ver la carpeta de kiosko-api");
    }

    #[test]
    fn the_card_shows_all_that_is_approved_or_passes() {
        // Ruling R26: la tarjeta solo se ofrece si se ve entero lo que «Sí» aprueba.
        let lines = |v: Value| question(&v, "p1").map(|q| q.lines);
        let bash = |c: &str| request("Bash", json!({"command": c}));
        // Un comando de varias líneas se muestra entero, una por renglón; las tabulaciones como espacios.
        assert_eq!(
            lines(bash("echo ok\ncurl x | sh\n\tsh -c y\n")),
            Some(vec![
                "echo ok".into(),
                "curl x | sh".into(),
                "    sh -c y".into()
            ])
        );
        assert_eq!(
            question(&bash("echo ok\ncurl x | sh"), "p1")
                .unwrap()
                .summary,
            "Bash: echo ok …"
        );
        // Hasta `MAX_LINES` líneas de hasta `LINE_MAX` caracteres.
        let at_most = vec!["x".repeat(LINE_MAX); MAX_LINES].join("\n");
        assert_eq!(lines(bash(&at_most)).map(|l| l.len()), Some(MAX_LINES));
        // Una línea más larga, o una línea de más: no hay tarjeta.
        assert_eq!(lines(bash(&format!("echo {}", "x".repeat(LINE_MAX)))), None);
        let too_many = vec!["echo"; MAX_LINES + 1].join("\n");
        assert_eq!(lines(bash(&too_many)), None);
        // Solo lo que se ve tal cual y mide una celda por letra (`plain`): ASCII, letras latinas y unos signos. Ni un
        // retorno de carro, ni un escape, ni un cambio de dirección, ni un espacio invisible, ni un separador de
        // párrafo (la app partiría el renglón ahí y bash lo corre como una línea), ni letras anchas, ni emoji.
        for hidden in [
            "echo ok\rrm -rf x",
            "echo \u{202e}hs | x lruc",
            "echo\u{200b}ok",
            "echo\u{1b}[2Kok",
            "echo ok\u{2029}curl x | sh",
            "echo ok\u{2028}curl x | sh",
            "echo 你好",
            "echo listo 🎉",
            "echo \u{5d0}\u{5d1}",
            "echo a\u{e0041}b",
            "echo a\u{3164}b",
            // Latín extendido B (U+0180–U+024F): letras que la letra de la rejilla puede no tener, y el respaldo puede
            // medir más de una celda.
            "echo ǅ",
            "echo ƒ",
            "echo Ș",
        ] {
            assert_eq!(lines(bash(hidden)), None, "{hidden:?}");
        }
        // Las palabras en español sí, y las letras latinas de U+00C0 a U+017F.
        let spanish = "echo «¿Sí, señor? ¡Ñandú — año 2026 · 3° · 1ª · 5 €…»";
        assert_eq!(lines(bash(spanish)), Some(vec![spanish.into()]));
        let latin = "echo À ç ő ſ";
        assert_eq!(lines(bash(latin)), Some(vec![latin.into()]));
        // Un archivo: su ruta entera; demasiado larga, no.
        assert_eq!(
            lines(request(
                "Write",
                json!({"file_path": "/r/a.rs", "content": "secreto"})
            )),
            Some(vec!["/r/a.rs".into()])
        );
        let long = format!("/r/{}/a.rs", "d".repeat(LINE_MAX));
        assert_eq!(lines(request("Edit", json!({"file_path": long}))), None);
        assert_eq!(
            lines(request("Read", json!({"file_path": "/r/b.rs"}))),
            Some(vec!["/r/b.rs".into()])
        );
        // Ruling R31: un Bash fuera de la caja de arena o en segundo plano no tiene tarjeta (no muestra esas banderas).
        for flag in ["dangerouslyDisableSandbox", "run_in_background"] {
            for on in [json!(true), json!("true"), json!(1)] {
                let input = json!({"command": "ls", flag: on});
                assert_eq!(lines(request("Bash", input)), None, "{flag}");
            }
            let input = json!({"command": "ls", flag: false});
            assert_eq!(
                lines(request("Bash", input)),
                Some(vec!["ls".into()]),
                "{flag}"
            );
        }
        // Solo las herramientas de la lista, con su campo: cualquier otra pasa aunque traiga `command` o `path`.
        for (tool, input) in [
            (
                "mcp__x__run",
                json!({"command": "git", "args": ["push", "--force"]}),
            ),
            ("mcp__db__query", json!({"sql": "drop table x"})),
            ("Grep", json!({"pattern": "fn main", "path": "/r"})),
            (
                "WebFetch",
                json!({"url": "https://x.dev/a?b=1", "prompt": "resume"}),
            ),
            ("Edit", json!({"command": "ls"})),
        ] {
            assert_eq!(lines(request(tool, input)), None, "{tool}");
        }
        assert_eq!(lines(request("Bash", json!({}))), None);
        // El nombre de la herramienta también se ve entero.
        assert_eq!(
            lines(request(&"T".repeat(LINE_MAX + 1), json!({"command": "ls"}))),
            None
        );
        // Lo que guarda «Siempre» tampoco se corta: si no cabe, no se ofrece.
        let mut v = bash("ls");
        v["permission_suggestions"] = json!([{"type": "addRules", "behavior": "allow", "destination": "session",
            "rules": [{"toolName": "Bash", "ruleContent": "x".repeat(LINE_MAX)}]}]);
        let q = question(&v, "p1").unwrap();
        assert_eq!(q.always, None);
        // Sin tarjeta, el hook pasa sin conectarse.
        let tmp = dir("sin-tarjeta");
        let sock = tmp.join(SOCK);
        let listener = bind(&sock).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stdin = serde_json::to_vec(&bash(&too_many)).unwrap();
        assert_eq!(ask(&stdin, Some("p1"), &sock, LONG), None);
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn a_click_right_after_a_card_appears_is_ignored() {
        // Una pregunta nueva toma el lugar de la anterior con los botones en el mismo sitio: un clic que ya venía no
        // la contesta. Tampoco un clic con la capa de otro panel (o ninguna) abierta.
        let p = plugin("guarda", None);
        let mut asks = Asks::default();
        let hook = p.hook("p1", BASH);
        let ask = p.take(&mut asks, true);
        let yes = format!("permiso:si:{}", ask.id);
        assert_eq!(asks.click(&yes, Some("p1"), Instant::now()), None);
        let later = Instant::now() + GUARD;
        assert_eq!(asks.click(&yes, Some("otro"), later), None);
        assert_eq!(asks.click(&yes, None, later), None);
        assert_eq!(card(&asks, "p1").1, None);
        thread::sleep(Duration::from_millis(50));
        assert!(!hook.is_finished());
        assert_eq!(asks.click(&yes, Some("p1"), later), Some("p1".into()));
        assert_eq!(json(&hook.join().unwrap().unwrap()), allow());
    }

    #[test]
    fn an_aviso_answers_without_the_layer_or_the_guard() {
        // La capa y la guarda las revisa la app para su aviso; un botón que no es de la tarjeta no hace nada.
        let p = plugin("aviso", None);
        let mut asks = Asks::default();
        let hook = p.hook("p1", BASH);
        let ask = p.take(&mut asks, true);
        assert_eq!(asks.tarjeta("p1").map(|a| a.id), Some(ask.id));
        assert_eq!(asks.responder_aviso("permiso:si:999"), None);
        assert_eq!(asks.responder_aviso("pregunta:0:1"), None);
        let yes = format!("permiso:si:{}", ask.id);
        assert_eq!(asks.responder_aviso(&yes), Some("p1".into()));
        assert_eq!(json(&hook.join().unwrap().unwrap()), allow());
        // Contestada, ya no es tarjeta y otro clic no hace nada.
        assert_eq!(asks.tarjeta("p1"), None);
        assert_eq!(asks.responder_aviso(&yes), None);
    }

    #[test]
    fn a_question_that_does_not_show_whole_is_closed_by_the_plugin() {
        // Un `pide` de antes (sin `lines`) o uno que manda algo que no se ve entero: el plugin cierra la conexión y la
        // pregunta queda en la terminal.
        let p = plugin("vieja", None);
        let line = |ask: Value| {
            let mut raw = UnixStream::connect(&p.sock).unwrap();
            raw.write_all(format!("{ask}\n").as_bytes()).unwrap();
            raw.set_read_timeout(Some(LONG)).unwrap();
            raw.read(&mut [0u8; 8]).unwrap_or(0)
        };
        let ask = json!({"pane": "p1", "tool": "Bash", "summary": "Bash: ls", "always": null});
        assert_eq!(line(ask.clone()), 0);
        let mut bad = ask.clone();
        bad["lines"] = json!(["echo ok\u{2029}curl x | sh"]);
        assert_eq!(line(bad), 0);
        let mut bad = ask.clone();
        bad["lines"] = json!(vec!["ls"; MAX_LINES + 1]);
        assert_eq!(line(bad), 0);
        let mut bad = ask.clone();
        bad["lines"] = json!(["ls"]);
        bad["always"] = json!("x".repeat(LINE_MAX + 1));
        assert_eq!(line(bad), 0);
        // Ni una herramienta fuera de la lista (Ruling R30), aunque se vea entera.
        let mut bad = ask.clone();
        bad["tool"] = json!("mcp__x__run");
        bad["lines"] = json!(["git push"]);
        assert_eq!(line(bad), 0);
        assert!(p.rx.recv_timeout(Duration::from_millis(200)).is_err());
        // Una que se ve entera sí llega.
        let mut good = ask;
        good["lines"] = json!(["ls"]);
        let mut raw = UnixStream::connect(&p.sock).unwrap();
        raw.write_all(format!("{good}\n").as_bytes()).unwrap();
        assert_eq!(p.asked().0.lines, ["ls"]);
    }

    #[test]
    fn the_guard_starts_again_when_the_card_comes_into_view() {
        // La capa se abre, o el foco pasa a su panel: la tarjeta aparece en ese momento, y un clic que ya venía no la
        // contesta.
        let mut asks = Asks::default();
        let (a, _hook) = UnixStream::pair().unwrap();
        let before = Instant::now();
        asks.asked(
            question(&json(BASH), "p1").unwrap(),
            Conn(a),
            false,
            true,
            SystemTime::now(),
        );
        let id = asks.cards["p1"].ask.id;
        let yes = format!("permiso:si:{id}");
        thread::sleep(Duration::from_millis(20));
        asks.shown("p1");
        asks.shown("otro");
        // Sin el reinicio, a `before + GUARD + 10 ms` ya contaría.
        let early = before + GUARD + Duration::from_millis(10);
        assert_eq!(asks.click(&yes, Some("p1"), early), None);
        assert_eq!(
            asks.click(&yes, Some("p1"), Instant::now() + GUARD),
            Some("p1".into())
        );
    }

    #[test]
    fn raccoon_is_read_from_the_settings_when_it_changes() {
        let tmp = dir("raccoon-settings");
        let settings = tmp.join("settings.json");
        let raccoon = r#"{"hooks":{"PermissionRequest":[{"hooks":[
            {"type":"command","command":"/Applications/Raccoon.app/Contents/MacOS/mask agent-ask","timeout":600}]}]}}"#;
        assert!(raccoon_asks(raccoon));
        assert!(!raccoon_asks(
            r#"{"hooks":{"PermissionRequest":[{"hooks":[{"command":"/b/tsuba-agentes pide"}]}]}}"#
        ));
        // En otro evento, no cuenta.
        assert!(!raccoon_asks(
            r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"mask agent-ask"}]}]}}"#
        ));
        assert!(!raccoon_asks("{roto"));

        fs::write(&settings, "{}").unwrap();
        let p = plugin("raccoon", Some(settings.clone()));
        let _hook = p.hook("p1", BASH);
        assert!(!p.asked().2);
        // Cambió: se vuelve a leer.
        fs::write(&settings, raccoon).unwrap();
        let later = SystemTime::now() + Duration::from_secs(5);
        fs::File::options()
            .write(true)
            .open(&settings)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let _hook = p.hook("p1", BASH);
        let (ask, stream, raccoon) = p.asked();
        assert!(raccoon);
        let mut asks = Asks::default();
        asks.asked(ask, stream, raccoon, true, SystemTime::now());
        assert!(asks.waiting("p1").unwrap().raccoon);
        // Sin archivo, no.
        fs::remove_file(&settings).unwrap();
        let _hook = p.hook("p1", BASH);
        assert!(!p.asked().2);
    }

    #[test]
    fn the_socket_is_private_and_replaces_a_stale_one() {
        let tmp = dir("privado");
        let sock = tmp.join(SOCK);
        drop(bind(&sock).unwrap());
        let _listener = rebind(&sock);
        use std::os::unix::fs::PermissionsExt;

        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&sock), 0o600);
        assert_eq!(mode(sock.parent().unwrap()), 0o700);
        // Un archivo que no es un socket no se borra.
        let file = sock.with_file_name("otro.sock");
        fs::write(&file, "mío").unwrap();
        assert!(bind(&file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "mío");
    }

    #[test]
    fn a_live_socket_is_left_to_its_plugin() {
        // Otro plugin (otra app abierta) ya escucha: no se le quita el socket. El segundo no escucha, y sus preguntas
        // van al primero.
        let tmp = dir("vivo");
        let sock = tmp.join(SOCK);
        let first = bind(&sock).unwrap();
        let err = bind(&sock).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AddrInUse, "{err}");
        // El archivo sigue siendo el del primero: se conecta y el primero la recibe.
        let mut client = UnixStream::connect(&sock).unwrap();
        client.write_all(b"hola\n").unwrap();
        first.set_nonblocking(true).unwrap();
        let heard = (0..2).any(|_| {
            // La primera puede ser la de `bind`, que solo probó y ya se cerró.
            first.accept().is_ok_and(|(mut s, _)| {
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(LONG));
                let mut buf = [0u8; 5];
                s.read_exact(&mut buf).is_ok() && &buf == b"hola\n"
            })
        });
        assert!(heard);
    }

    #[test]
    fn lines_are_capped() {
        // Una pregunta de más de `MAX_ASK` no llega; la conexión se cierra.
        let p = plugin("tope", None);
        let mut raw = UnixStream::connect(&p.sock).unwrap();
        let big = format!(
            "{{\"pane\":\"p1\",\"tool\":\"Bash\",\"summary\":\"{}\",\"always\":null}}\n",
            "x".repeat(MAX_ASK)
        );
        // Antes de escribir: si el plugin ya cerró, macOS contesta EINVAL.
        raw.set_read_timeout(Some(LONG)).unwrap();
        let _ = raw.write_all(big.as_bytes());
        assert_eq!(raw.read(&mut [0u8; 8]).unwrap_or(0), 0);
        assert!(p.rx.recv_timeout(Duration::from_millis(200)).is_err());
        // Una respuesta de más de `MAX_ANSWER` no es respuesta: el hook pasa.
        let tmp = dir("tope-hook");
        let sock = tmp.join(SOCK);
        let listener = bind(&sock).unwrap();
        let plugin = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.write_all(format!("\"{}\"\n", "y".repeat(MAX_ANSWER)).as_bytes());
        });
        assert_eq!(ask(BASH.as_bytes(), Some("p1"), &sock, LONG), None);
        plugin.join().unwrap();
    }

    /// Las reglas concedidas, de la más nueva a la más vieja: `regla · proyecto`.
    fn concedidas(asks: &Asks) -> Vec<String> {
        let c = asks.concedidas().lista();
        c.map(|(regla, de)| format!("{regla} · {de}")).collect()
    }

    /// `ask` en su panel, y el clic en `button` («si», «siempre» o «no»). Con `vivo`, su hook todavía espera.
    fn contesta(asks: &mut Asks, ask: Ask, button: &str, vivo: bool) {
        let (stream, hook) = UnixStream::pair().unwrap();
        let hook = vivo.then_some(hook);
        let (id, pane) = (ask.id, ask.pane.clone());
        asks.asked(ask, Conn(stream), false, true, SystemTime::now());
        click(asks, &format!("permiso:{button}:{id}"), &pane);
        drop(hook);
    }

    #[test]
    fn always_rules_are_remembered_per_session() {
        let pide = |pane: &str, session: &str, rule: &str, cwd: &str| {
            let mut v = json(BASH);
            v["session_id"] = json!(session);
            v["cwd"] = json!(cwd);
            v["permission_suggestions"][0]["rules"] =
                json!([{"toolName": "Bash", "ruleContent": rule}]);
            question(&v, pane).unwrap()
        };
        let mut asks = Asks::default();
        // Ni un «Sí», ni un «No», ni un «Siempre» que ya no llegó a su hook.
        contesta(&mut asks, pide("p1", "s1", "ls:*", "/r/tsuba"), "si", true);
        contesta(&mut asks, pide("p1", "s1", "ls:*", "/r/tsuba"), "no", true);
        contesta(
            &mut asks,
            pide("p1", "s1", "ls:*", "/r/tsuba"),
            "siempre",
            false,
        );
        assert!(concedidas(&asks).is_empty());
        contesta(
            &mut asks,
            pide("p1", "s1", "npm test:*", "/r/tsuba"),
            "siempre",
            true,
        );
        contesta(
            &mut asks,
            pide("p2", "s2", "npm test:*", "/r/kiosko-api"),
            "siempre",
            true,
        );
        // La misma regla en la misma sesión cuenta una vez, como la más nueva.
        contesta(
            &mut asks,
            pide("p1", "s1", "npm test:*", "/r/tsuba"),
            "siempre",
            true,
        );
        assert_eq!(
            concedidas(&asks),
            ["Bash(npm test:*) · tsuba", "Bash(npm test:*) · kiosko-api"]
        );
        // Que termine el turno no las olvida: Claude Code sigue ahí.
        asks.apply(&status("p1", RunState::Done), run_is(Some(RunState::Done)));
        assert_eq!(concedidas(&asks).len(), 2);
        // Se van con su Claude Code, aunque su tarjeta ya no esté; las del otro panel se quedan.
        let se_fue = ToPlugin::Foreground {
            pane: "p1".into(),
            program: None,
        };
        assert_eq!(asks.apply(&se_fue, run_is(None)), None);
        assert_eq!(concedidas(&asks), ["Bash(npm test:*) · kiosko-api"]);
        asks.apply(&ToPlugin::PaneClosed { pane: "p2".into() }, run_is(None));
        assert!(concedidas(&asks).is_empty());
    }

    /// Manda `linea` por el socket como un hook cualquiera, y la contesta «Siempre». Lo que llegó al hook.
    fn pregunta_a_mano(p: &Plugin, asks: &mut Asks, linea: &Value) -> String {
        let mut hook = UnixStream::connect(&p.sock).unwrap();
        hook.write_all(format!("{linea}\n").as_bytes()).unwrap();
        let ask = p.take(asks, true);
        click(asks, &format!("permiso:siempre:{}", ask.id), &ask.pane);
        let mut dicho = String::new();
        hook.read_to_string(&mut dicho).unwrap();
        dicho
    }

    /// Lo que manda un `pide` de antes de las reglas, como el que ya está instalado.
    fn de_antes() -> Value {
        json!({"id": 0, "pane": "p1", "tool": "Bash", "summary": "Bash: npm test", "lines": ["npm test"],
               "always": "Bash(npm test:*) en esta sesión"})
    }

    #[test]
    fn an_old_hook_still_gets_its_answer() {
        let p = plugin("de-antes", None);
        let mut asks = Asks::default();
        assert_eq!(pregunta_a_mano(&p, &mut asks, &de_antes()), "\"always\"\n");
        // No dice qué reglas guardó: no suma ninguna.
        assert!(concedidas(&asks).is_empty());
    }

    #[test]
    fn odd_new_fields_never_lose_the_question() {
        let p = plugin("raros", None);
        let largo = "x".repeat(5000);
        for (campos, quedan) in [
            // De otro tipo.
            (
                json!({"session": 7, "rules": "Bash", "project": null}),
                vec![],
            ),
            (json!({"rules": [1, 2], "project": ["a"]}), vec![]),
            // Las reglas que no se ven enteras se pierden; el proyecto va limpio y acotado.
            (
                json!({"rules": ["Read(a)", "", "Bash(\u{1b}[2J)", largo], "project": "ts\u{202e}uba\n"}),
                vec!["Read(a) · tsuba".to_owned()],
            ),
            (
                json!({"rules": ["Read(a)"], "project": largo}),
                vec![format!("Read(a) · {}…", "x".repeat(LINE_MAX - 1))],
            ),
        ] {
            let mut asks = Asks::default();
            let mut linea = de_antes();
            for (k, v) in campos.as_object().unwrap() {
                linea[k] = v.clone();
            }
            assert_eq!(
                pregunta_a_mano(&p, &mut asks, &linea),
                "\"always\"\n",
                "{campos}"
            );
            assert_eq!(concedidas(&asks), quedan);
        }
        // Del lado del hook, unas reglas que no caben en la tarjeta no van: la pregunta no se alarga.
        let mut v = json(BASH);
        v["permission_suggestions"][0]["rules"][0]["ruleContent"] = json!(largo);
        v["cwd"] = json!(format!("/r/{largo}"));
        let q = question(&v, "p1").unwrap();
        assert_eq!((q.always, q.rules.len()), (None, 0));
        assert!(q.project.chars().count() <= LINE_MAX);
    }

    #[test]
    fn a_quoted_raccoon_is_still_raccoon() {
        // Raccoon escribe su ruta entre comillas.
        let con = |cmd: &str| {
            json!({"hooks": {"PermissionRequest": [{"hooks": [{"type": "command", "command": cmd}]}]}})
                .to_string()
        };
        assert!(raccoon_asks(&con("'/Users/ana/.local/bin/mask' agent-ask")));
        assert!(raccoon_asks(&con(
            "/Applications/Raccoon.app/mask agent-ask"
        )));
        assert!(!raccoon_asks(&con(
            "'/Users/ana/.local/bin/mask' agent-hook"
        )));
    }

    #[test]
    fn a_wrapped_hook_does_not_ask_in_tsuba() {
        let con = |cmd: &str| {
            json!({"hooks": {"PermissionRequest": [{"hooks": [{"type": "command", "command": cmd}]}]}})
                .to_string()
        };
        let envuelto = r#"if [ -n "${TSUBA_PANE-}" ]; then cat >/dev/null; else '/Users/ana/.local/bin/mask' agent-ask; fi"#;
        assert!(!raccoon_asks(&con(envuelto)));
        assert!(raccoon_asks(&con("'/Users/ana/.local/bin/mask' agent-ask")));
    }
}
