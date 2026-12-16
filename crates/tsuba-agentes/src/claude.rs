//! `tsuba-agentes claude`: lo que hace el `claude` mínimo de los paneles (`src/bin/claude.rs`). Busca el `claude` de
//! verdad en el `PATH` saltándose los de Tsuba, le pone a la sesión la línea de estado de Tsuba con un solo
//! `--settings` (unido al de la persona si trae uno) y se reemplaza por él.

use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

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

/// Los subcomandos de Claude Code que solo se reconocen como primer argumento: con un `--settings` delante dejan de
/// ser subcomandos y su texto se vuelve el mensaje de una sesión nueva (`attach`, `logs`, `respawn`, `rm`, `stop`,
/// `kill`, `daemon` y los nombres de `remote-control` que no son él), o Claude Code se niega a arrancar
/// (`remote-control`, `rc`). Pasan tal cual, sin la línea de Tsuba. Probado el 16-dic con Claude Code 2.1.347, una
/// carpeta de Claude temporal y `claude [--settings '{}'] <sub> --help` para cada subcomando de `claude --help` y
/// los escondidos que se encontraron; los demás (`mcp`, `plugin`, `update`, `doctor`, `install`, `auth`…) dan lo
/// mismo con y sin `--settings`.
pub const PASAN_TAL_CUAL: &[&str] = &[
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

fn ejecutable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Los argumentos para el `claude` real.
///
/// Si el primero está en `PASAN_TAL_CUAL`, `args` tal cual. Si no, los `--settings X` y `--settings=X` de `args`
/// (antes de un `--`) se quitan y entra uno solo al principio, JSON en una línea: el del último X (JSON, o si no lo
/// es, el archivo X leído con `leer`, como hace Claude Code) con su `statusLine` cambiada por la de Tsuba,
/// `line_command(agentes, su command)` con sus demás claves. Sin `statusLine` suya, la de Tsuba es
/// `line_command(agentes, None)` (`linea` busca la original en cada llamada) con el `resto` de `original` (su
/// `padding`…). Un X que no se lee, no es JSON o no es un objeto, o un `--settings` sin X: Err con el porqué.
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
) -> Result<Vec<OsString>, String> {
    if args
        .first()
        .and_then(|a| a.to_str())
        .is_some_and(|a| PASAN_TAL_CUAL.contains(&a))
    {
        return Ok(args.to_vec());
    }
    let mut suyo: Option<OsString> = None;
    let mut resto = Vec::with_capacity(args.len());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            resto.push(a.clone());
            resto.extend(it.by_ref().cloned());
            break;
        }
        if a == "--settings" {
            let x = it.next().ok_or("--settings sin valor")?;
            suyo = Some(x.clone());
        } else if let Some(x) = a.to_str().and_then(|a| a.strip_prefix("--settings=")) {
            suyo = Some(x.into());
        } else {
            resto.push(a.clone());
        }
    }
    let mut settings = match &suyo {
        Some(x) => de_la_persona(x, leer)?,
        None => Map::new(),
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
    let mut v = vec![OsString::from("--settings"), OsString::from(json)];
    v.extend(resto);
    Ok(v)
}

/// El `--settings` de la persona: JSON, o el archivo que nombra.
fn de_la_persona(
    x: &OsStr,
    leer: &dyn Fn(&Path) -> io::Result<String>,
) -> Result<Map<String, Value>, String> {
    let texto = x.to_string_lossy();
    let valor = match serde_json::from_str::<Value>(&texto) {
        Ok(v) => v,
        Err(_) => {
            let archivo = Path::new(x);
            let leido = leer(archivo).map_err(|e| format!("{}: {e}", archivo.display()))?;
            serde_json::from_str(&leido).map_err(|e| format!("{}: {e}", archivo.display()))?
        }
    };
    match valor {
        Value::Object(m) => Ok(m),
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

    #[test]
    fn it_adds_tsuba_s_line_and_keeps_the_rest() {
        let agentes = "/a b/tsuba-agentes";
        let v = argumentos(&os(&["-p", "hola"]), agentes, None, &nadie).unwrap();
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
        let v = argumentos(&os(&["-c"]), agentes, Some(&original), &nadie).unwrap();
        let (json, resto) = partes(&v);
        assert_eq!(
            json,
            serde_json::json!({"statusLine": {
                "type": "command", "command": line_command(agentes, None), "padding": 1
            }})
        );
        assert_eq!(resto, ["-c"]);
        // Sin argumentos, igual.
        let v = argumentos(&[], agentes, None, &nadie).unwrap();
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
        // Dos: gana el último (el JSON), con sus hooks, y queda uno solo.
        let args = os(&[
            "--settings",
            "/tmp/x.json",
            "--settings={\"hooks\":{\"Stop\":[]}}",
            "-c",
        ]);
        let v = argumentos(&args, agentes, None, &leer).unwrap();
        let (json, resto) = partes(&v);
        assert_eq!(
            json,
            serde_json::json!({
                "hooks": {"Stop": []},
                "statusLine": {"type": "command", "command": line_command(agentes, None)}
            })
        );
        assert_eq!(resto, ["-c"]);

        // Un archivo con su línea: la de Tsuba encima, con la suya de original y sus demás claves.
        let v = argumentos(
            &os(&["-p", "--settings", "/tmp/x.json", "hola"]),
            agentes,
            None,
            &leer,
        )
        .unwrap();
        let (json, resto) = partes(&v);
        assert_eq!(
            json,
            serde_json::json!({
                "model": "opus",
                "statusLine": {"type": "command", "command": line_command(agentes, Some("echo yo")), "padding": 2}
            })
        );
        assert_eq!(resto, ["-p", "hola"]);

        // Lo de después de `--` es de la persona, no una opción.
        let v = argumentos(&os(&["-p", "--", "--settings"]), agentes, None, &leer).unwrap();
        assert_eq!(partes(&v).1, ["-p", "--", "--settings"]);

        // Lo que no se lee o no es JSON: el porqué, con el archivo.
        let e = argumentos(&os(&["--settings", "/tmp/no.json"]), agentes, None, &leer).unwrap_err();
        assert!(e.contains("/tmp/no.json"), "{e}");
        let e = argumentos(&os(&["--settings=/tmp/roto.json"]), agentes, None, &leer).unwrap_err();
        assert!(e.contains("/tmp/roto.json"), "{e}");
        let e = argumentos(&os(&["--settings", "[1]"]), agentes, None, &leer).unwrap_err();
        assert!(e.contains("[1]"), "{e}");
        assert!(argumentos(&os(&["-c", "--settings"]), agentes, None, &leer).is_err());
    }

    #[test]
    fn subcommands_that_break_pass_as_they_are() {
        for sub in PASAN_TAL_CUAL {
            let args = os(&[sub, "x", "--settings", "{}"]);
            assert_eq!(
                argumentos(&args, "/t/tsuba-agentes", None, &nadie).unwrap(),
                args
            );
        }
        // Los demás llevan la línea: solo cuenta el primero.
        for args in [&["mcp", "list"][..], &["-p", "stop"][..], &["update"][..]] {
            let v = argumentos(&os(args), "/t/tsuba-agentes", None, &nadie).unwrap();
            assert_eq!(partes(&v).1, args);
        }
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
