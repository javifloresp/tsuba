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

/// Lo que dejaba un `tsuba-agentes instalar` de antes en el `settings.json` global: los hooks de permisos, de las
/// preguntas y de las respuestas, con la ruta de otro `tsuba-agentes` (`{bin}`).
const ANTES: &str = r#"{
  "hooks": {
    "PermissionRequest": [
      {"hooks": [{"type": "command", "command": "{bin} pide", "timeout": 600}]}
    ],
    "PreToolUse": [
      {"matcher": "AskUserQuestion|ExitPlanMode",
       "hooks": [{"type": "command", "command": "{bin} pregunta", "timeout": 600}]}
    ],
    "PostToolUse": [
      {"matcher": "AskUserQuestion|ExitPlanMode",
       "hooks": [{"type": "command", "command": "{bin} contestada", "timeout": 600}]}
    ]
  }
}
"#;

const PREGUNTA: &str = r#"{"session_id":"s1","hook_event_name":"PreToolUse","tool_name":"AskUserQuestion",
    "tool_input":{"questions":[{"question":"¿El corte lleva las propinas?","header":"Corte","multiSelect":false,
    "options":[{"label":"Aparte","description":"En otra línea"},{"label":"Dentro","description":"Sumadas"}]}]}}"#;

const CONTESTADA: &str = r#"{"session_id":"s1","hook_event_name":"PostToolUse","tool_name":"AskUserQuestion",
    "tool_input":{},"tool_response":{}}"#;

/// Un `tsuba-agentes` de antes de mentiras en `dir`: un archivo que no hace nada, con modo `modo`.
fn binario_viejo(dir: &Path, modo: u32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin").join("tsuba-agentes");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    fs::write(&bin, "#!/bin/sh\ncat >/dev/null\n").unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(modo)).unwrap();
    bin
}

/// La carpeta de Claude de la prueba (el `CLAUDE_CONFIG_DIR`), con `settings` como su `settings.json`. Fuera de la
/// del socket, que tiene que ser corta: esta va en la carpeta temporal del sistema.
fn carpeta_claude(name: &str, settings: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tsuba-pide-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("settings.json"), settings).unwrap();
    dir
}

/// Corre `tsuba-agentes <sub> --plugin` en el panel `4127-3` con la carpeta de Claude `claude`; si no termina en 5 s,
/// lo mata y falla.
fn con_plugin(sub: &str, state: &Path, claude: &Path, stdin: &str) -> Output {
    con_fuentes(sub, state, claude, stdin, None)
}

