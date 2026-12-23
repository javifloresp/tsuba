//! `tsuba-agentes`: el plugin «agentes» de Tsuba (docs/plugins.md). Sin argumentos corre como plugin: dice en la
//! ficha de cada panel en qué anda Claude Code (OSC 7501) o Codex (su rollout), en el pie cuánto lleva usado, y con
//! ⌘J o un clic en el pie abre el panel del agente con sus turnos y pasos (panel.rs), y ⌘⇧U el consumo de cada sesión
//! de Claude Code y Codex (consumo.rs). En el panel de cada proyecto llena «Uso» (hoy.rs), y le dice a la app
//! cómo retomar la sesión de Claude Code de cada panel (lineas.rs). En los ajustes llena las secciones Claude y Codex
//! (ajustes.rs) y Agentes (ajustes_permisos.rs). De los planes que corren los agentes manda la tarjeta de cada panel
//! (avance.rs), y a quien dirige varios, su tablero (taisho.rs).
//! `tsuba-agentes linea -- '<comando>'` envuelve la línea de estado de Claude Code (lineas.rs). `tsuba-agentes pide` es
//! el hook de permisos: le pregunta al plugin y el permiso se contesta desde el panel del agente (permisos.rs).
//! `tsuba-agentes pregunta` es el hook de las preguntas y los planes de Claude Code que el aviso puede contestar, y
//! `tsuba-agentes contestada`, el que avisa que una ya se contestó (preguntas.rs). Los avisos flotantes, de un permiso,
//! una pregunta o un turno que terminó, salen de avisos.rs.
//! `tsuba-agentes avance` dice en qué va el plan que corre un agente (avisar.rs), y `tsuba-agentes taisho`, quién dirige
//! varios y a quién le pasa el mando (mando.rs).
//! `tsuba-agentes pagina` abre algo en el explorador de la pestaña del agente y le enseña cómo quedó (pagina.rs).
//! `tsuba-agentes dentro` es el hook de lo que hacen por dentro los agentes: guarda la sesión y sus subagentes, y el
//! plugin la lee (dentro.rs).
//! `tsuba-agentes inicio` es el hook del inicio de cada sesión: le presenta Tsuba a Claude (inicio.rs). Los hooks que
//! llama el plugin `tsuba` llevan `--plugin`, y ceden mientras quede una instalación de antes (`ceder`).
//! `desinstalar` quita lo que dejó fuera de sus paneles un Tsuba de antes, como «Quitar lo de antes» en los ajustes
//! (antes.rs); `instalar` ya no hace falta y solo lo dice. Lo que dicen los dos y el uso van en el idioma de `LANG`.
//! `tsuba-agentes claude` es lo que hace el `claude` mínimo de los paneles: le pone la línea de estado de Tsuba al
//! `claude` de verdad (claude.rs).

mod ajustes;
mod ajustes_permisos;
mod antes;
mod avance;
mod avisar;
mod avisos;
mod barra;
mod claude;
mod codex;
mod consumo;
mod cuadrilla;
mod cuentas;
mod dentro;
mod estado;
mod hoy;
mod idioma;
mod inicio;
mod instalar;
mod lineas;
mod mando;
mod pagina;
mod panel;
mod permisos;
mod preguntas;
mod taisho;
mod transcripcion;
mod vistazos;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::panic;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use tsuba_plugin::{
    AVISOS, ButtonId, FromPlugin, PaneRef, RunState, ToPlugin, VERSION, decode, encode,
};

use crate::ajustes::Rutas;
use crate::ajustes_permisos::{Permisos, QUITAR_ANTES, Vistas};
use crate::avance::{Lector, Plan};
use crate::barra::{Barra, Sabe};
use crate::codex::{CodexEvent, Follower, POLL};
use crate::consumo::{Index, Session, Usage};
use crate::cuadrilla::{Dentro, Fichas, Metas, Tokens};
use crate::estado::Panes;
use crate::lineas::{Capture, Relaunches, Watcher};
use crate::mando::{Eleccion, Mando};
use crate::panel::Panel;
use crate::permisos::{Asks, Concedidas};
use crate::preguntas::Preguntas;
use crate::taisho::Sitios;
use crate::transcripcion::{Transcript, Turn};

fn main() {
    let mut args = env::args_os().skip(1);
    match args.next() {
        None => plugin(),
        Some(cmd) if cmd == "linea" => linea(args),
        Some(cmd) if cmd == "claude" => claude_minimo(args.collect()),
        Some(cmd) if cmd == "pide" => pide(con_plugin(args)),
        Some(cmd) if cmd == "pregunta" => pregunta(con_plugin(args)),
        Some(cmd) if cmd == "contestada" => contestada(con_plugin(args)),
        Some(cmd) if cmd == "dentro" => dentro(con_plugin(args)),
        Some(cmd) if cmd == "inicio" => inicio(),
        Some(cmd) if cmd == "avance" => std::process::exit(avance(args)),
        Some(cmd) if cmd == "taisho" => std::process::exit(taisho(args)),
        Some(cmd) if cmd == "pagina" => std::process::exit(pagina(args)),
        Some(cmd) if cmd == "ir" => std::process::exit(ir(args)),
        Some(cmd) if cmd == "instalar" => std::process::exit(instalar()),
        Some(cmd) if cmd == "desinstalar" => std::process::exit(desinstalar()),
        Some(_) => {
            eprintln!("{}", idioma::t(lang_env(), "uso-comandos"));
            std::process::exit(2);
        }
    }
}

/// `tsuba-agentes linea [--] <comando>`: lo que sigue es la línea de comando original, que corre `/bin/sh -c`
/// (lineas.rs lo explica). Sin comando, el original es el que correría Claude Code sin Tsuba (`lineas::original`): el
/// proyecto es `CLAUDE_PROJECT_DIR` o el `workspace.project_dir` del stdin, y la carpeta de Claude, `CLAUDE_CONFIG_DIR`
/// o `~/.claude`, solo en las fuentes de `lineas::FUENTES` si está; dentro de otro `linea` (con `lineas::MARCA`) no
/// se busca. Lee el stdin, guarda la captura en la
/// carpeta de estado del panel (`pane_state_dir`), anota los límites de la cuenta de Claude (cuentas.rs) y se reemplaza
/// por el original. Nunca escribe nada propio en la salida ni en los errores.
fn linea(args: impl Iterator<Item = OsString>) -> ! {
    let mut original: Vec<String> = args.map(|a| a.to_string_lossy().into_owned()).collect();
    if original.first().is_some_and(|a| a == "--") {
        original.remove(0);
    }
    let mut stdin = Vec::new();
    // Si la lectura falla a medias, lo leído es lo que recibe el original.
    let _ = io::stdin().lock().read_to_end(&mut stdin);
    if original.is_empty() && env::var_os(lineas::MARCA).is_none() {
        let proyecto = env::var_os("CLAUDE_PROJECT_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| lineas::project_dir(&stdin));
        let claude = claude_dir(env::var_os("CLAUDE_CONFIG_DIR"), env::var_os("HOME"));
        let fuentes =
            env::var(lineas::FUENTES).map_or(lineas::Fuentes::TODAS, |f| lineas::Fuentes::de(&f));
        if let Some(o) = claude.and_then(|c| lineas::original(proyecto.as_deref(), &c, fuentes)) {
            original.push(o.command);
        }
    }
    let pane = env::var("TSUBA_PANE").ok();
    // El entorno del envoltorio es el de Claude Code: su `.claude.json` es el de la sesión.
    let config = cuentas::claude_json(
        env::var_os("CLAUDE_CONFIG_DIR").as_deref(),
        env::var_os("HOME").as_deref(),
    );
    let code = lineas::wrap(
        &stdin,
        pane.as_deref(),
        &pane_state_dir(),
        config.as_deref(),
        &original,
    )
    .unwrap_or(126);
    std::process::exit(code)
}

/// `tsuba-agentes claude <args…>`: lo que hace el `claude` mínimo (`src/bin/claude.rs`, claude.rs). Busca el `claude`
/// de verdad en el `PATH`, le arma los argumentos con la línea de estado de Tsuba (este binario, `linea`) y se
/// reemplaza por él: `argv[0]` es su ruta. La original de los archivos sale del proyecto (`CLAUDE_PROJECT_DIR` o la
/// carpeta actual) y de la carpeta de Claude, solo de las fuentes de su `--setting-sources`, y solo se lee; esas
/// fuentes van al entorno de la sesión para `linea` (`lineas::FUENTES`). Un `--settings` de la persona que venía de
/// un archivo se une en uno de la carpeta de estado de Tsuba (`claude::DIR`), nunca en la de Claude. Uno que Tsuba no
/// lee pasa tal cual, sin la línea: el real dice qué tiene. Sin real, una línea y 127; un real del instalador nativo más viejo que
/// `CLAUDE_MINIMO`, una línea y sigue; un `exec` que falla, una línea y 126.
fn claude_minimo(args: Vec<OsString>) -> ! {
    let lang = idioma::del_hello(&env::var("LANG").unwrap_or_default());
    // El mismo proceso ya pasó por aquí: el «real» de antes era otro `claude` mínimo que no se reconoció. Sin esto,
    // vueltas sin fin; los `claude` que abre la sesión son otros procesos.
    let pid = std::process::id().to_string();
    let vuelta = env::var_os(claude::VUELTA).is_some_and(|v| v == pid.as_str());
    let real = env::var_os("PATH")
        .and_then(|p| claude::real(&p))
        .filter(|_| !vuelta);
    let Some(real) = real else {
        eprintln!("{}", idioma::t(lang, "sin-claude"));
        std::process::exit(127);
    };
    if let Some(v) = claude::version_nativa(&real).filter(|v| *v < tsuba_plugin::CLAUDE_MINIMO) {
        let texto = |(a, b, c): (u32, u32, u32)| format!("{a}.{b}.{c}");
        eprintln!(
            "{}",
            idioma::t(lang, "claude-viejo")
                .replace("{v}", &texto(v))
                .replace("{min}", &texto(tsuba_plugin::CLAUDE_MINIMO))
        );
    }
    let agentes = env::current_exe().ok();
    let proyecto = env::var_os("CLAUDE_PROJECT_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::current_dir().ok());
    // Las fuentes que la persona eligió con `--setting-sources`: `linea` solo busca en ellas. Sin elegir, ninguna
    // marca, aunque la traiga el entorno (de una sesión de afuera que sí eligió).
    let fuentes = claude::fuentes(&args);
    let elegidas = fuentes.as_ref().map_or(lineas::Fuentes::TODAS, |f| {
        lineas::Fuentes::de(&f.to_string_lossy())
    });
    let carpeta = claude_dir(env::var_os("CLAUDE_CONFIG_DIR"), env::var_os("HOME"));
    let original = carpeta.and_then(|c| lineas::original(proyecto.as_deref(), &c, elegidas));
    let leer = |p: &Path| std::fs::read_to_string(p);
    let estado = pane_state_dir().join(claude::DIR);
    let guardar = |json: &str| claude::guardar(&estado, json);
    let finales = agentes
        .as_deref()
        .and_then(Path::to_str)
        .and_then(|a| claude::argumentos(&args, a, original.as_ref(), &leer, &guardar).ok())
        .unwrap_or(args);
    let mut real_cmd = std::process::Command::new(&real);
    real_cmd.args(finales).env(claude::VUELTA, &pid);
    match fuentes {
        Some(f) => real_cmd.env(lineas::FUENTES, f),
        None => real_cmd.env_remove(lineas::FUENTES),
    };
    let err = real_cmd.exec();
    eprintln!(
        "{}",
        idioma::t(lang, "claude-no-corre")
            .replace("{f}", &real.display().to_string())
            .replace("{err}", &err.to_string())
    );
    std::process::exit(126)
}

/// Si los argumentos de un hook traen `--plugin`: lo llama el plugin `tsuba` (`paneles/tsuba/hooks/hooks.json`), no
/// una instalación de antes. Lo demás se ignora, como siempre.
fn con_plugin(mut args: impl Iterator<Item = OsString>) -> bool {
    args.any(|a| a == "--plugin")
}

/// Con `--plugin`, mientras quede lo de antes: si el `settings.json` de la carpeta de Claude (`CLAUDE_CONFIG_DIR` o
/// `~/.claude`) ya trae el hook `sub` de Tsuba con un binario que todavía corre (`instalar::de_antes`, `instalar::vive`
/// con `HOME` y `PATH`), Claude Code también corre ese, y contesta él. Entonces este se traga el stdin y sale con 0 sin
/// hablar con la app: un permiso sale una vez, no dos. Solo lee. Una sesión cuyo `--setting-sources` no trae `user`
/// (`lineas::FUENTES`, que pone el `claude` mínimo) no carga los hooks de la carpeta de Claude: ahí no cede.
fn ceder(plugin: bool, sub: &str) {
    if !plugin {
        return;
    }
    let fuentes = env::var_os(lineas::FUENTES);
    if fuentes.is_some_and(|f| !lineas::Fuentes::de(&f.to_string_lossy()).user) {
        return;
    }
    let settings = settings_path(env::var_os("CLAUDE_CONFIG_DIR"), env::var_os("HOME"))
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let (home, path) = (env::var_os("HOME"), env::var_os("PATH"));
    let vive = |ruta: &str| instalar::vive(ruta, home.as_deref(), path.as_deref());
    if settings.is_some_and(|s| instalar::de_antes(&s, sub, &vive)) {
        let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
        std::process::exit(0);
    }
}

/// `tsuba-agentes inicio`: el hook `SessionStart` del plugin (inicio.rs). Imprime el contexto en el idioma de `LANG`
/// y marca la sesión en la carpeta de estado del panel. Sale siempre con 0; un error al marcar o un pánico se callan,
/// como en `pide`, y el contexto sale igual.
fn inicio() -> ! {
    let lang = idioma::del_hello(&env::var("LANG").unwrap_or_default());
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let salida =
        panic::catch_unwind(|| inicio::inicio(io::stdin().lock(), &pane_state_dir(), lang));
    panic::set_hook(hook);
    let salida = salida.unwrap_or_else(|_| inicio::salida(lang, env!("CARGO_PKG_VERSION")));
    let mut out = io::stdout().lock();
    let _ = out.write_all(salida.as_bytes());
    let _ = out.write_all(b"\n");
    let _ = out.flush();
    std::process::exit(0)
}

/// `tsuba-agentes pide`: el hook `PermissionRequest` (permisos.rs). Sale siempre con 0; imprime la decisión si el
/// permiso se contestó en Tsuba, y si no, nada: la pregunta es de la terminal. Un pánico se atrapa y se calla, como en
/// `linea`: una salida rota confundiría a Claude Code.
fn pide(plugin: bool) -> ! {
    ceder(plugin, "pide");
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let decision = panic::catch_unwind(|| {
        let mut stdin = Vec::new();
        let _ = io::stdin().lock().read_to_end(&mut stdin);
        let pane = env::var("TSUBA_PANE").ok();
        let sock = pane_state_dir().join(permisos::SOCK);
        permisos::ask(&stdin, pane.as_deref(), &sock, espera())
    });
    panic::set_hook(hook);
    if let Ok(Some(json)) = decision {
        let mut out = io::stdout().lock();
        let _ = out.write_all(json.as_bytes());
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }
    std::process::exit(0)
}

/// `tsuba-agentes pregunta`: el hook `PreToolUse` de `AskUserQuestion` y `ExitPlanMode` (preguntas.rs). Como `pide`:
/// sale siempre con 0, imprime la salida si la pregunta se contestó en Tsuba y, si no, nada; un pánico se atrapa y se
/// calla. La razón de «Seguir planeando» va en el idioma de `LANG`.
fn pregunta(plugin: bool) -> ! {
    ceder(plugin, "pregunta");
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let salida = panic::catch_unwind(|| {
        let mut stdin = Vec::new();
        let _ = io::stdin().lock().read_to_end(&mut stdin);
        let pane = env::var("TSUBA_PANE").ok();
        let sock = pane_state_dir().join(preguntas::SOCK);
        let lang = idioma::del_hello(&env::var("LANG").unwrap_or_default());
        preguntas::preguntar(&stdin, pane.as_deref(), &sock, espera(), lang)
    });
    panic::set_hook(hook);
    if let Ok(Some(json)) = salida {
        let mut out = io::stdout().lock();
        let _ = out.write_all(json.as_bytes());
        let _ = out.write_all(b"\n");
        let _ = out.flush();
    }
    std::process::exit(0)
}

/// `tsuba-agentes contestada`: el hook `PostToolUse` de `AskUserQuestion` y `ExitPlanMode` (preguntas.rs). Le dice al
/// plugin que la pregunta de su panel ya se contestó, y no espera nada. Como `pregunta`: sale siempre con 0, no imprime
/// nada, y un pánico se atrapa y se calla.
fn contestada(plugin: bool) -> ! {
    ceder(plugin, "contestada");
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let _ = panic::catch_unwind(|| {
        let mut stdin = Vec::new();
        let _ = io::stdin().lock().read_to_end(&mut stdin);
        let pane = env::var("TSUBA_PANE").ok();
        let sock = pane_state_dir().join(preguntas::SOCK);
        preguntas::contestada(&stdin, pane.as_deref(), &sock)
    });
    panic::set_hook(hook);
    std::process::exit(0)
}

/// `tsuba-agentes dentro`: el hook `PreToolUse`, `PostToolUse`, `SubagentStart` y `SubagentStop` de lo que hacen los
/// agentes por dentro (dentro.rs). Guarda la sesión y avisa al plugin. Como `contestada`: sale siempre con 0, no
/// imprime nada, y un pánico se atrapa y se calla.
fn dentro(plugin: bool) -> ! {
    ceder(plugin, "dentro");
    let pane = env::var("TSUBA_PANE").ok().filter(|p| !p.is_empty());
    let state_dir = pane_state_dir();
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let _ = panic::catch_unwind(|| {
        por_dentro(
            io::stdin().lock(),
            pane.clone(),
            &state_dir,
            SystemTime::now(),
        );
        // Fuera de un panel no se guardó nada que releer. El aviso va dentro: si no puede abrir su hilo, también se
        // calla.
        if pane.is_some() {
            avisar::tocar(&state_dir.join(avisar::SOCK));
        }
    });
    panic::set_hook(hook);
    std::process::exit(0)
}

/// Lee hasta MAX_STDIN y vacía lo que sobre (Claude Code no recibe un tubo roto); fuera de un panel (`pane` None) no
/// guarda nada. Uno de más de MAX_STDIN se descarta.
fn por_dentro(mut stdin: impl Read, pane: Option<String>, state_dir: &Path, ahora: SystemTime) {
    let mut bytes = Vec::new();
    let leido = match pane {
        Some(_) => (&mut stdin)
            .take(dentro::MAX_STDIN + 1)
            .read_to_end(&mut bytes),
        None => Ok(0),
    };
    let _ = io::copy(&mut stdin, &mut io::sink());
    let Some(pane) = pane else {
        return;
    };
    if leido.is_ok() && bytes.len() as u64 <= dentro::MAX_STDIN {
        let _ = dentro::registrar(&bytes, Some(&pane), state_dir, ahora);
    }
}

const USO_AVANCE: &str = "uso: tsuba-agentes avance --plan <id> < contrato.json
     tsuba-agentes avance --plan <id> --n <n> --state <estado> [--sha <sha>] [--note <texto>]
  <id>: el nombre del plan, el mismo en cada aviso, como 2026-12-12-mi-plan
  <estado>: pending, implementing, reviewing, fixing, approved o blocked";

/// `tsuba-agentes avance`: guarda en qué va un plan (avisar.rs). Sale con 2 si no entiende lo que se le pide y, si no,
/// con 0 aunque no haya podido: el agente no se detiene por esto. Lo que no pudo lo dice en los errores.
fn avance(args: impl Iterator<Item = OsString>) -> i32 {
    let pedido = match avisar::pedido(args.map(|a| a.to_string_lossy().into_owned())) {
        Ok(pedido) => pedido,
        Err(err) => {
            eprintln!("tsuba-agentes avance: {err}\n{USO_AVANCE}");
            return 2;
        }
    };
    let mut stdin = Vec::new();
    if pedido.cambio.is_none() {
        // Uno más grande que lo que se lee de un archivo se corta, y entonces no es un contrato.
        let _ = io::stdin()
            .lock()
            .take(avance::MAX_FILE)
            .read_to_end(&mut stdin);
    }
    let sesion = env::var("CLAUDE_CODE_SESSION_ID").ok();
    let hecho = avisar::avisar(
        &pedido,
        &stdin,
        &pane_state_dir(),
        sesion.as_deref(),
        SystemTime::now(),
    );
    if let Err(err) = hecho {
        eprintln!("tsuba-agentes avance: {err}");
    }
    0
}

const USO_TAISHO: &str = "uso: tsuba-agentes taisho --mando <id> < contrato.json
     tsuba-agentes taisho --mando <id> --vigila
     tsuba-agentes taisho --mando <id> --relevo <traspaso.md>
     tsuba-agentes taisho --mando <id> --tomar [--sin-relevo]
  <id>: el nombre del mando, el mismo siempre, como 2026-12-12-mi-proyecto
  contrato.json: {\"title\": \"Mi proyecto\", \"plans\": [los <id> de sus planes en `avance`]}
  --vigila y --relevo esperan: córrelos en segundo plano y haz lo que digan al terminar";

/// `tsuba-agentes taisho`: quién dirige unos planes y a quién le pasa el mando (mando.rs). Sale con 2 si no entiende lo
/// que se le pide y con 1 si no pudo: aquí el agente sí se detiene. Lo que Claude tiene que leer va en la salida.
fn taisho(args: impl Iterator<Item = OsString>) -> i32 {
    let falla = |err: String| {
        eprintln!("tsuba-agentes taisho: {err}");
        1
    };
    let pedido = match mando::pedido(args.map(|a| a.to_string_lossy().into_owned())) {
        Ok(pedido) => pedido,
        Err(err) => {
            falla(format!("{err}\n{USO_TAISHO}"));
            return 2;
        }
    };
    let Some(yo) = env::var("CLAUDE_CODE_SESSION_ID")
        .ok()
        .filter(|s| !s.is_empty())
    else {
        return falla(
            "no sé qué sesión eres: falta CLAUDE_CODE_SESSION_ID. Córrelo desde Claude Code".into(),
        );
    };
    let root = match env::current_dir() {
        Ok(root) => root,
        Err(err) => return falla(format!("no sé en qué carpeta estoy: {err}")),
    };
    let mut stdin = Vec::new();
    if pedido.forma == mando::Forma::Guarda {
        // Como en `avance`: uno más grande se corta, y entonces no es un contrato.
        let _ = io::stdin()
            .lock()
            .take(avance::MAX_FILE)
            .read_to_end(&mut stdin);
    }
    match mando::correr(&pedido, &stdin, &pane_state_dir(), &yo, &root) {
        Ok(dice) => {
            if let Some(dice) = dice {
                println!("{dice}");
            }
            0
        }
        Err(err) => falla(err),
    }
}

/// `tsuba-agentes pagina`: lo que un agente abre y ve en el explorador de su pestaña (pagina.rs).
fn pagina(args: impl Iterator<Item = OsString>) -> i32 {
    let args: Vec<OsString> = args.collect();
    pagina::pagina(
        &args,
        env::var("TSUBA_PANE").ok(),
        &pane_state_dir(),
        &env::current_dir().unwrap_or_default(),
        pagina::textos(|v| env::var(v).ok()),
    )
}

/// `tsuba-agentes ir <panel>`: la persona eligió ese panel fuera de Tsuba, como en la barra del escritorio (pagina.rs).
fn ir(args: impl Iterator<Item = OsString>) -> i32 {
    let args: Vec<OsString> = args.collect();
    pagina::ir(
        &args,
        &pane_state_dir(),
        pagina::textos(|v| env::var(v).ok()),
    )
}

/// El idioma de la línea de comandos: el de `LANG`.
fn lang_env() -> &'static str {
    idioma::del_hello(&env::var("LANG").unwrap_or_default())
}

/// `tsuba-agentes instalar`: ya no hace falta, porque el plugin `tsuba` entra por el entorno de cada panel. Lo dice y
/// no toca nada.
fn instalar() -> i32 {
    println!("{}", idioma::t(lang_env(), "instalar-ya-no"));
    0
}

/// `tsuba-agentes desinstalar`: «Quitar lo de antes» en la terminal, con `antes::leer` y `antes::quitar`, los mismos
/// del botón de los ajustes. Muestra lo que quedó de antes (el cambio en `settings.json`, los skills y la copia de
/// `~/.local/bin`), pregunta «¿Aplicar? [s/N]» y solo con «s» (o «y», en inglés) lo quita: el `settings.json` con su
/// respaldo, y lo demás a `agentes/respaldos/` de la carpeta de estado (`TSUBA_STATE_DIR` en un panel). Un
/// `settings.json` que no se puede leer o planear no se toca: lo dice, y sale con 1 aunque quite lo demás. Todo en el
/// idioma de `LANG`.
fn desinstalar() -> i32 {
    let lang = lang_env();
    let t = |clave| idioma::t(lang, clave);
    let Some(claude) = claude_dir(env::var_os("CLAUDE_CONFIG_DIR"), env::var_os("HOME")) else {
        eprintln!("{}", t("sin-carpeta-claude"));
        return 1;
    };
    let home = env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    let settings = claude.join("settings.json");
    println!("{}", settings.display());
    // Lo que no deja leer o planear el archivo: `antes::leer` lo deja fuera, y aquí se dice por qué.
    let (falla, plan) = match instalar::resolve(&settings) {
        Err(dicho) => (Some(dicho.texto(lang)), None),
        Ok((path, Some(text))) => match instalar::plan_uninstall(&text, Path::new("")) {
            Ok(plan) => (None, Some(plan)),
            Err(d) => {
                let dice = d.texto(lang);
                let falla = format!("{}: {dice}. {}", path.display(), t("no-cambie-settings"));
                (Some(falla), None)
            }
        },
        Ok((_, None)) => (None, None),
    };
    if let Some(falla) = &falla {
        eprintln!("{falla}");
    }
    let code = i32::from(falla.is_some());
    let antes = antes::leer(&settings, &claude, home.as_deref());
    let queda = antes.copia_queda.as_ref().map(|(copia, quien)| {
        let dice = quien.dicho(&copia.display().to_string()).texto(lang);
        dice.trim_start_matches("// ").to_owned()
    });
    // Lo que el plan no quita y dice por qué (la línea de Tsuba con claves de la persona), cuando no hay plan que
    // enseñar: `show` ya las dice si lo hay. Sin cambios en settings.json, que la línea de estado no sea la de Tsuba
    // no dice nada: es lo de siempre.
    let notas: Vec<&str> = match &antes.settings {
        Some(_) => Vec::new(),
        None => plan
            .iter()
            .flat_map(|p| &p.notes)
            .map(String::as_str)
            .filter(|n| *n != instalar::NOT_OURS)
            .collect(),
    };
    for nota in &notas {
        println!("  · {}", idioma::t(lang, nota));
    }
    if antes.nada() {
        if let Some(queda) = &queda {
            println!("{queda}");
        }
        // Algo de Tsuba se queda, aunque no sea mío quitarlo: no se puede decir que no quedó nada.
        if notas.is_empty() && queda.is_none() && falla.is_none() {
            println!("{}", t("desinstalar-nada"));
        } else if falla.is_none() {
            println!("{}", t("desinstalar-nada-mio"));
        }
        return code;
    }
    if let Some(plan) = &antes.settings {
        print!("{}", instalar::show(plan, lang));
    }
    // La carpeta de estado del panel, como el botón de los ajustes: en un panel, la de su Tsuba.
    let respaldos = pane_state_dir().join(instalar::BACKUPS);
    let mueve: Vec<&PathBuf> = antes.skills.iter().chain(&antes.copia).collect();
    if !mueve.is_empty() {
        let a = idioma::Dicho::new("desinstalar-mueve").con("dir", respaldos.display().to_string());
        println!("\n{}", a.texto(lang));
        for de in mueve {
            println!("  {}", de.display());
        }
    }
    if let Some(queda) = &queda {
        println!("\n{queda}");
    }
    print!("\n{} ", t("aplicar"));
    let _ = io::stdout().flush();
    let mut answer = String::new();
    let _ = io::stdin().lock().read_line(&mut answer);
    if !answer.ends_with('\n') {
        println!();
    }
    if !matches!(
        answer.trim().to_lowercase().as_str(),
        "s" | "sí" | "si" | "y" | "yes"
    ) {
        println!("{}", t("no-cambie"));
        return code;
    }
    let antes::Quitado {
        hechos,
        a_medias,
        error,
    } = antes::quitar(&antes, &settings, &respaldos);
    if hechos.is_empty() && error.is_none() {
        // Alguien lo quitó entre leer y contestar.
        println!("{}", t("desinstalar-nada"));
    } else if !hechos.is_empty() {
        println!("{}", t("desinstalar-listo"));
        for fue in &hechos {
            println!("  {}", fue.display());
        }
    }
    for sigue in &a_medias {
        let dice = idioma::Dicho::new("desinstalar-a-medias").con("f", sigue.display().to_string());
        eprintln!("{}", dice.texto(lang));
    }
    match error {
        Some(err) => {
            let dice =
                idioma::Dicho::new("desinstalar-no-pude").con("err", idioma::error(lang, &err));
            eprintln!("{}", dice.texto(lang));
            1
        }
        None => code,
    }
}

/// El `settings.json` de Claude Code: `$CLAUDE_CONFIG_DIR/settings.json` si la variable está (Claude Code la respeta;
/// Ruling R21), si no `~/.claude/settings.json`.
fn settings_path(config: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    claude_dir(config, home).map(|dir| dir.join("settings.json"))
}

/// La carpeta de Claude Code: `$CLAUDE_CONFIG_DIR` si está, si no `~/.claude`. Ahí están `settings.json` y
/// `projects/` (las transcripciones). Siempre absoluta: un `CLAUDE_CONFIG_DIR` relativo haría relativos los enlaces
/// que «Quitar lo de antes» deja en los respaldos.
fn claude_dir(config: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let nonempty = |v: Option<OsString>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = nonempty(config).or_else(|| nonempty(home).map(|home| home.join(".claude")))?;
    Some(std::path::absolute(&dir).unwrap_or(dir))
}

fn plugin() {
    let codex_home = std::env::var_os("CODEX_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".codex")));
    let sessions = codex_home.as_ref().map(|d| d.join("sessions"));
    let claude = claude_dir(env::var_os("CLAUDE_CONFIG_DIR"), env::var_os("HOME"));
    let projects = claude.as_ref().map(|d| d.join("projects"));
    let settings = claude.as_ref().map(|d| d.join("settings.json"));
    let rutas = Rutas {
        claude,
        config: cuentas::claude_json(
            env::var_os("CLAUDE_CONFIG_DIR").as_deref(),
            env::var_os("HOME").as_deref(),
        ),
        codex: codex_home,
        home: env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from),
        // Como en `instalar`: sin resolver enlaces.
        me: env::current_exe().and_then(std::path::absolute).ok(),
    };
    if let Err(err) = run(
        BufReader::new(io::stdin()),
        io::stdout().lock(),
        sessions,
        projects,
        settings,
        rutas,
    ) {
        eprintln!("agentes: la app ya no lee: {err}");
    }
}

/// La carpeta de estado de `linea`, `pide`, `avance` y `taisho`, que corren en un panel: la que la app puso en su
/// `TSUBA_STATE_DIR`, si es una ruta absoluta, y si no `state_dir`. Así una build de desarrollo, que usa `tsuba-dev`,
/// y su plugin se encuentran.
/// Lo que un hook espera la respuesta: lo que la app le puso al panel o, sin eso, lo de su `tsuba.toml`
/// (`permisos::espera`).
fn espera() -> Duration {
    let del_panel = env::var(tsuba_plugin::ESPERAR_ENV).ok();
    let path = config_path(env::var_os("XDG_CONFIG_HOME"), env::var_os("HOME"));
    permisos::espera(
        del_panel.as_deref(),
        std::fs::read_to_string(path).ok().as_deref(),
    )
}

/// El `tsuba.toml` de la app: `$XDG_CONFIG_HOME/tsuba/tsuba.toml`, o `~/.config/tsuba/tsuba.toml` si la variable no
/// está o no es una ruta absoluta (la regla de la app, config.rs).
fn config_path(xdg: Option<OsString>, home: Option<OsString>) -> PathBuf {
    xdg.map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(".config"))
        .join("tsuba/tsuba.toml")
}

fn pane_state_dir() -> PathBuf {
    from_pane(env::var_os("TSUBA_STATE_DIR"))
        .unwrap_or_else(|| state_dir(env::var_os("XDG_STATE_HOME"), env::var_os("HOME")))
}

fn from_pane(dir: Option<OsString>) -> Option<PathBuf> {
    dir.map(PathBuf::from).filter(|dir| dir.is_absolute())
}

/// La carpeta de estado de Tsuba: `$XDG_STATE_HOME/tsuba`, o `~/.local/state/tsuba` si la variable no está o no es una
/// ruta absoluta (la regla de la app). En modo plugin manda la que trae el `hello` de la app.
///
/// Siempre `tsuba`, nunca la `tsuba-dev` de las builds de desarrollo: `tsuba-agentes` es el binario que se instala, y
/// en un panel de una build de desarrollo `TSUBA_STATE_DIR` ya dice cuál (`pane_state_dir`).
fn state_dir(xdg: Option<OsString>, home: Option<OsString>) -> PathBuf {
    xdg.map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| PathBuf::from(home.unwrap_or_default()).join(".local/state"))
        .join("tsuba")
}

