//! `tsuba-agentes pide`: el binario de verdad como hook de permisos. Sale siempre con 0 y solo imprime una decisión;
//! fuera de Tsuba, o sin Tsuba que conteste, no imprime nada y no espera. El socket va en una carpeta temporal.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const BASH: &str = r#"{"session_id":"s1","hook_event_name":"PermissionRequest","tool_name":"Bash",
    "tool_input":{"command":"npm test"},"permission_suggestions":[]}"#;

/// Una carpeta propia y corta (la ruta de un socket no pasa de 104 bytes en la Mac): el `XDG_STATE_HOME`.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(format!("/tmp/tsa-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn pide(state: &Path, pane: Option<&str>, stdin: &str) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
    cmd.arg("pide")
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
    let _ = input.write_all(stdin.as_bytes());
    drop(input);
    child.wait_with_output().unwrap()
}

fn passes(out: &Output) {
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

#[test]
fn outside_tsuba_or_without_it_the_hook_passes_at_once() {
    let state = scratch("pide-pasa");
    let t = Instant::now();
    // Fuera de Tsuba.
    passes(&pide(&state, None, BASH));
    // Dentro, sin el plugin escuchando.
    passes(&pide(&state, Some("4127-3"), BASH));
    // Un stdin que no se entiende.
    passes(&pide(&state, Some("4127-3"), "{roto"));
    passes(&pide(&state, Some("4127-3"), ""));
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    let _ = fs::remove_dir_all(&state);
}

#[test]
fn an_answer_is_printed_as_the_decision() {
    let state = scratch("pide-contesta");
    let sock = state.join("tsuba/agentes/pide.sock");
    fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&sock).unwrap();
    // Un plugin de mentiras: lee la pregunta y contesta «no».
    let plugin = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut question = String::new();
        BufReader::new(&stream).read_line(&mut question).unwrap();
        (&stream).write_all(b"\"no\"\n").unwrap();
        question
    });
    let out = pide(&state, Some("4127-3"), BASH);
    let question: serde_json::Value = serde_json::from_str(&plugin.join().unwrap()).unwrap();
    assert_eq!(question["pane"], "4127-3");
    assert_eq!(question["summary"], "Bash: npm test");
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let decision: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(
        decision["hookSpecificOutput"]["hookEventName"],
        "PermissionRequest"
    );
    assert_eq!(
        decision["hookSpecificOutput"]["decision"]["behavior"],
        "deny"
    );
    let _ = fs::remove_dir_all(&state);
}
