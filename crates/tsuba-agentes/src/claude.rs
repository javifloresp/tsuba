//! `tsuba-agentes claude`: lo que hace el `claude` mínimo de los paneles (`src/bin/claude.rs`). Busca el `claude` de
//! verdad en el `PATH` saltándose los de Tsuba, le pone a la sesión la línea de estado de Tsuba con un solo
//! `--settings` (unido al de la persona si trae uno) y se reemplaza por él.

use std::env;
use std::ffi::{CString, OsStr, OsString};
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value};

use crate::instalar;
use crate::lineas::Original;

/// Lo que lleva dentro el binario del `claude` mínimo (`src/bin/claude.rs`, con el mismo texto) y ningún `claude` de
/// verdad: así se reconoce aunque esté en otra carpeta o tenga un enlace con otro nombre. No cambia nunca: un Tsuba
/// viejo en el `PATH` tiene que seguir reconociéndose.
pub const MARCA: &str = "tsuba:claude-minimo:9c1e";

/// El pid del proceso que ya pasó por `tsuba-agentes claude`, en el entorno del `claude` real: con `exec` el pid no
/// cambia, así que si vuelve a llegar el mismo, el «real» era otro `claude` mínimo y se para.
pub const VUELTA: &str = "TSUBA_CLAUDE_PID";

/// Hasta qué tamaño se busca la marca en un `claude`. El mínimo pesa menos de 1 MiB; el de verdad del instalador
/// nativo, cientos: ese ni se abre.
const MAX_MINIMO: u64 = 8 << 20;

/// Los subcomandos de Claude Code que aguantan un `--settings` delante: dan lo mismo con y sin él. Probado el 16-dic
/// con Claude Code 2.1.347, una carpeta de Claude temporal y `claude [--settings '{}'] <sub> --help` para cada
/// subcomando de `claude --help` y los escondidos que se encontraron. Otros, como `attach`, `logs`, `stop` o
/// `remote-control` (la lista de las pruebas), solo se reconocen como primer argumento: con un `--settings` delante su
/// texto se vuelve el mensaje de una sesión nueva, o Claude Code se niega a arrancar. Por eso una primera palabra que
/// no está aquí pasa tal cual, sin la línea de Tsuba: un subcomando nuevo nunca se rompe (y `claude hola` sale sin
/// ella).
pub const AGUANTAN: &[&str] = &[
    "accept-program",
    "agents",
    "auth",
    "auto-mode",
    "doctor",
    "gateway",
    "import",
    "install",
    "mcp",
    "plugin",
    "plugins",
    "purge",
    "setup-token",
    "ultrareview",
    "update",
    "upgrade",
];

/// Si `a` puede ser un subcomando de Claude Code: una sola palabra `[a-z][a-z0-9-]*`.
fn palabra(a: &OsStr) -> Option<&str> {
    let a = a.to_str()?;
    let mut c = a.bytes();
    (c.next()?.is_ascii_lowercase()
        && c.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
    .then_some(a)
}

/// Si `claude` es el `claude` mínimo de algún Tsuba: un archivo de menos de `MAX_MINIMO` con `MARCA` dentro. Sigue
/// enlaces. Lee el disco.
pub fn es_minimo(claude: &Path) -> bool {
    let Ok(meta) = fs::metadata(claude) else {
        return false;
    };
    if !meta.is_file() || meta.len() > MAX_MINIMO {
        return false;
    }
    let mut bytes = Vec::new();
    let leido = fs::File::open(claude).and_then(|f| f.take(MAX_MINIMO).read_to_end(&mut bytes));
    leido.is_ok() && bytes.windows(MARCA.len()).any(|w| w == MARCA.as_bytes())
}

/// El primer `claude` ejecutable de `path` que no sea el mínimo de un Tsuba (`es_minimo`): así dos Tsubas en el
/// `PATH` (la app y una build de desarrollo) no se llaman uno al otro, y un `claude` mínimo nunca se encuentra a sí
/// mismo. No basta con saltarse las carpetas que tienen `tsuba-agentes`: la copia que pedía el README vive en
/// `~/.local/bin`, junto al `claude` del instalador nativo. Las carpetas vacías o relativas se saltan (el `claude`
/// real no depende de la carpeta en que se abra el panel).
pub fn real(path: &OsStr) -> Option<PathBuf> {
    env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("claude"))
        .find(|claude| ejecutable(claude) && !es_minimo(claude))
}

