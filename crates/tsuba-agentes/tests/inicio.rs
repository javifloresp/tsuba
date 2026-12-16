//! `tsuba-agentes inicio`: el binario de verdad como el hook `SessionStart` del plugin. Sale siempre con 0, imprime el
//! `additionalContext` y deja la marca de la sesión en la carpeta de estado. También: ningún hook del plugin escribe
//! en la carpeta de Claude. Todo en carpetas temporales.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

/// Una carpeta propia y vacía: `state/` es el `TSUBA_STATE_DIR` del panel, `claude/` el `CLAUDE_CONFIG_DIR`.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tsuba-inicio-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("state")).unwrap();
    fs::create_dir_all(dir.join("claude")).unwrap();
    dir
}

/// `tsuba-agentes <args>` en el panel `4127-3` de la carpeta `dir`, con `stdin` y `LANG`.
fn run(dir: &Path, args: &[&str], lang: &str, stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"))
        .args(args)
        .env("TSUBA_STATE_DIR", dir.join("state"))
        .env("CLAUDE_CONFIG_DIR", dir.join("claude"))
        .env("HOME", dir.join("no-home"))
        .env("XDG_STATE_HOME", dir.join("xdg"))
        .env("TSUBA_PANE", "4127-3")
        .env("TSUBA_AVISOS_ESPERAR", "5")
        .env("LANG", lang)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let _ = input.write_all(stdin.as_bytes());
    drop(input);
    child.wait_with_output().unwrap()
}

/// El `additionalContext` de la salida, que es una sola línea de JSON.
fn contexto(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let stdout = String::from_utf8(out.stdout.clone()).unwrap();
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let json: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(json["hookSpecificOutput"]["hookEventName"], "SessionStart");
    json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
        .to_owned()
}

const INICIO: &str = r#"{"session_id":"s-1","transcript_path":"/r/s-1.jsonl","cwd":"/Users/ana/kiosko-api",
    "hook_event_name":"SessionStart","source":"startup"}"#;

fn marcas(dir: &Path) -> Vec<String> {
    match fs::read_dir(dir.join("state/agentes/inicios")) {
        Ok(d) => d
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    }
}