/// Cada cuánto se revisan las carpetas de los avances.
const AVANCE: Duration = Duration::from_secs(2);
/// Lo que se espera a los toques que siguen a uno que llegó en ráfaga: los hooks de por dentro tocan a cada paso de cada
/// agente, y una lectura los junta.
const RESPIRO: Duration = Duration::from_millis(250);

/// Lo que despierta al bucle del plugin.
enum Input {
    Msg(ToPlugin),
    /// Se cerró el stdin.
    End,
    Codex(PaneRef, Vec<CodexEvent>),
    /// Capturas nuevas de la línea de estado de Claude Code.
    Lineas(Vec<Capture>),
    /// La captura más nueva de cada panel que se abrió, aunque sea de antes del arranque: solo para su `Relaunch`
    /// (Ruling R26).
    Newest(Vec<Capture>),
    /// Lo que se leyó de la transcripción de Claude Code de un panel.
    Turns(PaneRef, PathBuf, Vec<Turn>),
    /// Las sesiones de Claude Code y Codex, para el consumo, con los nombres de los lados (`consumo::side_names`).
    Usage(Vec<Session>, Vec<(Option<String>, String)>),
    /// Lo que gastaron los agentes, para el vistazo del gasto de un panel, y cuándo se leyó.
    Gasto(PaneRef, hoy::Gasto, SystemTime),
    /// «Uso» de un proyecto (`FromPlugin::ProjectSection`) o una sección de los ajustes
    /// (`FromPlugin::SettingsSection`), tal cual se manda.
    Section(FromPlugin),
    /// Este plugin es el que escucha los permisos en su carpeta de estado.
    Escucha,
    /// Una pregunta de permiso, o que su hook se fue.
    Pide(permisos::Event),
    /// Una pregunta que el aviso puede contestar, o que su hook se fue.
    Pregunta(preguntas::Event),
    /// Los planes y los mandos, porque algo cambió.
    Avance(Avances),
}

/// Lo que dicen los archivos de los planes y de quién los dirige.
#[derive(Clone, Default, PartialEq)]
struct Avances {
    planes: Vec<Plan>,
    /// Los que se ven, con su id.
    mandos: Vec<(String, Mando)>,
    /// La elección de cada oferta de ahora.
    elegidos: BTreeMap<String, Eleccion>,
    /// Cómo se llama cada sesión de Claude Code. Solo si hay mandos.
    nombres: BTreeMap<String, String>,
    /// Lo que cuentan los hooks de cada sesión de Claude Code (dentro.rs), por su id.
    sesiones: BTreeMap<String, dentro::Sesion>,
    /// Los tokens de los agentes de los planes (`Fichas::al_dia`).
    tokens: Tokens,
    /// Lo que dice el `meta.json` de los subagentes de los planes que todavía cuentan (`cuadrilla::metas`).
    metas: Metas,
}

/// Lo que se le pide al hilo del consumo.
#[derive(Debug, PartialEq)]
enum Ask {
    /// Las sesiones, para la hoja (⌘⇧U).
    Usage,
    /// «Uso» del proyecto de `root`, con sus carpetas (`ProjectOpened`).
    Project(PathBuf, Vec<PathBuf>),
    /// El gasto para el vistazo del gasto de un panel, con las carpetas de su proyecto (`ToPlugin::Vistazo`).
    Gasto(PaneRef, Vec<PathBuf>),
}

/// Lo que un mensaje de la app le pide al hilo del consumo, aparte de las sesiones de la hoja: «Uso» del proyecto que
/// se abrió, o el gasto del vistazo del gasto que se abrió. Los otros vistazos no piden nada.
fn pide_al_consumo(msg: &ToPlugin) -> Option<Ask> {
    match msg {
        ToPlugin::ProjectOpened { root, dirs, .. } => {
            Some(Ask::Project(root.clone(), dirs.clone()))
        }
        ToPlugin::Vistazo { pane, id, dirs } if id == vistazos::GASTO => {
            Some(Ask::Gasto(pane.clone(), dirs.clone()))
        }
        _ => None,
    }
}

/// Lo que se le pide al hilo de los ajustes.
#[derive(PartialEq)]
enum Pedido {
    /// Una sección, por su id.
    Seccion(String),
    /// La de los permisos, con las reglas «Siempre» de ahora y la captura más nueva de cada panel abierto (para
    /// `ajustes_permisos::sin_cargar`); con un clic en uno de sus botones y cuándo fue, después de hacer lo suyo.
    Permisos(Concedidas, Vec<Capture>, Option<(ButtonId, Instant)>),
}

