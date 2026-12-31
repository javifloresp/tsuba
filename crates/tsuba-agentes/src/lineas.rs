//! La línea de estado de Claude Code, envuelta, y el uso que guarda.
//!
//! **El envoltorio** (`tsuba-agentes linea -- '<comando original>'`; investigacion-mercado.md, A.3). Claude Code corre
//! la línea de estado con el JSON de la sesión en stdin. El envoltorio:
//! 1. lee todo el stdin;
//! 2. si es una captura, la guarda en `agentes/lineas/<session_id>.json`, solo si cambió, de forma atómica (un
//!    temporal en la misma carpeta y `rename`, modo 0600), y anota los límites de la cuenta de Claude (cuentas.rs);
//! 3. se reemplaza (`exec`) por el original con el mismo stdin. La salida, los errores, el código de salida y las
//!    señales son los del original, sin un segundo proceso.
//!
//! Guarda antes de correr el original porque Claude Code cancela la corrida en vuelo si llega otro evento (debounce de
//! 300 ms). Si lo mata mientras guarda, la captura sigue siendo la de antes, entera: el `rename` es atómico.
//!
//! **La línea de comando.** Todo lo que sigue a `linea`, sin el `--` del principio, es una sola línea de comando de
//! shell. Los argumentos se unen con un espacio y la corre `/bin/sh -c`. El instalador (Task 8) escribe
//! `<me> linea -- '<original>'`: el original entre comillas simples, con cada `'` escrito `'\''`. Así llega como un
//! solo argumento, y `sh -c` lo corre tal como lo corría Claude Code, con sus tubos, comillas y `~`.
//!
//! **Sin original** (`<me> linea`, lo que pone el `claude` mínimo de los paneles), `original` busca en cada llamada la
//! línea que correría Claude Code sin Tsuba: la del proyecto (`settings.local.json`, luego `settings.json`) o la de la
//! carpeta de Claude, saltándose las de Tsuba. Si no hay ninguna, guarda y sale con 0 sin imprimir nada (Ruling R5).
//! Solo lee esos archivos: nunca escribe en la carpeta de Claude. Tsuba nunca se corre a sí misma: una línea que es
//! `tsuba-agentes linea` sin original se salta, y el original corre con `TSUBA_LINEA` en su entorno, así que un
//! `tsuba-agentes linea` que llame por dentro (un script de la persona) ya no busca otra vez.
//!
//! **El plugin.** `Watcher` revisa la carpeta cada segundo, en su propio hilo, y `fields` convierte cada captura en los
//! campos del pie. `Relaunches` le dice a la app cómo retomar la sesión de cada panel (`claude --resume`).

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::panic;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tsuba_plugin::{Field, FromPlugin, PaneRef, Tone};

use crate::ajustes::{entero, reinicio, vivo};
use crate::codex::{Limit, window_name};
use crate::consumo::money;
use crate::cuentas;
use crate::idioma::t;
use crate::instalar;

/// Las capturas, dentro de la carpeta de estado de Tsuba.
pub const DIR: &str = "agentes/lineas";

/// Un stdin más grande no es el JSON de una línea de estado (pesa unos KB): no se lee, solo se le pasa al original.
const MAX_STDIN: usize = 1 << 20;

/// Una captura guardada pesa unos cientos de bytes; un archivo más grande en la carpeta no es nuestro.
const MAX_SAVED: u64 = 64 << 10;

/// Las ventanas de Claude Code, en minutos.
const FIVE_HOURS: u32 = 300;
pub(crate) const SEVEN_DAYS: u32 = 7 * 24 * 60;

/// Lo que se guarda de una corrida de la línea de estado. `pane` es el `TSUBA_PANE` del panel donde corre Claude Code;
/// `ctx_used` va de 0 a 1; `at` es cuándo se leyó (la hora del archivo, al cargarla).
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    pub session: String,
    pub pane: Option<String>,
    pub model: String,
    /// El `model.id`: el nombre que dio el agente, como `claude-opus-5-5`.
    pub model_id: String,
    pub ctx_used: Option<f32>,
    /// La ventana de contexto, en tokens.
    pub ctx_size: Option<u64>,
    pub cost_usd: Option<f64>,
    /// Lo que lleva la sesión (`cost.total_duration_ms`).
    pub duration: Option<Duration>,
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    pub transcript: Option<PathBuf>,
    pub cwd: Option<PathBuf>,
    /// El `.claude.json` de la sesión (`wrap` lo recibe): su carpeta dice el lado, y la transcripción no.
    pub config: Option<PathBuf>,
    /// La versión de Claude Code (`version`), como `2.1.347`; vacía si no la trae. Ajustes → Agentes la nombra si esa
    /// sesión no cargó el plugin (`ajustes_permisos::sin_cargar`).
    pub version: String,
    pub at: SystemTime,
}

/// La captura del JSON que Claude Code manda a la línea de estado. Solo se leen las claves documentadas
/// (investigacion-fuentes.md, tema 2): `session_id`, `model.{display_name,id}`, `context_window.{used_percentage,
/// total_input_tokens, context_window_size}`, `cost.{total_cost_usd,total_duration_ms}`,
/// `rate_limits.{five_hour,seven_day}.{used_percentage,resets_at}`, `transcript_path`, `workspace.current_dir` o
/// `cwd`, y `version`. Sin `session_id` no hay captura; una clave que falta o trae otro tipo solo pierde ese dato.
pub fn parse(stdin: &[u8]) -> Option<Capture> {
    if stdin.len() > MAX_STDIN {
        return None;
    }
    let v: Value = serde_json::from_slice(stdin).ok()?;
    let text = |at: &str| {
        v.pointer(at)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    let number = |at: &str| {
        v.pointer(at)
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
    };
    let session = text("/session_id")?.to_owned();
    // `used_percentage` cuenta contra la ventana de auto-compact (lo que muestra Claude Code); llega en null al empezar
    // la sesión, y entonces se usa la ventana completa.
    let ctx_used = number("/context_window/used_percentage")
        .map(|p| p / 100.0)
        .or_else(|| {
            let size = number("/context_window/context_window_size").filter(|s| *s > 0.0)?;
            Some(number("/context_window/total_input_tokens")? / size)
        })
        .map(|r| r as f32)
        .filter(|r| r.is_finite());
    let limit = |window: &str, minutes: u32| {
        Some(Limit {
            used: Some(number(&format!("/rate_limits/{window}/used_percentage"))? as f32)
                .filter(|u| u.is_finite())?,
            window_minutes: minutes,
            resets_at: number(&format!("/rate_limits/{window}/resets_at"))
                .and_then(|s| (s >= 0.0).then_some(s as u64))
                .and_then(epoch),
        })
    };
    Some(Capture {
        session,
        pane: None,
        model: text("/model/display_name")
            .or_else(|| text("/model/id"))
            .unwrap_or_default()
            .to_owned(),
        model_id: text("/model/id").unwrap_or_default().to_owned(),
        ctx_used,
        ctx_size: number("/context_window/context_window_size")
            .filter(|s| *s >= 1.0)
            .map(|s| s as u64),
        cost_usd: number("/cost/total_cost_usd"),
        duration: number("/cost/total_duration_ms")
            .filter(|ms| *ms >= 0.0)
            .map(|ms| Duration::from_millis(ms as u64)),
        five_hour: limit("five_hour", FIVE_HOURS),
        seven_day: limit("seven_day", SEVEN_DAYS),
        transcript: text("/transcript_path").map(PathBuf::from),
        cwd: text("/workspace/current_dir")
            .or_else(|| text("/cwd"))
            .map(PathBuf::from),
        config: None,
        version: text("/version").unwrap_or_default().to_owned(),
        at: SystemTime::now(),
    })
}

/// Guarda la captura en `dir/<session>.json` si cambió: un temporal en la misma carpeta, en modo 0600, y `rename`.
/// Devuelve si escribió. Un `session_id` que no sirve de nombre de archivo es un error.
pub fn save(c: &Capture, dir: &Path) -> io::Result<bool> {
    let name = file_name(&c.session)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "session_id"))?;
    let bytes = serde_json::to_vec(&Saved::from(c)).map_err(io::Error::other)?;
    if read_upto(&dir.join(format!("{name}.json")), MAX_SAVED).is_some_and(|old| old == bytes) {
        return Ok(false);
    }
    write_json(dir, name, &bytes).map(|()| true)
}

