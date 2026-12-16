//! `tsuba-agentes linea`: el binario de verdad, con una carpeta de estado temporal y comandos `sh` de prueba. Nunca el
//! `~/.claude` de nadie.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Una carpeta de estado propia y vacía: las pruebas corren en paralelo.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tsuba-linea-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// `tsuba-agentes <args>` con `XDG_STATE_HOME` en `state` y `TSUBA_PANE` = `pane`, fuera de un panel de Tsuba: sin
/// `TSUBA_STATE_DIR`, aunque las pruebas corran en uno. La carpeta de Claude es `state/claude` y el `HOME`,
/// `state/home`, nunca los de quien corre las pruebas; sin `CLAUDE_PROJECT_DIR`, aunque corran dentro de Claude Code.
fn command(state: &Path, pane: Option<&str>, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
    cmd.args(args)
        .env("XDG_STATE_HOME", state)
        .env("CLAUDE_CONFIG_DIR", state.join("claude"))
        .env("HOME", state.join("home"))
        .env_remove("CLAUDE_PROJECT_DIR")
        .env_remove("TSUBA_LINEA")
        .env_remove("TSUBA_LINEA_FUENTES")
        .env_remove("TSUBA_PANE")
        .env_remove("TSUBA_STATE_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(pane) = pane {
        cmd.env("TSUBA_PANE", pane);
    }
    cmd
}

/// Corre `tsuba-agentes <args>` con `stdin`, `XDG_STATE_HOME` en `state` y `TSUBA_PANE` = `pane`.
fn linea(state: &Path, pane: Option<&str>, args: &[&str], stdin: &[u8]) -> Output {
    feed(command(state, pane, args), stdin)
}

fn feed(mut cmd: Command, stdin: &[u8]) -> Output {
    let mut child = cmd.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let bytes = stdin.to_vec();
    // En otro hilo: con un stdin grande, el comando escribe mientras lee.
    let feeder = std::thread::spawn(move || {
        let _ = input.write_all(&bytes);
    });
    let out = child.wait_with_output().unwrap();
    feeder.join().unwrap();
    out
}