/// El plugin: lee mensajes de `input` hasta `bye` o el fin del stdin (Ruling R12: el menú Salir de la Mac cierra la
/// app sin `bye`), y escribe sus respuestas en `out`. Los rollouts de Codex en `sessions` y las capturas de la línea de
/// estado (en la carpeta de estado del `hello`) y las transcripciones de Claude Code se leen en otros hilos: este no
/// espera al disco, salvo mientras un taisho ofrece el mando: entonces lee el `.git` de la carpeta de cada agente, una
/// vez por oferta (`taisho::Sitios`), y guarda a quién se eligió (`elige`). En otros hilos van también el consumo y
/// «Uso», de `sessions` y de `projects` (la carpeta de las transcripciones), con los commits de cada proyecto, y el
/// socket de los permisos, que lee `settings` (el `settings.json` de Claude Code) para saber si Raccoon también pregunta.
/// El socket de las preguntas que contesta el aviso. Los avances de los planes, de la carpeta de estado y de la
/// de Raccoon, con los mandos, sus elecciones y los nombres de las sesiones, y lo que dejan los hooks de por dentro:
/// las sesiones, los tokens de sus agentes y el `meta.json` de sus subagentes; aquí solo se arman las tarjetas con lo
/// que ya se leyó (`cuadrilla::Dentro`). Y las secciones de los ajustes, de `rutas`; la de los agentes, además, quita
/// lo de antes (antes.rs) de la carpeta de Claude de `rutas` si se lo pide su botón.
fn run(
    input: impl BufRead + Send + 'static,
    mut out: impl Write,
    sessions: Option<PathBuf>,
    projects: Option<PathBuf>,
    settings: Option<PathBuf>,
    rutas: Rutas,
) -> io::Result<()> {
    // Ruling R11: las capturas de antes de este arranque son de otro arranque de la app.
    let started = SystemTime::now();
    let (tx, rx) = mpsc::channel();
    let reader = tx.clone();
    thread::spawn(move || read_input(input, &reader));
    let mut captures_tx = Some(tx.clone());
    // Las capturas que llegaron antes que su panel vuelven al hilo que las lee, y los paneles que se abren van ahí a
    // buscar su captura más nueva.
    let mut retry: Option<Sender<String>> = None;
    let mut opened: Option<Sender<PaneRef>> = None;
    let (transcripts, list) = mpsc::channel();
    let turns_tx = tx.clone();
    thread::spawn(move || read_transcripts(&list, &turns_tx));
    let mut usage_tx = Some((tx.clone(), sessions.clone(), projects));
    let mut usage_ask: Option<Sender<Ask>> = None;
    let mut pide_tx = Some((tx.clone(), settings));
    let mut pregunta_tx = Some(tx.clone());
    let mut ajustes_tx = Some(tx.clone());
    let mut ajustes_ask: Option<Sender<Pedido>> = None;
    let mut avance_tx = Some((tx.clone(), rutas.home.clone()));
    let watch = sessions.map(|dir| {
        let (watch, list) = mpsc::channel();
        thread::spawn(move || follow(dir, &list, &tx));
        watch
    });

    let mut panes = Panes::default();
    let mut panel = Panel::default();
    let mut usage = Usage::default();
    let mut asks = Asks::default();
    let mut preguntas = Preguntas::default();
    let mut relaunches = Relaunches::default();
    // La captura más nueva de cada panel abierto, de las que leyó `watch_lineas` desde el arranque.
    let mut vistas = Vistas::default();
    let mut watched = Vec::new();
    let mut read = Vec::new();
    let mut avances = Avances::default();
    let mut dichas = BTreeMap::new();
    let mut dichos = BTreeMap::new();
    let mut avisados = Vec::new();
    let mut sitios = Sitios::default();
    // La carpeta de estado del `hello`, y la última elección que guardó este plugin en cada mando.
    let mut estado = PathBuf::new();
    let mut barra = Barra::new(rutas.me.clone());
    let mut elecciones = BTreeMap::new();
    for got in rx {
        let now = SystemTime::now();
        let replies = match got {
            Input::Msg(ToPlugin::Bye) | Input::End => break,
            Input::Msg(ToPlugin::Hello {
                state_dir, lang, ..
            }) => {
                eprintln!("agentes: carpeta de estado {}", state_dir.display());
                estado.clone_from(&state_dir);
                let lang = idioma::del_hello(&lang);
                panes.lang = lang;
                usage.set_lang(lang);
                if let Some(tx) = captures_tx.take() {
                    let watcher = Watcher::new(state_dir.join(lineas::DIR), started);
                    let (again, retries) = mpsc::channel();
                    retry = Some(again);
                    let (open, opens) = mpsc::channel();
                    opened = Some(open);
                    thread::spawn(move || watch_lineas(watcher, &retries, &opens, &tx));
                }
                if let Some((tx, codex, claude)) = usage_tx.take() {
                    let (ask, asks) = mpsc::channel();
                    let state = state_dir.clone();
                    let roots = (claude.unwrap_or_default(), codex.unwrap_or_default());
                    thread::spawn(move || read_usage(&state, &roots.0, &roots.1, lang, &asks, &tx));
                    usage_ask = Some(ask);
                }
                if let Some(tx) = ajustes_tx.take() {
                    let (ask, asks) = mpsc::channel();
                    let (rutas, cuentas) = (rutas.clone(), state_dir.join(cuentas::DIR));
                    let respaldos = state_dir.join(instalar::BACKUPS);
                    let inicios = state_dir.join(inicio::INICIOS);
                    thread::spawn(move || {
                        // Busca `paneles/` junto a este binario: en este hilo, no en el del plugin.
                        let permisos = rutas.claude.clone().map(|claude| Permisos {
                            inicios: Some(inicios),
                            desde: started,
                            ..Permisos::nueva(
                                claude,
                                rutas.me.as_deref(),
                                rutas.home.clone(),
                                respaldos,
                            )
                        });
                        read_settings(&rutas, &cuentas, permisos, lang, &asks, &tx);
                    });
                    ajustes_ask = Some(ask);
                }
                if let Some((tx, settings)) = pide_tx.take() {
                    let sock = state_dir.join(permisos::SOCK);
                    thread::spawn(move || match permisos::bind(&sock) {
                        Ok(listener) => {
                            let _ = tx.send(Input::Escucha);
                            permisos::listen(listener, settings, move |e| {
                                tx.send(Input::Pide(e)).is_ok()
                            });
                        }
                        Err(err) => {
                            eprintln!("agentes: no puedo escuchar en {}: {err}", sock.display());
                        }
                    });
                }
                if let Some(tx) = pregunta_tx.take() {
                    let sock = state_dir.join(preguntas::SOCK);
                    thread::spawn(move || match permisos::bind(&sock) {
                        Ok(listener) => preguntas::listen(listener, move |e| {
                            tx.send(Input::Pregunta(e)).is_ok()
                        }),
                        Err(err) => {
                            eprintln!("agentes: no puedo escuchar en {}: {err}", sock.display());
                        }
                    });
                }
                // Sin casa no se sabe dónde están los de Raccoon.
                if let Some((tx, Some(home))) = avance_tx.take() {
                    let lector = Lector::new(&state_dir, &home);
                    let (toques, relee) = mpsc::channel();
                    let sock = state_dir.join(avisar::SOCK);
                    thread::spawn(move || match permisos::bind(&sock) {
                        Ok(listener) => listen_plans(&listener, &toques),
                        Err(err) => {
                            eprintln!("agentes: no puedo escuchar en {}: {err}", sock.display());
                        }
                    });
                    let claude = rutas.claude.clone();
                    thread::spawn(move || {
                        read_plans(lector, &state_dir, claude.as_deref(), &relee, AVANCE, &tx);
                    });
                }
                vec![FromPlugin::Hello {
                    version: VERSION,
                    name: "agentes".into(),
                    shortcuts: vec!["agent-panel".into(), "usage".into()],
                }]
            }
            Input::Msg(ToPlugin::Clicked { layer, button }) if layer == taisho::CAPA => {
                let at = avance::epoca(now);
                let clic = taisho::clic(&button, &avances, &panes, &relaunches, &mut sitios, at);
                // La pestaña se abre solo si la elección quedó guardada.
                clic.and_then(|(id, e, abre)| {
                    elige(&estado, id, e, &mut elecciones, &mut avances)
                        .then_some(abre)
                        .flatten()
                })
                .into_iter()
                .collect()
            }
            // Un botón de un aviso flotante: contesta un permiso o una pregunta, o la suelta a la terminal.
            Input::Msg(ToPlugin::Clicked { layer, button }) if layer == AVISOS => {
                if let Some(pane) = asks.responder_aviso(&button) {
                    ask_card(&pane, &asks, &mut panel, &mut panes, now)
                } else if let Some(pane) = preguntas.click(&button) {
                    // Soltada, sigue esperando, ahora en la terminal.
                    let at = preguntas.de(&pane).map(|(_, at)| at);
                    panes.preguntando(&pane, at, now)
                } else {
                    Vec::new()
                }
            }
            Input::Msg(msg) => {
                if let (ToPlugin::PaneOpened { pane, .. }, Some(opened)) = (&msg, &opened) {
                    let _ = opened.send(pane.clone());
                }
                if let ToPlugin::PaneClosed { pane } = &msg {
                    vistas.cerrado(pane);
                }
                if let ToPlugin::Focus { pane } = &msg {
                    barra.visto(pane, &panes);
                }
                let open = panel.open_pane().map(str::to_owned);
                let mut out = panes.apply(&msg, now);
                out.extend(panel.apply(&msg, &panes));
                // «Abrir el consumo» de un vistazo es su atajo.
                let atajo = ToPlugin::Shortcut {
                    name: consumo::SHORTCUT.into(),
                };
                let al_consumo = matches!(&msg, ToPlugin::Clicked { layer, button }
                    if layer == vistazos::CAPA && button == vistazos::CONSUMO);
                let (closed, read) = usage.apply(if al_consumo { &atajo } else { &msg });
                out.extend(closed);
                if let Some(ask) = &usage_ask {
                    if read {
                        let _ = ask.send(Ask::Usage);
                    }
                    if let Some(pedido) = pide_al_consumo(&msg) {
                        let _ = ask.send(pedido);
                    }
                }
                let de_permisos = |clic| {
                    let capturas = vistas.para_la_hoja(Instant::now());
                    Pedido::Permisos(asks.concedidas().clone(), capturas, clic)
                };
                let pedido = match &msg {
                    ToPlugin::SettingsOpened { id } if id == ajustes_permisos::ID => {
                        Some(de_permisos(None))
                    }
                    ToPlugin::SettingsOpened { id } => Some(Pedido::Seccion(id.clone())),
                    ToPlugin::Clicked { layer, button } => {
                        let id = layer.strip_prefix(ajustes::CAPA);
                        // Una pestaña en una carpeta que no existe nacería en la casa.
                        if button == ajustes::ABRIR
                            && let Some(dir) = id.and_then(|id| rutas.carpeta(id))
                            && dir.is_dir()
                        {
                            let cwd = Some(dir.to_path_buf());
                            out.push(FromPlugin::OpenTab { cwd, text: None });
                        }
                        match button.as_str() {
                            QUITAR_ANTES if id == Some(ajustes_permisos::ID) => {
                                Some(de_permisos(Some((button.clone(), Instant::now()))))
                            }
                            ajustes::RELEER => id.map(|id| Pedido::Seccion(id.to_owned())),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let (Some(pedido), Some(ask)) = (pedido, &ajustes_ask) {
                    let _ = ask.send(pedido);
                }
                let changed = match &msg {
                    ToPlugin::Clicked { layer, button } if layer == panel::LAYER => {
                        asks.click(button, panel.open_pane(), Instant::now())
                    }
                    _ => asks.apply(&msg, |p| panes.run(p)),
                };
                if let Some(pane) = changed {
                    out.extend(ask_card(&pane, &asks, &mut panel, &mut panes, now));
                }
                // El agente ya no está: su pregunta pasa a la terminal y la ficha deja de esperarla.
                if let Some(pane) = preguntas.apply(&msg, |p| panes.run(p)) {
                    out.extend(panes.preguntando(&pane, None, now));
                }
                // La capa se abrió o el foco pasó a otro panel: la tarjeta de ese panel se acaba de poner a la vista.
                if let Some(seen) = panel.open_pane()
                    && open.as_deref() != Some(seen)
                {
                    asks.shown(seen);
                }
                out
            }
            Input::Pide(permisos::Event::Asked {
                ask,
                stream,
                raccoon,
            }) => {
                // La de un panel que la app no abrió pasa: su conexión se cierra aquí.
                if panes.knows(&ask.pane) {
                    let blocked = panes.run(&ask.pane) == Some(RunState::Blocked);
                    let pane = asks.asked(ask, stream, raccoon, blocked, now);
                    ask_card(&pane, &asks, &mut panel, &mut panes, now)
                } else {
                    Vec::new()
                }
            }
            Input::Pide(permisos::Event::Gone(id)) => match asks.gone(id) {
                Some(pane) => ask_card(&pane, &asks, &mut panel, &mut panes, now),
                None => Vec::new(),
            },
            Input::Pregunta(preguntas::Event::Asked { pregunta, stream }) => {
                // La de un panel que la app no abrió pasa: su conexión se cierra aquí.
                if panes.knows(&pregunta.pane) {
                    let pane = preguntas.asked(pregunta, stream, now);
                    panes.preguntando(&pane, Some(now), now)
                } else {
                    Vec::new()
                }
            }
            // Se contestó en la terminal: el recordatorio se va y la ficha deja de esperar.
            Input::Pregunta(preguntas::Event::Contestada(pane)) => {
                match preguntas.contestada(&pane) {
                    Some(pane) => panes.preguntando(&pane, None, now),
                    None => Vec::new(),
                }
            }
            Input::Pregunta(preguntas::Event::Gone(id)) => match preguntas.gone(id) {
                Some(pane) => panes.preguntando(&pane, None, now),
                None => Vec::new(),
            },
            Input::Codex(pane, events) => {
                let out = panes.codex(&pane, &events, now);
                panel.codex(&pane, &events, &panes, now);
                out
            }
            Input::Lineas(captures) => {
                let mut out = Vec::new();
                for c in captures {
                    // Su `pane_opened` todavía no se leyó: el hilo la vuelve a leer en su siguiente sondeo.
                    if let (Some(pane), Some(retry)) = (&c.pane, &retry)
                        && !panes.knows(pane)
                    {
                        let _ = retry.send(c.session.clone());
                    }
                    out.extend(relaunches.capture(&c));
                    // La más nueva de cada panel abierto, para Ajustes → Agentes. La de un panel que todavía no se abrió
                    // vuelve en el siguiente sondeo.
                    if c.pane.as_deref().is_some_and(|p| panes.knows(p)) {
                        vistas.vista(&c, Instant::now());
                    }
                    out.extend(panes.capture(c, now));
                }
                out
            }
            Input::Newest(captures) => captures
                .iter()
                .filter_map(|c| relaunches.capture(c))
                .collect(),
            Input::Turns(pane, path, turns) => {
                panel.claude(&pane, path, turns);
                Vec::new()
            }
            Input::Usage(sessions, names) => {
                usage.sides_named(names);
                usage.loaded(sessions);
                Vec::new()
            }
            Input::Gasto(pane, g, leido) => panes.poner_gasto(&pane, g, leido, now),
            Input::Section(section) => vec![section],
            Input::Escucha => {
                barra.manda(&estado);
                Vec::new()
            }
            Input::Avance(nuevos) => {
                avances = nuevos;
                recordar(&mut avances, &elecciones);
                Vec::new()
            }
        };
        // En cada vuelta: el panel de quien manda se puede saber después de que su oferta venció. Una por una: a quien ya
        // se eligió en la anterior no le toca otra.
        let at = avance::epoca(now);
        for i in 0..avances.mandos.len() {
            let (id, m) = &avances.mandos[i];
            let e = taisho::vencido(id, m, &avances, &panes, &relaunches, &mut sitios, at);
            if let Some(e) = e {
                elige(&estado, id.clone(), e, &mut elecciones, &mut avances);
            }
        }
        // Quién trabaja por dentro, con la hora de esta vuelta: uno que terminó deja de verse a su tiempo.
        let dentro = Dentro::new(
            &avances.sesiones,
            &avances.planes,
            &avances.tokens,
            &avances.metas,
            &avances.nombres,
            panes.lang,
            at,
        );
        let tarjetas = avance::tarjetas(&avances.planes, &panes, &relaunches, &dentro);
        let cambios = avance::cambios(&dichas, &tarjetas);
        dichas = tarjetas;
        let tableros = taisho::tarjetas(&avances, &panes, &relaunches, &mut sitios, at, &dentro);
        let mudanzas = taisho::cambios(&dichos, &tableros);
        dichos = tableros;
        // La lista entera de avisos, si cambió.
        let avisos = avisos::lista(&panes, &asks, &preguntas, panes.lang);
        let avisa = (avisos != avisados).then(|| FromPlugin::Avisos {
            avisos: avisos.clone(),
        });
        avisados = avisos;
        barra.al_dia(&Sabe {
            panes: &panes,
            avisos: &avisados,
            planes: &dichas,
            sesiones: &avances.sesiones,
            relanzar: &relaunches,
        });
        let replies = replies
            .into_iter()
            .chain(cambios)
            .chain(mudanzas)
            .chain(avisa)
            .chain(panel.refresh(&panes, now))
            .chain(usage.refresh_at(now));
        for reply in replies {
            out.write_all(encode(&reply).as_bytes())?;
        }
        out.flush()?;
        let codex = panes.codex_panes();
        if codex != watched {
            if let Some(watch) = &watch {
                let _ = watch.send(codex.clone());
            }
            watched = codex;
        }
        let follow = panel.follow(&panes);
        if follow != read {
            let _ = transcripts.send(follow.clone());
            read = follow;
        }
    }
    barra.adios();
    Ok(())
}

/// La tarjeta del permiso de `pane` al final de su panel del agente, y su pie.
fn ask_card(
    pane: &str,
    asks: &Asks,
    panel: &mut Panel,
    panes: &mut Panes,
    now: SystemTime,
) -> Vec<FromPlugin> {
    panel.set_tail(pane, asks.rows(pane));
    panes.asking(pane, asks.waiting(pane), now)
}

/// Cada línea del stdin, como mensaje; las que no se entienden se anotan y se saltan.
fn read_input(mut input: impl BufRead, tx: &Sender<Input>) {
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => match decode::<ToPlugin>(&String::from_utf8_lossy(&line)) {
                Ok(msg) => {
                    if tx.send(Input::Msg(msg)).is_err() {
                        return;
                    }
                }
                // Sin la línea: podría traer texto de un panel.
                Err(_) => eprintln!("agentes: una línea de la app que no entiendo"),
            },
        }
    }
    let _ = tx.send(Input::End);
}

/// Lee las sesiones cada vez que se abre la capa del consumo, el panel de un proyecto o el vistazo del gasto (`asks`):
/// solo las que cambiaron (`Index::refresh`), guarda el índice en `state` (`consumo::INDEX`) y manda todas al bucle del
/// plugin, con su lado (de las capturas de la línea de estado) y los nombres de los lados, «Uso» de cada proyecto que se
/// pidió, con sus commits, o el gasto de cada panel que lo pidió. Varios pedidos juntos se leen una vez; los de un mismo
/// proyecto o panel, con sus carpetas más nuevas.
fn read_usage(
    state: &Path,
    claude: &Path,
    codex: &Path,
    lang: &str,
    asks: &Receiver<Ask>,
    tx: &Sender<Input>,
) {
    let index = &state.join(consumo::INDEX);
    let mut read: Option<Index> = None;
    let mut commits = hoy::Commits::default();
    while let Ok(first) = asks.recv() {
        let mut usage = false;
        let mut projects: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        let mut gastos: Vec<(PaneRef, Vec<PathBuf>)> = Vec::new();
        for ask in std::iter::once(first).chain(asks.try_iter()) {
            match ask {
                Ask::Usage => usage = true,
                Ask::Project(root, dirs) => {
                    projects.retain(|(r, _)| *r != root);
                    projects.push((root, dirs));
                }
                Ask::Gasto(pane, dirs) => {
                    gastos.retain(|(p, _)| *p != pane);
                    gastos.push((pane, dirs));
                }
            }
        }
        let i = read.get_or_insert_with(|| Index::load(index));
        i.refresh(claude, codex);
        if let Err(err) = i.save(index) {
            eprintln!("agentes: no pude guardar {}: {err}", index.display());
        }
        // Tras cada `refresh`: las sesiones nuevas llegan sin lado, y una captura nueva pudo decir otro.
        i.mark_sides(&consumo::sides(&state.join(lineas::DIR)));
        let sessions = i.sessions();
        if usage
            && tx
                .send(Input::Usage(
                    sessions.iter().map(|s| (*s).clone()).collect(),
                    consumo::side_names(state),
                ))
                .is_err()
        {
            return;
        }
        let now = SystemTime::now();
        for (root, mut dirs) in projects {
            // La raíz siempre es del proyecto, aunque la app no la mande.
            if !dirs.contains(&root) {
                dirs.push(root.clone());
            }
            let mut day = hoy::sumar(&sessions, &dirs, now);
            day.commits = commits.get(&root, now).map_or([None; 2], |n| n.map(Some));
            if tx
                .send(Input::Section(hoy::seccion(&root, &day, lang)))
                .is_err()
            {
                return;
            }
        }
        for (pane, dirs) in gastos {
            let g = hoy::gasto(&sessions, &dirs, now);
            if tx.send(Input::Gasto(pane, g, now)).is_err() {
                return;
            }
        }
    }
}

/// Lee y manda al bucle del plugin cada sección de los ajustes que se pide en `asks`, en orden. Varios pedidos iguales
/// juntos se leen una vez; cada clic es uno distinto. Sin `permisos`, esa sección no se contesta.
fn read_settings(
    rutas: &Rutas,
    cuentas: &Path,
    mut permisos: Option<Permisos>,
    lang: &str,
    asks: &Receiver<Pedido>,
    tx: &Sender<Input>,
) {
    while let Ok(first) = asks.recv() {
        let mut pedidos = vec![first];
        for pedido in asks.try_iter() {
            if !pedidos.contains(&pedido) {
                pedidos.push(pedido);
            }
        }
        for pedido in pedidos {
            let section = match &pedido {
                Pedido::Seccion(id) => rutas.seccion(id, cuentas, lang),
                Pedido::Permisos(concedidas, capturas, clic) => permisos.as_mut().and_then(|p| {
                    p.seccion(clic.as_ref(), Instant::now(), concedidas, capturas, lang)
                }),
            };
            if let Some(section) = section
                && tx.send(Input::Section(section)).is_err()
            {
                return;
            }
        }
    }
}

/// Revisa los avances, los mandos y lo que dejaron los hooks de por dentro `cada` tanto, y en cuanto alguien toca el
/// socket (`relee`), y le manda al bucle del plugin lo que dicen cuando cambia. Al arrancar borra las sesiones viejas
/// de por dentro (`dentro::limpiar`), y si un hook tiene la carpeta, lo intenta en la vuelta siguiente.
fn read_plans(
    mut lector: Lector,
    state_dir: &Path,
    claude: Option<&Path>,
    relee: &Receiver<()>,
    cada: Duration,
    tx: &Sender<Input>,
) {
    let mut dentro = dentro::Lector::new(state_dir);
    let mut fichas = Fichas::new();
    let mut limpio = false;
    let mut toque: Option<Instant> = None;
    let mut antes = Avances::default();
    loop {
        let ahora = SystemTime::now();
        limpio = limpio || dentro::limpiar(state_dir, ahora).is_some();
        let avances = leer_avances(
            &mut lector,
            &mut dentro,
            &mut fichas,
            state_dir,
            claude,
            ahora,
        );
        if avances != antes {
            if tx.send(Input::Avance(avances.clone())).is_err() {
                return;
            }
            antes = avances;
        }
        match relee.recv_timeout(cada) {
            // Varios avisos juntos se leen una vez. Uno que llega a menos de RESPIRO del anterior es de una ráfaga:
            // espera a los que siguen. Uno suelto, como el de `avance`, se lee en el acto.
            Ok(()) => {
                if toque.is_some_and(|t| t.elapsed() < RESPIRO) {
                    thread::sleep(RESPIRO);
                }
                while relee.try_recv().is_ok() {}
                toque = Some(Instant::now());
            }
            Err(RecvTimeoutError::Timeout) => {}
            // Sin socket (otra app ya lo atiende), solo el reloj.
            Err(RecvTimeoutError::Disconnected) => thread::sleep(cada),
        }
    }
}

/// Lo que dicen los archivos: los avances, los mandos de `state_dir`, los nombres de la carpeta de Claude Code, las
/// sesiones que guardan los hooks de por dentro y los tokens de los agentes de los planes. Un mando sale con todos sus
/// planes mientras él o alguno haya cambiado en las últimas 24 h.
fn leer_avances(
    lector: &mut Lector,
    dentro: &mut dentro::Lector,
    fichas: &mut Fichas,
    state_dir: &Path,
    claude: Option<&Path>,
    ahora: SystemTime,
) -> Avances {
    let mut mandos = mando::todos(state_dir);
    let siempre: BTreeSet<String> = mandos.iter().flat_map(|(_, m)| m.plans.clone()).collect();
    let mut planes = lector.vivos(ahora, &siempre);
    mandos.retain(|(_, m)| {
        avance::epoca(ahora).saturating_sub(m.updated) <= avance::VIDA.as_secs()
            || planes.iter().any(|p| !p.viejo && taisho::lleva(m, p))
    });
    // Los viejos solo venían por su mando: se van con él.
    planes.retain(|p| !p.viejo || mandos.iter().any(|(_, m)| taisho::lleva(m, p)));
    taisho::entregar(&mandos, &mut planes);
    let elegidos = mandos
        .iter()
        .filter_map(|(id, m)| {
            let e = mando::eleccion(state_dir, id);
            let (_, e) = mando::respuesta(m, e.as_ref())?;
            Some((id.clone(), e.clone()))
        })
        .collect();
    let nombres = claude
        .filter(|_| !mandos.is_empty())
        .map(taisho::nombres)
        .unwrap_or_default();
    let sesiones = dentro.vivas(ahora);
    let at = avance::epoca(ahora);
    let metas = cuadrilla::metas(&sesiones, &planes, at);
    let tokens = fichas.al_dia(&sesiones, &planes, &metas, at);
    Avances {
        planes,
        mandos,
        elegidos,
        nombres,
        sesiones,
        tokens,
        metas,
    }
}

/// Guarda la elección `e` del mando `id` en la carpeta `estado` y la recuerda en `elecciones` y en `avances`. `false` si
/// no se pudo guardar: entonces no se recuerda nada.
fn elige(
    estado: &Path,
    id: String,
    e: Eleccion,
    elecciones: &mut BTreeMap<String, Eleccion>,
    avances: &mut Avances,
) -> bool {
    if let Err(err) = mando::elegir(estado, &id, &e) {
        eprintln!("agentes: no pude guardar a quién se le pasa el mando «{id}»: {err}");
        return false;
    }
    elecciones.insert(id, e);
    recordar(avances, elecciones);
    true
}

/// Lo último que eligió este plugin gana a lo que se leyó, si es de la oferta de ahora: el hilo que lee los archivos
/// pudo leerlos antes de que se guardara.
fn recordar(avances: &mut Avances, elecciones: &BTreeMap<String, Eleccion>) {
    for (id, m) in &avances.mandos {
        if let Some((_, e)) = mando::respuesta(m, elecciones.get(id)) {
            avances.elegidos.insert(id.clone(), e.clone());
        }
    }
}

/// Cada conexión al socket de los avances es un aviso de que hay algo nuevo en la carpeta. No se lee nada de ella.
fn listen_plans(listener: &UnixListener, toques: &Sender<()>) {
    for conn in listener.incoming() {
        if conn.is_err() {
            // Sin descriptores libres, por ejemplo: no da vueltas en vano.
            thread::sleep(Duration::from_millis(100));
        } else if toques.send(()).is_err() {
            return;
        }
    }
}

/// Revisa las capturas de la línea de estado cada `POLL`, hasta que el bucle del plugin se va. Las sesiones de
/// `retries` llegaron antes que su panel: se vuelven a leer (`Watcher::retry`). De cada panel de `opened` se busca su
/// captura más nueva (`Watcher::newest`), para su `Relaunch`.
fn watch_lineas(
    mut watcher: Watcher,
    retries: &Receiver<String>,
    opened: &Receiver<PaneRef>,
    tx: &Sender<Input>,
) {
    loop {
        while let Ok(session) = retries.try_recv() {
            watcher.retry(&session);
        }
        // Los paneles que se abrieron desde el sondeo anterior, juntos: al arrancar la app los avisa todos de una vez.
        let panes: Vec<PaneRef> = opened.try_iter().collect();
        if !panes.is_empty() {
            let newest = watcher.newest(&panes);
            if !newest.is_empty() && tx.send(Input::Newest(newest)).is_err() {
                return;
            }
        }
        let captures = watcher.tick();
        if !captures.is_empty() && tx.send(Input::Lineas(captures)).is_err() {
            return;
        }
        thread::sleep(POLL);
    }
}

/// Lee las transcripciones de Claude Code que manda `list` (`Panel::follow`), cada `POLL` mientras haya alguna, solo
/// lo nuevo de cada una; lo que cambió va al bucle del plugin. Una que sale de la lista se olvida.
fn read_transcripts(list: &Receiver<Vec<(PaneRef, PathBuf)>>, tx: &Sender<Input>) {
    let mut each: BTreeMap<PaneRef, Transcript> = BTreeMap::new();
    loop {
        let got = if each.is_empty() {
            list.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            list.recv_timeout(POLL)
        };
        match got {
            Ok(set) => {
                each.retain(|pane, t| set.iter().any(|(p, path)| p == pane && path == t.path()));
                for (pane, path) in set {
                    each.entry(pane).or_insert_with(|| Transcript::new(path));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        for (pane, t) in &mut each {
            if t.read_more() {
                let turns = Input::Turns(pane.clone(), t.path().to_path_buf(), t.turns().to_vec());
                if tx.send(turns).is_err() {
                    return;
                }
            }
        }
    }
}

/// Sigue los rollouts de los paneles que manda `list`, cada `POLL` mientras haya alguno.
fn follow(
    sessions: PathBuf,
    list: &Receiver<Vec<(PaneRef, PathBuf, SystemTime)>>,
    tx: &Sender<Input>,
) {
    let mut follower = Follower::new(sessions);
    loop {
        let got = if follower.is_empty() {
            list.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            list.recv_timeout(POLL)
        };
        match got {
            Ok(panes) => follower.set(&panes),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        for (pane, events) in follower.tick() {
            if tx.send(Input::Codex(pane, events)).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;
    use std::thread::JoinHandle;

    use tsuba_plugin::{FromPlugin, RunState, TaishoCard, ToPlugin, VERSION, decode, encode};

    use super::*;
    use crate::mando::A;

    fn talk(msgs: &[ToPlugin]) -> Vec<FromPlugin> {
        let input: String = msgs.iter().map(encode).collect();
        let mut out = Vec::new();
        run(
            Cursor::new(input.into_bytes()),
            &mut out,
            Some(PathBuf::from("/no-existe/sessions")),
            Some(PathBuf::from("/no-existe/projects")),
            None,
            Rutas::default(),
        )
        .unwrap();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| decode(l).unwrap())
            .collect()
    }

    #[test]
    fn the_plugin_says_hello_and_badges() {
        let pane = "4127-3".to_owned();
        let out = talk(&[
            ToPlugin::Hello {
                version: VERSION,
                state_dir: std::env::temp_dir().join("tsuba-agentes-pruebas/hola"),
                lang: "es".into(),
            },
            ToPlugin::PaneOpened {
                pane: pane.clone(),
                cwd: None,
            },
            ToPlugin::ProgramStatus {
                pane: pane.clone(),
                id: "s1".into(),
                app: "claude-code".into(),
                state: RunState::Working,
                kind: tsuba_plugin::BlockedKind::None,
                progress: None,
                title: String::new(),
                message: String::new(),
            },
            ToPlugin::Bye,
            // Tras `bye` ya no contesta.
            ToPlugin::ProgramStatusClear {
                pane: pane.clone(),
                id: String::new(),
            },
        ]);
        assert_eq!(
            out[..2],
            [
                FromPlugin::Hello {
                    version: VERSION,
                    name: "agentes".into(),
                    shortcuts: vec!["agent-panel".into(), "usage".into()],
                },
                FromPlugin::Badge {
                    pane: pane.clone(),
                    state: Some(RunState::Working),
                },
            ]
        );
        // Y el estado en el pie: el plugin mide la hora él mismo.
        let [FromPlugin::Status { pane: p, fields }] = &out[2..] else {
            panic!("{out:?}");
        };
        assert_eq!(p, &pane);
        assert!(
            matches!(&fields[..], [tsuba_plugin::Field::Event { text, button, .. }] if text == "Trabajando" && button == "agent-panel"),
            "{fields:?}"
        );
    }

    #[test]
    fn the_footer_speaks_the_language_of_the_hello() {
        let pane = "4127-3".to_owned();
        let out = talk(&[
            ToPlugin::Hello {
                version: VERSION,
                state_dir: std::env::temp_dir().join("tsuba-agentes-pruebas/ingles"),
                lang: "en".into(),
            },
            ToPlugin::PaneOpened {
                pane: pane.clone(),
                cwd: None,
            },
            ToPlugin::ProgramStatus {
                pane,
                id: "s1".into(),
                app: "claude-code".into(),
                state: RunState::Done,
                kind: tsuba_plugin::BlockedKind::None,
                progress: None,
                title: String::new(),
                message: String::new(),
            },
        ]);
        // Después del pie va el aviso de que terminó.
        let [.., pie, FromPlugin::Avisos { avisos }] = &out[..] else {
            panic!("{out:?}");
        };
        assert!(
            matches!(
                pie,
                FromPlugin::Status { fields, .. }
                    if matches!(&fields[..], [tsuba_plugin::Field::Event { text, .. }] if text == "Done")
            ),
            "{out:?}"
        );
        assert!(
            matches!(&avisos[..], [a] if a.titulo == "Claude"),
            "{avisos:?}"
        );
    }

    /// La salida del plugin, mensaje por mensaje, mientras corre en otro hilo.
    struct Lines(Sender<Vec<u8>>);

    impl Write for Lines {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let _ = self.0.send(buf.to_vec());
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Lo que va escribiendo el plugin, ya leído.
    struct Heard {
        rx: Receiver<Vec<u8>>,
        pending: Vec<u8>,
    }

    impl Heard {
        /// El siguiente mensaje, o `None` si no llega en `wait`.
        fn next(&mut self, wait: std::time::Duration) -> Option<FromPlugin> {
            loop {
                if let Some(end) = self.pending.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = self.pending.drain(..=end).collect();
                    return Some(decode(&String::from_utf8(line).unwrap()).unwrap());
                }
                let more = self.rx.recv_timeout(wait).ok()?;
                self.pending.extend(more);
            }
        }
    }

    #[test]
    fn the_socket_makes_it_read_at_once() {
        use std::os::unix::net::UnixStream;

        use crate::transcripcion::tests::scratch;

        let dir = scratch("toca");
        let avances = dir.join("estado").join(avance::DIR);
        fs::create_dir_all(&avances).unwrap();
        let sock = PathBuf::from(format!("/tmp/tsv-{}-toca.sock", std::process::id()));
        let (toques, relee) = mpsc::channel();
        let listener = permisos::bind(&sock).unwrap();
        thread::spawn(move || listen_plans(&listener, &toques));
        let estado = dir.join("estado");
        let lector = Lector::new(&estado, &dir);
        let (tx, rx) = mpsc::channel();
        // Sola, la siguiente lectura sería en una hora.
        let cada = Duration::from_secs(3600);
        thread::spawn(move || read_plans(lector, &estado, None, &relee, cada, &tx));
        for nombre in ["Uno", "Dos"] {
            let text = format!(r#"{{"plans":[{{"name":"{nombre}","tasks":[{{"n":1}}]}}]}}"#);
            fs::write(avances.join("a.json"), text).unwrap();
            drop(UnixStream::connect(&sock).unwrap());
            let Ok(Input::Avance(Avances { planes, .. })) =
                rx.recv_timeout(Duration::from_secs(20))
            else {
                panic!("no releyó");
            };
            assert_eq!(planes[0].name, nombre);
        }
        let _ = fs::remove_file(&sock);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plan_reaches_its_pane_and_only_when_it_changes() {
        use std::time::Duration;

        use crate::transcripcion::tests::scratch;

        let dir = scratch("plan-a-su-panel");
        let avances = dir.join("casa/.local/state/raccoon/progress");
        fs::create_dir_all(&avances).unwrap();
        let escribe = |estado: &str| {
            let text = format!(
                r#"{{"plans":[{{"name":"Uno","worktree":"{}","tasks":[{{"n":1,"title":"a","state":"{estado}"}}]}}]}}"#,
                dir.join("obra").display()
            );
            fs::write(avances.join("a.json"), text).unwrap();
        };
        escribe("implementing");
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let rutas = Rutas {
            home: Some(dir.join("casa")),
            ..Rutas::default()
        };
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some("/no-existe/sessions".into()),
                Some("/no-existe/projects".into()),
                None,
                rutas,
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        let pane = "4127-9".to_owned();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: dir.join("estado"),
            lang: "es".into(),
        });
        send(ToPlugin::PaneOpened {
            pane: pane.clone(),
            cwd: Some(dir.join("obra")),
        });
        send(ToPlugin::Foreground {
            pane: pane.clone(),
            program: Some("codex".into()),
        });
        let wait = Duration::from_secs(10);
        assert!(matches!(heard.next(wait), Some(FromPlugin::Hello { .. })));
        let mut tarea = |wait| match heard.next(wait) {
            Some(FromPlugin::PlanCard { pane: p, card }) => {
                assert_eq!(p, pane);
                Some(card.map(|c| c.current.map(|t| t.title)))
            }
            None => None,
            otro => panic!("{otro:?}"),
        };
        assert_eq!(tarea(wait), Some(Some(Some("a".into()))));
        // Lo mismo no se repite, ni con los mensajes de la app ni al releer la carpeta.
        send(ToPlugin::Focus {
            pane: "4127-9".into(),
        });
        assert_eq!(tarea(AVANCE * 3 / 2), None);
        escribe("approved");
        assert_eq!(tarea(wait), Some(Some(None)));
        fs::remove_file(avances.join("a.json")).unwrap();
        assert_eq!(tarea(wait), Some(None));
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    /// `leer_avances`, con un lector de por dentro y unas fichas nuevos.
    fn leer(
        lector: &mut Lector,
        estado: &Path,
        claude: Option<&Path>,
        ahora: SystemTime,
    ) -> Avances {
        let mut dentro = dentro::Lector::new(estado);
        leer_avances(
            lector,
            &mut dentro,
            &mut Fichas::new(),
            estado,
            claude,
            ahora,
        )
    }

    /// El mando `id` de la sesión `session`, sin tocar desde `updated`, con un solo plan.
    fn guarda_mando(estado: &Path, id: &str, session: &str, plan: &str, updated: SystemTime) {
        let dir = estado.join(mando::DIR);
        fs::create_dir_all(&dir).unwrap();
        let at = avance::epoca(updated);
        let text = format!(
            r#"{{"title":"Kiosko","root":"/r/kiosko-api","session":"{session}","plans":["{plan}"],
                "started":{at},"updated":{at},"relevo":{{"traspaso":"/r/kiosko.md","desde":{at}}}}}"#
        );
        fs::write(dir.join(format!("{id}.json")), text).unwrap();
    }

    #[test]
    fn a_day_without_changes_hides_the_board() {
        use crate::transcripcion::tests::scratch;

        let dir = scratch("mandos-vivos");
        let estado = dir.join("estado");
        let avances = estado.join(avance::DIR);
        fs::create_dir_all(&avances).unwrap();
        let claude = dir.join("claude");
        fs::create_dir_all(claude.join("sessions")).unwrap();
        fs::write(
            claude.join("sessions/1.json"),
            r#"{"sessionId":"s-1","name":"caja"}"#,
        )
        .unwrap();
        let ahora = SystemTime::now();
        let hace = |horas: u64| ahora - Duration::from_secs(horas * 3600);
        for (id, horas) in [("nuevo", 1), ("viejo", 30), ("otro-viejo", 30)] {
            let path = avances.join(format!("{id}.json"));
            fs::write(&path, r#"{"plans":[{"name":"Uno","tasks":[{"n":1}]}]}"#).unwrap();
            let archivo = fs::File::options().write(true).open(&path).unwrap();
            archivo.set_modified(hace(horas)).unwrap();
        }
        guarda_mando(&estado, "a-de-hoy", "s-1", "viejo", hace(2));
        guarda_mando(&estado, "b-plan-de-hoy", "s-1", "nuevo", hace(40));
        guarda_mando(&estado, "c-quieto", "s-1", "otro-viejo", hace(40));
        let mut lector = Lector::new(&estado, &dir);
        let mut lee = |ahora| leer(&mut lector, &estado, Some(&claude), ahora);
        let ids = |a: &Avances| {
            a.mandos
                .iter()
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>()
        };

        let a = lee(ahora);
        assert_eq!(ids(&a), ["a-de-hoy", "b-plan-de-hoy"]);
        assert!(a.planes.iter().any(|p| p.es_de("viejo") && p.viejo));
        // El plan viejo de un mando que ya no se ve se va con él.
        assert!(!a.planes.iter().any(|p| p.es_de("otro-viejo")));
        assert_eq!(a.nombres["s-1"], "caja");
        // Al pasar las 24 h se van, aunque ningún archivo cambie; y sin mandos no se leen los nombres.
        let despues = lee(ahora + Duration::from_secs(22 * 3600 + 60));
        assert_eq!(ids(&despues), ["b-plan-de-hoy"]);
        let despues = lee(ahora + Duration::from_secs(24 * 3600));
        assert!(ids(&despues).is_empty() && despues.nombres.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plan_follows_its_command() {
        use crate::transcripcion::tests::scratch;

        let dir = scratch("plan-entregado");
        let avances = dir.join(avance::DIR);
        fs::create_dir_all(&avances).unwrap();
        // Los dos los avisó por última vez la sesión que le pasó el mando a s-2; solo uno va en él.
        for id in ["uno", "suelto"] {
            let text = r#"{"session":"s-1","plans":[{"name":"Uno","tasks":[{"n":1}]}]}"#;
            fs::write(avances.join(format!("{id}.json")), text).unwrap();
        }
        guarda_mando(&dir, "kiosko", "s-2", "uno", SystemTime::now());
        let path = dir.join(mando::DIR).join("kiosko.json");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replacen('{', r#"{"antes":["s-1"],"#, 1)).unwrap();
        let mut lector = Lector::new(&dir, &dir);
        let a = leer(&mut lector, &dir, None, SystemTime::now());
        let de = |id| {
            let plan = a.planes.iter().find(|p| p.es_de(id)).unwrap();
            plan.session.as_deref()
        };
        assert_eq!((de("uno"), de("suelto")), (Some("s-2"), Some("s-1")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_choice_counts_only_for_its_offer() {
        use crate::transcripcion::tests::scratch;

        let dir = scratch("eleccion-de-su-oferta");
        let ahora = SystemTime::now();
        guarda_mando(&dir, "kiosko", "s-1", "uno", ahora);
        let mut lector = Lector::new(&dir, &dir);
        let desde = avance::epoca(ahora);
        for (de, cuenta) in [(desde - 60, false), (desde, true)] {
            let e = Eleccion {
                desde: de,
                a: A::Nuevo,
                at: desde,
            };
            mando::elegir(&dir, "kiosko", &e).unwrap();
            let a = leer(&mut lector, &dir, None, ahora);
            assert_eq!(a.elegidos.contains_key("kiosko"), cuenta);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_board_reaches_its_pane() {
        use crate::transcripcion::tests::scratch;

        let dir = scratch("tablero-a-su-panel");
        let estado = dir.join("estado");
        let pane = "4127-9".to_owned();
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let rutas = Rutas {
            home: Some(dir.join("casa")),
            ..Rutas::default()
        };
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some("/no-existe/sessions".into()),
                Some("/no-existe/projects".into()),
                None,
                rutas,
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: estado.clone(),
            lang: "es".into(),
        });
        send(ToPlugin::PaneOpened {
            pane: pane.clone(),
            cwd: None,
        });
        // Ya arrancó: una captura de antes no se lee.
        assert!(matches!(heard.next(PLAZO), Some(FromPlugin::Hello { .. })));
        let mut tablero = || loop {
            match heard.next(Duration::from_secs(10)) {
                Some(FromPlugin::TaishoCard { pane, card }) => return (pane, card),
                Some(_) => {}
                None => panic!("no llegó el tablero"),
            }
        };
        let captura = r#"{"session_id":"s-1","context_window":{"used_percentage":25}}"#;
        let mut captura = lineas::parse(captura.as_bytes()).unwrap();
        captura.pane = Some(pane.clone());
        lineas::save(&captura, &estado.join(lineas::DIR)).unwrap();
        guarda_mando(&estado, "kiosko", "s-1", "uno", SystemTime::now());
        // Con la máquina cargada, uno puede llegar antes de que se sepa el contexto.
        let (p, card) = loop {
            let (p, card) = tablero();
            let card = card.expect("un tablero");
            if card.ctx.is_some() {
                break (p, card);
            }
        };
        assert_eq!((p, card.id.as_str()), (pane.clone(), "kiosko"));
        assert_eq!((card.ctx, card.plans.len()), (Some(0.25), 1));
        // Otra sesión toma el mando: este panel se queda sin tablero.
        guarda_mando(&estado, "kiosko", "s-2", "uno", SystemTime::now());
        assert_eq!(tablero(), (pane, None));
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    /// Lo que guarda el hook `dentro` de `ev`, en el panel 4127-9.
    fn hook(estado: &Path, ev: &serde_json::Value) {
        let stdin = ev.to_string();
        dentro::registrar(stdin.as_bytes(), Some("4127-9"), estado, SystemTime::now()).unwrap();
    }

    /// La sesión s-1 le encarga `prompt` a «construye», que nace como a1 y corre `cargo test`.
    fn encarga_y_corre(estado: &Path, prompt: &str) {
        use serde_json::json;

        hook(
            estado,
            &json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "tool_name": "Agent",
                "tool_use_id": "t1", "tool_input": {"prompt": prompt, "description": "construye"}}),
        );
        hook(
            estado,
            &json!({"hook_event_name": "SubagentStart", "session_id": "s-1", "agent_id": "a1",
                "agent_type": "general-purpose"}),
        );
        corre_cargo_test(estado);
    }

    /// El subagente a1 de s-1 corre `cargo test`.
    fn corre_cargo_test(estado: &Path) {
        hook(
            estado,
            &serde_json::json!({"hook_event_name": "PreToolUse", "session_id": "s-1", "agent_id": "a1",
                "agent_type": "general-purpose", "tool_name": "Bash", "tool_use_id": "u1",
                "tool_input": {"command": "cargo test"}}),
        );
    }

    /// El avance del archivo «uno», que dirige s-1: el plan «Uno», con una tarea que corre.
    fn avance_uno(estado: &Path) {
        let dir = estado.join(avance::DIR);
        fs::create_dir_all(&dir).unwrap();
        let text = r#"{"session":"s-1","plans":[{"name":"Uno","tasks":[{"n":1,"title":"a","state":"implementing"}]}]}"#;
        fs::write(dir.join("uno.json"), text).unwrap();
    }

    /// Cierra el plugin y borra su carpeta.
    fn cierra(estado: &Path, app: io::PipeWriter, plugin: JoinHandle<io::Result<()>>) {
        drop(app);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(estado.parent().unwrap());
    }

    #[test]
    fn the_board_shows_who_works_inside() {
        let estado = crate::transcripcion::tests::scratch("tablero-por-dentro").join("estado");
        guarda_mando(&estado, "kiosko", "s-1", "uno", SystemTime::now());
        avance_uno(&estado);
        let (mut app, mut heard, plugin) = arranca(&estado);
        abre_panel(&mut app, "4127-9");
        captura_de(&estado, "4127-9", r#"{"session_id":"s-1"}"#);
        encarga_y_corre(&estado, "plan: uno · tarea: 1\nConstruye el corte.");
        avisar::tocar(&estado.join(avisar::SOCK));
        let card = loop {
            let card = tablero(&mut heard);
            if card.plans.first().is_some_and(|p| !p.agents.is_empty()) {
                break card;
            }
        };
        let p = &card.plans[0];
        let a = &p.agents[0];
        assert_eq!(
            (a.role.as_str(), a.task, a.doing.as_str()),
            ("construye", Some(1), "corre cargo test")
        );
        // Quien manda no sale entre sus agentes.
        assert_eq!(p.agents.len(), 1);
        assert_eq!(p.thread.len(), 1, "el encargo");
        assert!(p.id.starts_with("tsuba:uno/"), "{}", p.id);
        cierra(&estado, app, plugin);
    }

    #[test]
    fn a_plugin_that_starts_later_reads_what_hooks_left() {
        let estado = crate::transcripcion::tests::scratch("hooks-antes").join("estado");
        guarda_mando(&estado, "kiosko", "s-1", "uno", SystemTime::now());
        avance_uno(&estado);
        encarga_y_corre(&estado, "plan: uno · tarea: 1\nConstruye el corte.");
        let (mut app, mut heard, plugin) = arranca(&estado);
        abre_panel(&mut app, "4127-9");
        captura_de(&estado, "4127-9", r#"{"session_id":"s-1"}"#);
        let card = tablero(&mut heard);
        let agentes: Vec<_> = card.plans[0].agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(agentes, ["a1"], "el primer tablero ya los trae");
        cierra(&estado, app, plugin);
    }

    #[test]
    fn a_plan_card_has_its_agents_too() {
        let estado = crate::transcripcion::tests::scratch("tarjeta-por-dentro").join("estado");
        avance_uno(&estado);
        // Sin etiqueta: es del único plan de s-1.
        corre_cargo_test(&estado);
        let (mut app, mut heard, plugin) = arranca(&estado);
        abre_panel(&mut app, "4127-9");
        captura_de(&estado, "4127-9", r#"{"session_id":"s-1"}"#);
        let card = loop {
            match heard.next(PLAZO).expect("una tarjeta") {
                FromPlugin::PlanCard {
                    card: Some(card), ..
                } => break card,
                FromPlugin::TaishoCard { .. } => panic!("sin mando no hay tablero"),
                _ => {}
            }
        };
        let agentes: Vec<_> = card
            .agents
            .iter()
            .map(|a| (a.id.as_str(), a.kind))
            .collect();
        // La sesión es la de la tarjeta: no sale.
        assert_eq!(agentes, [("a1", tsuba_plugin::AgentKind::Subagent)]);
        assert_eq!(card.agents[0].doing, "corre cargo test");
        cierra(&estado, app, plugin);
    }

    /// Una sesión de por dentro, s-1, que no cambia hace más de LIMPIA, y el avance del plan «Uno».
    fn sesion_vieja(estado: &Path) -> PathBuf {
        avance_uno(estado);
        corre_cargo_test(estado);
        let vieja = estado.join(dentro::DIR).join("s-1.json");
        let hace = SystemTime::now() - dentro::LIMPIA - Duration::from_secs(60);
        let archivo = fs::File::options().write(true).open(&vieja).unwrap();
        archivo.set_modified(hace).unwrap();
        vieja
    }

    /// `read_plans` en su hilo, sobre `estado`, que solo relee con un toque: el reloj tardaría una hora.
    struct Lee {
        toques: Sender<()>,
        rx: Receiver<Input>,
        hilo: JoinHandle<()>,
        estado: PathBuf,
    }

    impl Lee {
        fn new(estado: &Path) -> Lee {
            let (toques, relee) = mpsc::channel();
            let (tx, rx) = mpsc::channel();
            let lector = Lector::new(estado, estado);
            let dir = estado.to_path_buf();
            let hilo = thread::spawn(move || {
                read_plans(lector, &dir, None, &relee, Duration::from_secs(3600), &tx);
            });
            let estado = estado.to_path_buf();
            Lee {
                toques,
                rx,
                hilo,
                estado,
            }
        }

        /// El plan del archivo «uno» pasa a llamarse `nombre`, y se toca el socket.
        fn renombra(&self, nombre: &str) {
            renombra(&self.estado, nombre);
            self.toques.send(()).unwrap();
        }

        /// El nombre del plan de lo siguiente que manda.
        fn plan(&self) -> String {
            match self.rx.recv_timeout(Duration::from_secs(20)) {
                Ok(Input::Avance(a)) => a.planes[0].name.clone(),
                _ => panic!("no leyó"),
            }
        }

        /// Sin nadie que lo escuche, el hilo se va en cuanto tiene algo que decir.
        fn termina(self) {
            drop(self.rx);
            renombra(&self.estado, "Fin");
            self.toques.send(()).unwrap();
            self.hilo.join().unwrap();
        }
    }

    fn renombra(estado: &Path, nombre: &str) {
        let text =
            format!(r#"{{"session":"s-1","plans":[{{"name":"{nombre}","tasks":[{{"n":1}}]}}]}}"#);
        fs::write(estado.join(avance::DIR).join("uno.json"), text).unwrap();
    }

    #[test]
    fn old_inside_sessions_are_cleaned_when_reading_starts() {
        let dir = crate::transcripcion::tests::scratch("limpia-al-leer");
        let estado = dir.join("estado");
        let vieja = sesion_vieja(&estado);
        let lee = Lee::new(&estado);
        assert_eq!(lee.plan(), "Uno");
        assert!(!vieja.exists());
        lee.termina();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleaning_is_tried_again_while_a_hook_holds_the_folder() {
        let dir = crate::transcripcion::tests::scratch("limpia-luego");
        let estado = dir.join("estado");
        let vieja = sesion_vieja(&estado);
        let hook = fs::File::open(estado.join(dentro::DIR)).unwrap();
        hook.lock().unwrap();
        let lee = Lee::new(&estado);
        assert_eq!(lee.plan(), "Uno");
        assert!(
            vieja.exists(),
            "con la carpeta tomada no se borra ni se espera"
        );
        drop(hook);
        lee.renombra("Dos");
        assert_eq!(lee.plan(), "Dos");
        assert!(!vieja.exists(), "en la vuelta siguiente, sí");
        lee.termina();
        let _ = fs::remove_dir_all(&dir);
    }

    /// El plugin con el mando «kiosko» de la sesión «s-1» en el panel «4127-9», ofrecido y, con `vencido`, sin que
    /// nadie eligiera a tiempo. Ya mandó su tablero, que va al final.
    fn con_relevo(
        name: &str,
        vencido: bool,
    ) -> (
        PathBuf,
        io::PipeWriter,
        Heard,
        JoinHandle<io::Result<()>>,
        TaishoCard,
    ) {
        let estado = crate::transcripcion::tests::scratch(name).join("estado");
        guarda_mando(&estado, "kiosko", "s-1", "uno", SystemTime::now());
        if vencido {
            vence(&estado, "kiosko");
        }
        let (mut app, mut heard, plugin) = arranca(&estado);
        abre_panel(&mut app, "4127-9");
        captura_de(&estado, "4127-9", r#"{"session_id":"s-1"}"#);
        let card = tablero(&mut heard);
        (estado, app, heard, plugin, card)
    }

    /// El plugin con la carpeta de estado `estado`, ya saludado: las capturas de antes de que arranque no se leen.
    fn arranca(estado: &Path) -> (io::PipeWriter, Heard, JoinHandle<io::Result<()>>) {
        let rutas = Rutas {
            home: Some(estado.with_file_name("casa")),
            ..Rutas::default()
        };
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            let input = BufReader::new(input);
            run(input, Lines(out), None, None, None, rutas)
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let hello = ToPlugin::Hello {
            version: VERSION,
            state_dir: estado.to_path_buf(),
            lang: "es".into(),
        };
        app.write_all(encode(&hello).as_bytes()).unwrap();
        assert!(matches!(heard.next(PLAZO), Some(FromPlugin::Hello { .. })));
        (app, heard, plugin)
    }

    fn abre_panel(app: &mut impl Write, pane: &str) {
        let abre = ToPlugin::PaneOpened {
            pane: pane.into(),
            cwd: None,
        };
        app.write_all(encode(&abre).as_bytes()).unwrap();
    }

    /// Nadie eligió a tiempo en la oferta del mando `id`.
    fn vence(estado: &Path, id: &str) {
        cambia_mando(estado, id, |m| m.relevo.as_mut().unwrap().vencido = true);
    }

    /// Cambia el mando `id`, entero de una vez: el plugin lo está leyendo.
    fn cambia_mando(estado: &Path, id: &str, cambio: impl FnOnce(&mut Mando)) {
        let mut m = mando::leer(estado, id).unwrap();
        cambio(&mut m);
        let bytes = serde_json::to_vec(&m).unwrap();
        lineas::write_json(&estado.join(mando::DIR), id, &bytes).unwrap();
    }

    /// Claude Code corre en `pane` y le dice `stdin` a su línea de estado.
    fn captura_de(estado: &Path, pane: &str, stdin: &str) {
        let mut captura = lineas::parse(stdin.as_bytes()).unwrap();
        captura.pane = Some(pane.into());
        lineas::save(&captura, &estado.join(lineas::DIR)).unwrap();
    }

    /// El siguiente tablero que manda el plugin. Antes no abre ninguna pestaña.
    fn tablero(heard: &mut Heard) -> TaishoCard {
        loop {
            match heard.next(PLAZO).expect("un tablero") {
                FromPlugin::TaishoCard { card, .. } => return *card.expect("con algo"),
                m => assert!(!matches!(m, FromPlugin::OpenTab { .. }), "{m:?}"),
            }
        }
    }

    /// Clics en el tablero, en estos botones, de una vez.
    fn toca_tablero(app: &mut impl Write, buttons: &[&str]) {
        let clics = buttons.iter().map(|b| {
            encode(&ToPlugin::Clicked {
                layer: "taisho".into(),
                button: (*b).into(),
            })
        });
        app.write_all(clics.collect::<String>().as_bytes()).unwrap();
    }

    /// Cierra el plugin y da las pestañas que abrió en lo que no se había leído.
    fn pestanas(
        app: impl Write,
        mut heard: Heard,
        plugin: JoinHandle<io::Result<()>>,
    ) -> Vec<FromPlugin> {
        drop(app);
        plugin.join().unwrap().unwrap();
        std::iter::from_fn(|| heard.next(PLAZO))
            .filter(|m| matches!(m, FromPlugin::OpenTab { .. }))
            .collect()
    }

    /// La que abre «Agente nuevo» en el mando de `guarda_mando`.
    fn la_del_nuevo() -> FromPlugin {
        FromPlugin::OpenTab {
            cwd: Some("/r/kiosko-api".into()),
            text: Some(taisho::comando("kiosko", Path::new("/r/kiosko.md"))),
        }
    }

    #[test]
    fn a_click_is_saved_and_opens_one_tab() {
        let (estado, mut app, mut heard, plugin, card) = con_relevo("clic-nuevo", false);
        assert_eq!(card.relief.unwrap().chosen, None);
        // El de otra capa no es suyo, y el segundo clic llega antes de que se vea el primero.
        let otra = ToPlugin::Clicked {
            layer: "otra".into(),
            button: "relevo:kiosko:nuevo".into(),
        };
        app.write_all(encode(&otra).as_bytes()).unwrap();
        toca_tablero(&mut app, &["relevo:kiosko:nadie", "relevo:kiosko:nuevo"]);
        toca_tablero(&mut app, &["relevo:kiosko:nuevo"]);
        let abre = std::iter::from_fn(|| heard.next(PLAZO))
            .find(|m| matches!(m, FromPlugin::OpenTab { .. }));
        assert_eq!(abre, Some(la_del_nuevo()));
        // Cuando se abre la pestaña, ya está guardada, y el tablero lo dice enseguida.
        let m = mando::leer(&estado, "kiosko").unwrap();
        let e = mando::eleccion(&estado, "kiosko").expect("guardada");
        assert_eq!((e.a, e.desde), (A::Nuevo, m.relevo.unwrap().desde));
        let relief = tablero(&mut heard).relief.unwrap();
        assert_eq!(relief.chosen.as_deref(), Some(""));
        assert_eq!(pestanas(app, heard, plugin), []);
        let _ = fs::remove_dir_all(estado.parent().unwrap());
    }

    #[test]
    fn an_expired_offer_without_anyone_says_nobody() {
        let (estado, mut app, heard, plugin, _) = con_relevo("vencido-sin-nadie", true);
        // El tablero ya salió: la oferta ya se contestó, y sigue en pie.
        let e = mando::eleccion(&estado, "kiosko").expect("contestada");
        assert_eq!(e.a, A::Nadie);
        toca_tablero(&mut app, &["relevo:kiosko:nuevo", "relevo:kiosko:nuevo"]);
        assert_eq!(pestanas(app, heard, plugin), [la_del_nuevo()]);
        assert_eq!(mando::eleccion(&estado, "kiosko").unwrap().a, A::Nuevo);
        let _ = fs::remove_dir_all(estado.parent().unwrap());
    }

    #[test]
    fn an_expired_offer_waits_for_the_pane_in_command() {
        let (estado, mut app, mut heard, plugin, _) = con_relevo("vencido-sin-panel", false);
        // El otro mando venció, pero quien lo lleva no está en ningún panel de esta app.
        guarda_mando(&estado, "recibos", "s-2", "dos", SystemTime::now());
        vence(&estado, "recibos");
        // Con este cambio a la vista, el plugin ya leyó los dos.
        cambia_mando(&estado, "kiosko", |m| m.title = "Kiosko, la caja".into());
        assert_eq!(tablero(&mut heard).title, "Kiosko, la caja");
        assert_eq!(mando::eleccion(&estado, "recibos"), None);
        // En cuanto se sabe su panel, elige, sin que cambie ningún mando.
        abre_panel(&mut app, "4127-10");
        captura_de(&estado, "4127-10", r#"{"session_id":"s-2"}"#);
        assert_eq!(tablero(&mut heard).id, "recibos");
        let e = mando::eleccion(&estado, "recibos").expect("contestada");
        assert_eq!(e.a, A::Nadie);
        assert_eq!(mando::eleccion(&estado, "kiosko"), None, "esa no venció");
        assert_eq!(pestanas(app, heard, plugin), []);
        let _ = fs::remove_dir_all(estado.parent().unwrap());
    }

    #[test]
    fn two_expired_offers_do_not_share_an_agent() {
        let estado = crate::transcripcion::tests::scratch("dos-vencidos").join("estado");
        // Los dos son de la misma sesión: al saberse su panel, se contestan en la misma vuelta.
        for id in ["kiosko", "recibos"] {
            guarda_mando(&estado, id, "s-1", "uno", SystemTime::now());
            vence(&estado, id);
        }
        let (mut app, mut heard, plugin) = arranca(&estado);
        // Primero el único libre. Su contexto en el pie dice que ya se sabe.
        abre_panel(&mut app, "4127-10");
        captura_de(
            &estado,
            "4127-10",
            r#"{"session_id":"s-2","cwd":"/r/kiosko-api","context_window":{"used_percentage":20}}"#,
        );
        loop {
            match heard.next(PLAZO).expect("el pie") {
                FromPlugin::Status { pane, fields } if pane == "4127-10" && !fields.is_empty() => {
                    break;
                }
                _ => {}
            }
        }
        abre_panel(&mut app, "4127-9");
        captura_de(&estado, "4127-9", r#"{"session_id":"s-1"}"#);
        tablero(&mut heard);
        let a = |id| mando::eleccion(&estado, id).expect("contestada").a;
        let libre = A::Agente {
            session: "s-2".into(),
            name: None,
            dir: "/r/kiosko-api".into(),
        };
        assert_eq!((a("kiosko"), a("recibos")), (libre, A::Nadie));
        assert_eq!(pestanas(app, heard, plugin), []);
        let _ = fs::remove_dir_all(estado.parent().unwrap());
    }

    #[test]
    fn a_choice_that_is_not_saved_opens_nothing() {
        let (estado, mut app, mut heard, plugin, _) = con_relevo("sin-guardar", false);
        // Donde va la carpeta de las elecciones hay un archivo.
        let carpeta = estado.join(mando::ELECCION);
        fs::write(&carpeta, "").unwrap();
        toca_tablero(&mut app, &["relevo:kiosko:nuevo"]);
        // Contesta en orden: con la marca de lo que sigue, ya pasó por el clic.
        let trabaja = ToPlugin::ProgramStatus {
            pane: "4127-9".into(),
            id: "s1".into(),
            app: "claude-code".into(),
            state: RunState::Working,
            kind: tsuba_plugin::BlockedKind::None,
            progress: None,
            title: String::new(),
            message: String::new(),
        };
        app.write_all(encode(&trabaja).as_bytes()).unwrap();
        loop {
            match heard.next(PLAZO).expect("la marca") {
                FromPlugin::Badge { .. } => break,
                FromPlugin::OpenTab { .. } => panic!("no se guardó"),
                FromPlugin::TaishoCard { card, .. } => {
                    assert_eq!(card.unwrap().relief.unwrap().chosen, None);
                }
                _ => {}
            }
        }
        // No se recordó: el siguiente clic sí cuenta.
        fs::remove_file(&carpeta).unwrap();
        toca_tablero(&mut app, &["relevo:kiosko:nuevo"]);
        assert_eq!(pestanas(app, heard, plugin), [la_del_nuevo()]);
        let _ = fs::remove_dir_all(estado.parent().unwrap());
    }

    #[test]
    fn the_last_choice_wins_over_what_was_read() {
        let dir = crate::transcripcion::tests::scratch("eleccion-recordada");
        guarda_mando(&dir, "kiosko", "s-1", "uno", SystemTime::now());
        let mandos = mando::todos(&dir);
        let desde = mandos[0].1.relevo.as_ref().unwrap().desde;
        // Lo que se leyó antes de que se guardara: nada, o un «Nadie».
        for leido in [None, Some(A::Nadie)] {
            for (de, queda) in [(desde, Some(A::Nuevo)), (desde - 60, leido.clone())] {
                let mut avances = Avances {
                    mandos: mandos.clone(),
                    elegidos: leido
                        .clone()
                        .map(|a| {
                            (
                                "kiosko".into(),
                                Eleccion {
                                    desde,
                                    a,
                                    at: desde,
                                },
                            )
                        })
                        .into_iter()
                        .collect(),
                    ..Avances::default()
                };
                let e = Eleccion {
                    desde: de,
                    a: A::Nuevo,
                    at: de,
                };
                recordar(&mut avances, &BTreeMap::from([("kiosko".to_owned(), e)]));
                let a = avances.elegidos.get("kiosko").map(|e| &e.a);
                assert_eq!(a, queda.as_ref());
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_capture_that_comes_before_its_pane_is_read_again() {
        // El sondeo de las capturas corre en su hilo: puede entregar una antes de que el bucle lea el `pane_opened` de
        // su panel. Esa no se da por vista: se vuelve a leer en el siguiente sondeo.
        use std::time::Duration;

        use crate::lineas::Capture;
        use crate::transcripcion::tests::scratch;

        let dir = scratch("antes-que-su-panel");
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some("/no-existe/sessions".into()),
                Some("/no-existe/projects".into()),
                None,
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        let pane = "4127-9".to_owned();
        let state = dir.join("estado");
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: state.clone(),
            lang: "es".into(),
        });
        let wait = Duration::from_secs(10);
        assert!(matches!(heard.next(wait), Some(FromPlugin::Hello { .. })));
        let capture = Capture {
            session: "antes".into(),
            pane: Some(pane.clone()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: None,
            ctx_size: None,
            cost_usd: None,
            duration: None,
            five_hour: None,
            seven_day: None,
            transcript: None,
            cwd: None,
            config: None,
            version: String::new(),
            at: SystemTime::now(),
        };
        lineas::save(&capture, &state.join(lineas::DIR)).unwrap();
        // El sondeo la entrega mientras el panel no existe.
        thread::sleep(POLL * 5 / 2);
        send(ToPlugin::PaneOpened {
            pane: pane.clone(),
            cwd: None,
        });
        let model = |m: &FromPlugin| {
            matches!(m, FromPlugin::Status { pane: p, fields } if *p == pane
                && fields.iter().any(|f| matches!(f, tsuba_plugin::Field::Text { text, .. } if text == "Opus 5.5")))
        };
        let mut heard_all = Vec::new();
        loop {
            let m = heard.next(wait).expect("el modelo de la captura en el pie");
            let done = model(&m);
            heard_all.push(m);
            if done {
                break;
            }
        }
        // Y cómo retomar esa sesión en ese panel, una sola vez aunque la captura se haya leído dos.
        let resume = FromPlugin::Relaunch {
            pane: pane.clone(),
            command: Some("claude --resume antes".into()),
        };
        assert_eq!(
            heard_all.iter().filter(|m| **m == resume).count(),
            1,
            "{heard_all:?}"
        );
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_open_pane_gets_its_newest_capture_relaunch_at_start() {
        // Ruling R26: al volver la app, un Claude quieto no escribe captura nueva. Su panel abierto recibe igual cómo
        // retomarlo, con la captura más nueva que trae ese panel aunque sea de antes del arranque; solo para eso.
        use std::time::Duration;

        use crate::lineas::Capture;
        use crate::transcripcion::tests::scratch;

        let dir = scratch("relanzar-al-arrancar");
        let state = dir.join("estado");
        let lineas_dir = state.join(lineas::DIR);
        let pane = "4127-9".to_owned();
        let capture = |session: &str, pane: &str| Capture {
            session: session.into(),
            pane: Some(pane.into()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: None,
            ctx_size: None,
            cost_usd: None,
            duration: None,
            five_hour: None,
            seven_day: None,
            transcript: None,
            cwd: None,
            config: None,
            version: String::new(),
            at: SystemTime::now(),
        };
        // Dos del panel, de antes del arranque (la más nueva gana), y una de otro panel que no se abre.
        let hace = |secs: u64| SystemTime::now() - Duration::from_secs(secs);
        for (session, de, at) in [
            ("vieja", pane.as_str(), hace(7200)),
            ("nueva", pane.as_str(), hace(3600)),
            ("ajena", "4127-1", hace(60)),
        ] {
            lineas::save(&capture(session, de), &lineas_dir).unwrap();
            fs::File::options()
                .write(true)
                .open(lineas_dir.join(format!("{session}.json")))
                .unwrap()
                .set_modified(at)
                .unwrap();
        }
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some("/no-existe/sessions".into()),
                Some("/no-existe/projects".into()),
                None,
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: state.clone(),
            lang: "es".into(),
        });
        send(ToPlugin::PaneOpened {
            pane: pane.clone(),
            cwd: None,
        });
        let wait = Duration::from_secs(10);
        let resume = FromPlugin::Relaunch {
            pane: pane.clone(),
            command: Some("claude --resume nueva".into()),
        };
        let mut heard_all = Vec::new();
        while !heard_all.contains(&resume) {
            heard_all.push(heard.next(wait).expect("cómo retomar la sesión del panel"));
        }
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        while let Some(m) = heard.next(Duration::from_millis(100)) {
            heard_all.push(m);
        }
        // Una sola vez, nada del otro panel, y las capturas viejas siguen sin llegar al pie (R11).
        let relaunches: Vec<&FromPlugin> = heard_all
            .iter()
            .filter(|m| matches!(m, FromPlugin::Relaunch { .. }))
            .collect();
        assert_eq!(relaunches, [&resume], "{heard_all:?}");
        assert!(
            !heard_all
                .iter()
                .any(|m| matches!(m, FromPlugin::Status { .. })),
            "{heard_all:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_preview_from_the_panel_is_not_covered_by_it() {
        // Fix 1 de la Task 9: la app abre la vista previa encima y cierra el panel; si después llegara su `Layer`, la
        // app lo volvería a abrir sobre la vista previa y el plugin ya no atendería sus clics.
        use std::time::Duration;

        use crate::lineas::Capture;
        use crate::transcripcion::tests::{scratch, three_steps, write};

        let dir = scratch("vista-previa");
        let transcript = dir.join("s.jsonl");
        write(&transcript, &three_steps());
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some("/no-existe/sessions".into()),
                Some("/no-existe/projects".into()),
                None,
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        let pane = "4127-3".to_owned();
        let state = dir.join("estado");
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: state.clone(),
            lang: "es".into(),
        });
        send(ToPlugin::PaneOpened {
            pane: pane.clone(),
            cwd: Some("/r".into()),
        });
        send(ToPlugin::Focus { pane: pane.clone() });
        // Ruling R11: el plugin no lee las capturas de antes de su arranque. Se escribe cuando ya contestó.
        let wait = Duration::from_secs(10);
        assert!(matches!(heard.next(wait), Some(FromPlugin::Hello { .. })));
        let capture = Capture {
            session: "s".into(),
            pane: Some(pane.clone()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: None,
            ctx_size: None,
            cost_usd: None,
            duration: None,
            five_hour: None,
            seven_day: None,
            transcript: Some(transcript.clone()),
            cwd: Some("/r".into()),
            config: None,
            version: String::new(),
            at: SystemTime::now(),
        };
        lineas::save(&capture, &state.join(lineas::DIR)).unwrap();
        let shortcut = ToPlugin::Shortcut {
            name: "agent-panel".into(),
        };
        send(shortcut.clone());
        // Espera a que la hoja traiga los pasos: la captura y la transcripción se leen en sus hilos.
        let has_steps = |m: &FromPlugin| {
            matches!(m, FromPlugin::Layer { sheet, .. }
                if sheet.rows.iter().any(|r| matches!(r, tsuba_plugin::Row::Step { button: Some(b), .. } if b == "paso:toolu_read")))
        };
        while !has_steps(&heard.next(wait).expect("la hoja con los pasos")) {}

        send(ToPlugin::Clicked {
            layer: panel::LAYER.into(),
            button: "paso:toolu_read".into(),
        });
        assert_eq!(
            heard.next(wait),
            Some(FromPlugin::Preview {
                path: "/r/src/tabs.rs".into(),
                line: Some(10)
            })
        );
        // Nada del panel después de la vista previa, ni en los sondeos que siguen.
        let after: Vec<FromPlugin> = std::iter::from_fn(|| heard.next(POLL * 2)).collect();
        assert!(
            after
                .iter()
                .all(|m| !matches!(m, FromPlugin::Layer { .. } | FromPlugin::CloseLayer { .. })),
            "{after:?}"
        );
        // La app cierra el panel al cubrirlo; el plugin ya lo daba por cerrado: un solo ⌘J lo vuelve a abrir.
        send(ToPlugin::LayerClosed {
            layer: panel::LAYER.into(),
        });
        send(shortcut);
        let reopened = loop {
            match heard.next(wait).expect("el panel otra vez") {
                FromPlugin::Layer { sheet, .. } => break sheet,
                FromPlugin::CloseLayer { .. } => panic!("⌘J lo cerró"),
                _ => {}
            }
        };
        // Con el paso que se marcó.
        assert!(
            reopened
                .rows
                .iter()
                .any(|r| matches!(r, tsuba_plugin::Row::Step { marked: true, .. }))
        );
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
    }

    #[test]
    fn usage_opens_reading_and_then_shows_the_sessions() {
        // ⌘⇧U: la hoja al centro dice «Leyendo…» al instante (el stdin no espera al disco) y la reemplaza cuando el
        // hilo terminó de leer; el índice queda en la carpeta de estado.
        use std::time::Duration;

        use crate::transcripcion::tests::{scratch, write};

        let dir = scratch("consumo-plugin");
        let projects = dir.join("claude/projects");
        fs::create_dir_all(projects.join("-r-tsuba")).unwrap();
        let now = crate::transcripcion::tests::ts(0);
        write(
            &projects.join("-r-tsuba/s1.jsonl"),
            &[
                format!(r#"{{"type":"user","message":{{"role":"user","content":"hola"}},"timestamp":"{now}","cwd":"/r/tsuba"}}"#),
                r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":1500,"output_tokens":20}}}"#.to_owned(),
                // Poco: en la semana, «Casa» (con esta) sigue gastando menos que «Trabajo», sea el día que sea.
                r#"{"type":"cost-state","totalCostUSD":0.05,"totalLinesAdded":3,"totalLinesRemoved":1}"#.to_owned(),
            ],
        );
        // Dos de ahora (sin `timestamp`: empiezan a la hora del archivo), una de cada lado.
        for (session, usd) in [("s2", 0.25), ("s3", 0.75)] {
            write(
                &projects.join(format!("-r-tsuba/{session}.jsonl")),
                &[
                    r#"{"type":"user","message":{"role":"user","content":"hola"},"cwd":"/r/tsuba"}"#.to_owned(),
                    r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":10,"output_tokens":0}}}"#.to_owned(),
                    format!(r#"{{"type":"cost-state","totalCostUSD":{usd}}}"#),
                ],
            );
        }
        let state = dir.join("estado");
        // `s3` corrió en el lado «trabajo»; los nombres los dice la app.
        lineas::save(
            &Capture {
                session: "s3".into(),
                pane: None,
                model: "Opus".into(),
                model_id: String::new(),
                ctx_used: None,
                ctx_size: None,
                cost_usd: Some(0.75),
                duration: None,
                five_hour: None,
                seven_day: None,
                transcript: Some(projects.join("-r-tsuba/s3.jsonl")),
                cwd: Some("/r/tsuba".into()),
                config: Some(
                    "/Users/ana/.local/share/tsuba/lados/trabajo/claude/.claude.json".into(),
                ),
                version: String::new(),
                at: SystemTime::now(),
            },
            &state.join(lineas::DIR),
        )
        .unwrap();
        fs::write(
            state.join("lados.json"),
            r#"{"version":1,"omision":{"nombre":"Casa","kanji":"家"},"otros":[{"id":"trabajo","nombre":"Trabajo","kanji":"職"}]}"#,
        )
        .unwrap();
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let roots = (dir.join("codex/sessions"), projects);
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some(roots.0),
                Some(roots.1),
                None,
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: state.clone(),
            lang: "es".into(),
        });
        let wait = Duration::from_secs(10);
        assert!(matches!(heard.next(wait), Some(FromPlugin::Hello { .. })));
        let shortcut = ToPlugin::Shortcut {
            name: "usage".into(),
        };
        send(shortcut.clone());
        let mut sheets = Vec::new();
        while sheets.len() < 2 {
            match heard.next(wait).expect("la hoja del consumo") {
                FromPlugin::Layer { id, anchor, sheet } => {
                    assert_eq!(
                        (id.as_str(), anchor),
                        (consumo::LAYER, tsuba_plugin::Anchor::Center)
                    );
                    sheets.push(sheet);
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(
            matches!(&sheets[0].rows[..], [tsuba_plugin::Row::Note { text, .. }] if text.starts_with("Leyendo"))
        );
        // La Semana, no Hoy: lo que empezó hace segundos cae en ella aunque en medio den las 0:00. Ahí, «Por lado»
        // con los dos, con sus nombres de `lados.json`, de más a menos.
        send(ToPlugin::Clicked {
            layer: consumo::LAYER.into(),
            button: "rango:semana".into(),
        });
        let Some(FromPlugin::Layer { sheet, .. }) = heard.next(wait) else {
            panic!("la hoja de la semana");
        };
        assert!(sheet.chips.iter().any(|c| c.pressed && c.text == "Semana"));
        let ledger = sheet.ledger.as_ref().expect("con registro");
        let sides: Vec<&str> = ledger.sides.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(sides, ["Trabajo", "Casa"]);
        send(shortcut);
        assert_eq!(
            heard.next(wait),
            Some(FromPlugin::CloseLayer {
                id: consumo::LAYER.into()
            })
        );
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        let index = consumo::Index::load(&state.join(consumo::INDEX));
        assert_eq!(index.sessions().len(), 3);
        // De la más nueva a la más vieja: `s1` es la de 2026-12-10.
        assert_eq!(index.sessions()[2].tokens, 1520);
    }

    #[test]
    fn the_spend_row_opens_the_usage() {
        // «Abrir el consumo», en el vistazo de los límites o del gasto, hace lo mismo que ⌘⇧U.
        use std::time::Duration;

        use crate::transcripcion::tests::scratch;

        let dir = scratch("vistazo-consumo");
        let projects = dir.join("claude/projects");
        fs::create_dir_all(&projects).unwrap();
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let roots = (dir.join("codex/sessions"), projects);
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some(roots.0),
                Some(roots.1),
                None,
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: dir.join("estado"),
            lang: "es".into(),
        });
        let wait = Duration::from_secs(10);
        assert!(matches!(heard.next(wait), Some(FromPlugin::Hello { .. })));
        let clic = ToPlugin::Clicked {
            layer: vistazos::CAPA.into(),
            button: vistazos::CONSUMO.into(),
        };
        send(clic.clone());
        match heard.next(wait) {
            Some(FromPlugin::Layer { id, .. }) => assert_eq!(id, consumo::LAYER),
            other => panic!("la hoja del consumo: {other:?}"),
        }
        // Como el atajo: con la hoja abierta, la cierra. Antes pueden llegar otras hojas (ya leídas las sesiones).
        send(clic);
        let close = std::iter::from_fn(|| heard.next(wait))
            .find(|m| !matches!(m, FromPlugin::Layer { .. }));
        assert_eq!(
            close,
            Some(FromPlugin::CloseLayer {
                id: consumo::LAYER.into()
            })
        );
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
    }

    #[test]
    fn opening_the_spend_glance_asks_once() {
        // Abrir el vistazo del gasto le pide el gasto al hilo del consumo, con las carpetas de la pestaña; los otros
        // vistazos no piden nada.
        use std::time::Duration;

        use crate::transcripcion::tests::{scratch, write};

        let kiosko = vec![PathBuf::from("/Users/ana/kiosko-api")];
        let abre = |id: &str| ToPlugin::Vistazo {
            pane: "p1".into(),
            id: id.into(),
            dirs: kiosko.clone(),
        };
        assert_eq!(
            pide_al_consumo(&abre(vistazos::GASTO)),
            Some(Ask::Gasto("p1".into(), kiosko.clone()))
        );
        assert_eq!(pide_al_consumo(&abre("ctx")), None);

        // De punta a punta: la respuesta llega a los vistazos de su panel.
        let dir = scratch("vistazo-gasto");
        let projects = dir.join("claude/projects");
        fs::create_dir_all(projects.join("-Users-ana-kiosko-api")).unwrap();
        fs::create_dir_all(projects.join("-Users-ana-estudio-ana")).unwrap();
        // Sin `timestamp`: empiezan a la hora del archivo, que es ahora.
        let sesion = |cwd: &str, usd: f64| {
            vec![
                format!(r#"{{"type":"user","message":{{"role":"user","content":"hola"}},"cwd":"{cwd}"}}"#),
                r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":10,"output_tokens":1}}}"#.to_owned(),
                format!(r#"{{"type":"cost-state","totalCostUSD":{usd}}}"#),
            ]
        };
        write(
            &projects.join("-Users-ana-kiosko-api/s1.jsonl"),
            &sesion("/Users/ana/kiosko-api", 2.0),
        );
        write(
            &projects.join("-Users-ana-estudio-ana/s2.jsonl"),
            &sesion("/Users/ana/estudio-ana", 5.0),
        );
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let roots = (dir.join("codex/sessions"), projects);
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some(roots.0),
                Some(roots.1),
                None,
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        let state = dir.join("estado");
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: state.clone(),
            lang: "es".into(),
        });
        send(ToPlugin::PaneOpened {
            pane: "p1".into(),
            cwd: Some("/Users/ana/kiosko-api".into()),
        });
        let wait = Duration::from_secs(10);
        assert!(matches!(heard.next(wait), Some(FromPlugin::Hello { .. })));
        // Ruling R11: la captura se escribe cuando el plugin ya contestó.
        let capture = Capture {
            session: "s".into(),
            pane: Some("p1".into()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: None,
            ctx_size: None,
            cost_usd: Some(1.0),
            duration: None,
            five_hour: None,
            seven_day: None,
            transcript: None,
            cwd: Some("/Users/ana/kiosko-api".into()),
            config: None,
            version: String::new(),
            at: SystemTime::now(),
        };
        lineas::save(&capture, &state.join(lineas::DIR)).unwrap();
        // Las cifras del vistazo del gasto en unos `Vistazos` de p1.
        let cifras = |m: &FromPlugin| match m {
            FromPlugin::Vistazos { pane, vistazos } if pane == "p1" => {
                vistazos.iter().find(|v| v.id == vistazos::GASTO).map(|v| {
                    v.cifras
                        .iter()
                        .map(|c| format!("{} {}", c.nombre, c.valor))
                        .collect::<Vec<_>>()
                })
            }
            _ => None,
        };
        let antes = std::iter::from_fn(|| heard.next(wait))
            .find_map(|m| cifras(&m))
            .expect("el vistazo del gasto");
        assert_eq!(antes, Vec::<String>::new());
        send(abre("ctx"));
        send(abre(vistazos::GASTO));
        let despues = std::iter::from_fn(|| heard.next(wait))
            .find_map(|m| cifras(&m))
            .expect("el gasto");
        assert_eq!(
            despues,
            ["hoy $7.00", "esta semana $7.00", "este proyecto, hoy $2.00"]
        );
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_project_gets_its_day_and_week() {
        // `project_opened`: el hilo del consumo relee el índice y contesta con «Uso» de esas carpetas.
        use std::time::Duration;

        use crate::transcripcion::tests::{scratch, write};

        let dir = scratch("hoy-plugin");
        let projects = dir.join("claude/projects");
        fs::create_dir_all(projects.join("-r-tsuba")).unwrap();
        fs::create_dir_all(projects.join("-r-otro")).unwrap();
        // Sin `timestamp`: empieza a la hora del archivo, que es ahora.
        write(
            &projects.join("-r-tsuba/s1.jsonl"),
            &[
                r#"{"type":"user","message":{"role":"user","content":"hola"},"cwd":"/r/tsuba/crates"}"#.to_owned(),
                r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":1500,"output_tokens":20}}}"#.to_owned(),
                r#"{"type":"cost-state","totalCostUSD":0.5}"#.to_owned(),
            ],
        );
        write(
            &projects.join("-r-otro/s2.jsonl"),
            &[
                r#"{"type":"user","message":{"role":"user","content":"hola"},"cwd":"/r/otro"}"#.to_owned(),
                r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":9000,"output_tokens":0}}}"#.to_owned(),
            ],
        );
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let roots = (dir.join("codex/sessions"), projects);
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some(roots.0),
                Some(roots.1),
                None,
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: dir.join("estado"),
            lang: "es".into(),
        });
        let wait = Duration::from_secs(10);
        assert!(matches!(heard.next(wait), Some(FromPlugin::Hello { .. })));
        // La raíz no es un repo: los commits no se saben.
        let root = dir.join("no-es-repo");
        send(ToPlugin::ProjectOpened {
            root: root.clone(),
            dirs: vec![PathBuf::from("/r/tsuba")],
            pinned: false,
        });
        let Some(FromPlugin::ProjectSection {
            root: r, id, rows, ..
        }) = heard.next(wait)
        else {
            panic!("la sección del proyecto");
        };
        assert_eq!((r, id.as_str()), (root, "hoy"));
        // Bajo el encabezado, cada fila: lo de hoy y lo de la semana.
        let values: Vec<[&str; 2]> = rows[1..]
            .iter()
            .map(|r| match r {
                tsuba_plugin::Row::Cells { cells } => [cells[1].0.as_str(), cells[2].0.as_str()],
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(values, [["$0.50"; 2], ["1.5 k"; 2], ["0 min"; 2], ["—"; 2]]);
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    /// El plugin con una cuenta de Claude, «Ana», y una carpeta de Codex con una llave de API, ya saludado. Da su
    /// carpeta, su stdin, lo que dice y su hilo.
    fn con_ajustes(name: &str) -> (PathBuf, io::PipeWriter, Heard, JoinHandle<io::Result<()>>) {
        let dir = crate::transcripcion::tests::scratch(name);
        let rutas = Rutas {
            claude: Some(dir.join("claude")),
            config: Some(dir.join("claude.json")),
            codex: Some(dir.join("codex")),
            home: Some(dir.clone()),
            me: Some(dir.join("tsuba-agentes")),
        };
        let settings = Some(dir.join("claude/settings.json"));
        sesion_de(&dir, "Ana");
        fs::create_dir_all(dir.join("codex")).unwrap();
        fs::write(dir.join("codex/auth.json"), r#"{"auth_mode":"apikey"}"#).unwrap();
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            let input = BufReader::new(input);
            run(input, Lines(out), None, None, settings, rutas)
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let hello = ToPlugin::Hello {
            version: VERSION,
            state_dir: dir.join("estado"),
            lang: "es-MX".into(),
        };
        app.write_all(encode(&hello).as_bytes()).unwrap();
        assert!(matches!(heard.next(PLAZO), Some(FromPlugin::Hello { .. })));
        (dir, app, heard, plugin)
    }

    const PLAZO: std::time::Duration = std::time::Duration::from_secs(10);

    /// El `.claude.json` de `con_ajustes`, con la sesión de `name`.
    fn sesion_de(dir: &Path, name: &str) {
        let text =
            format!(r#"{{"oauthAccount":{{"accountUuid":"acc-1","displayName":"{name}"}}}}"#);
        fs::write(dir.join("claude.json"), text).unwrap();
    }

    /// La siguiente sección: su id, su palabra, su kanji, su título y el valor de «Cuenta».
    fn seccion(heard: &mut Heard) -> (String, String, char, String, String) {
        match heard.next(PLAZO) {
            Some(FromPlugin::SettingsSection {
                id,
                ghost,
                kanji,
                title,
                dossier,
            }) => {
                assert_eq!(dossier.rows[0].0, "Cuenta");
                (id, ghost, kanji, title, dossier.rows[0].1.clone())
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn open_sends_a_tab_and_reload_resends() {
        let (dir, mut app, mut heard, plugin) = con_ajustes("ajustes-botones");
        let mut clic = |layer: &str, button: &str| {
            let m = ToPlugin::Clicked {
                layer: layer.into(),
                button: button.into(),
            };
            app.write_all(encode(&m).as_bytes()).unwrap();
        };
        fs::create_dir(dir.join("claude")).unwrap();
        for id in ["claude", "codex"] {
            clic(&format!("settings:{id}"), "abrir");
            assert_eq!(
                heard.next(PLAZO),
                Some(FromPlugin::OpenTab {
                    cwd: Some(dir.join(id)),
                    text: None,
                })
            );
        }
        // Cada vez se leen los archivos de nuevo.
        for name in ["Ana", "Beto"] {
            sesion_de(&dir, name);
            clic("settings:claude", "releer");
            let (id, .., cuenta) = seccion(&mut heard);
            assert_eq!((id.as_str(), cuenta.as_str()), ("claude", name));
        }
        // Los de otra capa no son suyos.
        clic("otra", "abrir");
        clic("otra", "releer");
        clic("settings:codex", "releer");
        assert_eq!(seccion(&mut heard).0, "codex");
        drop(app);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_folder_does_not_open() {
        // `con_ajustes` no crea la de Claude.
        let (dir, mut app, mut heard, plugin) = con_ajustes("ajustes-sin-carpeta");
        let mut abrir_y_releer = || {
            for button in ["abrir", "releer"] {
                let m = ToPlugin::Clicked {
                    layer: "settings:claude".into(),
                    button: button.into(),
                };
                app.write_all(encode(&m).as_bytes()).unwrap();
            }
        };
        let off = |heard: &mut Heard| match heard.next(PLAZO) {
            Some(FromPlugin::SettingsSection { dossier, .. }) => dossier.buttons[0].off.clone(),
            other => panic!("{other:?}"),
        };
        // Lo primero que llega es la sección, con el botón apagado: ninguna pestaña.
        abrir_y_releer();
        let dice = off(&mut heard).expect("el botón va apagado");
        assert!(dice.starts_with("No existe "), "{dice}");
        // Ya con la carpeta, se abre, y al volver a leer el botón responde.
        let claude = dir.join("claude");
        fs::create_dir(&claude).unwrap();
        abrir_y_releer();
        let cwd = Some(claude);
        let abre = FromPlugin::OpenTab { cwd, text: None };
        assert_eq!(heard.next(PLAZO), Some(abre));
        assert_eq!(off(&mut heard), None);
        drop(app);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_opened_answers_with_its_section() {
        let (dir, mut app, mut heard, plugin) = con_ajustes("ajustes-secciones");
        // La de GitHub es de otro plugin: lo primero que llega es la de Codex.
        for id in ["github", "codex", "claude"] {
            let m = ToPlugin::SettingsOpened { id: id.into() };
            app.write_all(encode(&m).as_bytes()).unwrap();
        }
        let es = |[a, b, c, d]: [&str; 4], k| (a.into(), b.into(), k, c.into(), d.into());
        assert_eq!(
            seccion(&mut heard),
            es(["codex", "SIGNUM", "Codex", "llave de API"], '符')
        );
        assert_eq!(
            seccion(&mut heard),
            es(["claude", "LOGOS", "Claude", "Ana"], '言')
        );
        drop(app);
        // Nada más, ni de GitHub.
        assert_eq!(heard.next(PLAZO), None);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_click_removes_and_a_second_click_does_nothing() {
        let (dir, mut app, mut heard, plugin) = con_ajustes("ajustes-agentes");
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        let clic = ToPlugin::Clicked {
            layer: "settings:agentes".into(),
            button: QUITAR_ANTES.into(),
        };
        let abre = ToPlugin::SettingsOpened {
            id: ajustes_permisos::ID.into(),
        };
        let mut llega = || match heard.next(PLAZO) {
            Some(FromPlugin::SettingsSection { id, dossier, .. }) => {
                let boton = dossier.buttons.first().map(|b| b.button.clone());
                (id, boton.unwrap_or_default())
            }
            other => panic!("{other:?}"),
        };
        let es = |id: &str, boton: &str| (id.to_owned(), boton.to_owned());
        // Lo que dejaba un Tsuba de antes: el settings.json y un skill.
        fs::create_dir(dir.join("claude")).unwrap();
        let settings = dir.join("claude/settings.json");
        let viejo = dir.join("viejo/tsuba-agentes");
        let instalado = instalar::plan_install(Some("{}\n"), &viejo).unwrap().text;
        fs::write(&settings, &instalado).unwrap();
        let skill = dir.join("claude/skills/tsuba-avance");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), "---\nname: tsuba-avance\n---\n").unwrap();
        send(abre);
        assert_eq!(llega(), es("agentes", QUITAR_ANTES));
        // Mostrarla no cambió nada.
        assert_eq!(fs::read_to_string(&settings).unwrap(), instalado);
        send(clic);
        assert_eq!(llega(), es("agentes", ""));
        assert_eq!(fs::read_to_string(&settings).unwrap(), "{}\n");
        assert!(!skill.exists());
        // El respaldo del archivo y la carpeta con el skill, en la carpeta de estado que dijo la app.
        let copias = dir.join("estado").join(instalar::BACKUPS);
        assert_eq!(fs::read_dir(&copias).unwrap().count(), 2);
        drop(app);
        plugin.join().unwrap().unwrap();

        // Lo de antes vuelve, y un segundo clic dentro de la guarda (aquí de 60 s, para no depender del reloj) no hace
        // nada: el hilo de los ajustes no contesta ese clic, y la sección que sigue es la de abrirla.
        fs::write(&settings, &instalado).unwrap();
        let mut permisos = Permisos::nueva(
            dir.join("claude"),
            None,
            Some(dir.clone()),
            dir.join("estado").join(instalar::BACKUPS),
        );
        permisos.guarda = Duration::from_secs(60);
        let (ask, asks) = mpsc::channel();
        let nada = Concedidas::default();
        let clic = |at| {
            Pedido::Permisos(
                nada.clone(),
                Vec::new(),
                Some((QUITAR_ANTES.to_owned(), at)),
            )
        };
        let ahora = Instant::now();
        ask.send(clic(ahora)).unwrap();
        // Un segundo después: fuera de la guarda de siempre (400 ms), dentro de esta.
        ask.send(clic(ahora + Duration::from_secs(1))).unwrap();
        ask.send(Pedido::Permisos(nada.clone(), Vec::new(), None))
            .unwrap();
        drop(ask);
        let (tx, rx) = mpsc::channel();
        read_settings(
            &Rutas::default(),
            &dir.join("cuentas"),
            Some(permisos),
            "es",
            &asks,
            &tx,
        );
        drop(tx);
        let botones: Vec<String> = rx
            .iter()
            .map(|got| match got {
                Input::Section(FromPlugin::SettingsSection { dossier, .. }) => dossier
                    .buttons
                    .first()
                    .map(|b| b.button.clone())
                    .unwrap_or_default(),
                _ => panic!("no es una sección de ajustes"),
            })
            .collect();
        // El primer clic quitó; el segundo no contestó; abrirla dice que ya no hay nada.
        assert_eq!(botones, ["", ""]);
        assert_eq!(fs::read_to_string(&settings).unwrap(), "{}\n");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_sheet_names_an_open_pane_that_did_not_load_the_plugin() {
        // Las capturas son las que ya leyó el hilo de la línea de estado: la hoja no vuelve a leer su carpeta. Una sesión
        // de un panel abierto sin la marca de `inicio` sale en ámbar; con la marca, o cerrado el panel, ya no.
        let dir = crate::transcripcion::tests::scratch("ajustes-sin-cargar");
        let me = dir.join("Tsuba.app/Contents/MacOS/tsuba-agentes");
        let plugin = dir.join("Tsuba.app/Contents/Resources/paneles/tsuba/.claude-plugin");
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("plugin.json"), r#"{"name":"tsuba"}"#).unwrap();
        fs::create_dir_all(dir.join("claude")).unwrap();
        let rutas = Rutas {
            claude: Some(dir.join("claude")),
            home: Some(dir.clone()),
            me: Some(me),
            ..Rutas::default()
        };
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let hilo =
            thread::spawn(move || run(BufReader::new(input), Lines(out), None, None, None, rutas));
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        let estado = dir.join("estado");
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: estado.clone(),
            lang: "es-MX".into(),
        });
        assert!(matches!(heard.next(PLAZO), Some(FromPlugin::Hello { .. })));
        let pane = "4127-1".to_owned();
        send(ToPlugin::PaneOpened {
            pane: pane.clone(),
            cwd: None,
        });
        let json =
            r#"{"session_id":"s-1","version":"2.1.347","model":{"display_name":"Opus 5.5"}}"#;
        let mut captura = lineas::parse(json.as_bytes()).unwrap();
        captura.pane = Some(pane.clone());
        lineas::save(&captura, &estado.join(lineas::DIR)).unwrap();
        // El pie del panel dice el modelo: el bucle ya tiene la captura.
        loop {
            let m = heard.next(PLAZO).expect("el modelo en el pie");
            if matches!(&m, FromPlugin::Status { pane: p, fields } if *p == pane
                && fields.iter().any(|f| matches!(f, tsuba_plugin::Field::Text { text, .. } if text == "Opus 5.5")))
            {
                break;
            }
        }
        let mut renglon = |send: &mut dyn FnMut(ToPlugin)| {
            send(ToPlugin::SettingsOpened {
                id: ajustes_permisos::ID.into(),
            });
            loop {
                match heard.next(PLAZO) {
                    Some(FromPlugin::SettingsSection { dossier, .. }) => {
                        let r = dossier
                            .rows
                            .iter()
                            .find(|(e, _)| e.starts_with("Claude Code"));
                        break r.map(|(e, v)| format!("{e} · {v}"));
                    }
                    Some(_) => {}
                    None => panic!("sin la sección"),
                }
            }
        };
        // Recién vista, su `inicio` pudo no haber marcado todavía: espera `RECIEN`.
        assert_eq!(renglon(&mut send), None);
        thread::sleep(ajustes_permisos::RECIEN);
        assert_eq!(
            renglon(&mut send).as_deref(),
            Some("Claude Code 2.1.347 · no cargó lo de Tsuba")
        );
        // Con su marca, cargó.
        let inicios = estado.join(inicio::INICIOS);
        fs::create_dir_all(&inicios).unwrap();
        fs::write(inicios.join("s-1"), "").unwrap();
        assert_eq!(renglon(&mut send), None);
        // Sin la marca otra vez, pero con el panel cerrado: ahí ya no hay nada que arreglar.
        fs::remove_file(inicios.join("s-1")).unwrap();
        send(ToPlugin::PaneClosed { pane: pane.clone() });
        assert_eq!(renglon(&mut send), None);
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn repeated_settings_asks_are_read_once() {
        let dir = crate::transcripcion::tests::scratch("ajustes-repetidos");
        let rutas = Rutas {
            claude: Some(dir.join("claude")),
            config: Some(dir.join("claude.json")),
            codex: Some(dir.join("codex")),
            ..Rutas::default()
        };
        // Todos esperaban ya cuando el hilo los toma.
        let (ask, asks) = mpsc::channel();
        for id in ["codex", "claude", "codex", "codex"] {
            ask.send(Pedido::Seccion(id.to_owned())).unwrap();
        }
        drop(ask);
        let (tx, rx) = mpsc::channel();
        read_settings(&rutas, &dir.join("cuentas"), None, "es", &asks, &tx);
        drop(tx);
        let ids: Vec<String> = rx
            .iter()
            .map(|got| match got {
                Input::Section(FromPlugin::SettingsSection { id, .. }) => id,
                _ => panic!("no es una sección de ajustes"),
            })
            .collect();
        assert_eq!(ids, ["codex", "claude"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shortcut_opens_the_panel_of_the_focused_pane() {
        let pane = "4127-3".to_owned();
        let shortcut = ToPlugin::Shortcut {
            name: "agent-panel".into(),
        };
        let out = talk(&[
            ToPlugin::Hello {
                version: VERSION,
                state_dir: std::env::temp_dir().join("tsuba-agentes-pruebas/atajo"),
                lang: "es".into(),
            },
            ToPlugin::PaneOpened {
                pane: pane.clone(),
                cwd: None,
            },
            ToPlugin::Focus { pane: pane.clone() },
            shortcut.clone(),
            ToPlugin::LayerClosed {
                layer: panel::LAYER.into(),
            },
            shortcut.clone(),
            shortcut,
            ToPlugin::Bye,
        ]);
        let layers: Vec<&str> = out
            .iter()
            .filter_map(|m| match m {
                FromPlugin::Layer { id, sheet, .. } => {
                    assert!(matches!(&sheet.rows[..], [tsuba_plugin::Row::Note { .. }]));
                    Some(id.as_str())
                }
                FromPlugin::CloseLayer { .. } => Some("cerrar"),
                _ => None,
            })
            .collect();
        // Abre; tras Esc se vuelve a abrir con ⌘J (la hoja se manda otra vez); ⌘J la cierra.
        assert_eq!(layers, [panel::LAYER, panel::LAYER, "cerrar"]);
    }

    #[test]
    fn the_footer_event_toggles_the_panel_like_the_shortcut() {
        let pane = "4127-3".to_owned();
        let footer = ToPlugin::Clicked {
            layer: "footer".into(),
            button: estado::PANEL.into(),
        };
        let out = talk(&[
            ToPlugin::Hello {
                version: VERSION,
                state_dir: std::env::temp_dir().join("tsuba-agentes-pruebas/pie"),
                lang: "es".into(),
            },
            ToPlugin::PaneOpened {
                pane: pane.clone(),
                cwd: None,
            },
            ToPlugin::Focus { pane: pane.clone() },
            footer.clone(),
            footer.clone(),
            footer,
            ToPlugin::Bye,
        ]);
        let layers: Vec<&str> = out
            .iter()
            .filter_map(|m| match m {
                FromPlugin::Layer { id, .. } => Some(id.as_str()),
                FromPlugin::CloseLayer { .. } => Some("cerrar"),
                _ => None,
            })
            .collect();
        // Abre, cierra y vuelve a abrir.
        assert_eq!(layers, [panel::LAYER, "cerrar", panel::LAYER]);
    }

    #[test]
    fn transcripts_are_read_in_their_own_thread() {
        use std::time::Duration;

        use crate::transcripcion::tests::{scratch, three_steps, write};

        let path = scratch("hilo").join("s.jsonl");
        let lines = three_steps();
        write(&path, &lines[..3]);
        let (list_tx, list) = mpsc::channel();
        let (tx, rx) = mpsc::channel();
        let reader = thread::spawn(move || read_transcripts(&list, &tx));
        let wait = Duration::from_secs(10);
        let turns = |got: Input| match got {
            Input::Turns(pane, p, turns) => {
                assert_eq!((pane.as_str(), p.as_path()), ("a", path.as_path()));
                turns
            }
            _ => panic!("no es Turns"),
        };
        list_tx.send(vec![("a".to_owned(), path.clone())]).unwrap();
        let first = turns(rx.recv_timeout(wait).unwrap());
        assert_eq!(first[0].steps.len(), 1);
        // Lo nuevo llega solo, en el siguiente sondeo.
        let mut more = fs::OpenOptions::new().append(true).open(&path).unwrap();
        more.write_all((lines[3..].join("\n") + "\n").as_bytes())
            .unwrap();
        let second = turns(rx.recv_timeout(wait).unwrap());
        assert_eq!(second[0].steps.len(), 3);
        // Fuera de la lista ya no se lee; sin quien mande la lista, el hilo termina.
        list_tx.send(Vec::new()).unwrap();
        more.write_all((you_line() + "\n").as_bytes()).unwrap();
        assert!(rx.recv_timeout(POLL * 2).is_err());
        drop(list_tx);
        reader.join().unwrap();
    }

    fn you_line() -> String {
        crate::transcripcion::tests::you(40, "otra")
    }

    #[test]
    fn the_end_of_stdin_is_a_bye() {
        // Ruling R12: el menú Salir de la Mac cierra la app sin `bye`; `run` vuelve igual. Una línea rota se salta.
        let input = format!(
            "{{roto\n{}",
            encode(&ToPlugin::Hello {
                version: VERSION,
                state_dir: std::env::temp_dir().join("tsuba-agentes-pruebas/fin"),
                lang: "es".into(),
            })
        );
        let mut out = Vec::new();
        run(
            Cursor::new(input.into_bytes()),
            &mut out,
            None,
            None,
            None,
            Rutas::default(),
        )
        .unwrap();
        assert_eq!(String::from_utf8(out).unwrap().lines().count(), 1);
    }

    #[test]
    fn a_question_waits_in_the_footer_and_the_panel() {
        // De punta a punta: el hook le pregunta al plugin por el socket de la carpeta de estado del `hello`; el pie dice
        // que pide permiso, el panel del agente muestra cuál al final y el clic en «Sí» llega al hook como su decisión.
        use std::time::Duration;

        let dir = PathBuf::from(format!("/tmp/tsa-{}-plugin", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let state = dir.join("estado");
        let settings = dir.join("settings.json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            &settings,
            r#"{"hooks":{"PermissionRequest":[{"hooks":[{"type":"command","command":"mask agent-ask"}]}]}}"#,
        )
        .unwrap();
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                Some("/no-existe/sessions".into()),
                Some("/no-existe/projects".into()),
                Some(settings),
                Rutas::default(),
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        let pane = "4127-3".to_owned();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: state.clone(),
            lang: "es".into(),
        });
        send(ToPlugin::PaneOpened {
            pane: pane.clone(),
            cwd: Some("/r".into()),
        });
        send(ToPlugin::Focus { pane: pane.clone() });
        send(ToPlugin::ProgramStatus {
            pane: pane.clone(),
            id: "s1".into(),
            app: "claude-code".into(),
            state: RunState::Blocked,
            kind: tsuba_plugin::BlockedKind::Permission,
            progress: None,
            title: String::new(),
            message: String::new(),
        });
        let wait = Duration::from_secs(10);
        let sock = state.join(permisos::SOCK);
        let t = std::time::Instant::now();
        while !sock.exists() {
            assert!(t.elapsed() < wait, "el socket");
            thread::sleep(Duration::from_millis(20));
        }
        // Una pregunta de un panel que la app no abrió pasa.
        let stdin = r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"npm test"},
            "permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"npm test:*"}],
            "behavior":"allow","destination":"localSettings"}]}"#;
        let t = std::time::Instant::now();
        assert_eq!(
            permisos::ask(stdin.as_bytes(), Some("nadie"), &sock, wait),
            None
        );
        assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
        let hook = {
            let (sock, pane) = (sock.clone(), pane.clone());
            thread::spawn(move || permisos::ask(stdin.as_bytes(), Some(&pane), &sock, wait * 2))
        };
        // El pie: que pide permiso, y que Raccoon también pregunta. El panel no se abre solo.
        let pide = |fields: &[tsuba_plugin::Field]| match fields {
            [_, tsuba_plugin::Field::Event { text, .. }] => text == "Pide permiso",
            _ => false,
        };
        let footer = loop {
            match heard.next(wait).expect("el pie") {
                FromPlugin::Status { fields, .. } if pide(&fields) => break fields,
                FromPlugin::Layer { .. } => panic!("el panel se abrió solo"),
                _ => {}
            }
        };
        assert!(footer.iter().any(|f| matches!(f, tsuba_plugin::Field::Text { text, .. } if text == "Raccoon también pregunta")));
        // ⌘J: la tarjeta al final del panel, con lo que aprueba en la misma fila.
        send(ToPlugin::Shortcut {
            name: "agent-panel".into(),
        });
        let rows = loop {
            if let FromPlugin::Layer { sheet, .. } = heard.next(wait).expect("el panel") {
                break sheet.rows;
            }
        };
        let [
            ..,
            tsuba_plugin::Row::Ask {
                buttons,
                done: None,
                detail,
                ..
            },
        ] = &rows[..]
        else {
            panic!("{rows:?}");
        };
        assert_eq!(detail.first().map(String::as_str), Some("npm test"));
        let yes = buttons[0].1.clone();
        assert_eq!(buttons[0].0, "Sí");
        // Pasada la guarda (que empezó al abrir el panel), el clic la contesta. Que un clic antes no la conteste lo
        // prueba `a_click_right_after_a_card_appears_is_ignored`, con el reloj en la mano.
        thread::sleep(permisos::GUARD);
        send(ToPlugin::Clicked {
            layer: panel::LAYER.into(),
            button: yes,
        });
        let decision: serde_json::Value =
            serde_json::from_str(&hook.join().unwrap().expect("la decisión")).unwrap();
        assert_eq!(
            decision["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );
        // La fila queda «Permitido».
        let rows = loop {
            if let FromPlugin::Layer { sheet, .. } = heard.next(wait).expect("el panel otra vez") {
                break sheet.rows;
            }
        };
        assert!(
            matches!(rows.last(), Some(tsuba_plugin::Row::Ask { done: Some(d), buttons, .. }) if d == "Permitido" && buttons.is_empty()),
            "{rows:?}"
        );
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    /// El plugin con su carpeta de estado en `dir`, ya saludado y con el panel `pane` abierto; espera a que exista el
    /// socket `sock` de esa carpeta.
    fn con_panel(
        dir: &Path,
        pane: &str,
        sock: &str,
    ) -> (io::PipeWriter, Heard, JoinHandle<io::Result<()>>, PathBuf) {
        let _ = fs::remove_dir_all(dir);
        let state = dir.join("estado");
        fs::create_dir_all(dir).unwrap();
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            let input = BufReader::new(input);
            run(input, Lines(out), None, None, None, Rutas::default())
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let hello = ToPlugin::Hello {
            version: VERSION,
            state_dir: state.clone(),
            lang: "es".into(),
        };
        app.write_all(encode(&hello).as_bytes()).unwrap();
        assert!(matches!(heard.next(PLAZO), Some(FromPlugin::Hello { .. })));
        abre_panel(&mut app, pane);
        let sock = state.join(sock);
        let t = Instant::now();
        while !sock.exists() {
            assert!(t.elapsed() < PLAZO, "el socket");
            thread::sleep(Duration::from_millis(20));
        }
        (app, heard, plugin, sock)
    }

    /// La siguiente lista de avisos, y lo que salió antes.
    fn avisos_de(heard: &mut Heard) -> (Vec<tsuba_plugin::Aviso>, Vec<FromPlugin>) {
        let mut antes = Vec::new();
        loop {
            match heard.next(PLAZO).expect("los avisos") {
                FromPlugin::Avisos { avisos } => return (avisos, antes),
                otro => antes.push(otro),
            }
        }
    }

    #[test]
    fn an_aviso_answers_its_permission() {
        // De punta a punta: el hook pide permiso, sale su aviso, y el clic en «Sí» del aviso llega al hook como su
        // decisión, sin abrir el panel del agente. El aviso se va, aunque Claude todavía diga que pide permiso.
        let dir = PathBuf::from(format!("/tmp/tsa-{}-aviso-p", std::process::id()));
        let pane = "4127-3";
        let (mut app, mut heard, plugin, sock) = con_panel(&dir, pane, permisos::SOCK);
        let pide = ToPlugin::ProgramStatus {
            pane: pane.into(),
            id: "s1".into(),
            app: "claude-code".into(),
            state: RunState::Blocked,
            kind: tsuba_plugin::BlockedKind::Permission,
            progress: None,
            title: String::new(),
            message: String::new(),
        };
        app.write_all(encode(&pide).as_bytes()).unwrap();
        // Antes de la tarjeta, el aviso del 7501, sin botones.
        let (avisos, _) = avisos_de(&mut heard);
        assert!(
            matches!(&avisos[..], [a] if a.botones.is_empty()),
            "{avisos:?}"
        );
        let stdin = r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash",
            "tool_input":{"command":"npm test","description":"Corre las pruebas"}}"#;
        let hook = thread::spawn(move || permisos::ask(stdin.as_bytes(), Some(pane), &sock, PLAZO));
        let (avisos, _) = avisos_de(&mut heard);
        let [aviso] = &avisos[..] else {
            panic!("{avisos:?}");
        };
        assert_eq!(aviso.clase, tsuba_plugin::Clase::Permiso);
        assert_eq!(aviso.titulo, "Corre las pruebas");
        assert_eq!(aviso.detalle, ["npm test"]);
        let si = &aviso.botones[0];
        assert!(si.id.starts_with("permiso:si:"), "{si:?}");
        let clic = ToPlugin::Clicked {
            layer: AVISOS.into(),
            button: si.id.clone(),
        };
        app.write_all(encode(&clic).as_bytes()).unwrap();
        let decision: serde_json::Value =
            serde_json::from_str(&hook.join().unwrap().expect("la decisión")).unwrap();
        assert_eq!(
            decision["hookSpecificOutput"]["decision"]["behavior"],
            "allow"
        );
        assert_eq!(avisos_de(&mut heard).0, Vec::new());
        app.write_all(encode(&ToPlugin::Bye).as_bytes()).unwrap();
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_aviso_answers_its_question() {
        // Igual con una pregunta: el clic en su primera opción llega al hook con su texto, la ficha deja de esperar y el
        // aviso se va. Y si el comando del agente termina, la pregunta que esperaba pasa y la ficha tampoco espera.
        let dir = PathBuf::from(format!("/tmp/tsa-{}-aviso-q", std::process::id()));
        let pane = "4127-5";
        let (mut app, mut heard, plugin, sock) = con_panel(&dir, pane, preguntas::SOCK);
        let stdin = r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":{"questions":[
            {"question":"¿El corte lleva las propinas?","multiSelect":false,
            "options":[{"label":"Aparte"},{"label":"Dentro (Recommended)"}]}]}}"#;
        let pregunta = || {
            let sock = sock.clone();
            thread::spawn(move || {
                preguntas::preguntar(stdin.as_bytes(), Some(pane), &sock, PLAZO, "es")
            })
        };
        let hook = pregunta();
        let (avisos, antes) = avisos_de(&mut heard);
        let [aviso] = &avisos[..] else {
            panic!("{avisos:?}");
        };
        assert!(antes.contains(&FromPlugin::Badge {
            pane: pane.into(),
            state: Some(RunState::Blocked),
        }));
        assert_eq!(aviso.clase, tsuba_plugin::Clase::Pregunta);
        assert_eq!(aviso.titulo, "¿El corte lleva las propinas?");
        let textos: Vec<_> = aviso.botones.iter().map(|b| b.texto.as_str()).collect();
        assert_eq!(textos, ["Aparte", "Dentro"]);
        assert!(
            aviso
                .soltar
                .as_deref()
                .is_some_and(|s| s.starts_with("pregunta:soltar:"))
        );
        let primera = &aviso.botones[0];
        assert!(primera.id.starts_with("pregunta:0:"), "{primera:?}");
        let clic = ToPlugin::Clicked {
            layer: AVISOS.into(),
            button: primera.id.clone(),
        };
        app.write_all(encode(&clic).as_bytes()).unwrap();
        let salida: serde_json::Value =
            serde_json::from_str(&hook.join().unwrap().expect("la salida")).unwrap();
        assert_eq!(
            salida["hookSpecificOutput"]["updatedInput"]["answers"]["¿El corte lleva las propinas?"],
            "Aparte"
        );
        let (avisos, antes) = avisos_de(&mut heard);
        assert_eq!(avisos, Vec::new());
        assert!(antes.contains(&FromPlugin::Badge {
            pane: pane.into(),
            state: None,
        }));
        let hook = pregunta();
        assert_eq!(avisos_de(&mut heard).0.len(), 1);
        let fin = ToPlugin::CommandEnd {
            pane: pane.into(),
            exit: Some(0),
        };
        app.write_all(encode(&fin).as_bytes()).unwrap();
        assert_eq!(hook.join().unwrap(), None);
        let (avisos, antes) = avisos_de(&mut heard);
        assert_eq!(avisos, Vec::new());
        assert!(antes.contains(&FromPlugin::Badge {
            pane: pane.into(),
            state: None,
        }));
        app.write_all(encode(&ToPlugin::Bye).as_bytes()).unwrap();
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_aviso_let_go_stays_until_the_terminal_answers() {
        // La app suelta la pregunta (venció o se escondió): el hook pasa, el aviso se queda sin botones y la ficha
        // sigue esperando, hasta que Claude Code la muestra en la terminal y sigue.
        let dir = PathBuf::from(format!("/tmp/tsa-{}-aviso-s", std::process::id()));
        let pane = "4127-6";
        let (mut app, mut heard, plugin, sock) = con_panel(&dir, pane, preguntas::SOCK);
        let stdin = r#"{"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":{"questions":[
            {"question":"¿El corte lleva las propinas?","multiSelect":false,
            "options":[{"label":"Aparte"},{"label":"Dentro"}]}]}}"#;
        let hook = {
            let sock = sock.clone();
            thread::spawn(move || {
                preguntas::preguntar(stdin.as_bytes(), Some(pane), &sock, PLAZO, "es")
            })
        };
        let (avisos, _) = avisos_de(&mut heard);
        let [aviso] = &avisos[..] else {
            panic!("{avisos:?}");
        };
        let vence = aviso.vence.clone().expect("se suelta al vencer");
        let clic = ToPlugin::Clicked {
            layer: AVISOS.into(),
            button: vence,
        };
        app.write_all(encode(&clic).as_bytes()).unwrap();
        assert_eq!(hook.join().unwrap(), None);
        let (avisos, antes) = avisos_de(&mut heard);
        let [suelto] = &avisos[..] else {
            panic!("{avisos:?}");
        };
        assert_eq!(suelto.id, aviso.id);
        assert_eq!(
            (&suelto.botones, &suelto.soltar, &suelto.vence),
            (&Vec::new(), &None, &None)
        );
        assert!(!antes.iter().any(|m| matches!(m, FromPlugin::Badge { .. })));
        let estado = |state| ToPlugin::ProgramStatus {
            pane: pane.into(),
            id: "s1".into(),
            app: "claude-code".into(),
            state,
            kind: tsuba_plugin::BlockedKind::Question,
            progress: None,
            title: String::new(),
            message: String::new(),
        };
        app.write_all(encode(&estado(RunState::Blocked)).as_bytes())
            .unwrap();
        app.write_all(encode(&estado(RunState::Working)).as_bytes())
            .unwrap();
        loop {
            let (avisos, _) = avisos_de(&mut heard);
            if avisos.is_empty() {
                break;
            }
            assert_eq!(avisos[0].id, aviso.id);
        }
        // Y la señal firme: el hook `contestada` lo retira sin esperar al 7501.
        let hook = {
            let sock = sock.clone();
            thread::spawn(move || {
                preguntas::preguntar(stdin.as_bytes(), Some(pane), &sock, PLAZO, "es")
            })
        };
        let (avisos, _) = avisos_de(&mut heard);
        let vence = avisos[0].vence.clone().expect("se suelta al vencer");
        let clic = ToPlugin::Clicked {
            layer: AVISOS.into(),
            button: vence,
        };
        app.write_all(encode(&clic).as_bytes()).unwrap();
        assert_eq!(hook.join().unwrap(), None);
        assert_eq!(avisos_de(&mut heard).0.len(), 1);
        let post = stdin.replace("PreToolUse", "PostToolUse");
        assert_eq!(
            preguntas::contestada(post.as_bytes(), Some(pane), &sock),
            Some(())
        );
        let (avisos, antes) = avisos_de(&mut heard);
        assert_eq!(avisos, Vec::new());
        assert!(antes.contains(&FromPlugin::Badge {
            pane: pane.into(),
            state: Some(RunState::Working),
        }));
        app.write_all(encode(&ToPlugin::Bye).as_bytes()).unwrap();
        plugin.join().unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_settings_path() {
        let os = |s: &str| Some(OsString::from(s));
        assert_eq!(
            settings_path(os("/cfg"), os("/Users/ana")),
            Some(PathBuf::from("/cfg/settings.json"))
        );
        assert_eq!(
            settings_path(None, os("/Users/ana")),
            Some(PathBuf::from("/Users/ana/.claude/settings.json"))
        );
        assert_eq!(
            settings_path(os(""), os("/Users/ana")),
            Some(PathBuf::from("/Users/ana/.claude/settings.json"))
        );
        assert_eq!(settings_path(None, None), None);
        // Uno relativo, desde la carpeta de ahora.
        let aqui = env::current_dir().unwrap();
        assert_eq!(
            claude_dir(os("cfg"), os("/Users/ana")),
            Some(aqui.join("cfg"))
        );
    }

    #[test]
    fn the_config_path() {
        let home = || Some(OsString::from("/Users/ana"));
        let xdg = |s: &str| Some(OsString::from(s));
        assert_eq!(
            config_path(xdg("/x/cfg"), home()),
            PathBuf::from("/x/cfg/tsuba/tsuba.toml")
        );
        for otra in [None, xdg(""), xdg("rel")] {
            assert_eq!(
                config_path(otra, home()),
                PathBuf::from("/Users/ana/.config/tsuba/tsuba.toml")
            );
        }
    }

    #[test]
    fn the_state_dir() {
        let home = || Some(OsString::from("/Users/ana"));
        let xdg = |s: &str| Some(OsString::from(s));
        assert_eq!(
            state_dir(xdg("/x/state"), home()),
            PathBuf::from("/x/state/tsuba")
        );
        assert_eq!(
            state_dir(None, home()),
            PathBuf::from("/Users/ana/.local/state/tsuba")
        );
        // Vacía o relativa es como si no estuviera, igual que en la app (config.rs).
        assert_eq!(
            state_dir(xdg(""), home()),
            PathBuf::from("/Users/ana/.local/state/tsuba")
        );
        assert_eq!(
            state_dir(xdg("rel"), home()),
            PathBuf::from("/Users/ana/.local/state/tsuba")
        );
        // La del panel, solo si es absoluta.
        assert_eq!(
            from_pane(xdg("/x/tsuba-dev")),
            Some(PathBuf::from("/x/tsuba-dev"))
        );
        assert_eq!(from_pane(xdg("rel")), None);
        assert_eq!(from_pane(xdg("")), None);
        assert_eq!(from_pane(None), None);
    }
}