/// `bytes` en `dir/<name>.json`, entero o nada: un temporal en la misma carpeta, en modo 0600, y `rename`. Si la carpeta
/// no existe, se crea en modo 0700.
pub(crate) fn write_json(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| f.write_all(bytes))
        .and_then(|()| fs::rename(&tmp, dir.join(format!("{name}.json"))));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

/// Una captura guardada por `save`, leída en `at`.
pub fn load(bytes: &[u8], at: SystemTime) -> Option<Capture> {
    let s: Saved = serde_json::from_slice(bytes).ok()?;
    let limit = |l: Option<SavedLimit>, minutes| {
        l.map(|l| Limit {
            used: l.used,
            window_minutes: minutes,
            resets_at: l.resets_at.and_then(epoch),
        })
    };
    Some(Capture {
        session: s.session,
        pane: s.pane,
        model: s.model,
        model_id: s.model_id,
        ctx_used: s.ctx_used,
        ctx_size: s.ctx_size,
        cost_usd: s.cost_usd,
        duration: s.duration,
        five_hour: limit(s.five_hour, FIVE_HOURS),
        seven_day: limit(s.seven_day, SEVEN_DAYS),
        transcript: s.transcript,
        cwd: s.cwd,
        config: s.config,
        version: s.version,
        at,
    })
}

/// La variable que el envoltorio pone al original: un `tsuba-agentes linea` sin original que la ve no busca la de la
/// persona (sería él mismo, en vueltas sin fin).
pub const MARCA: &str = "TSUBA_LINEA";

/// Hasta dónde se lee un `settings.json`.
const MAX_SETTINGS: u64 = 1 << 20;

/// La `statusLine` que correría Claude Code sin Tsuba.
#[derive(Clone, Debug, PartialEq)]
pub struct Original {
    pub command: String,
    /// Las demás claves (`padding`…), sin `type` ni `command`.
    pub resto: serde_json::Map<String, Value>,
}

/// Las fuentes de `--setting-sources` que eligió la persona al abrir `claude`, como las escribió (`user,project`): el
/// `claude` mínimo las pone en el entorno de la sesión y `linea` solo busca en ellas. Sin la variable, en todas.
pub const FUENTES: &str = "TSUBA_LINEA_FUENTES";

/// En qué archivos de Claude Code se busca la línea original: `local` es `<proyecto>/.claude/settings.local.json`,
/// `project` `<proyecto>/.claude/settings.json` y `user` `<config>/settings.json`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fuentes {
    pub local: bool,
    pub project: bool,
    pub user: bool,
}

impl Fuentes {
    pub const TODAS: Fuentes = Fuentes {
        local: true,
        project: true,
        user: true,
    };

    /// Las de un `--setting-sources`: nombres separados por comas; los que no conoce no cuentan.
    pub fn de(texto: &str) -> Fuentes {
        let hay = |n: &str| texto.split(',').any(|f| f.trim() == n);
        Fuentes {
            local: hay("local"),
            project: hay("project"),
            user: hay("user"),
        }
    }
}

/// La primera `statusLine` con `command` de texto en `<proyecto>/.claude/settings.local.json`,
/// `<proyecto>/.claude/settings.json` y `<config>/settings.json` (el orden en que manda Claude Code), solo de las
/// `fuentes` que Claude Code carga. Un envoltorio de Tsuba con original da su original; uno sin original (o cualquier
/// `tsuba-agentes linea …` que no se entienda) se salta. Un archivo que no se lee, pasa de 1 MiB o no es JSON también
/// se salta. Solo lee.
pub fn original(proyecto: Option<&Path>, config: &Path, fuentes: Fuentes) -> Option<Original> {
    let dir = proyecto.map(|p| p.join(".claude"));
    let local = dir
        .as_ref()
        .filter(|_| fuentes.local)
        .map(|d| d.join("settings.local.json"));
    let compartida = dir
        .as_ref()
        .filter(|_| fuentes.project)
        .map(|d| d.join("settings.json"));
    let global = fuentes.user.then(|| config.join("settings.json"));
    [local, compartida, global]
        .into_iter()
        .flatten()
        .find_map(|path| de_archivo(&path))
}

fn de_archivo(path: &Path) -> Option<Original> {
    let v: Value = serde_json::from_slice(&read_upto(path, MAX_SETTINGS)?).ok()?;
    let line = v.get("statusLine")?.as_object()?;
    let mut command = line.get("command")?.as_str()?.to_owned();
    // Cada vuelta acorta el texto (el original va dentro del envoltorio): termina.
    while de_tsuba(&command) {
        command = instalar::parse_line(&command)?.1?;
    }
    if command.trim().is_empty() {
        return None;
    }
    let mut resto = line.clone();
    resto.remove("type");
    resto.remove("command");
    Some(Original { command, resto })
}

/// Si `command` es `tsuba-agentes linea …`: como la escribe el instalador o con cualquier palabra `…/tsuba-agentes`
/// seguida de `linea`, entre comillas o no.
fn de_tsuba(command: &str) -> bool {
    if instalar::tsuba_word(command, "linea").is_some() {
        return true;
    }
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || ";|&()`".contains(c))
        .map(|w| w.trim_matches(['\'', '"', '\\']))
        .filter(|w| !w.is_empty())
        .collect();
    words.windows(2).any(|w| {
        Path::new(w[0])
            .file_name()
            .is_some_and(|name| name == "tsuba-agentes")
            && w[1] == "linea"
    })
}

/// El `workspace.project_dir` del JSON de la línea de estado, si es una ruta absoluta.
pub fn project_dir(stdin: &[u8]) -> Option<PathBuf> {
    if stdin.len() > MAX_STDIN {
        return None;
    }
    let v: Value = serde_json::from_slice(stdin).ok()?;
    let dir = Path::new(v.pointer("/workspace/project_dir")?.as_str()?);
    dir.is_absolute().then(|| dir.to_path_buf())
}

/// El envoltorio: guarda la captura de `stdin` en `state/agentes/lineas`, con el panel `env_pane` y el `.claude.json`
/// de la sesión (`config`: su carpeta le dice el lado al consumo); anota los límites de la cuenta de ese `config` en
/// `state/agentes/cuentas`, y se reemplaza por `/bin/sh -c '<original>'` con el mismo stdin y `MARCA` en su entorno.
/// Solo vuelve si no hay original (0, Ruling R5) o si el `exec` falló (127 o 126, como la shell); el original que no
/// existe lo resuelve `sh`, con 127. Lo que falle al guardar o al anotar se calla: el envoltorio no escribe nada en la
/// salida ni en los errores.
pub fn wrap(
    stdin: &[u8],
    env_pane: Option<&str>,
    state: &Path,
    config: Option<&Path>,
    original: &[String],
) -> io::Result<i32> {
    // Guardar nunca detiene ni ensucia al original: un pánico ahí (un número fuera de rango que se coló, un error
    // futuro) se atrapa, y mientras tanto el aviso de pánico se calla para no salir en los errores del original.
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let _ = panic::catch_unwind(|| {
        if let Some(mut c) = parse(stdin) {
            c.pane = env_pane.filter(|p| !p.is_empty()).map(str::to_owned);
            c.config = config.map(Path::to_path_buf);
            let _ = save(&c, &state.join(DIR));
            if let Some(config) = config {
                // Cuándo respondió la sesión por última vez: la hora de su transcripción.
                let respondio = c
                    .transcript
                    .as_deref()
                    .and_then(|t| fs::metadata(t).ok()?.modified().ok())
                    .map(cuentas::segundos);
                let now = cuentas::segundos(SystemTime::now());
                let _ = cuentas::anotar(&state.join(cuentas::DIR), config, &c, respondio, now);
            }
        }
    });
    panic::set_hook(hook);
    if original.is_empty() {
        return Ok(0);
    }
    // `exec` también restaura SIGPIPE, que Rust ignora en sus binarios: el original no la hereda ignorada.
    let err = Command::new("/bin/sh")
        .arg("-c")
        .arg(original.join(" "))
        .env(MARCA, "1")
        .stdin(feed(stdin))
        .exec();
    Ok(if err.kind() == io::ErrorKind::NotFound {
        127
    } else {
        126
    })
}

