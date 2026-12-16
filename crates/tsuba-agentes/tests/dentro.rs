//! `tsuba-agentes dentro`: el binario de verdad como hook de lo que hacen los agentes por dentro. Sale siempre con 0 y
//! no imprime nada; dentro de un panel guarda la sesión y fuera no. La carpeta de estado es temporal.

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const BASH: &str = r#"{"session_id":"s-1","hook_event_name":"PreToolUse","tool_name":"Bash",
    "tool_use_id":"u1","tool_input":{"command":"cargo test"}}"#;

/// Lo más que lee el hook del stdin (`dentro::MAX_STDIN`).
const MAX_STDIN: usize = 16 << 20;

/// Una carpeta propia, el `XDG_STATE_HOME`, que se borra al terminar aunque la prueba falle.
struct Carpeta(PathBuf);

impl Drop for Carpeta {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Carpeta {
    let dir = PathBuf::from(format!("/tmp/tsd-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    Carpeta(dir)
}

/// Corre el hook con `stdin`; también dice si el stdin se pudo escribir entero (sin un tubo roto).
fn dentro(state: &Path, pane: Option<&str>, stdin: &[u8]) -> (Output, io::Result<()>) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
    cmd.arg("dentro")
        .env("XDG_STATE_HOME", state)
        .env("HOME", state.join("no-home"))
        .env_remove("TSUBA_PANE")
        .env_remove("TSUBA_STATE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(pane) = pane {
        cmd.env("TSUBA_PANE", pane);
    }
    let mut child = cmd.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let escrito = input.write_all(stdin);
    drop(input);
    (child.wait_with_output().unwrap(), escrito)
}

fn callado(out: &Output) {
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// El archivo de la sesión `s-1`.
fn guardado(state: &Path) -> PathBuf {
    state.join("tsuba/agentes/dentro/s-1.json")
}

#[test]
fn outside_tsuba_the_hook_writes_nothing_and_exits_0() {
    let state = scratch("fuera");
    let (out, escrito) = dentro(&state.0, None, BASH.as_bytes());
    callado(&out);
    escrito.unwrap();
    assert!(!state.0.join("tsuba").exists());
}

#[test]
fn inside_tsuba_it_writes_and_prints_nothing() {
    let state = scratch("escribe");
    let (out, escrito) = dentro(&state.0, Some("4127-3"), BASH.as_bytes());
    callado(&out);
    escrito.unwrap();
    let sesion: serde_json::Value =
        serde_json::from_slice(&fs::read(guardado(&state.0)).unwrap()).unwrap();
    assert_eq!(sesion["session"], "s-1");
    assert_eq!(sesion["pane"], "4127-3");
    assert_eq!(sesion["hace"]["arg"], "cargo test");
}

#[test]
fn a_stdin_over_the_cap_is_drained_and_dropped() {
    let state = scratch("enorme");
    // Un evento que se entendería, de 16 MiB y 10 bytes.
    let cabeza = r#"{"session_id":"s-1","hook_event_name":"PreToolUse","tool_name":"Write","tool_use_id":"u1","tool_input":{"file_path":"/a","content":""#;
    let cola = r#""}}"#;
    let relleno = MAX_STDIN + 10 - cabeza.len() - cola.len();
    let stdin = format!("{cabeza}{}{cola}", "x".repeat(relleno));
    assert_eq!(stdin.len(), MAX_STDIN + 10);
    let (out, escrito) = dentro(&state.0, Some("4127-3"), stdin.as_bytes());
    callado(&out);
    // Lo leyó entero: Claude Code no ve un tubo roto.
    escrito.unwrap();
    assert!(!guardado(&state.0).exists());
}

#[test]
fn a_broken_stdin_exits_0() {
    let state = scratch("roto");
    for stdin in [&b"{roto"[..], b"", b"\xff\xfe"] {
        let (out, _) = dentro(&state.0, Some("4127-3"), stdin);
        callado(&out);
    }
    assert!(!guardado(&state.0).exists());
}

/// El hook de por dentro que dejaba un `tsuba-agentes instalar` de antes, con su guarda, en uno de sus eventos; `{bin}`
/// es su ruta.
const ANTES: &str = r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command",
    "command":"if [ -n \"${TSUBA_PANE-}\" ]; then exec {bin} dentro; else cat >/dev/null; fi",
    "async":true,"timeout":10}]}]}}"#;

/// `dentro --plugin` en el panel `4127-3`, con `settings` como el `settings.json` de la carpeta de Claude de la prueba.
fn con_plugin(state: &Path, settings: Option<&str>) -> Output {
    let claude = state.join("claude");
    fs::create_dir_all(&claude).unwrap();
    let _ = fs::remove_file(claude.join("settings.json"));
    if let Some(settings) = settings {
        fs::write(claude.join("settings.json"), settings).unwrap();
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"))
        .args(["dentro", "--plugin"])
        .env("XDG_STATE_HOME", state)
        .env("HOME", state.join("no-home"))
        .env("CLAUDE_CONFIG_DIR", &claude)
        .env("TSUBA_PANE", "4127-3")
        .env_remove("TSUBA_STATE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(BASH.as_bytes()).unwrap();
    drop(input);
    child.wait_with_output().unwrap()
}

#[test]
fn the_plugin_steps_aside_while_the_old_hook_is_there() {
    let state = scratch("cede");
    // Un `tsuba-agentes` de antes de mentiras: con modo 0755 corre; con 0644, o sin el archivo, no.
    let bin = state.0.join("bin/tsuba-agentes");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, "#!/bin/sh\ncat >/dev/null\n").unwrap();
    let modo = |m| fs::set_permissions(&bin, fs::Permissions::from_mode(m)).unwrap();
    let antes = ANTES.replace("{bin}", bin.to_str().unwrap());
    // Con el de antes, el del plugin no guarda nada: lo guarda el viejo.
    modo(0o755);
    callado(&con_plugin(&state.0, Some(&antes)));
    assert!(!guardado(&state.0).exists());
    // Con el de antes que ya no corre, el del plugin guarda.
    modo(0o644);
    callado(&con_plugin(&state.0, Some(&antes)));
    assert!(guardado(&state.0).exists());
    fs::remove_file(guardado(&state.0)).unwrap();
    fs::remove_file(&bin).unwrap();
    callado(&con_plugin(&state.0, Some(&antes)));
    assert!(guardado(&state.0).exists());
    // Sin el de antes, o sin `settings.json`, guarda como hoy.
    for settings in [Some("{}"), Some("{roto"), None] {
        let _ = fs::remove_file(guardado(&state.0));
        callado(&con_plugin(&state.0, settings));
        assert!(guardado(&state.0).exists(), "{settings:?}");
    }
}
