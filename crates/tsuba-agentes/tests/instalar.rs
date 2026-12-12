//! `tsuba-agentes instalar` y `desinstalar`: el binario de verdad contra un `settings.json` de ejemplo en una carpeta
//! temporal (`CLAUDE_CONFIG_DIR`), con la respuesta por stdin. Nunca el `~/.claude` de nadie.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SAMPLE: &str = r#"{
  "model": "opus",
  "statusLine": {
    "type": "command",
    "command": "bash ~/.claude/statusline-command.sh"
  },
  "hooks": {
    "PermissionRequest": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/Raccoon.app/Contents/MacOS/mask agent-ask",
            "timeout": 600
          }
        ]
      }
    ]
  }
}
"#;

/// Una carpeta propia y vacía, con `claude/` (el `CLAUDE_CONFIG_DIR`) y `state/` (el `XDG_STATE_HOME`).
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tsuba-instalar-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("claude")).unwrap();
    dir
}

/// Corre `tsuba-agentes <what>` con `answer` en el stdin (o el stdin cerrado).
fn run(dir: &Path, what: &str, answer: Option<&str>) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"))
        .arg(what)
        .env("CLAUDE_CONFIG_DIR", dir.join("claude"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("HOME", dir.join("no-home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    if let Some(answer) = answer {
        stdin.write_all(answer.as_bytes()).unwrap();
    }
    drop(stdin);
    child.wait_with_output().unwrap()
}

fn settings(dir: &Path) -> PathBuf {
    dir.join("claude/settings.json")
}

fn backups(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir.join("state/tsuba/agentes/respaldos"))
        .map(|d| d.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn install_asks_backs_up_and_uninstall_restores() {
    let dir = scratch("ida-y-vuelta");
    let file = settings(&dir);
    fs::write(&file, SAMPLE).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();

    // «n», cualquier otra cosa y el stdin cerrado son no: nada cambia y no hay copia.
    for answer in [Some("n\n"), Some("claro\n"), Some(""), None] {
        let out = run(&dir, "instalar", answer);
        assert!(out.status.success(), "{}", text(&out));
        assert!(text(&out).contains("¿Aplicar? [s/N]"), "{}", text(&out));
        assert!(
            text(&out).contains(&file.display().to_string()),
            "{}",
            text(&out)
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), SAMPLE);
        assert!(backups(&dir).is_empty());
    }

    // Este binario está en `target/`: el plan lo advierte antes de preguntar, y no impide instalar.
    let out = run(&dir, "instalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    let said = text(&out);
    let warned = said.find("cargo clean").expect(&said);
    assert!(warned < said.find("¿Aplicar? [s/N]").unwrap(), "{said}");
    let installed = fs::read_to_string(&file).unwrap();
    // M8.1: la ruta tal como se corrió, sin resolver enlaces.
    let me = Path::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
    assert!(
        installed.contains(&format!("\"command\": \"{} pide\"", me.display())),
        "{installed}"
    );
    assert_eq!(mode(&file), 0o640, "el archivo conserva sus permisos");
    let [backup] = &backups(&dir)[..] else {
        panic!("{:?}", backups(&dir));
    };
    let name = backup.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("settings-") && name.ends_with(".json"),
        "{name}"
    );
    assert_eq!(fs::read_to_string(backup).unwrap(), SAMPLE);
    assert_eq!(mode(backup), 0o600);
    assert!(
        text(&out).contains(&backup.display().to_string()),
        "{}",
        text(&out)
    );
    // Ningún temporal se queda junto al settings.
    assert_eq!(fs::read_dir(dir.join("claude")).unwrap().count(), 1);

    // Otra vez: ya está, sin pregunta ni copia.
    let out = run(&dir, "instalar", Some("s\n"));
    assert!(out.status.success());
    assert!(text(&out).contains("Ya está"), "{}", text(&out));
    assert!(!text(&out).contains("¿Aplicar?"), "{}", text(&out));
    assert_eq!(backups(&dir).len(), 1);

    let out = run(&dir, "desinstalar", Some("sí\n"));
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(fs::read_to_string(&file).unwrap(), SAMPLE);
    assert_eq!(mode(&file), 0o640);
    assert_eq!(backups(&dir).len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_file_is_never_touched() {
    let dir = scratch("roto");
    let file = settings(&dir);
    let bad = "{\n  \"model\": \"opus\",\n  \"x\": tru\n}\n";
    fs::write(&file, bad).unwrap();
    for what in ["instalar", "desinstalar"] {
        let out = run(&dir, what, Some("s\n"));
        assert!(!out.status.success());
        assert!(text(&out).contains("línea 3"), "{}", text(&out));
        assert!(!text(&out).contains("¿Aplicar?"), "{}", text(&out));
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        assert!(backups(&dir).is_empty());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_file_is_created_only_by_install() {
    let dir = scratch("sin-archivo");
    fs::remove_dir_all(dir.join("claude")).unwrap();
    let out = run(&dir, "desinstalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    assert!(!settings(&dir).exists());

    let out = run(&dir, "instalar", Some("S\n"));
    assert!(out.status.success(), "{}", text(&out));
    let created: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(settings(&dir)).unwrap()).unwrap();
    assert_eq!(
        created["hooks"]["PermissionRequest"][0]["hooks"][0]["timeout"],
        600
    );
    // No había nada que respaldar.
    assert!(backups(&dir).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_linked_settings_stays_a_link() {
    // Muchos guardan su settings.json en un repo de dotfiles y lo enlazan: se escribe el archivo de verdad.
    let dir = scratch("enlace");
    let real = dir.join("dotfiles-settings.json");
    fs::write(&real, SAMPLE).unwrap();
    std::os::unix::fs::symlink(&real, settings(&dir)).unwrap();
    let out = run(&dir, "instalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        fs::symlink_metadata(settings(&dir))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(fs::read_to_string(&real).unwrap().contains(" pide\""));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_dangling_link_is_never_replaced() {
    // M8.2: el enlace apunta a un archivo que no existe; escribir ahí cambiaría el enlace por un archivo.
    let dir = scratch("enlace-roto");
    let real = dir.join("dotfiles/settings.json");
    std::os::unix::fs::symlink(&real, settings(&dir)).unwrap();
    for what in ["instalar", "desinstalar"] {
        let out = run(&dir, what, Some("s\n"));
        assert!(!out.status.success(), "{}", text(&out));
        assert!(text(&out).contains("que no existe"), "{}", text(&out));
        assert!(!text(&out).contains("¿Aplicar?"), "{}", text(&out));
        assert!(
            fs::symlink_metadata(settings(&dir))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(!real.exists());
        assert!(backups(&dir).is_empty());
    }
    let _ = fs::remove_dir_all(&dir);
}

/// M8.1: la ruta del hook es la que se corrió, con su enlace: uno estable como ~/.local/bin/tsuba-agentes sobrevive a
/// que el binario de verdad se mueva. En Linux `current_exe` resuelve el enlace (/proc/self/exe): solo en la Mac.
#[cfg(target_os = "macos")]
#[test]
fn the_hook_keeps_the_linked_path() {
    let dir = scratch("bin-enlazado");
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let link = bin.join("tsuba-agentes");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_tsuba-agentes"), &link).unwrap();
    let mut child = Command::new(&link)
        .arg("instalar")
        .env("CLAUDE_CONFIG_DIR", dir.join("claude"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("HOME", dir.join("no-home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"s\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", text(&out));
    let installed = fs::read_to_string(settings(&dir)).unwrap();
    assert!(
        installed.contains(&format!("\"command\": \"{} pide\"", link.display())),
        "{installed}"
    );
    let _ = fs::remove_dir_all(&dir);
}