/// El stdin del original: un tubo con los mismos bytes. Si no caben en el tubo (escribir más bloquearía, y no queda
/// nadie que lea antes del `exec`), un archivo temporal ya borrado. Sin ninguno de los dos, vacío: el original corre
/// igual.
fn feed(stdin: &[u8]) -> Stdio {
    if stdin.is_empty() {
        return Stdio::null();
    }
    if let Some(pipe) = piped(stdin) {
        return pipe.into();
    }
    spooled(stdin).map_or_else(Stdio::null, Stdio::from)
}

fn piped(bytes: &[u8]) -> Option<io::PipeReader> {
    let (reader, mut writer) = io::pipe().ok()?;
    let fd = writer.as_raw_fd();
    // SAFETY: `fd` es el extremo de escritura del tubo, vivo mientras `writer` lo esté; F_GETFL y F_SETFL solo leen y
    // cambian sus banderas.
    let nonblocking = unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        flags >= 0 && libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) >= 0
    };
    // Con el tubo lleno, `write_all` falla con WouldBlock en vez de esperar.
    (nonblocking && writer.write_all(bytes).is_ok()).then_some(reader)
}

fn spooled(bytes: &[u8]) -> Option<File> {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let path =
        std::env::temp_dir().join(format!("tsuba-linea-stdin-{}-{nanos}", std::process::id()));
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .ok()?;
    // Borrado enseguida: el archivo vive mientras el original lo tenga abierto, y no queda nada si alguien nos mata.
    let _ = fs::remove_file(&path);
    file.write_all(bytes).ok()?;
    file.rewind().ok()?;
    Some(file)
}

/// Los campos del pie de una captura, con el costo de la sesión y los límites de `limits`.
pub fn fields(
    c: &Capture,
    newest_limits: Option<&Capture>,
    now: SystemTime,
    lang: &str,
) -> Vec<Field> {
    usage_fields(
        &c.model,
        c.ctx_used,
        c.cost_usd.map(money),
        &limits(c, newest_limits),
        now,
        lang,
    )
}

/// Los límites de una captura. Son de la cuenta: salen de `newest_limits`, la lectura más nueva entre todas las
/// sesiones, o de la misma captura.
pub fn limits(c: &Capture, newest_limits: Option<&Capture>) -> Vec<Limit> {
    let l = newest_limits.unwrap_or(c);
    [&l.five_hour, &l.seven_day]
        .into_iter()
        .flatten()
        .cloned()
        .collect()
}

/// Lo que conserva cada campo del uso cuando falta lugar (`keep`). También dice qué vistazo abre (vistazos.rs).
pub const KEEP_CTX: u8 = 6;
pub const KEEP_MODELO: u8 = 4;
/// La ventana más corta de los límites, y la más larga, en su anillo.
pub const KEEP_VENTANA: u8 = 3;
pub const KEEP_ANILLO: u8 = 2;
pub const KEEP_COSTO: u8 = 1;

/// Los campos del pie de un agente, de Claude Code o de Codex (que no tiene costo en dinero), en su orden:
/// - `Meter` «CTX» con su barrita y el contexto usado;
/// - `Text` con el modelo, en pastilla;
/// - los límites, cada uno con cuánto se ha usado y, en `tip`, cuándo se reinicia: la ventana más larga del plan va en
///   un `Ring` y la otra, antes, en un `Meter` sin barrita. Una que ya se reinició no se manda;
/// - `Text` con el costo.
///
/// Cuando falta lugar se van en este orden (`keep`): costo, semana, 5 h, modelo y contexto. Lo que no se sabe todavía
/// no aparece.
pub fn usage_fields(
    model: &str,
    ctx: Option<f32>,
    cost: Option<String>,
    limits: &[Limit],
    now: SystemTime,
    lang: &str,
) -> Vec<Field> {
    let used = |percent: f32| t(lang, "por-ciento").replace("{n}", &entero(percent));
    let mut out = Vec::new();
    if let Some(ctx) = ctx {
        let ratio = ratio(ctx);
        out.push(Field::Meter {
            label: "CTX".into(),
            ratio,
            text: used(ratio * 100.0),
            bar: true,
            tip: String::new(),
            keep: KEEP_CTX,
        });
    }
    if !model.is_empty() {
        out.push(Field::Text {
            text: model.to_owned(),
            tone: Tone::Ink,
            pill: true,
            icon: None,
            keep: KEEP_MODELO,
        });
    }
    let mut limits: Vec<&Limit> = limits.iter().collect();
    limits.sort_by_key(|l| l.window_minutes);
    for (i, l) in limits.iter().enumerate().filter(|(_, l)| vivo(l, now)) {
        let ratio = ratio(l.used / 100.0);
        let (name, text) = (window_name(l.window_minutes), used(l.used));
        let tip = reinicio(l, lang, now, false);
        out.push(if i + 1 == limits.len() {
            Field::Ring {
                ratio,
                before: name,
                after: text,
                tip,
                keep: KEEP_ANILLO,
            }
        } else {
            Field::Meter {
                label: name,
                ratio,
                text,
                bar: false,
                tip,
                keep: KEEP_VENTANA,
            }
        });
    }
    if let Some(cost) = cost {
        out.push(Field::Text {
            text: cost,
            tone: Tone::Ink,
            pill: false,
            icon: None,
            keep: KEEP_COSTO,
        });
    }
    out
}

