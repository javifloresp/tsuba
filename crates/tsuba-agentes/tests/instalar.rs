//! `tsuba-agentes instalar` (ya no hace falta) y `desinstalar` (quita lo de antes): el binario de verdad contra un
//! `settings.json` de ejemplo en una carpeta temporal (`CLAUDE_CONFIG_DIR`, `HOME` y `XDG_STATE_HOME` propios), con la
//! respuesta por stdin. Nunca el `~/.claude` de nadie.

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

/// `SAMPLE` como lo dejaba el `instalar` de antes, con el binario en la app.
const INSTALLED: &str = r#"{
  "model": "opus",
  "statusLine": {
    "type": "command",
    "command": "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes linea -- 'bash ~/.claude/statusline-command.sh'"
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
      },
      {
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes pide",
            "timeout": 600
          }
        ]
      }
    ],
    "PreToolUse": [
      {
        "matcher": "AskUserQuestion|ExitPlanMode",
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes pregunta",
            "timeout": 600
          }
        ]
      },
      {
        "hooks": [
          {
            "type": "command",
            "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec /Applications/Tsuba.app/Contents/MacOS/tsuba-agentes dentro; else cat >/dev/null; fi",
            "async": true,
            "timeout": 10
          }
        ]
      }
    ],
    "PostToolUse": [
      {
        "matcher": "AskUserQuestion|ExitPlanMode",
        "hooks": [
          {
            "type": "command",
            "command": "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes contestada",
            "timeout": 600
          }
        ]
      },
      {
        "hooks": [
          {
            "type": "command",
            "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec /Applications/Tsuba.app/Contents/MacOS/tsuba-agentes dentro; else cat >/dev/null; fi",
            "async": true,
            "timeout": 10
          }
        ]
      }
    ],
    "SubagentStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec /Applications/Tsuba.app/Contents/MacOS/tsuba-agentes dentro; else cat >/dev/null; fi",
            "async": true,
            "timeout": 10
          }
        ]
      }
    ],
    "SubagentStop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "if [ -n \"${TSUBA_PANE-}\" ]; then exec /Applications/Tsuba.app/Contents/MacOS/tsuba-agentes dentro; else cat >/dev/null; fi",
            "async": true,
            "timeout": 10
          }
        ]
      }
    ]
  }
}
"#;

/// Una carpeta propia y vacía, con `claude/` (el `CLAUDE_CONFIG_DIR`), `home/` (la casa) y, al escribir, `state/` (el
/// `XDG_STATE_HOME`).
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tsuba-instalar-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("claude")).unwrap();
    fs::create_dir_all(dir.join("home")).unwrap();
    dir
}