/// Un archivo que esta persona puede correr (`access(X_OK)`, como la shell).
pub(crate) fn ejecutable(path: &Path) -> bool {
    let Ok(c) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `c` es una cadena C válida mientras dura la llamada.
    fs::metadata(path).is_ok_and(|m| m.is_file())
        && unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0
}

/// Los argumentos para el `claude` real.
///
/// Si el primero es una palabra que no está en `AGUANTAN`, `args` tal cual. Si `args` trae `--settings X` o
/// `--settings=X` (antes de un `--`), solo cambia el valor del último, en su mismo lugar (las opciones de varios
/// valores, como `--add-dir a b`, se leen por su orden): el del X (JSON, o si no lo es, el archivo X leído con `leer`,
/// como hace Claude Code) con su `statusLine` cambiada por la de Tsuba, `line_command(agentes, su command)` con sus
/// demás claves. Los anteriores se quedan donde están (gana el último). Sin ninguno, entra uno al principio. Sin
/// `statusLine` de la persona, la de Tsuba es `line_command(agentes, None)` (`linea` busca la original en cada
/// llamada) con el `resto` de `original` (su `padding`…).
///
/// El valor nuevo va en línea, en JSON de una línea, si X ya lo era. Si X era un archivo, lo que tenía (puede traer
/// llaves en `env` o un `apiKeyHelper`) no va a los argumentos, que cualquiera ve con `ps`: va en un archivo que
/// escribe `guardar` y entra su ruta. Un X que no se lee, no es JSON o no es un objeto, un `--settings` sin X o un
/// `guardar` que falla: Err con el porqué.
///
/// La línea de Tsuba corre la `statusLine` de los archivos del proyecto (`lineas::original`). Claude Code no corre la
/// de `--settings` mientras pregunta si se confía en la carpeta: probado el 16-dic con Claude Code 2.1.347, una
/// carpeta de Claude temporal y una carpeta sin `hasTrustDialogAccepted`; con el diálogo abierto 30 s, una
/// `statusLine` que deja una marca no la dejó, y en una carpeta de confianza sí, al instante. Por eso `linea` no
/// pregunta por la confianza.
pub fn argumentos(
    args: &[OsString],
    agentes: &str,
    original: Option<&Original>,
    leer: &dyn Fn(&Path) -> io::Result<String>,
    guardar: &dyn Fn(&str) -> io::Result<PathBuf>,
) -> Result<Vec<OsString>, String> {
    if args
        .first()
        .and_then(|a| palabra(a))
        .is_some_and(|a| !AGUANTAN.contains(&a))
    {
        return Ok(args.to_vec());
    }
    // El último `--settings`: dónde va su valor y si va pegado (`--settings=X`).
    let fin = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut ultimo: Option<(usize, bool)> = None;
    let mut i = 0;
    while i < fin {
        if args[i] == "--settings" {
            if i + 1 >= fin {
                return Err("--settings sin valor".into());
            }
            ultimo = Some((i + 1, false));
            i += 2;
            continue;
        }
        if args[i]
            .to_str()
            .is_some_and(|a| a.starts_with("--settings="))
        {
            ultimo = Some((i, true));
        }
        i += 1;
    }
    let suyo = ultimo.map(|(i, pegado)| {
        let a = args[i].to_str().unwrap_or_default();
        if pegado {
            OsString::from(&a["--settings=".len()..])
        } else {
            args[i].clone()
        }
    });
    let (mut settings, de_archivo) = match &suyo {
        Some(x) => de_la_persona(x, leer)?,
        None => (Map::new(), false),
    };
    let suya = settings
        .remove("statusLine")
        .and_then(|l| match l {
            Value::Object(l) => Some(l),
            _ => None,
        })
        .filter(|l| l.get("command").and_then(Value::as_str).is_some());
    let mut line = match suya {
        Some(mut l) => {
            let command = l
                .remove("command")
                .and_then(|c| c.as_str().map(str::to_owned));
            l.insert(
                "command".into(),
                instalar::line_command(agentes, command.as_deref()).into(),
            );
            l
        }
        None => {
            let mut l = original.map(|o| o.resto.clone()).unwrap_or_default();
            l.insert(
                "command".into(),
                instalar::line_command(agentes, None).into(),
            );
            l
        }
    };
    line.insert("type".into(), "command".into());
    settings.insert("statusLine".into(), Value::Object(line));
    let json = Value::Object(settings).to_string();
    let valor = if de_archivo {
        guardar(&json)
            .map_err(|e| format!("no pude guardar el --settings unido: {e}"))?
            .into_os_string()
    } else {
        OsString::from(json)
    };
    let mut v = args.to_vec();
    match ultimo {
        None => {
            v.splice(0..0, [OsString::from("--settings"), valor]);
        }
        Some((i, false)) => v[i] = valor,
        Some((i, true)) => {
            let mut pegado = OsString::from("--settings=");
            pegado.push(valor);
            v[i] = pegado;
        }
    }
    Ok(v)
}