fn captures(state: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(state.join("tsuba/agentes/lineas"))
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

const STDIN: &str = r#"{"session_id":"s-1","model":{"id":"claude-opus-5-5","display_name":"Opus 5.5"},"cost":{"total_cost_usd":9.9},"context_window":{"used_percentage":55},"cwd":"/r"}"#;

#[test]
fn the_wrapper_is_transparent() {
    let state = scratch("transparent");
    // La salida, los errores y el código de salida son los del original; el stdin le llega igual.
    let out = linea(
        &state,
        Some("4127-3"),
        &["linea", "--", "cat; echo; echo aviso >&2; exit 3"],
        STDIN.as_bytes(),
    );
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("{STDIN}\n"));
    assert_eq!(String::from_utf8(out.stderr).unwrap(), "aviso\n");
    assert_eq!(captures(&state), ["s-1.json"]);
    let saved = fs::read_to_string(state.join("tsuba/agentes/lineas/s-1.json")).unwrap();
    assert!(saved.contains(r#""pane":"4127-3""#), "{saved}");
    assert!(saved.contains("Opus 5.5"), "{saved}");

    // Un stdin que no es una captura no se guarda, pero el original corre igual.
    let state = scratch("invalid");
    let out = linea(
        &state,
        Some("4127-3"),
        &["linea", "--", "cat; exit 3"],
        b"no es json",
    );
    assert_eq!(
        (out.status.code(), &out.stdout[..]),
        (Some(3), &b"no es json"[..])
    );
    assert!(captures(&state).is_empty());

    // Un original que no existe: 127, como en la shell.
    let out = linea(
        &state,
        None,
        &["linea", "--", "no-existe-tsuba-7"],
        STDIN.as_bytes(),
    );
    assert_eq!(out.status.code(), Some(127));
    assert!(out.stdout.is_empty());
}

#[test]
fn agentes_prefers_the_pane_state_dir() {
    // En un panel, la carpeta es la que la app puso en `TSUBA_STATE_DIR` (la de una build de desarrollo es otra), no
    // la que se calcula con `XDG_STATE_HOME`.
    let state = scratch("pane-dir");
    let pane_dir = state.join("de-la-app");
    let mut cmd = command(&state, Some("4127-3"), &["linea"]);
    cmd.env("TSUBA_STATE_DIR", &pane_dir);
    let out = feed(cmd, STDIN.as_bytes());
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(pane_dir.join("agentes/lineas/s-1.json").is_file());
    assert!(captures(&state).is_empty());
    // Una relativa no vale: la de siempre.
    let mut cmd = command(&state, Some("4127-3"), &["linea"]);
    cmd.env("TSUBA_STATE_DIR", "relativa");
    assert_eq!(feed(cmd, STDIN.as_bytes()).status.code(), Some(0));
    assert_eq!(captures(&state), ["s-1.json"]);
}

#[test]
fn the_original_is_one_shell_command_line() {
    let state = scratch("shell");
    // Lo que escribe el instalador: un solo argumento, que corre `/bin/sh -c`, con tubos y comillas.
    let out = linea(
        &state,
        None,
        &["linea", "--", r#"tr 'a-z' 'A-Z' | sed "s/OPUS/opus/""#],
        b"opus 5.5\n",
    );
    assert_eq!(
        (out.status.code(), &out.stdout[..]),
        (Some(0), &b"opus 5.5\n"[..])
    );
    // Varios argumentos se unen con un espacio.
    let out = linea(
        &state,
        None,
        &["linea", "--", "printf", "%s-%s", "a", "b"],
        b"",
    );
    assert_eq!(&out.stdout[..], b"a-b");
    // Sin `--` también.
    let out = linea(&state, None, &["linea", "echo hola"], b"");
    assert_eq!(&out.stdout[..], b"hola\n");
}

#[test]
fn without_an_original_it_saves_and_says_nothing() {
    // Ruling R5.
    let state = scratch("alone");
    for args in [&["linea"][..], &["linea", "--"][..]] {
        let out = linea(&state, Some("4127-3"), args, STDIN.as_bytes());
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    }
    assert_eq!(captures(&state), ["s-1.json"]);
}

#[test]
fn a_huge_stdin_reaches_the_original_whole() {
    // Más de lo que cabe en un tubo: el original lo recibe entero, byte a byte.
    let state = scratch("huge");
    let big: Vec<u8> = (0..3 << 20).map(|i| b'a' + (i % 26) as u8).collect();
    let out = linea(&state, None, &["linea", "--", "cksum"], &big);
    let expected = {
        let mut c = Command::new("cksum")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(&big).unwrap();
        c.wait_with_output().unwrap().stdout
    };
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, expected);
    assert!(captures(&state).is_empty());
    // Sin temporales en la carpeta de estado.
    assert!(!state.join("tsuba").exists() || captures(&state).is_empty());
}

#[test]
fn a_signal_ends_the_wrapper_like_the_original() {
    // El original reemplaza al envoltorio (`exec`): una señal le pega a él, y SIGPIPE vuelve a su acción por omisión
    // (Rust la ignora en sus binarios; heredarla cambiaría al script).
    let state = scratch("signal");
    let out = linea(&state, None, &["linea", "--", "kill -PIPE $$; exit 0"], b"");
    assert_eq!(out.status.signal(), Some(13), "{out:?}");
    let out = linea(&state, None, &["linea", "--", "kill -TERM $$; exit 0"], b"");
    assert_eq!(out.status.signal(), Some(15), "{out:?}");
}

#[test]
fn hostile_numbers_never_stop_the_original() {
    // Números fuera de rango en las claves que se leen: el original corre igual, con su salida, sus errores y su
    // código, y el envoltorio no agrega nada (ni un pánico) a los errores.
    let inputs = [
        r#"{"session_id":"x","rate_limits":{"five_hour":{"used_percentage":1,"resets_at":1e19}}}"#,
        r#"{"session_id":"x","rate_limits":{"seven_day":{"used_percentage":1,"resets_at":1.7e308}}}"#,
        r#"{"session_id":"x","rate_limits":{"five_hour":{"used_percentage":-1e308,"resets_at":-5}}}"#,
        r#"{"session_id":"x","rate_limits":{"five_hour":{"used_percentage":1e308,"resets_at":18446744073709551615}}}"#,
        r#"{"session_id":"x","context_window":{"used_percentage":1e308}}"#,
        r#"{"session_id":"x","context_window":{"used_percentage":null,"total_input_tokens":1e308,"context_window_size":1e-308}}"#,
        r#"{"session_id":"x","context_window":{"used_percentage":null,"total_input_tokens":5,"context_window_size":1.7e308}}"#,
        r#"{"session_id":"x","cost":{"total_cost_usd":1e308}}"#,
    ];
    for input in inputs {
        let state = scratch("hostile");
        let out = linea(
            &state,
            Some("4127-3"),
            &["linea", "--", "cat; echo; echo aviso >&2; exit 4"],
            input.as_bytes(),
        );
        assert_eq!(out.status.code(), Some(4), "{input}: {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("{input}\n"),
            "{input}"
        );
        assert_eq!(String::from_utf8_lossy(&out.stderr), "aviso\n", "{input}");
    }
}

#[test]
fn the_wrapper_notes_the_account_and_still_runs() {
    let state = scratch("cuenta");
    let claude = state.join("claude");
    fs::create_dir_all(&claude).unwrap();
    fs::write(
        claude.join(".claude.json"),
        r#"{"oauthAccount":{"accountUuid":"acc-1","emailAddress":"ana@ejemplo.mx","displayName":"Ana","profileFetchedAt":1000},"projects":{}}"#,
    )
    .unwrap();
    // Reinicios en 2100: una ventana que ya se reinició no se anota.
    let input = r#"{"session_id":"s-1","rate_limits":{"five_hour":{"used_percentage":12,"resets_at":4102444800},"seven_day":{"used_percentage":62,"resets_at":4102704000}}}"#;
    let out = linea(
        &state,
        Some("4127-3"),
        &["linea", "--", "cat; exit 3"],
        input.as_bytes(),
    );
    // El original corre igual, con el mismo stdin, y el envoltorio no dice nada.
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), input);
    assert!(out.stderr.is_empty(), "{out:?}");
    let saved = fs::read_to_string(state.join("tsuba/agentes/cuentas/acc-1.json")).unwrap();
    assert!(saved.contains(r#""name":"Ana""#), "{saved}");
    assert!(
        saved.contains(r#"{"minutes":300,"resets":4102444800,"used":12.0}"#),
        "{saved}"
    );
    assert!(
        saved.contains(r#"{"minutes":10080,"resets":4102704000,"used":62.0}"#),
        "{saved}"
    );
    assert!(!saved.contains("ana@ejemplo.mx"), "{saved}");
    assert_eq!(captures(&state), ["s-1.json"]);

    // Sin sesión de Claude (no hay `.claude.json`): no se anota nada y el original corre igual.
    let state = scratch("sin-cuenta");
    let out = linea(&state, None, &["linea", "--", "cat"], input.as_bytes());
    assert_eq!(
        (out.status.code(), &out.stdout[..]),
        (Some(0), input.as_bytes())
    );
    assert!(!state.join("tsuba/agentes/cuentas").exists());
}

/// `<state>/claude/settings.json` con la línea de estado `command`.
fn person_line(state: &Path, command: &str) {
    let dir = state.join("claude");
    fs::create_dir_all(&dir).unwrap();
    let v = format!(
        r#"{{"statusLine":{{"type":"command","command":{},"padding":0}}}}"#,
        serde_json::Value::from(command)
    );
    fs::write(dir.join("settings.json"), v).unwrap();
}

#[test]
fn without_an_original_it_runs_the_person_line() {
    let state = scratch("person");
    person_line(&state, "printf hola");
    let out = linea(&state, Some("4127-3"), &["linea"], STDIN.as_bytes());
    assert_eq!(
        (out.status.code(), &out.stdout[..]),
        (Some(0), &b"hola"[..]),
        "{out:?}"
    );
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(captures(&state), ["s-1.json"]);
    // Con su mismo stdin, sus errores y su código.
    person_line(&state, "cat; echo aviso >&2; exit 3");
    let out = linea(&state, None, &["linea", "--"], STDIN.as_bytes());
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), STDIN);
    assert_eq!(String::from_utf8_lossy(&out.stderr), "aviso\n");

    // La del proyecto gana: por `CLAUDE_PROJECT_DIR` o por el `workspace.project_dir` del stdin.
    let proyecto = state.join("kiosko-api");
    fs::create_dir_all(proyecto.join(".claude")).unwrap();
    fs::write(
        proyecto.join(".claude/settings.local.json"),
        r#"{"statusLine":{"type":"command","command":"printf local"}}"#,
    )
    .unwrap();
    let mut cmd = command(&state, None, &["linea"]);
    cmd.env("CLAUDE_PROJECT_DIR", &proyecto);
    assert_eq!(&feed(cmd, STDIN.as_bytes()).stdout[..], b"local");
    let stdin = format!(
        r#"{{"session_id":"s-2","workspace":{{"project_dir":{}}}}}"#,
        serde_json::Value::from(proyecto.to_str().unwrap())
    );
    let out = linea(&state, None, &["linea"], stdin.as_bytes());
    assert_eq!(&out.stdout[..], b"local", "{out:?}");

    // La vieja de Tsuba en la global da su original.
    let state = scratch("person-old");
    person_line(
        &state,
        "/Users/ana/Tsuba.app/Contents/MacOS/tsuba-agentes linea -- 'printf vieja'",
    );
    let out = linea(&state, None, &["linea"], STDIN.as_bytes());
    assert_eq!(&out.stdout[..], b"vieja", "{out:?}");
}

#[test]
fn only_the_sources_claude_loads_are_run() {
    // Con `--setting-sources user`, Claude Code no carga la línea del proyecto: `linea` tampoco la corre.
    let state = scratch("fuentes");
    person_line(&state, "printf global");
    let proyecto = state.join("kiosko-api");
    fs::create_dir_all(proyecto.join(".claude")).unwrap();
    fs::write(
        proyecto.join(".claude/settings.json"),
        r#"{"statusLine":{"type":"command","command":"printf proyecto"}}"#,
    )
    .unwrap();
    let correr = |fuentes: Option<&str>| {
        let mut cmd = command(&state, None, &["linea"]);
        cmd.env("CLAUDE_PROJECT_DIR", &proyecto);
        if let Some(f) = fuentes {
            cmd.env("TSUBA_LINEA_FUENTES", f);
        }
        String::from_utf8(feed(cmd, STDIN.as_bytes()).stdout).unwrap()
    };
    assert_eq!(correr(None), "proyecto");
    assert_eq!(correr(Some("user")), "global");
    assert_eq!(correr(Some("project,user")), "proyecto");
    assert_eq!(correr(Some("")), "");
}

#[test]
fn a_line_that_calls_linea_again_stops() {
    // Una línea de la persona que, por dentro, vuelve a llamar a `tsuba-agentes linea` sin original: esa segunda no
    // busca otra vez (daría vueltas sin fin). `N` cuenta las vueltas por si no se detiene.
    let state = scratch("again");
    person_line(
        &state,
        r#"printf a; n=${N:-0}; [ "$n" -ge 3 ] && exit 9; N=$((n+1)) "$AGENTES_PRUEBA" linea </dev/null; printf b"#,
    );
    let mut cmd = command(&state, None, &["linea"]);
    cmd.env("AGENTES_PRUEBA", env!("CARGO_BIN_EXE_tsuba-agentes"));
    let out = feed(cmd, STDIN.as_bytes());
    assert_eq!(
        (out.status.code(), String::from_utf8_lossy(&out.stdout)),
        (Some(0), "ab".into()),
        "{out:?}"
    );
}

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
    let state = scratch("untouched");
    let claude = state.join("claude");
    person_line(&state, "printf hola");
    fs::write(
        claude.join(".claude.json"),
        r#"{"oauthAccount":{"accountUuid":"acc-1","displayName":"Ana"},"projects":{}}"#,
    )
    .unwrap();
    fs::create_dir_all(claude.join("projects/-r")).unwrap();
    fs::write(claude.join("projects/-r/s-1.jsonl"), "{}\n").unwrap();
    let proyecto = state.join("kiosko-api");
    fs::create_dir_all(proyecto.join(".claude")).unwrap();
    fs::write(proyecto.join(".claude/settings.json"), "{}").unwrap();
    let antes = (snapshot(&claude), snapshot(&proyecto));

    let input = r#"{"session_id":"s-1","transcript_path":"/r/s-1.jsonl","rate_limits":{"five_hour":{"used_percentage":12,"resets_at":4102444800}}}"#;
    for args in [&["linea"][..], &["linea", "--", "cat >/dev/null"][..]] {
        let mut cmd = command(&state, Some("4127-3"), args);
        cmd.env("CLAUDE_PROJECT_DIR", &proyecto);
        let out = feed(cmd, input.as_bytes());
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
    }
    assert_eq!((snapshot(&claude), snapshot(&proyecto)), antes);
    // Y lo que sí guarda va a la carpeta de estado.
    assert_eq!(captures(&state), ["s-1.json"]);
}