/// Corre `tsuba-agentes <what>` en `lang` con `answer` en el stdin (o el stdin cerrado).
fn run_in(dir: &Path, what: &str, answer: Option<&str>, lang: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"))
        .arg(what)
        .env("CLAUDE_CONFIG_DIR", dir.join("claude"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("HOME", dir.join("home"))
        .env("LANG", lang)
        .env_remove("TSUBA_STATE_DIR")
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

fn run(dir: &Path, what: &str, answer: Option<&str>) -> Output {
    run_in(dir, what, answer, "es_MX.UTF-8")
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

/// Un skill de antes en la carpeta de Claude de `dir`, con su `name:`.
fn skill(dir: &Path, name: &str) -> PathBuf {
    let skill = dir.join("claude/skills").join(name);
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: x\n---\n"),
    )
    .unwrap();
    skill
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
fn instalar_says_it_is_not_needed() {
    let dir = scratch("instalar");
    let file = settings(&dir);
    for (antes, lang, dice) in [
        (
            SAMPLE,
            "es_MX.UTF-8",
            "Ya no hace falta: Tsuba se carga sola en sus paneles.",
        ),
        (
            INSTALLED,
            "en_US.UTF-8",
            "No longer needed: Tsuba loads itself in its panes.",
        ),
    ] {
        fs::write(&file, antes).unwrap();
        let out = run_in(&dir, "instalar", Some("s\ny\n"), lang);
        assert!(out.status.success(), "{}", text(&out));
        assert!(text(&out).contains(dice), "{}", text(&out));
        assert!(!text(&out).contains("[s/N]"), "{}", text(&out));
        assert!(!text(&out).contains("[y/N]"), "{}", text(&out));
        assert_eq!(fs::read_to_string(&file).unwrap(), antes);
        assert!(backups(&dir).is_empty());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn desinstalar_shows_asks_and_removes_the_old_setup() {
    let dir = scratch("desinstalar");
    let file = settings(&dir);
    fs::write(&file, INSTALLED).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    let avance = skill(&dir, "tsuba-avance");
    // Uno que no es de Tsuba se queda.
    let otro = skill(&dir, "tsuba-otro");
    // La copia que pedía el README.
    let copia = dir.join("home/.local/bin/tsuba-agentes");
    fs::create_dir_all(copia.parent().unwrap()).unwrap();
    fs::write(&copia, "#!/bin/sh\n").unwrap();

    // «n», cualquier otra cosa y el stdin cerrado son no: nada cambia y no hay copia.
    for answer in [Some("n\n"), Some("claro\n"), Some(""), None] {
        let out = run(&dir, "desinstalar", answer);
        assert!(out.status.success(), "{}", text(&out));
        let said = text(&out);
        let pregunta = said.find("¿Aplicar? [s/N]").expect(&said);
        // El archivo, los cambios, el skill y la copia, antes de preguntar.
        for dice in [
            file.display().to_string(),
            "statusLine.command".to_owned(),
            "hooks.PermissionRequest[1]".to_owned(),
            avance.display().to_string(),
            copia.display().to_string(),
        ] {
            let at = said.find(&dice).unwrap_or_else(|| panic!("{dice}: {said}"));
            assert!(at < pregunta, "{dice}: {said}");
        }
        assert!(!said.contains("tsuba-otro"), "{said}");
        assert!(said.contains("No cambié nada."), "{said}");
        assert_eq!(fs::read_to_string(&file).unwrap(), INSTALLED);
        assert!(avance.join("SKILL.md").exists());
        assert!(copia.exists());
        assert!(backups(&dir).is_empty());
    }

    let out = run(&dir, "desinstalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    // El settings.json como lo deja `plan_uninstall`: el de antes de instalar, con sus permisos.
    assert_eq!(fs::read_to_string(&file).unwrap(), SAMPLE);
    assert_eq!(mode(&file), 0o640);
    // Ningún temporal se queda junto al settings: solo él y `skills/`.
    assert_eq!(fs::read_dir(dir.join("claude")).unwrap().count(), 2);
    // El respaldo del archivo, y la carpeta con el skill y la copia.
    let [antes, respaldo] = &backups(&dir)[..] else {
        panic!("{:?}", backups(&dir));
    };
    let name = respaldo.file_name().unwrap().to_string_lossy();
    assert!(
        name.starts_with("settings-") && name.ends_with(".json"),
        "{name}"
    );
    assert_eq!(fs::read_to_string(respaldo).unwrap(), INSTALLED);
    assert_eq!(mode(respaldo), 0o600);
    let name = antes.file_name().unwrap().to_string_lossy();
    assert!(name.starts_with("antes-"), "{name}");
    assert_eq!(mode(antes), 0o700);
    assert!(antes.join("tsuba-avance/SKILL.md").exists());
    assert!(antes.join("tsuba-agentes").exists());
    assert!(!avance.exists());
    assert!(!copia.exists());
    assert!(otro.join("SKILL.md").exists());
    // Dice a dónde fue cada cosa.
    for fue in [respaldo, &antes.join("tsuba-avance")] {
        let said = text(&out);
        assert!(said.contains(&fue.display().to_string()), "{fue:?}: {said}");
    }

    // Otra vez: no queda nada, sin pregunta ni copia.
    let out = run(&dir, "desinstalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("No quedó nada de antes"),
        "{}",
        text(&out)
    );
    assert!(!text(&out).contains("¿Aplicar?"), "{}", text(&out));
    assert_eq!(backups(&dir).len(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn desinstalar_backs_up_in_the_pane_state() {
    // En un panel, `TSUBA_STATE_DIR` es la carpeta de estado de su Tsuba: los respaldos van ahí, como los del botón.
    let dir = scratch("desinstalar-panel");
    fs::write(settings(&dir), INSTALLED).unwrap();
    let avance = skill(&dir, "tsuba-avance");
    let panel = dir.join("panel/tsuba");
    let mut child = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"))
        .arg("desinstalar")
        .env("CLAUDE_CONFIG_DIR", dir.join("claude"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("HOME", dir.join("home"))
        .env("LANG", "es_MX.UTF-8")
        .env("TSUBA_STATE_DIR", &panel)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"s\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(!avance.exists());
    let copias = panel.join("agentes/respaldos");
    assert_eq!(fs::read_dir(&copias).unwrap().count(), 2, "{}", text(&out));
    assert!(
        text(&out).contains(&copias.display().to_string()),
        "{}",
        text(&out)
    );
    assert!(backups(&dir).is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn desinstalar_speaks_english() {
    let dir = scratch("en");
    let file = settings(&dir);
    fs::write(&file, INSTALLED).unwrap();
    let avance = skill(&dir, "tsuba-avance");
    let out = run_in(&dir, "desinstalar", Some("n\n"), "en_US.UTF-8");
    assert!(out.status.success(), "{}", text(&out));
    let said = text(&out);
    for dice in ["Apply? [y/N]", "Nothing changed.", "removed:"] {
        assert!(said.contains(dice), "{dice}: {said}");
    }
    assert!(!said.contains("Aplicar"), "{said}");
    assert_eq!(fs::read_to_string(&file).unwrap(), INSTALLED);

    let out = run_in(&dir, "desinstalar", Some("y\n"), "en_US.UTF-8");
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(fs::read_to_string(&file).unwrap(), SAMPLE);
    assert!(!avance.exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_usage_follows_the_language() {
    let dir = scratch("uso");
    let es = run_in(&dir, "otra-cosa", None, "es_MX.UTF-8");
    assert_eq!(es.status.code(), Some(2));
    let en = run_in(&dir, "otra-cosa", None, "en_US.UTF-8");
    assert_eq!(en.status.code(), Some(2));
    let (es, en) = (text(&es), text(&en));
    assert!(es.starts_with("uso: tsuba-agentes"), "{es}");
    assert!(en.starts_with("usage: tsuba-agentes"), "{en}");
    assert!(es.contains("lo de antes"), "{es}");
    assert!(en.contains("old setup"), "{en}");
    for uso in [&es, &en] {
        assert!(uso.contains("\n  desinstalar: "), "{uso}");
        // `instalar` ya no se ofrece.
        assert!(!uso.contains("instalar |"), "{uso}");
        assert!(!uso.contains("\n  instalar"), "{uso}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_bad_file_is_never_touched() {
    let dir = scratch("roto");
    let file = settings(&dir);
    let bad = "{\n  \"model\": \"opus\",\n  \"x\": tru\n}\n";
    fs::write(&file, bad).unwrap();
    for (lang, dice, cual, no) in [
        (
            "es_MX.UTF-8",
            "línea 3",
            "No cambié settings.json.",
            "Aplicar",
        ),
        (
            "en_US.UTF-8",
            "line 3",
            "I didn't change settings.json.",
            "línea",
        ),
    ] {
        let out = run_in(&dir, "desinstalar", Some("s\ny\n"), lang);
        assert!(!out.status.success());
        assert!(text(&out).contains(dice), "{}", text(&out));
        assert!(text(&out).contains(cual), "{}", text(&out));
        assert!(!text(&out).contains(no), "{}", text(&out));
        assert!(!text(&out).contains("[y/N]"), "{}", text(&out));
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
        assert!(backups(&dir).is_empty());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_tsuba_line_with_your_keys_is_not_nothing() {
    // (A) La línea de Tsuba sin original, con una clave de la persona: no hay plan que la quite, pero tampoco se puede
    // decir que no quedó nada.
    let dir = scratch("linea-con-claves");
    let file = settings(&dir);
    let linea = r#"{
  "statusLine": {
    "type": "command",
    "command": "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes linea",
    "padding": 2
  }
}
"#;
    fs::write(&file, linea).unwrap();
    for (lang, nota, dice, no) in [
        (
            "es_MX.UTF-8",
            "claves que Tsuba no puso",
            "No queda nada que yo pueda quitar.",
            "No quedó nada de antes",
        ),
        (
            "en_US.UTF-8",
            "keys Tsuba didn't put there",
            "Nothing is left that I can remove.",
            "Nothing is left from the old setup",
        ),
    ] {
        let out = run_in(&dir, "desinstalar", Some("s\ny\n"), lang);
        assert!(out.status.success(), "{}", text(&out));
        let said = text(&out);
        assert!(said.contains(nota) && said.contains(dice), "{said}");
        assert!(!said.contains(no), "{said}");
        assert!(!said.contains("[s/N]") && !said.contains("[y/N]"), "{said}");
        assert_eq!(fs::read_to_string(&file).unwrap(), linea);
        assert!(backups(&dir).is_empty());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_tsuba_line_with_your_keys_is_said_with_a_skill_too() {
    // (A) con un skill que mover: la nota sale antes de preguntar, y la línea se queda.
    let dir = scratch("linea-con-claves-y-skill");
    let file = settings(&dir);
    let linea = r#"{
  "statusLine": {
    "type": "command",
    "command": "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes linea",
    "padding": 2
  }
}
"#;
    fs::write(&file, linea).unwrap();
    let avance = skill(&dir, "tsuba-avance");
    for (lang, nota, pregunta) in [
        ("es_MX.UTF-8", "claves que Tsuba no puso", "¿Aplicar? [s/N]"),
        ("en_US.UTF-8", "keys Tsuba didn't put there", "Apply? [y/N]"),
    ] {
        let out = run_in(&dir, "desinstalar", Some("n\n"), lang);
        assert!(out.status.success(), "{}", text(&out));
        let said = text(&out);
        let at = said.find(nota).expect(&said);
        assert!(at < said.find(pregunta).expect(&said), "{said}");
        assert!(said.contains(&avance.display().to_string()), "{said}");
        assert!(avance.exists());
    }
    let out = run(&dir, "desinstalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    assert!(!avance.exists());
    assert_eq!(fs::read_to_string(&file).unwrap(), linea);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_copy_another_hook_calls_is_not_nothing() {
    // (B) Un hook que Tsuba no reconoce llama a la copia de `~/.local/bin`: se queda, y se dice por qué.
    let dir = scratch("copia-queda");
    let file = settings(&dir);
    let ajeno = r#"{
  "statusLine": {
    "type": "command",
    "command": "bash ~/mi-linea.sh"
  },
  "hooks": {
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "~/.local/bin/tsuba-agentes otra-cosa"
          }
        ]
      }
    ]
  }
}
"#;
    fs::write(&file, ajeno).unwrap();
    let copia = dir.join("home/.local/bin/tsuba-agentes");
    fs::create_dir_all(copia.parent().unwrap()).unwrap();
    fs::write(&copia, "#!/bin/sh\n").unwrap();
    for (lang, queda, dice, no) in [
        (
            "es_MX.UTF-8",
            "se queda: la llama un hook Stop",
            "No queda nada que yo pueda quitar.",
            "No quedó nada de antes",
        ),
        (
            "en_US.UTF-8",
            "stays: a Stop hook calls it",
            "Nothing is left that I can remove.",
            "Nothing is left from the old setup",
        ),
    ] {
        let out = run_in(&dir, "desinstalar", Some("s\ny\n"), lang);
        assert!(out.status.success(), "{}", text(&out));
        let said = text(&out);
        assert!(said.contains(queda) && said.contains(dice), "{said}");
        assert!(said.contains(&copia.display().to_string()), "{said}");
        assert!(!said.contains(no), "{said}");
        // Que la línea de la persona no sea la de Tsuba es lo de siempre: no se dice.
        assert!(
            !said.contains("Tsuba left") && !said.contains("dejó Tsuba"),
            "{said}"
        );
        assert!(!said.contains("[s/N]") && !said.contains("[y/N]"), "{said}");
        assert_eq!(fs::read_to_string(&file).unwrap(), ajeno);
        assert!(copia.exists());
        assert!(backups(&dir).is_empty());
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_file_stays_missing() {
    let dir = scratch("sin-archivo");
    fs::remove_dir_all(dir.join("claude")).unwrap();
    let out = run(&dir, "desinstalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("No quedó nada de antes"),
        "{}",
        text(&out)
    );
    assert!(!dir.join("claude").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_linked_settings_stays_a_link() {
    // Muchos guardan su settings.json en un repo de dotfiles y lo enlazan: se escribe el archivo de verdad.
    let dir = scratch("enlace");
    let real = dir.join("dotfiles-settings.json");
    fs::write(&real, INSTALLED).unwrap();
    std::os::unix::fs::symlink(&real, settings(&dir)).unwrap();
    let out = run(&dir, "desinstalar", Some("s\n"));
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        fs::symlink_metadata(settings(&dir))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(&real).unwrap(), SAMPLE);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_dangling_link_is_never_replaced() {
    // M8.2: el enlace apunta a un archivo que no existe; escribir ahí cambiaría el enlace por un archivo.
    let dir = scratch("enlace-roto");
    let real = dir.join("dotfiles/settings.json");
    std::os::unix::fs::symlink(&real, settings(&dir)).unwrap();
    for (lang, dice) in [
        ("es_MX.UTF-8", "que no existe"),
        ("en_US.UTF-8", "which doesn't exist"),
    ] {
        let out = run_in(&dir, "desinstalar", Some("s\ny\n"), lang);
        assert!(!out.status.success(), "{}", text(&out));
        assert!(text(&out).contains(dice), "{}", text(&out));
        assert!(!text(&out).contains("[s/N]"), "{}", text(&out));
        assert!(!text(&out).contains("[y/N]"), "{}", text(&out));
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