/// El valor del último `--setting-sources X` o `--setting-sources=X` de `args`, antes de un `--`.
pub fn fuentes(args: &[OsString]) -> Option<OsString> {
    let fin = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut valor = None;
    let mut i = 0;
    while i < fin {
        if args[i] == "--setting-sources" && i + 1 < fin {
            valor = Some(args[i + 1].clone());
            i += 2;
            continue;
        }
        if let Some(x) = args[i]
            .to_str()
            .and_then(|a| a.strip_prefix("--setting-sources="))
        {
            valor = Some(x.into());
        }
        i += 1;
    }
    valor
}

/// La carpeta, dentro de la de estado de Tsuba, de los `--settings` unidos que venían de un archivo.
pub const DIR: &str = "agentes/claude";

/// Cuánto duran las uniones que nadie volvió a usar: la llave que traía un `--settings` viejo no se queda para
/// siempre.
const VIGENCIA: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Guarda `json` en `dir` en un archivo 0600 nombrado por su contenido: el mismo contenido da el mismo archivo (y le
/// renueva la hora) y no se acumulan. `dir` tiene que ser absoluta (si no, quedaría dentro del proyecto) y, ya
/// creada, una carpeta de verdad (no un enlace), de esta persona y 0700; si no, Err y no se escribe nada. Se escribe
/// aparte y se mueve, para que una sesión que lo está leyendo no vea uno a medias; si algo falla, el aparte se borra.
/// Las uniones de más de `VIGENCIA` se borran. Nunca en la carpeta de Claude.
///
/// La sesión lee esta copia: si la persona cambia su archivo original a media sesión, Claude Code no lo ve hasta el
/// próximo `claude`.
pub fn guardar(dir: &Path, json: &str) -> io::Result<PathBuf> {
    if !dir.is_absolute() {
        return Err(io::Error::other(format!(
            "{}: la carpeta de estado no es absoluta",
            dir.display()
        )));
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let meta = fs::symlink_metadata(dir)?;
    // SAFETY: `getuid` no falla ni toca memoria.
    let yo = unsafe { libc::getuid() };
    if !meta.file_type().is_dir() || meta.uid() != yo || meta.permissions().mode() & 0o777 != 0o700
    {
        return Err(io::Error::other(format!(
            "{}: no es una carpeta 0700 de esta persona",
            dir.display()
        )));
    }
    let path = dir.join(format!("settings-{:016x}.json", fnv1a(json.as_bytes())));
    if fs::read(&path).is_ok_and(|b| b == json.as_bytes()) {
        let _ = fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_modified(SystemTime::now()));
        podar(dir, SystemTime::now());
        return Ok(path);
    }
    let tmp = dir.join(format!(".settings-{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let escrito = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| {
            f.write_all(json.as_bytes())?;
            f.sync_all()?;
            fs::rename(&tmp, &path)
        });
    if let Err(e) = escrito {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    podar(dir, SystemTime::now());
    Ok(path)
}

/// Borra de `dir` las uniones (`settings-*.json`) que no se tocan desde hace más de `VIGENCIA`.
fn podar(dir: &Path, ahora: SystemTime) {
    let Ok(entradas) = fs::read_dir(dir) else {
        return;
    };
    for e in entradas.flatten() {
        let nombre = e.file_name();
        let Some(nombre) = nombre.to_str() else {
            continue;
        };
        if !(nombre.starts_with("settings-") && nombre.ends_with(".json")) {
            continue;
        }
        let vieja = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| ahora.duration_since(t).is_ok_and(|d| d > VIGENCIA));
        if vieja {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// FNV-1a de 64 bits: estable entre versiones de Rust, para que el nombre no cambie.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// El `--settings` de la persona: JSON, o el archivo que nombra (y entonces `true`).
fn de_la_persona(
    x: &OsStr,
    leer: &dyn Fn(&Path) -> io::Result<String>,
) -> Result<(Map<String, Value>, bool), String> {
    let texto = x.to_string_lossy();
    let (valor, de_archivo) = match serde_json::from_str::<Value>(&texto) {
        Ok(v) => (v, false),
        Err(_) => {
            let archivo = Path::new(x);
            let leido = leer(archivo).map_err(|e| format!("{}: {e}", archivo.display()))?;
            let v =
                serde_json::from_str(&leido).map_err(|e| format!("{}: {e}", archivo.display()))?;
            (v, true)
        }
    };
    match valor {
        Value::Object(m) => Ok((m, de_archivo)),
        _ => Err(format!("{texto}: no es un objeto JSON")),
    }
}

/// La versión del instalador nativo: el nombre del archivo al que lleva el enlace (`…/versions/2.1.347`). Sin
/// enlace, o con otro nombre (Homebrew, npm), `None`.
pub fn version_nativa(real: &Path) -> Option<(u32, u32, u32)> {
    let destino = fs::canonicalize(real).ok()?;
    let nombre = destino.file_name()?.to_str()?;
    let mut partes = nombre.split('.').map(|p| p.parse::<u32>().ok());
    let v = (partes.next()??, partes.next()??, partes.next()??);
    partes.next().is_none().then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instalar::line_command;
    use std::fs;
    use std::os::unix::fs::symlink;

    /// Una carpeta temporal vacía, propia de la prueba.
    fn carpeta(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tsuba-agentes-claude-{}-{nombre}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Un ejecutable `path` con `texto` dentro.
    fn ejecutable(path: &Path, texto: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, texto).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Una carpeta de Tsuba: `tsuba-agentes` y el `claude` mínimo (con la marca).
    fn de_tsuba(dir: &Path) {
        ejecutable(&dir.join("tsuba-agentes"), "#!/bin/sh\n");
        ejecutable(&dir.join("claude"), &format!("\0bin\0{MARCA}\0"));
    }

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    fn nadie(p: &Path) -> io::Result<String> {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            p.display().to_string(),
        ))
    }

    /// El JSON del `--settings` que arma `argumentos` (el segundo argumento) y lo que sigue.
    fn partes(v: &[OsString]) -> (Value, Vec<String>) {
        assert_eq!(v[0], "--settings", "{v:?}");
        let s = v[1].to_str().unwrap();
        assert!(!s.contains('\n'), "{s}");
        (
            serde_json::from_str(s).unwrap(),
            v[2..]
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect(),
        )
    }

    /// Un `guardar` que no debe llamarse: lo que iba en línea sigue en línea.
    fn sin_guardar(json: &str) -> io::Result<PathBuf> {
        panic!("guardar con {json}")
    }

    #[test]
    fn it_adds_tsuba_s_line_and_keeps_the_rest() {
        let agentes = "/a b/tsuba-agentes";
        let v = argumentos(&os(&["-p", "hola"]), agentes, None, &nadie, &sin_guardar).unwrap();
        let (json, resto) = partes(&v);
        assert_eq!(
            json,
            serde_json::json!({"statusLine": {"type": "command", "command": "'/a b/tsuba-agentes' linea"}})
        );
        assert_eq!(resto, ["-p", "hola"]);

        // Con una original de los archivos: su `padding` sí, su comando no (`linea` la busca en cada llamada).
        let mut extra = Map::new();
        extra.insert("padding".into(), 1.into());
        let original = Original {
            command: "bash s.sh".into(),
            resto: extra,
        };
        let v = argumentos(&os(&["-c"]), agentes, Some(&original), &nadie, &sin_guardar).unwrap();
        let (json, resto) = partes(&v);
        assert_eq!(
            json,
            serde_json::json!({"statusLine": {
                "type": "command", "command": line_command(agentes, None), "padding": 1
            }})
        );
        assert_eq!(resto, ["-c"]);
        // Sin argumentos, igual.
        let v = argumentos(&[], agentes, None, &nadie, &sin_guardar).unwrap();
        assert_eq!(partes(&v).1, Vec::<String>::new());
    }

    #[test]
    fn the_person_settings_are_joined_once() {
        let agentes = "/t/tsuba-agentes";
        let leer = |p: &Path| -> io::Result<String> {
            match p.to_str() {
                Some("/tmp/x.json") => Ok(
                    r#"{"model":"opus","statusLine":{"type":"command","command":"echo yo","padding":2}}"#
                        .into(),
                ),
                Some("/tmp/roto.json") => Ok("no es json".into()),
                _ => nadie(p),
            }
        };
        let guardado = std::cell::RefCell::new(Vec::new());
        let guardar = |json: &str| -> io::Result<PathBuf> {
            guardado.borrow_mut().push(json.to_owned());
            Ok(PathBuf::from("/estado/settings-1.json"))
        };
        // Dos: el último (en línea) cambia en su lugar, el de antes se queda donde estaba, y nada más se mueve.
        let args = os(&[
            "--settings",
            "/tmp/x.json",
            "--settings={\"hooks\":{\"Stop\":[]}}",
            "-c",
        ]);
        let v = argumentos(&args, agentes, None, &leer, &sin_guardar).unwrap();
        assert_eq!(v.len(), 4, "{v:?}");
        assert_eq!(v[..2], args[..2]);
        assert_eq!(v[3], "-c");
        let json: Value =
            serde_json::from_str(v[2].to_str().unwrap().strip_prefix("--settings=").unwrap())
                .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "hooks": {"Stop": []},
                "statusLine": {"type": "command", "command": line_command(agentes, None)}
            })
        );

        // Un archivo con su línea: la de Tsuba encima, con la suya de original y sus demás claves, en un archivo
        // (no en los argumentos) y en el mismo lugar: `--add-dir` sigue leyendo solo `a`.
        let args = os(&["--add-dir", "a", "--settings", "/tmp/x.json", "hola"]);
        let v = argumentos(&args, agentes, None, &leer, &guardar).unwrap();
        assert_eq!(
            v,
            os(&[
                "--add-dir",
                "a",
                "--settings",
                "/estado/settings-1.json",
                "hola"
            ])
        );
        let json: Value = serde_json::from_str(&guardado.borrow()[0]).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "model": "opus",
                "statusLine": {"type": "command", "command": line_command(agentes, Some("echo yo")), "padding": 2}
            })
        );
        // Pegado también.
        let v = argumentos(
            &os(&["-p", "--settings=/tmp/x.json"]),
            agentes,
            None,
            &leer,
            &guardar,
        )
        .unwrap();
        assert_eq!(v, os(&["-p", "--settings=/estado/settings-1.json"]));

        // Lo de después de `--` es de la persona, no una opción.
        let v = argumentos(
            &os(&["-p", "--", "--settings"]),
            agentes,
            None,
            &leer,
            &sin_guardar,
        )
        .unwrap();
        assert_eq!(partes(&v).1, ["-p", "--", "--settings"]);

        // Lo que no se lee o no es JSON: el porqué, con el archivo. Y si no se puede guardar.
        let e = argumentos(
            &os(&["--settings", "/tmp/no.json"]),
            agentes,
            None,
            &leer,
            &guardar,
        )
        .unwrap_err();
        assert!(e.contains("/tmp/no.json"), "{e}");
        let e = argumentos(
            &os(&["--settings=/tmp/roto.json"]),
            agentes,
            None,
            &leer,
            &guardar,
        )
        .unwrap_err();
        assert!(e.contains("/tmp/roto.json"), "{e}");
        let e =
            argumentos(&os(&["--settings", "[1]"]), agentes, None, &leer, &guardar).unwrap_err();
        assert!(e.contains("[1]"), "{e}");
        assert!(argumentos(&os(&["-c", "--settings"]), agentes, None, &leer, &guardar).is_err());
        assert!(
            argumentos(
                &os(&["-c", "--settings", "--"]),
                agentes,
                None,
                &leer,
                &guardar
            )
            .is_err()
        );
        let falla = |_: &str| -> io::Result<PathBuf> { Err(io::Error::other("lleno")) };
        let e = argumentos(
            &os(&["--settings", "/tmp/x.json"]),
            agentes,
            None,
            &leer,
            &falla,
        )
        .unwrap_err();
        assert!(e.contains("lleno"), "{e}");
    }

    /// Los subcomandos de Claude Code 2.1.347 que se rompen con un `--settings` delante (ver `AGUANTAN`).
    const PASAN_TAL_CUAL: &[&str] = &[
        "attach",
        "bridge",
        "daemon",
        "kill",
        "logs",
        "rc",
        "remote",
        "remote-control",
        "respawn",
        "rm",
        "stop",
        "sync",
    ];

    #[test]
    fn subcommands_that_break_pass_as_they_are() {
        // Los que se rompen, uno nuevo que nadie conoce y una palabra suelta, tal cual.
        for sub in PASAN_TAL_CUAL.iter().chain(&["subcomando-nuevo2", "hola"]) {
            assert!(!AGUANTAN.contains(sub), "{sub}");
            let args = os(&[sub, "x", "--settings", "{}"]);
            assert_eq!(
                argumentos(&args, "/t/tsuba-agentes", None, &nadie, &sin_guardar).unwrap(),
                args
            );
        }
        // Los que aguantan y lo que no es una palabra llevan la línea: solo cuenta el primero.
        for args in [
            &["mcp", "list"][..],
            &["-p", "stop"][..],
            &["update"][..],
            &["arregla el bug"][..],
            &["Hola"][..],
        ] {
            let v = argumentos(&os(args), "/t/tsuba-agentes", None, &nadie, &sin_guardar).unwrap();
            assert_eq!(partes(&v).1, args);
        }
    }

    #[test]
    fn the_joined_settings_file_is_private() {
        let raiz = carpeta("guardar");
        let dir = raiz.join("estado/agentes/claude");
        let json = r#"{"env":{"ANTHROPIC_API_KEY":"sk-secreto"}}"#;
        let path = guardar(&dir, json).unwrap();
        assert!(path.starts_with(&dir), "{path:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), json);
        let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(modo(&path), 0o600);
        assert_eq!(modo(&dir), 0o700);
        // El mismo contenido, el mismo archivo; otro, otro. Sin restos.
        assert_eq!(guardar(&dir, json).unwrap(), path);
        let otro = guardar(&dir, "{}").unwrap();
        assert_ne!(otro, path);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        // Una carpeta abierta a otros, un enlace o una ruta relativa: Err, y no se escribe nada.
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(guardar(&dir, "{\"a\":1}").is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        let enlace = raiz.join("enlace");
        symlink(&dir, &enlace).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(guardar(&enlace, "{\"a\":1}").is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        assert!(guardar(Path::new("estado/agentes/claude"), json).is_err());
        assert!(!Path::new("estado").exists());
        let _ = fs::remove_dir_all(&raiz);
    }

    #[test]
    fn old_joined_settings_are_removed() {
        let raiz = carpeta("podar");
        let dir = raiz.join("agentes/claude");
        let usada = guardar(&dir, "{}").unwrap();
        let hace = |dias: u64| SystemTime::now() - Duration::from_secs(dias * 24 * 60 * 60);
        let viejo = |nombre: &str, dias: u64| {
            let p = dir.join(nombre);
            fs::write(&p, "{}").unwrap();
            fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(hace(dias))
                .unwrap();
            p
        };
        let vieja = viejo("settings-00000000000000aa.json", 8);
        let reciente = viejo("settings-00000000000000bb.json", 6);
        let ajeno = viejo("otro.json", 30);
        // La que se vuelve a usar renueva su hora y se queda.
        fs::File::options()
            .write(true)
            .open(&usada)
            .unwrap()
            .set_modified(hace(9))
            .unwrap();
        assert_eq!(guardar(&dir, "{}").unwrap(), usada);
        assert!(!vieja.exists());
        assert!(reciente.exists() && ajeno.exists() && usada.exists());
        let _ = fs::remove_dir_all(&raiz);
    }

    #[test]
    fn the_setting_sources_are_the_last_ones() {
        assert_eq!(fuentes(&os(&["-p", "hola"])), None);
        assert_eq!(
            fuentes(&os(&[
                "--setting-sources",
                "user",
                "--setting-sources=project,local",
                "-c"
            ])),
            Some("project,local".into())
        );
        assert_eq!(
            fuentes(&os(&["-c", "--setting-sources", "user"])),
            Some("user".into())
        );
        assert_eq!(fuentes(&os(&["--", "--setting-sources", "user"])), None);
        assert_eq!(fuentes(&os(&["--setting-sources"])), None);
    }

    #[test]
    fn two_tsubas_never_loop() {
        let raiz = carpeta("dos");
        let app = raiz.join("Tsuba.app/Contents/MacOS");
        let dev = raiz.join("tsuba/target/release");
        let bin = raiz.join("bin");
        de_tsuba(&app);
        de_tsuba(&dev);
        ejecutable(&bin.join("claude"), "#!/bin/sh\nexit 0\n");
        let path = std::env::join_paths([&app, &dev, &bin]).unwrap();
        assert_eq!(real(&path), Some(bin.join("claude")));

        // Un enlace al mínimo desde otra carpeta, una carpeta relativa, una vacía y un `claude` que no se puede
        // correr también se saltan.
        let otra = raiz.join("otra");
        fs::create_dir_all(&otra).unwrap();
        symlink(app.join("claude"), otra.join("claude")).unwrap();
        let rota = raiz.join("rota");
        fs::create_dir_all(&rota).unwrap();
        fs::write(rota.join("claude"), "x").unwrap();
        let path = std::env::join_paths([
            otra.as_path(),
            Path::new(""),
            Path::new("bin"),
            &rota,
            &dev,
            &bin,
        ])
        .unwrap();
        assert_eq!(real(&path), Some(bin.join("claude")));
        // Solo Tsubas: ninguno.
        let path = std::env::join_paths([&app, &dev]).unwrap();
        assert_eq!(real(&path), None);
        let _ = fs::remove_dir_all(&raiz);
    }

    #[test]
    fn an_old_copy_beside_the_real_claude_is_not_tsuba() {
        // La copia de `tsuba-agentes` que pedía el README vive en `~/.local/bin`, junto al `claude` del instalador
        // nativo: esa carpeta no es de Tsuba, su `claude` es el de verdad.
        let raiz = carpeta("copia");
        let local = raiz.join("home/.local/bin");
        ejecutable(&local.join("tsuba-agentes"), "#!/bin/sh\n");
        let version = raiz.join("home/.local/share/claude/versions/2.1.347");
        ejecutable(&version, "#!/bin/sh\nexit 0\n");
        symlink(&version, local.join("claude")).unwrap();
        assert!(!es_minimo(&local.join("claude")));
        assert_eq!(real(local.as_os_str()), Some(local.join("claude")));
        let _ = fs::remove_dir_all(&raiz);
    }

    #[test]
    fn the_mark_is_looked_for_only_in_small_files() {
        let raiz = carpeta("grande");
        let grande = raiz.join("claude");
        let mut bytes = vec![0u8; (MAX_MINIMO + 1) as usize];
        bytes[..MARCA.len()].copy_from_slice(MARCA.as_bytes());
        fs::write(&grande, bytes).unwrap();
        fs::set_permissions(&grande, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!es_minimo(&grande));
        let chico = raiz.join("chico");
        ejecutable(&chico, &format!("abc{MARCA}"));
        assert!(es_minimo(&chico));
        assert!(!es_minimo(&raiz.join("no-existe")));
        let _ = fs::remove_dir_all(&raiz);
    }

    #[test]
    fn the_native_version_is_read_from_its_link() {
        let raiz = carpeta("version");
        let version = raiz.join("versions/2.1.279");
        ejecutable(&version, "#!/bin/sh\n");
        let enlace = raiz.join("bin/claude");
        fs::create_dir_all(enlace.parent().unwrap()).unwrap();
        symlink(&version, &enlace).unwrap();
        assert_eq!(version_nativa(&enlace), Some((2, 1, 279)));
        let suelto = raiz.join("suelto/claude");
        ejecutable(&suelto, "#!/bin/sh\n");
        assert_eq!(version_nativa(&suelto), None);
        let rara = raiz.join("versions/2.1.x");
        ejecutable(&rara, "#!/bin/sh\n");
        let enlace = raiz.join("bin/raro");
        symlink(&rara, &enlace).unwrap();
        assert_eq!(version_nativa(&enlace), None);
        let _ = fs::remove_dir_all(&raiz);
    }
}