/// Como `con_plugin`, en una sesión abierta con `--setting-sources <fuentes>` (lo que el `claude` mínimo deja en
/// `TSUBA_LINEA_FUENTES`).
fn con_fuentes(
    sub: &str,
    state: &Path,
    claude: &Path,
    stdin: &str,
    fuentes: Option<&str>,
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
    match fuentes {
        Some(f) => cmd.env("TSUBA_LINEA_FUENTES", f),
        None => cmd.env_remove("TSUBA_LINEA_FUENTES"),
    };
    let mut child = cmd
        .args([sub, "--plugin"])
        .env("XDG_STATE_HOME", state)
        .env("HOME", claude.join("no-home"))
        .env("CLAUDE_CONFIG_DIR", claude)
        .env("TSUBA_PANE", "4127-3")
        .env("TSUBA_AVISOS_ESPERAR", "5")
        .env_remove("TSUBA_STATE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let _ = input.write_all(stdin.as_bytes());
    drop(input);
    let t = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if t.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
            panic!("{sub} --plugin no terminó");
        }
        thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

/// Un plugin de mentiras en `sock` que no contesta: solo dice si alguien llegó.
fn escucha(sock: &Path) -> UnixListener {
    fs::create_dir_all(sock.parent().unwrap()).unwrap();
    let _ = fs::remove_file(sock);
    let listener = UnixListener::bind(sock).unwrap();
    listener.set_nonblocking(true).unwrap();
    listener
}

fn llego(listener: &UnixListener) -> bool {
    match listener.accept() {
        Ok(_) => true,
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => false,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn the_plugin_steps_aside_while_the_old_hook_is_there() {
    let state = scratch("cede");
    let agentes = state.join("tsuba/agentes");
    let antes = carpeta_claude("cede-antes", "{}");
    let bin = binario_viejo(&antes, 0o755);
    fs::write(
        antes.join("settings.json"),
        ANTES.replace("{bin}", bin.to_str().unwrap()),
    )
    .unwrap();
    // Con lo de antes, los del plugin no hablan con la app: contesta el viejo.
    for (sub, sock, stdin) in [
        ("pide", "pide.sock", BASH),
        ("pregunta", "pregunta.sock", PREGUNTA),
        ("contestada", "pregunta.sock", CONTESTADA),
    ] {
        let listener = escucha(&agentes.join(sock));
        passes(&con_plugin(sub, &state, &antes, stdin));
        assert!(!llego(&listener), "{sub}");
        // Igual en una sesión que sí carga los de la carpeta de Claude (`user`).
        passes(&con_fuentes(
            sub,
            &state,
            &antes,
            stdin,
            Some("user,project"),
        ));
        assert!(!llego(&listener), "{sub}, con user");
    }
    // Una sesión sin `user` en su `--setting-sources` no corre los hooks de antes: el del plugin sí llega a la app.
    for fuentes in ["project,local", ""] {
        let listener = escucha(&agentes.join("pregunta.sock"));
        passes(&con_fuentes(
            "contestada",
            &state,
            &antes,
            CONTESTADA,
            Some(fuentes),
        ));
        assert!(llego(&listener), "{fuentes:?}");
    }

    // Lo de antes con un binario que ya no corre (no está, o no se puede correr): el viejo fallaría, así que el del
    // plugin sí llega a la app.
    let muertos = carpeta_claude("cede-muertos", "{}");
    let sin_x = binario_viejo(&muertos, 0o644);
    let no_esta = muertos.join("borrado").join("tsuba-agentes");
    for bin in [&no_esta, &sin_x] {
        fs::write(
            muertos.join("settings.json"),
            ANTES.replace("{bin}", bin.to_str().unwrap()),
        )
        .unwrap();
        let listener = escucha(&agentes.join("pregunta.sock"));
        passes(&con_plugin("contestada", &state, &muertos, CONTESTADA));
        assert!(llego(&listener), "{}", bin.display());
    }

    // Sin lo de antes, el del plugin pregunta como hoy.
    let limpia = carpeta_claude("cede-limpia", "{}\n");
    let sock = agentes.join("pide.sock");
    let _ = fs::remove_file(&sock);
    let listener = UnixListener::bind(&sock).unwrap();
    let plugin = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut question = String::new();
        BufReader::new(&stream).read_line(&mut question).unwrap();
        (&stream).write_all(b"\"no\"\n").unwrap();
    });
    let out = con_plugin("pide", &state, &limpia, BASH);
    plugin.join().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let decision: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        decision["hookSpecificOutput"]["decision"]["behavior"],
        "deny"
    );
    let listener = escucha(&agentes.join("pregunta.sock"));
    passes(&con_plugin("contestada", &state, &limpia, CONTESTADA));
    assert!(llego(&listener));
    // Sin `settings.json`, igual.
    fs::remove_file(limpia.join("settings.json")).unwrap();
    passes(&con_plugin("contestada", &state, &limpia, CONTESTADA));
    assert!(llego(&listener));
    // Sin `--plugin`, el de antes no cuenta: es él mismo.
    let mut child = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"))
        .arg("contestada")
        .env("XDG_STATE_HOME", &state)
        .env("CLAUDE_CONFIG_DIR", &antes)
        .env("TSUBA_PANE", "4127-3")
        .env_remove("TSUBA_STATE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(CONTESTADA.as_bytes())
        .unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert!(llego(&listener));

    for dir in [&state, &antes, &muertos, &limpia] {
        let _ = fs::remove_dir_all(dir);
    }
}