/// Una fracción para el protocolo: de 0 a 1, y 0 si no es finita. serde_json escribe NaN o infinito como `null`, y la
/// app descarta la línea entera.
pub fn ratio(x: f32) -> f32 {
    if x.is_finite() {
        x.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Cuánto tiempo después de escrita se vuelve a leer una captura que llegó antes que su panel (`Watcher::retry`). El
/// `pane_opened` llega milisegundos después; una de un panel que nunca se abre aquí (el de otra app) deja de leerse.
const RETRY: Duration = Duration::from_secs(10);

/// Lo que la fecha de un archivo puede ir detrás del reloj: Linux la toma del último tic del kernel (hasta 10 ms, con
/// `HZ=100`). Sin este margen, una captura escrita justo al arrancar parecería de antes.
const RELOJ_DE_ARCHIVOS: Duration = Duration::from_millis(10);

/// Revisa la carpeta de capturas: en cada `tick`, las que cambiaron desde la vez anterior (por hora y tamaño). Ruling
/// R11: las escritas antes de `since` (el arranque del plugin) no se leen. Pudieron ser de otro arranque, donde el
/// mismo pid nombró otros paneles. Con `tsuba-sesion` también se ignora la de un panel que sobrevivió a la app, con
/// el mismo `TSUBA_PANE`: un Claude Code vivo vuelve a escribir la suya en segundos (docs/plugins.md). La excepción es
/// `newest`, solo para el `Relaunch` (Ruling R26).
pub struct Watcher {
    dir: PathBuf,
    since: SystemTime,
    seen: HashMap<OsString, (SystemTime, u64)>,
}

impl Watcher {
    pub fn new(dir: PathBuf, since: SystemTime) -> Watcher {
        Watcher {
            dir,
            since: since - RELOJ_DE_ARCHIVOS,
            seen: HashMap::new(),
        }
    }

    /// Las capturas nuevas o cambiadas, de la más vieja a la más nueva. Los temporales del envoltorio (`.…tmp`) y lo
    /// que no es `.json` se saltan.
    pub fn tick(&mut self) -> Vec<Capture> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut seen = HashMap::new();
        let mut out = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name();
            let n = name.to_string_lossy();
            if n.starts_with('.') || !n.ends_with(".json") {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let Ok(at) = meta.modified() else { continue };
            if !meta.is_file() || at < self.since {
                continue;
            }
            let stamp = (at, meta.len());
            let changed = self.seen.get(&name) != Some(&stamp);
            seen.insert(name, stamp);
            if !changed || meta.len() > MAX_SAVED {
                continue;
            }
            if let Some(c) = read_upto(&e.path(), MAX_SAVED).and_then(|b| load(&b, at)) {
                out.push(c);
            }
        }
        self.seen = seen;
        out.sort_by_key(|c| c.at);
        out
    }

    /// La captura más nueva de cada uno de `panes`, sin mirar `since` (Ruling R26): al volver la app, un Claude Code
    /// quieto no escribe otra, y su panel necesita cómo retomarlo (`Relaunches`). Solo para eso: lo demás de la captura
    /// puede ser de otro arranque. No cambia lo visto por `tick`. De la más vieja a la más nueva.
    pub fn newest(&self, panes: &[PaneRef]) -> Vec<Capture> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut newest: HashMap<PaneRef, Capture> = HashMap::new();
        for e in entries.flatten() {
            let name = e.file_name();
            let n = name.to_string_lossy();
            if n.starts_with('.') || !n.ends_with(".json") {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let Ok(at) = meta.modified() else { continue };
            if !meta.is_file() || meta.len() > MAX_SAVED {
                continue;
            }
            let Some(c) = read_upto(&e.path(), MAX_SAVED).and_then(|b| load(&b, at)) else {
                continue;
            };
            let Some(pane) = c.pane.clone().filter(|p| panes.contains(p)) else {
                continue;
            };
            if newest.get(&pane).is_none_or(|n| n.at < c.at) {
                newest.insert(pane, c);
            }
        }
        let mut out: Vec<Capture> = newest.into_values().collect();
        out.sort_by_key(|c| c.at);
        out
    }

    /// La captura de `session` llegó antes que su panel: no se da por vista, y el siguiente `tick` la vuelve a leer.
    /// Solo si se escribió hace menos de `RETRY` (y, como todas, después de `since`).
    pub fn retry(&mut self, session: &str) {
        let Some(name) = file_name(session) else {
            return;
        };
        let name = OsString::from(format!("{name}.json"));
        let young = |at: SystemTime| {
            SystemTime::now()
                .duration_since(at)
                .map_or(true, |age| age < RETRY)
        };
        if self.seen.get(&name).is_some_and(|&(at, _)| young(at)) {
            self.seen.remove(&name);
        }
    }
}

/// Cómo se retoma la sesión de Claude Code de cada panel (P5): la app lo guarda en la Mesa y lo escribe, sin Enter, al
/// volver a abrirla. Se dice una vez por sesión y panel: una captura nueva de la misma sesión no lo repite, y una más
/// vieja que la que se dijo (la de `Watcher::newest`, que pudo llegar después) tampoco.
#[derive(Default)]
pub struct Relaunches {
    said: HashMap<PaneRef, (String, SystemTime)>,
}

impl Relaunches {
    /// `Relaunch` con `claude --resume <session>` si la captura trae panel, su sesión no es la que ya se dijo para él y
    /// no es más vieja que esa. La sesión pasa otra vez por `file_name` (letras, números, `-` y `_`): la captura viene
    /// de un archivo que pudo escribir otro, y el texto termina en una terminal.
    pub fn capture(&mut self, c: &Capture) -> Option<FromPlugin> {
        let pane = c.pane.as_ref()?;
        let session = file_name(&c.session)?;
        if self
            .said
            .get(pane)
            .is_some_and(|(s, at)| s == session || c.at < *at)
        {
            return None;
        }
        self.said.insert(pane.clone(), (session.to_owned(), c.at));
        Some(FromPlugin::Relaunch {
            pane: pane.clone(),
            command: Some(format!("claude --resume {session}")),
        })
    }

    /// La sesión de la última captura del panel. Su Claude Code ya pudo irse.
    pub fn session(&self, pane: &str) -> Option<&str> {
        self.said.get(pane).map(|(s, _)| s.as_str())
    }
}

/// Lo que se guarda: la captura sin `at`, que es la hora del archivo, y con la duración como la muestra su vistazo
/// (`visible`). Así dos corridas iguales dan los mismos bytes y la segunda no escribe, aunque la duración, que crece en
/// cada corrida, haya cambiado unos segundos.
#[derive(Serialize, Deserialize)]
struct Saved {
    session: String,
    pane: Option<String>,
    model: String,
    /// Las capturas de antes no traen el id, el tamaño de la ventana ni la duración.
    #[serde(default)]
    model_id: String,
    ctx_used: Option<f32>,
    #[serde(default)]
    ctx_size: Option<u64>,
    cost_usd: Option<f64>,
    #[serde(default)]
    duration: Option<Duration>,
    five_hour: Option<SavedLimit>,
    seven_day: Option<SavedLimit>,
    transcript: Option<PathBuf>,
    cwd: Option<PathBuf>,
    /// Las capturas de antes no lo traen.
    #[serde(default)]
    config: Option<PathBuf>,
    /// Ni la versión.
    #[serde(default)]
    version: String,
}

/// `resets_at` en segundos desde 1970, como lo da Claude Code.
#[derive(Serialize, Deserialize)]
struct SavedLimit {
    used: f32,
    resets_at: Option<u64>,
}

impl From<&Capture> for Saved {
    fn from(c: &Capture) -> Saved {
        let limit = |l: &Option<Limit>| {
            l.as_ref().map(|l| SavedLimit {
                used: l.used,
                resets_at: l.resets_at.map(|at| {
                    at.duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs()
                }),
            })
        };
        Saved {
            session: c.session.clone(),
            pane: c.pane.clone(),
            model: c.model.clone(),
            model_id: c.model_id.clone(),
            ctx_used: c.ctx_used,
            ctx_size: c.ctx_size,
            cost_usd: c.cost_usd,
            duration: c.duration.map(visible),
            five_hour: limit(&c.five_hour),
            seven_day: limit(&c.seven_day),
            transcript: c.transcript.clone(),
            cwd: c.cwd.clone(),
            config: c.config.clone(),
            version: c.version.clone(),
        }
    }
}

/// `d` como la muestra el vistazo del modelo (`panel::span`): por segundos el primer minuto, luego por minutos, hacia
/// abajo.
fn visible(d: Duration) -> Duration {
    let secs = d.as_secs();
    Duration::from_secs(if secs < 60 { secs } else { secs / 60 * 60 })
}

/// `secs` desde 1970, si cabe en un `SystemTime`: un número enorme en el stdin no puede tumbar al envoltorio.
pub(crate) fn epoch(secs: u64) -> Option<SystemTime> {
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

/// El `session_id` como nombre de archivo, si sirve: letras, números, `-` y `_` (Claude Code usa UUID). Nada de `/`,
/// `..` ni puntos al principio.
pub(crate) fn file_name(session: &str) -> Option<&str> {
    (!session.is_empty()
        && session.len() <= 128
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then_some(session)
}

/// El archivo entero, si no pasa de `max` bytes.
pub(crate) fn read_upto(path: &Path, max: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use tsuba_plugin::{ToPlugin, Tone};

    use super::*;
    use crate::ajustes::tests::{local_at, viernes};
    use crate::estado::Panes;

    /// Una carpeta propia y vacía: las pruebas corren en paralelo.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-lineas-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Lo que Claude Code manda a la línea de estado (las claves de la documentación, con algunas que no se leen).
    fn stdin(session: &str, model: &str, five_hour: f64) -> String {
        format!(
            r#"{{"session_id":"{session}","session_name":"arreglo","transcript_path":"/h/.claude/projects/-r/{session}.jsonl","cwd":"/r","version":"2.1.341",
"workspace":{{"current_dir":"/r/sub","project_dir":"/r"}},"model":{{"id":"claude-opus-5-5","display_name":"{model}"}},
"cost":{{"total_cost_usd":9.9,"total_duration_ms":1000}},
"context_window":{{"total_input_tokens":110000,"context_window_size":200000,"used_percentage":55,"remaining_percentage":45,"current_usage":null}},
"rate_limits":{{"five_hour":{{"used_percentage":{five_hour},"resets_at":1767225600}},"seven_day":{{"used_percentage":62,"resets_at":1767484800}}}},
"prompt_cache":{{"hit_ratio":0.9}},"vim":{{"mode":"INSERT"}}}}"#
        )
    }

    fn limit(used: f32, window_minutes: u32, resets_at: Option<SystemTime>) -> Limit {
        Limit {
            used,
            window_minutes,
            resets_at,
        }
    }

    #[test]
    fn only_the_documented_keys_are_read() {
        let c = parse(stdin("s-1", "Opus 5.5", 12.5).as_bytes()).unwrap();
        let epoch = |s: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
        assert_eq!(c.session, "s-1");
        assert_eq!(c.pane, None);
        assert_eq!(c.model, "Opus 5.5");
        assert_eq!(c.ctx_used, Some(0.55));
        assert_eq!(c.cost_usd, Some(9.9));
        assert_eq!(c.five_hour, Some(limit(12.5, 300, epoch(1_767_225_600))));
        assert_eq!(c.seven_day, Some(limit(62.0, 10080, epoch(1_767_484_800))));
        assert_eq!(
            c.transcript.as_deref(),
            Some(Path::new("/h/.claude/projects/-r/s-1.jsonl"))
        );
        assert_eq!(c.cwd.as_deref(), Some(Path::new("/r/sub")));

        // Al empezar la sesión: sin límites, `used_percentage` en null y sin nombre del modelo para mostrar.
        let early = r#"{"session_id":"s-2","model":{"id":"claude-opus-5-5"},"context_window":{"total_input_tokens":50000,"context_window_size":200000,"used_percentage":null},"cwd":"/r"}"#;
        let c = parse(early.as_bytes()).unwrap();
        assert_eq!(c.model, "claude-opus-5-5");
        assert_eq!(
            c.ctx_used,
            Some(0.25),
            "la ventana completa, si no hay porcentaje"
        );
        assert_eq!((c.five_hour, c.seven_day, c.cost_usd), (None, None, None));
        assert_eq!(c.cwd.as_deref(), Some(Path::new("/r")));

        // Una clave de otro tipo no tira la captura: solo se pierde ese dato.
        let odd = r#"{"session_id":"s-3","model":"Opus","cost":{"total_cost_usd":"caro"}}"#;
        let c = parse(odd.as_bytes()).unwrap();
        assert_eq!((c.model.as_str(), c.cost_usd), ("", None));

        for bad in [
            "",
            "no es json",
            "[]",
            r#"{"model":{"display_name":"Opus"}}"#,
            r#"{"session_id":""}"#,
        ] {
            assert_eq!(parse(bad.as_bytes()), None, "{bad}");
        }
    }

    #[test]
    fn parse_reads_size_id_and_duration() {
        let json = r#"{"session_id":"s-1","model":{"id":"claude-opus-5-5","display_name":"Opus 5.5"},"context_window":{"context_window_size":1000000},"cost":{"total_duration_ms":4320000}}"#;
        let c = parse(json.as_bytes()).unwrap();
        assert_eq!(c.model_id, "claude-opus-5-5");
        assert_eq!(c.ctx_size, Some(1_000_000));
        assert_eq!(c.duration, Some(Duration::from_secs(72 * 60)));
        // Se guardan y se vuelven a leer.
        let dir = scratch("tamano");
        assert!(save(&c, &dir).unwrap());
        assert_eq!(
            load(&fs::read(dir.join("s-1.json")).unwrap(), c.at),
            Some(c)
        );
        // Sin esas claves, o con otro tipo, no se saben.
        let c = parse(br#"{"session_id":"s-2","context_window":{"context_window_size":0},"cost":{"total_duration_ms":"mucho"}}"#).unwrap();
        assert_eq!(
            (c.model_id.as_str(), c.ctx_size, c.duration),
            ("", None, None)
        );
        // Una captura guardada de antes no las trae.
        let old = br#"{"session":"s-3","pane":null,"model":"Opus","ctx_used":null,"cost_usd":null,"five_hour":null,"seven_day":null,"transcript":null,"cwd":null}"#;
        let c = load(old, SystemTime::now()).expect("la captura de antes");
        assert_eq!(
            (c.model_id.as_str(), c.ctx_size, c.duration),
            ("", None, None)
        );
    }

    #[test]
    fn parse_reads_the_version() {
        let c = parse(br#"{"session_id":"s-1","version":"2.1.347"}"#).unwrap();
        assert_eq!(c.version, "2.1.347");
        // Se guarda y se vuelve a leer.
        let dir = scratch("version");
        assert!(save(&c, &dir).unwrap());
        let back = load(&fs::read(dir.join("s-1.json")).unwrap(), c.at).unwrap();
        assert_eq!(back.version, "2.1.347");
        assert_eq!(back, c);
        // La del stdin de siempre.
        let c = parse(stdin("s-2", "Opus 5.5", 1.0).as_bytes()).unwrap();
        assert_eq!(c.version, "2.1.341");
        // Sin la clave, o con otro tipo, no se sabe.
        for json in [
            &br#"{"session_id":"s-3"}"#[..],
            br#"{"session_id":"s-3","version":2.1}"#,
            br#"{"session_id":"s-3","version":""}"#,
        ] {
            assert_eq!(parse(json).unwrap().version, "");
        }
        // Una guardada sin la clave, de antes.
        let old = br#"{"session":"s-4","pane":null,"model":"Opus","ctx_used":null,"cost_usd":null,"five_hour":null,"seven_day":null,"transcript":null,"cwd":null}"#;
        let c = load(old, SystemTime::now()).expect("la captura de antes");
        assert_eq!(c.version, "");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn seconds_of_duration_do_not_rewrite_the_capture() {
        // La duración crece en cada corrida; pasado el primer minuto, el vistazo la muestra por minuto.
        let dir = scratch("duracion");
        let mut c = parse(br#"{"session_id":"s-1","cost":{"total_duration_ms":4330000}}"#).unwrap();
        assert!(save(&c, &dir).unwrap());
        c.duration = Some(Duration::from_millis(4_359_999));
        assert!(
            !save(&c, &dir).unwrap(),
            "72 min 10 s y 72 min 59 s son 72 min"
        );
        let saved = load(&fs::read(dir.join("s-1.json")).unwrap(), c.at).unwrap();
        assert_eq!(saved.duration, Some(Duration::from_secs(72 * 60)));
        // Otro minuto sí escribe.
        c.duration = Some(Duration::from_secs(73 * 60));
        assert!(save(&c, &dir).unwrap());
        // El primer minuto se ve por segundos (`panel::span`): se guardan los segundos, sin los milisegundos.
        c.duration = Some(Duration::from_millis(45_300));
        assert!(save(&c, &dir).unwrap());
        c.duration = Some(Duration::from_millis(45_900));
        assert!(!save(&c, &dir).unwrap());
        let saved = load(&fs::read(dir.join("s-1.json")).unwrap(), c.at).unwrap();
        assert_eq!(saved.duration, Some(Duration::from_secs(45)));
    }

    #[test]
    fn numbers_out_of_range_are_dropped() {
        // Una hora de reinicio que no cabe en un `SystemTime` se pierde; el porcentaje queda.
        let c = parse(
            br#"{"session_id":"x","rate_limits":{"five_hour":{"used_percentage":1,"resets_at":1e19}}}"#,
        )
        .unwrap();
        assert_eq!(c.five_hour, Some(limit(1.0, 300, None)));
        // Un porcentaje o un contexto que no cabe en un f32 no es un número que se pueda mostrar.
        let c = parse(
            br#"{"session_id":"x","rate_limits":{"five_hour":{"used_percentage":1e308}},"context_window":{"used_percentage":1e308}}"#,
        )
        .unwrap();
        assert_eq!((c.five_hour, c.ctx_used), (None, None));
        let c = parse(
            br#"{"session_id":"x","context_window":{"used_percentage":null,"total_input_tokens":1e308,"context_window_size":1e-308}}"#,
        )
        .unwrap();
        assert_eq!(c.ctx_used, None);
        // Lo que queda se guarda y se vuelve a leer.
        let dir = scratch("range");
        let mut c = parse(
            br#"{"session_id":"x","rate_limits":{"seven_day":{"used_percentage":5,"resets_at":1.7e308}}}"#,
        )
        .unwrap();
        c.pane = Some("p".into());
        assert!(save(&c, &dir).unwrap());
        assert_eq!(load(&fs::read(dir.join("x.json")).unwrap(), c.at), Some(c));
    }

    #[test]
    fn captures_are_atomic_and_only_on_change() {
        let dir = scratch("atomic");
        let mut c = parse(stdin("s-1", "Opus 5.5", 12.5).as_bytes()).unwrap();
        c.pane = Some("4127-3".into());
        assert!(save(&c, &dir).unwrap());
        let path = dir.join("s-1.json");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let back = load(&fs::read(&path).unwrap(), c.at).unwrap();
        assert_eq!(back, c);

        // Lo mismo otra vez no escribe: la hora del archivo no se mueve.
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let mut again = c.clone();
        again.at = SystemTime::now();
        assert!(!save(&again, &dir).unwrap());
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), old);
        // Un cambio sí.
        again.cost_usd = Some(10.0);
        assert!(save(&again, &dir).unwrap());
        assert_ne!(fs::metadata(&path).unwrap().modified().unwrap(), old);

        // Un session_id que no sirve de nombre de archivo no se guarda.
        for session in ["../fuera", "a/b", ".oculto", ""] {
            let mut bad = c.clone();
            bad.session = session.into();
            assert!(save(&bad, &dir).is_err(), "{session}");
        }

        // Nunca queda a medias: mientras un hilo escribe una y otra vez, cada lectura es una captura entera.
        let (mut a, mut b) = (c.clone(), c.clone());
        a.model = "A".repeat(5000);
        b.model = "B".repeat(20);
        save(&a, &dir).unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let writer = {
            let (dir, done) = (dir.clone(), done.clone());
            thread::spawn(move || {
                for i in 0..400 {
                    save(if i % 2 == 0 { &a } else { &b }, &dir).unwrap();
                }
                done.store(true, Ordering::SeqCst);
            })
        };
        let mut reads = 0;
        while !done.load(Ordering::SeqCst) {
            let bytes = fs::read(&path).unwrap();
            let got = load(&bytes, c.at).expect("una captura entera");
            assert!(got.model == "A".repeat(5000) || got.model == "B".repeat(20));
            reads += 1;
        }
        writer.join().unwrap();
        assert!(reads > 0);
        let left: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left, ["s-1.json"], "sin temporales");
    }

    #[test]
    fn wrap_keeps_the_config_of_the_session() {
        // El `.claude.json` de la sesión dice su lado: la transcripción es compartida entre lados.
        let state = scratch("config");
        let config = Path::new("/Users/ana/.local/share/tsuba/lados/personal/claude/.claude.json");
        let code = wrap(
            stdin("s-1", "Opus", 1.0).as_bytes(),
            None,
            &state,
            Some(config),
            &[],
        )
        .unwrap();
        assert_eq!(code, 0);
        let saved = fs::read(state.join(DIR).join("s-1.json")).unwrap();
        let c = load(&saved, SystemTime::now()).unwrap();
        assert_eq!(c.config.as_deref(), Some(config));

        // Una captura de antes, sin `config`, se lee igual.
        let old = br#"{"session":"s-2","pane":null,"model":"Opus","ctx_used":null,"cost_usd":null,"five_hour":null,"seven_day":null,"transcript":null,"cwd":null}"#;
        let c = load(old, SystemTime::now()).expect("la captura de antes");
        assert_eq!((c.session.as_str(), c.config), ("s-2", None));
    }

    #[test]
    fn the_stdin_goes_by_pipe_or_by_file() {
        // Lo de siempre (unos KB) cabe en el tubo.
        let small = stdin("s-1", "Opus", 1.0).into_bytes();
        let mut got = Vec::new();
        piped(&small).unwrap().read_to_end(&mut got).unwrap();
        assert_eq!(got, small);
        // Lo que no cabe no espera a nadie: va a un archivo ya borrado.
        let big = vec![b'x'; 4 << 20];
        assert!(piped(&big).is_none());
        let mut got = Vec::new();
        spooled(&big).unwrap().read_to_end(&mut got).unwrap();
        assert_eq!(got, big);
        let prefix = format!("tsuba-linea-stdin-{}-", std::process::id());
        let left = fs::read_dir(std::env::temp_dir())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(&prefix));
        assert!(!left, "el temporal no queda");
    }

    /// Los límites del boceto, un viernes a las 18:00: 5 h al 77 % y la semana al 57 %.
    fn del_boceto() -> Capture {
        Capture {
            session: "s-1".into(),
            pane: Some("4127-3".into()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: Some(0.47),
            ctx_size: None,
            cost_usd: Some(17.54),
            duration: None,
            five_hour: Some(limit(77.0, 300, Some(local_at(12, 11, 18, 40)))),
            seven_day: Some(limit(57.0, 10080, Some(local_at(12, 14, 9, 0)))),
            transcript: None,
            cwd: None,
            config: None,
            version: String::new(),
            at: viernes(),
        }
    }

    fn ring(used: f32, before: &str, after: &str, tip: &str) -> Field {
        Field::Ring {
            ratio: used,
            before: before.into(),
            after: after.into(),
            tip: tip.into(),
            keep: 2,
        }
    }

    fn cost(text: &str) -> Field {
        Field::Text {
            text: text.into(),
            tone: Tone::Ink,
            pill: false,
            icon: None,
            keep: 1,
        }
    }

    #[test]
    fn limits_say_how_much_was_used() {
        let now = viernes();
        let c = del_boceto();
        let pie = |ctx: &str, cinco: [&str; 2], semana: [&str; 2]| {
            [
                Field::Meter {
                    label: "CTX".into(),
                    ratio: 0.47,
                    text: ctx.into(),
                    bar: true,
                    tip: String::new(),
                    keep: 6,
                },
                Field::Text {
                    text: "Opus 5.5".into(),
                    tone: Tone::Ink,
                    pill: true,
                    icon: None,
                    keep: 4,
                },
                Field::Meter {
                    label: "5 h".into(),
                    ratio: 0.77,
                    text: cinco[0].into(),
                    bar: false,
                    tip: cinco[1].into(),
                    keep: 3,
                },
                ring(0.57, "7 d", semana[0], semana[1]),
                cost("$17.54"),
            ]
        };
        assert_eq!(
            fields(&c, None, now, "es"),
            pie(
                "47 %",
                ["77 %", "se reinicia a las 18:40"],
                ["57 %", "se reinicia el lunes"]
            )
        );
        assert_eq!(
            fields(&c, None, now, "en"),
            pie(
                "47%",
                ["77%", "resets at 18:40"],
                ["57%", "resets on Monday"]
            )
        );

        // El orden es el de las ventanas, no el de quien las dice ni el de cuál va más llena.
        let dichas = [c.seven_day.clone().unwrap(), c.five_hour.clone().unwrap()];
        assert_eq!(
            usage_fields("", None, None, &dichas, now, "es"),
            fields(&c, None, now, "es")[2..4]
        );
        // Los límites de otra lectura, si se la pasan.
        let mut newer = c.clone();
        newer.seven_day = Some(limit(70.0, 10080, None));
        assert_eq!(
            fields(&c, Some(&newer), now, "es")[3],
            ring(0.7, "7 d", "70 %", "")
        );
        // Lo que no se sabe todavía no aparece.
        let mut early = c.clone();
        early.ctx_used = None;
        early.cost_usd = None;
        assert_eq!(fields(&early, None, now, "es").len(), 3);
        // Sin límites (una llave de API), el costo sigue.
        let mut api = c;
        api.five_hour = None;
        api.seven_day = None;
        assert_eq!(fields(&api, None, now, "es")[2..], [cost("$17.54")]);
        // Los miles, separados como en el panel del consumo.
        api.cost_usd = Some(1204.85);
        assert_eq!(fields(&api, None, now, "es")[2..], [cost("$1,204.85")]);
    }

    #[test]
    fn a_window_that_reset_is_not_sent() {
        let now = viernes();
        let antes = Some(now - Duration::from_secs(1));
        // Sin la de 5 h, la semana sigue siendo el anillo.
        let mut c = del_boceto();
        c.five_hour = Some(limit(99.0, 300, antes));
        assert_eq!(
            fields(&c, None, now, "es")[2..],
            [
                ring(0.57, "7 d", "57 %", "se reinicia el lunes"),
                cost("$17.54")
            ]
        );
        // Sin la semana, la de 5 h no se vuelve anillo: el plan tiene dos ventanas.
        let mut c = del_boceto();
        c.seven_day = Some(limit(99.0, 10080, antes));
        let sin_semana = fields(&c, None, now, "es");
        assert_eq!(sin_semana.len(), 4);
        assert!(
            matches!(&sin_semana[2], Field::Meter { label, bar: false, .. } if label == "5 h"),
            "{sin_semana:?}"
        );
    }

    #[test]
    fn a_single_limit_goes_as_it_is() {
        // Codex con un plan de una sola ventana de 30 días: su anillo y nada más.
        let mes = limit(12.5, 43_200, Some(local_at(12, 30, 9, 0)));
        for (lang, after, tip) in [
            ("es", "13 %", "se reinicia el 30 de diciembre"),
            ("en", "13%", "resets on December 30"),
        ] {
            assert_eq!(
                usage_fields("", None, None, std::slice::from_ref(&mes), viernes(), lang),
                [ring(0.125, "30 d", after, tip)]
            );
        }
    }

    #[test]
    fn the_footer_and_the_settings_round_alike() {
        // 26.5 entre 100 y otra vez por 100 ya no es 26.5 en un `f32`.
        let c = limit(26.5, 10080, None);
        let pie = usage_fields("", None, None, std::slice::from_ref(&c), viernes(), "es");
        assert_eq!(pie, [ring(0.265, "7 d", "27 %", "")]);
        assert_eq!(crate::ajustes::entero(c.used), "27");
        // Uno de más de 100 dice su número en los dos, con el anillo lleno.
        let c = limit(130.0, 10080, None);
        let pie = usage_fields("", None, None, std::slice::from_ref(&c), viernes(), "es");
        assert_eq!(pie, [ring(1.0, "7 d", "130 %", "")]);
        assert_eq!(crate::ajustes::entero(c.used), "130");
    }

    #[test]
    fn ratios_are_always_finite() {
        assert_eq!(ratio(0.25), 0.25);
        assert_eq!(ratio(1.7), 1.0);
        assert_eq!(ratio(-0.2), 0.0);
        assert_eq!(ratio(f32::NAN), 0.0);
        assert_eq!(ratio(f32::INFINITY), 0.0);
        let mut c = parse(stdin("s-1", "Opus", 130.0).as_bytes()).unwrap();
        c.ctx_used = Some(f32::NAN);
        for f in fields(&c, None, c.at, "es") {
            if let Field::Meter { ratio, .. } | Field::Ring { ratio, .. } = f {
                assert!((0.0..=1.0).contains(&ratio), "{ratio}");
            }
        }
    }

    #[test]
    fn captures_go_to_their_pane() {
        let dir = scratch("panes");
        let started = SystemTime::now() - Duration::from_secs(5);
        let save_in = |session: &str, pane: Option<&str>, model: &str| {
            let mut c = parse(stdin(session, model, 10.0).as_bytes()).unwrap();
            c.pane = pane.map(str::to_owned);
            save(&c, &dir).unwrap();
            dir.join(format!("{session}.json"))
        };
        // Ruling R11: una captura de antes de que arrancara el plugin es de otro arranque: no se asigna.
        let stale = save_in("s-viejo", Some("a"), "Viejo");
        File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(started - Duration::from_secs(60))
            .unwrap();
        save_in("s-a", Some("a"), "Opus A");
        save_in("s-b", Some("b"), "Opus B");
        save_in("s-fuera", None, "Fuera");
        fs::write(dir.join(".s-a.123.tmp"), "{a medias").unwrap();

        let mut panes = Panes::default();
        for pane in ["a", "b", "c"] {
            let _ = panes.apply(
                &ToPlugin::PaneOpened {
                    pane: pane.into(),
                    cwd: None,
                },
                started,
            );
        }
        let mut watcher = Watcher::new(dir.clone(), started);
        let captures = watcher.tick();
        assert_eq!(captures.len(), 3, "{captures:?}");
        let now = SystemTime::now();
        let mut out = Vec::new();
        for c in captures {
            out.extend(panes.capture(c, now));
        }
        let mut models: Vec<(String, String)> = out
            .iter()
            .filter_map(|m| match m {
                FromPlugin::Status { pane, fields } => fields.iter().find_map(|f| match f {
                    Field::Text { text, .. } if text.starts_with("Opus") => {
                        Some((pane.clone(), text.clone()))
                    }
                    _ => None,
                }),
                _ => None,
            })
            .collect();
        models.dedup();
        // Escritas en el mismo tic del kernel llevan la misma fecha, y entonces el orden no dice nada.
        models.sort();
        assert_eq!(
            models,
            [("a".into(), "Opus A".into()), ("b".into(), "Opus B".into())]
        );
        assert!(
            out.iter()
                .all(|m| !matches!(m, FromPlugin::Status { pane, .. } if pane == "c")),
            "{out:?}"
        );
        // Una captura marca a Claude en su panel.
        assert_eq!(
            panes.get("a").unwrap().agent,
            Some(crate::estado::Agent::Claude)
        );
        assert_eq!(panes.get("c").unwrap().agent, None);

        // Sin cambios no se relee; un cambio llega solo.
        assert!(watcher.tick().is_empty());
        save_in("s-b", Some("b"), "Opus B2");
        let again = watcher.tick();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].model, "Opus B2");
        // Una carpeta que no existe no tiene capturas.
        assert!(Watcher::new(dir.join("no"), started).tick().is_empty());
    }

    #[test]
    fn a_capture_before_its_pane_is_read_again() {
        let dir = scratch("reintento");
        let started = SystemTime::now() - Duration::from_secs(60);
        let save_in = |session: &str, written: SystemTime| {
            let mut c = parse(stdin(session, "Opus", 10.0).as_bytes()).unwrap();
            c.pane = Some("a".into());
            save(&c, &dir).unwrap();
            File::options()
                .write(true)
                .open(dir.join(format!("{session}.json")))
                .unwrap()
                .set_modified(written)
                .unwrap();
        };
        save_in("s-a", SystemTime::now());
        let mut watcher = Watcher::new(dir.clone(), started);
        assert_eq!(watcher.tick().len(), 1);
        assert!(watcher.tick().is_empty());
        // Su panel no se conocía: el siguiente sondeo la vuelve a dar, una vez.
        watcher.retry("s-a");
        let again = watcher.tick();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].session, "s-a");
        assert!(watcher.tick().is_empty());
        // Una escrita hace más de `RETRY` no se vuelve a leer: es de un panel que no es de esta app.
        save_in("s-otra", SystemTime::now() - RETRY - Duration::from_secs(5));
        assert_eq!(watcher.tick().len(), 1);
        watcher.retry("s-otra");
        assert!(watcher.tick().is_empty());
        // Ni una de antes del arranque (Ruling R11), ni una sesión que no es un nombre de archivo.
        save_in("s-vieja", started - Duration::from_secs(1));
        assert!(watcher.tick().is_empty());
        watcher.retry("s-vieja");
        watcher.retry("../s-a");
        assert!(watcher.tick().is_empty());
    }

    #[test]
    fn a_new_capture_says_how_to_resume() {
        let capture = |session: &str, pane: Option<&str>| {
            let mut c = parse(stdin(session, "Opus", 10.0).as_bytes()).unwrap();
            c.pane = pane.map(str::to_owned);
            c
        };
        let resume = |pane: &str, session: &str| FromPlugin::Relaunch {
            pane: pane.into(),
            command: Some(format!("claude --resume {session}")),
        };
        let mut r = Relaunches::default();
        assert_eq!(
            r.capture(&capture("s-1", Some("4127-3"))),
            Some(resume("4127-3", "s-1"))
        );
        // La misma sesión en el mismo panel: ya se dijo.
        assert_eq!(r.capture(&capture("s-1", Some("4127-3"))), None);
        // Otra sesión en ese panel (un `/clear` o un Claude nuevo), y la misma en otro panel.
        assert_eq!(
            r.capture(&capture("s-2", Some("4127-3"))),
            Some(resume("4127-3", "s-2"))
        );
        assert_eq!(
            r.capture(&capture("s-2", Some("4127-4"))),
            Some(resume("4127-4", "s-2"))
        );
        // Sin panel no hay a quién decírselo, y una sesión que no es un nombre de archivo no se escribe.
        assert_eq!(r.capture(&capture("s-3", None)), None);
        let mut odd = capture("s-4", Some("4127-5"));
        odd.session = "s-4; rm -rf ~".into();
        assert_eq!(r.capture(&odd), None);
        // Una más vieja que la que se dijo (la más nueva de antes del arranque que llega tarde) no la pisa.
        let mut vieja = capture("s-0", Some("4127-3"));
        vieja.at -= Duration::from_secs(60);
        assert_eq!(r.capture(&vieja), None);
    }

    /// `<dir>/kiosko-api` (el proyecto) y `<dir>/claude` (la carpeta de Claude), vacíos.
    fn carpetas(name: &str) -> (PathBuf, PathBuf) {
        let dir = scratch(name);
        let (proyecto, config) = (dir.join("kiosko-api"), dir.join("claude"));
        fs::create_dir_all(proyecto.join(".claude")).unwrap();
        fs::create_dir_all(&config).unwrap();
        (proyecto, config)
    }

    fn con_linea(path: &Path, command: &str) {
        let v = serde_json::json!({"statusLine": {"type": "command", "command": command}});
        fs::write(path, v.to_string()).unwrap();
    }

    fn comando(proyecto: Option<&Path>, config: &Path) -> Option<String> {
        original(proyecto, config, Fuentes::TODAS).map(|o| o.command)
    }

    #[test]
    fn the_project_line_wins() {
        let (proyecto, config) = carpetas("project-wins");
        let local = proyecto.join(".claude/settings.local.json");
        let compartida = proyecto.join(".claude/settings.json");
        let global = config.join("settings.json");
        con_linea(&local, "a.sh");
        con_linea(&compartida, "b.sh");
        con_linea(&global, "c.sh");
        assert_eq!(comando(Some(&proyecto), &config).as_deref(), Some("a.sh"));
        // Sin proyecto, la global.
        assert_eq!(comando(None, &config).as_deref(), Some("c.sh"));
        fs::remove_file(&local).unwrap();
        assert_eq!(comando(Some(&proyecto), &config).as_deref(), Some("b.sh"));
        fs::remove_file(&compartida).unwrap();
        assert_eq!(comando(Some(&proyecto), &config).as_deref(), Some("c.sh"));
        fs::remove_file(&global).unwrap();
        assert_eq!(original(Some(&proyecto), &config, Fuentes::TODAS), None);
        // Un proyecto sin `.claude` y una carpeta de Claude que no existe: nada, sin errores.
        let nada = scratch("project-wins-nada");
        assert_eq!(
            original(Some(&nada), &nada.join("no-existe"), Fuentes::TODAS),
            None
        );
    }

    #[test]
    fn only_the_chosen_sources_are_read() {
        let (proyecto, config) = carpetas("fuentes");
        con_linea(&proyecto.join(".claude/settings.local.json"), "a.sh");
        con_linea(&proyecto.join(".claude/settings.json"), "b.sh");
        con_linea(&config.join("settings.json"), "c.sh");
        let de = |f: &str| original(Some(&proyecto), &config, Fuentes::de(f)).map(|o| o.command);
        assert_eq!(de("user").as_deref(), Some("c.sh"));
        assert_eq!(de("project, user").as_deref(), Some("b.sh"));
        assert_eq!(de("user,local").as_deref(), Some("a.sh"));
        assert_eq!(de(""), None);
        assert_eq!(de("otra"), None);
        assert_eq!(Fuentes::de("local,project,user"), Fuentes::TODAS);
    }

    #[test]
    fn an_old_wrapper_gives_its_original() {
        let (proyecto, config) = carpetas("old-wrapper");
        let envuelta = instalar::line_command("/x/tsuba-agentes", Some("bash ~/s.sh"));
        let v = serde_json::json!({"statusLine": {"type": "command", "command": envuelta, "padding": 1}});
        fs::write(config.join("settings.json"), v.to_string()).unwrap();
        let mut resto = serde_json::Map::new();
        resto.insert("padding".into(), Value::from(1));
        assert_eq!(
            original(Some(&proyecto), &config, Fuentes::TODAS),
            Some(Original {
                command: "bash ~/s.sh".into(),
                resto
            })
        );
        // Envuelta dos veces (dos instalaciones): la de la persona, de una vez.
        let dos = instalar::line_command("/y/tsuba-agentes", Some(&envuelta));
        con_linea(&config.join("settings.json"), &dos);
        assert_eq!(comando(None, &config).as_deref(), Some("bash ~/s.sh"));
        // Con comillas y tubos en el original.
        let raro = r#"jq -r '.model.display_name' | sed "s/a/b/""#;
        con_linea(
            &config.join("settings.json"),
            &instalar::line_command(
                "/Users/ana/Tsuba.app/Contents/MacOS/tsuba-agentes",
                Some(raro),
            ),
        );
        assert_eq!(comando(None, &config).as_deref(), Some(raro));
    }

    #[test]
    fn tsuba_never_runs_itself() {
        let (proyecto, config) = carpetas("never-itself");
        con_linea(&config.join("settings.json"), "'/x/tsuba-agentes' linea");
        assert_eq!(original(Some(&proyecto), &config, Fuentes::TODAS), None);
        // Cualquier forma de `tsuba-agentes linea` que no se entienda se salta, y se mira la siguiente.
        con_linea(&config.join("settings.json"), "c.sh");
        for propia in [
            "tsuba-agentes linea --raro",
            "/x/tsuba-agentes linea",
            r#""/x/tsuba-agentes" linea"#,
            r#"/x/tsuba-agentes linea -- "bash s.sh""#,
            "exec '/a b/tsuba-agentes' linea",
            // Un envoltorio cuyo original es otra vez Tsuba sin original.
            &instalar::line_command("/x/tsuba-agentes", Some("/y/tsuba-agentes linea")),
        ] {
            con_linea(&proyecto.join(".claude/settings.local.json"), propia);
            assert_eq!(
                comando(Some(&proyecto), &config).as_deref(),
                Some("c.sh"),
                "{propia}"
            );
        }
        // Lo que solo se parece no se salta.
        for ajena in [
            "tsuba-agentes-viejo linea",
            "echo tsuba-agentes",
            "/x/tsuba-agentes pide",
        ] {
            con_linea(&proyecto.join(".claude/settings.local.json"), ajena);
            assert_eq!(comando(Some(&proyecto), &config).as_deref(), Some(ajena));
        }
    }

    #[test]
    fn a_broken_file_is_skipped() {
        let (proyecto, config) = carpetas("broken");
        let local = proyecto.join(".claude/settings.local.json");
        con_linea(&proyecto.join(".claude/settings.json"), "b.sh");
        for roto in [
            "{no es json",
            "",
            "[]",
            r#"{"statusLine": "a.sh"}"#,
            r#"{"statusLine": {"type": "command"}}"#,
            r#"{"statusLine": {"type": "command", "command": 5}}"#,
            r#"{"statusLine": {"type": "command", "command": "  "}}"#,
            r#"{"permissions": {}}"#,
        ] {
            fs::write(&local, roto).unwrap();
            assert_eq!(
                comando(Some(&proyecto), &config).as_deref(),
                Some("b.sh"),
                "{roto}"
            );
        }
        // Uno de más de 1 MiB no se lee.
        let grande = format!(
            r#"{{"statusLine":{{"type":"command","command":"a.sh"}},"x":"{}"}}"#,
            "y".repeat(1 << 20)
        );
        fs::write(&local, grande).unwrap();
        assert_eq!(comando(Some(&proyecto), &config).as_deref(), Some("b.sh"));
        // Una carpeta donde debería ir el archivo.
        fs::remove_file(&local).unwrap();
        fs::create_dir(&local).unwrap();
        assert_eq!(comando(Some(&proyecto), &config).as_deref(), Some("b.sh"));
    }

    #[test]
    fn the_project_comes_from_the_stdin() {
        let dentro =
            br#"{"session_id":"s-1","workspace":{"current_dir":"/r/sub","project_dir":"/r"}}"#;
        assert_eq!(project_dir(dentro), Some(PathBuf::from("/r")));
        for sin in [
            &br#"{"workspace":{"project_dir":""}}"#[..],
            br#"{"workspace":{"project_dir":"relativa"}}"#,
            br#"{"workspace":{"project_dir":5}}"#,
            br#"{"cwd":"/r"}"#,
            b"no es json",
        ] {
            assert_eq!(project_dir(sin), None, "{}", String::from_utf8_lossy(sin));
        }
    }
}