#[test]
fn inicio_marks_the_session() {
    let dir = scratch("marca");
    let es = contexto(&run(&dir, &["inicio", "--plugin"], "es_MX.UTF-8", INICIO));
    assert!(es.contains("Tsuba") && es.contains("tsuba:avance"), "{es}");
    assert!(es.contains("Novedades"), "{es}");
    assert_eq!(marcas(&dir), ["s-1"]);
    // En inglés, con la misma sesión: la marca sigue siendo una.
    let en = contexto(&run(&dir, &["inicio", "--plugin"], "en_US.UTF-8", INICIO));
    assert!(
        en.contains("tsuba:taisho") && en.contains("What's new"),
        "{en}"
    );
    // Las novedades, en el idioma del sistema: las de NEWS.md en inglés y las de NOVEDADES.md en español.
    let primera = |archivo: &str| {
        let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../paneles/tsuba")
            .join(archivo);
        let texto = fs::read_to_string(ruta).unwrap();
        let seccion = texto
            .split(&format!("## {}\n", env!("CARGO_PKG_VERSION")))
            .nth(1)
            .unwrap()
            .to_owned();
        let renglon = seccion.lines().find(|l| !l.trim().is_empty()).unwrap();
        renglon.trim_start_matches(['-', ' ']).to_owned()
    };
    assert!(en.contains(&primera("NEWS.md")), "{en}");
    assert!(!en.contains(&primera("NOVEDADES.md")), "{en}");
    assert!(es.contains(&primera("NOVEDADES.md")), "{es}");
    assert!(!es.contains(&primera("NEWS.md")), "{es}");
    assert_eq!(marcas(&dir), ["s-1"]);
    // Un session_id que no sirve de nombre, o un stdin roto: no marca nada y aún imprime.
    for stdin in [
        r#"{"session_id":"a/b"}"#,
        r#"{"session_id":"../x"}"#,
        "{roto",
        "",
    ] {
        contexto(&run(&dir, &["inicio", "--plugin"], "es", stdin));
    }
    assert_eq!(marcas(&dir), ["s-1"]);
    // Sin `--plugin`, lo mismo.
    contexto(&run(&dir, &["inicio"], "es", r#"{"session_id":"s-2"}"#));
    let mut hay = marcas(&dir);
    hay.sort();
    assert_eq!(hay, ["s-1", "s-2"]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn inicio_never_fails_toward_claude() {
    let dir = scratch("falla");
    // La carpeta de estado es un archivo: no puede marcar, y aun así imprime y sale con 0.
    fs::remove_dir_all(dir.join("state")).unwrap();
    fs::write(dir.join("state"), "").unwrap();
    contexto(&run(&dir, &["inicio", "--plugin"], "es", INICIO));
    let _ = fs::remove_dir_all(&dir);
}

/// Lo que dejaba un `tsuba-agentes instalar` de antes: la línea envuelta, los tres hooks y los cuatro de por dentro.
/// `{bin}` es la ruta de ese `tsuba-agentes`.
const ANTES: &str = r#"{
  "statusLine": {"type": "command", "command": "{bin} linea -- 'printf hola'"},
  "hooks": {
    "PermissionRequest": [
      {"hooks": [{"type": "command", "command": "{bin} pide", "timeout": 600}]}
    ],
    "PreToolUse": [
      {"matcher": "AskUserQuestion|ExitPlanMode",
       "hooks": [{"type": "command", "command": "{bin} pregunta", "timeout": 600}]},
      {"hooks": [{"type": "command", "async": true, "timeout": 10,
        "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec {bin} dentro; else cat >/dev/null; fi"}]}
    ],
    "PostToolUse": [
      {"matcher": "AskUserQuestion|ExitPlanMode",
       "hooks": [{"type": "command", "command": "{bin} contestada", "timeout": 600}]},
      {"hooks": [{"type": "command", "async": true, "timeout": 10,
        "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec {bin} dentro; else cat >/dev/null; fi"}]}
    ],
    "SubagentStart": [
      {"hooks": [{"type": "command", "async": true, "timeout": 10,
        "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec {bin} dentro; else cat >/dev/null; fi"}]}
    ],
    "SubagentStop": [
      {"hooks": [{"type": "command", "async": true, "timeout": 10,
        "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec {bin} dentro; else cat >/dev/null; fi"}]}
    ]
  }
}
"#;

/// Cada archivo bajo `dir`, con sus bytes.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(d) = pending.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                all.insert(path.clone(), Vec::new());
                pending.push(path);
            } else {
                all.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    all
}

#[test]
fn the_claude_folder_is_untouched() {
    let bash = r#"{"session_id":"s-1","hook_event_name":"PermissionRequest","tool_name":"Bash",
        "tool_input":{"command":"npm test"},"permission_suggestions":[]}"#;
    let pre = r#"{"session_id":"s-1","hook_event_name":"PreToolUse","tool_name":"Bash","tool_use_id":"u1",
        "tool_input":{"command":"cargo test"}}"#;
    let post = r#"{"session_id":"s-1","hook_event_name":"PostToolUse","tool_name":"AskUserQuestion",
        "tool_input":{},"tool_response":{}}"#;
    for (name, settings) in [
        ("con-antes", Some(ANTES)),
        ("sin-antes", Some("{}\n")),
        ("sin-nada", None),
    ] {
        let dir = scratch(name);
        let claude = dir.join("claude");
        // El `tsuba-agentes` de antes, de mentiras, que sí corre: con él, los del plugin ceden.
        let bin = dir.join("bin/tsuba-agentes");
        fs::create_dir_all(bin.parent().unwrap()).unwrap();
        fs::write(&bin, "#!/bin/sh\ncat >/dev/null\n").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        if let Some(settings) = settings {
            let settings = settings.replace("{bin}", bin.to_str().unwrap());
            fs::write(claude.join("settings.json"), settings).unwrap();
        }
        fs::write(
            claude.join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"acc-1","displayName":"Ana"},"projects":{}}"#,
        )
        .unwrap();
        fs::create_dir_all(claude.join("projects/-r")).unwrap();
        fs::write(claude.join("projects/-r/s-1.jsonl"), "{}\n").unwrap();
        let antes = snapshot(&claude);
        for (sub, stdin) in [
            ("pide", bash),
            ("pregunta", pre),
            ("contestada", post),
            ("dentro", pre),
            ("inicio", INICIO),
        ] {
            let out = run(&dir, &[sub, "--plugin"], "es", stdin);
            assert_eq!(out.status.code(), Some(0), "{name} {sub}: {out:?}");
        }
        assert_eq!(snapshot(&claude), antes, "{name}");
        let _ = fs::remove_dir_all(&dir);
    }
}
