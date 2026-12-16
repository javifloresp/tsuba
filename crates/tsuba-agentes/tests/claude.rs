//! El `claude` mínimo: los binarios de verdad (`claude` y `tsuba-agentes`) copiados a una carpeta temporal y un
//! `claude` falso que anota sus argumentos y su entorno. Nunca el `claude` de la Mac ni el `~/.claude` de nadie.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// Una carpeta propia y vacía: las pruebas corren en paralelo.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tsuba-claude-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Una carpeta de Tsuba en `dir`: el `claude` mínimo y `tsuba-agentes`, copiados.
fn tsuba(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_claude"), dir.join("claude")).unwrap();
    fs::copy(
        env!("CARGO_BIN_EXE_tsuba-agentes"),
        dir.join("tsuba-agentes"),
    )
    .unwrap();
}

/// El `claude` falso en `path`: escribe `$0` y cada argumento en su renglón en `<su carpeta>/../llamada`, y
/// `TSUBA_LINEA_FUENTES` (o «sin») en `<su carpeta>/../fuentes`, y sale con 7.
fn falso(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let llamada = path.parent().unwrap().parent().unwrap().join("llamada");
    fs::write(
        path,
        format!(
            "#!/bin/sh\n{{ printf '%s\\n' \"$0\" \"$@\"; }} > '{}'\nprintf '%s' \"${{TSUBA_LINEA_FUENTES-sin}}\" > '{}'\nexit 7\n",
            llamada.display(),
            llamada.with_file_name("fuentes").display()
        ),
    )
    .unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Lo que recibió el falso: `$0` y sus argumentos.
fn llamada(raiz: &Path) -> Vec<String> {
    fs::read_to_string(raiz.join("llamada"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// `<carpeta de Tsuba>/claude <args>` con este `PATH`, en `raiz/proyecto`, con `HOME`, `CLAUDE_CONFIG_DIR` y
/// `TSUBA_STATE_DIR` (`raiz/estado`) dentro de `raiz`.
fn claude(raiz: &Path, tsuba: &Path, path: &[&Path], args: &[&str]) -> Output {
    claude_con(raiz, tsuba, path, args, &[])
}

/// Como `claude`, con más variables en el entorno.
fn claude_con(
    raiz: &Path,
    tsuba: &Path,
    path: &[&Path],
    args: &[&str],
    mas: &[(&str, &str)],
) -> Output {
    let proyecto = raiz.join("proyecto");
    fs::create_dir_all(&proyecto).unwrap();
    Command::new(tsuba.join("claude"))
        .args(args)
        .current_dir(&proyecto)
        .env_clear()
        .env("PATH", std::env::join_paths(path).unwrap())
        .env("HOME", raiz.join("home"))
        .env("CLAUDE_CONFIG_DIR", raiz.join("claude"))
        .env("TSUBA_STATE_DIR", raiz.join("estado"))
        .env("LANG", "es_MX.UTF-8")
        .envs(mas.iter().copied())
        .output()
        .unwrap()
}

/// El JSON del `--settings` que recibió el falso.
fn settings(llamada: &[String]) -> Value {
    assert_eq!(llamada[1], "--settings", "{llamada:?}");
    serde_json::from_str(&llamada[2]).unwrap()
}

#[test]
fn the_minimal_claude_reaches_the_real_one() {
    let raiz = scratch("llega");
    let app = raiz.join("app");
    tsuba(&app);
    let real = raiz.join("bin/claude");
    falso(&real);
    let out = claude(
        &raiz,
        &app,
        &[&app, real.parent().unwrap()],
        &["-p", "hola"],
    );
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let ll = llamada(&raiz);
    // `$0` es la ruta del real; luego un solo `--settings` con la línea de Tsuba, y lo de la persona.
    assert_eq!(ll[0], real.to_str().unwrap());
    let command = settings(&ll)["statusLine"]["command"]
        .as_str()
        .unwrap()
        .to_owned();
    let agentes = fs::canonicalize(app.join("tsuba-agentes")).unwrap();
    assert_eq!(command, format!("{} linea", agentes.display()));
    assert_eq!(ll[3..], ["-p", "hola"]);

    // Un subcomando que se rompe con `--settings` llega tal cual.
    let out = claude(
        &raiz,
        &app,
        &[&app, real.parent().unwrap()],
        &["attach", "a1"],
    );
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert_eq!(llamada(&raiz)[1..], ["attach", "a1"]);

    // Un `--settings` que Tsuba no lee también: el real dice qué tiene.
    let out = claude(
        &raiz,
        &app,
        &[&app, real.parent().unwrap()],
        &["--settings", "/no/existe.json"],
    );
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert_eq!(llamada(&raiz)[1..], ["--settings", "/no/existe.json"]);
    let _ = fs::remove_dir_all(&raiz);
}

#[test]
fn two_real_tsubas_never_loop() {
    // La app y una build de desarrollo, las dos con el `claude` mínimo de verdad, delante del real; y un enlace al
    // mínimo en otra carpeta.
    let raiz = scratch("dos");
    let app = raiz.join("Tsuba.app/Contents/MacOS");
    let dev = raiz.join("tsuba/target/release");
    tsuba(&app);
    tsuba(&dev);
    let enlace = raiz.join("enlace");
    fs::create_dir_all(&enlace).unwrap();
    symlink(dev.join("claude"), enlace.join("claude")).unwrap();
    let real = raiz.join("bin/claude");
    falso(&real);
    for desde in [&app, &dev] {
        let out = claude(
            &raiz,
            desde,
            &[&enlace, &app, &dev, real.parent().unwrap()],
            &["-c"],
        );
        assert_eq!(out.status.code(), Some(7), "{out:?}");
        assert_eq!(llamada(&raiz)[0], real.to_str().unwrap());
    }
    let _ = fs::remove_dir_all(&raiz);
}

#[test]
fn an_old_claude_is_warned_and_still_runs() {
    let raiz = scratch("viejo");
    let app = raiz.join("app");
    tsuba(&app);
    let version = raiz.join("versions/2.1.100");
    falso(&version);
    let bin = raiz.join("bin");
    fs::create_dir_all(&bin).unwrap();
    symlink(&version, bin.join("claude")).unwrap();
    let out = claude(&raiz, &app, &[&app, &bin], &["-c"]);
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("2.1.100") && err.contains("2.1.280"), "{err}");
    assert_eq!(llamada(&raiz)[3..], ["-c"]);

    // Con la mínima o más, nada.
    let version = raiz.join("versions/2.1.280");
    falso(&version);
    fs::remove_file(bin.join("claude")).unwrap();
    symlink(&version, bin.join("claude")).unwrap();
    let out = claude(&raiz, &app, &[&app, &bin], &["-c"]);
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let _ = fs::remove_dir_all(&raiz);
}

#[test]
fn without_a_real_claude_it_says_so() {
    let raiz = scratch("sin");
    let app = raiz.join("app");
    tsuba(&app);
    let out = claude(&raiz, &app, &[&app], &["-p", "hola"]);
    assert_eq!(out.status.code(), Some(127), "{out:?}");
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(err.lines().count(), 1, "{err}");
    assert!(err.contains("claude"), "{err}");
    assert!(out.stdout.is_empty());

    // Sin `tsuba-agentes` junto al mínimo: 126 y una línea.
    fs::remove_file(app.join("tsuba-agentes")).unwrap();
    let out = claude(&raiz, &app, &[&app], &[]);
    assert_eq!(out.status.code(), Some(126), "{out:?}");
    assert_eq!(String::from_utf8(out.stderr).unwrap().lines().count(), 1);
    let _ = fs::remove_dir_all(&raiz);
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
    let raiz = scratch("intacta");
    let app = raiz.join("app");
    tsuba(&app);
    let real = raiz.join("bin/claude");
    falso(&real);
    let carpeta = raiz.join("claude");
    fs::create_dir_all(carpeta.join("projects/-r")).unwrap();
    fs::write(
        carpeta.join("settings.json"),
        r#"{"statusLine":{"type":"command","command":"printf global","padding":1}}"#,
    )
    .unwrap();
    fs::write(
        carpeta.join(".claude.json"),
        r#"{"oauthAccount":{"accountUuid":"acc-1","displayName":"Ana"},"projects":{}}"#,
    )
    .unwrap();
    fs::write(carpeta.join("projects/-r/s-1.jsonl"), "{}\n").unwrap();
    let proyecto = raiz.join("proyecto");
    fs::create_dir_all(proyecto.join(".claude")).unwrap();
    fs::write(
        proyecto.join(".claude/settings.json"),
        r#"{"statusLine":{"type":"command","command":"printf kiosko-api","padding":3}}"#,
    )
    .unwrap();
    let antes = (snapshot(&carpeta), snapshot(&proyecto));

    let out = claude(&raiz, &app, &[&app, real.parent().unwrap()], &["-c"]);
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    // La línea del proyecto da su `padding`; su comando lo busca `linea` en cada llamada.
    let line = &settings(&llamada(&raiz))["statusLine"];
    assert_eq!(line["padding"], 3, "{line}");
    assert!(
        line["command"].as_str().unwrap().ends_with(" linea"),
        "{line}"
    );
    assert_eq!((snapshot(&carpeta), snapshot(&proyecto)), antes);
    let _ = fs::remove_dir_all(&raiz);
}

#[test]
fn the_minimal_claude_carries_the_mark() {
    // Sin la marca, `tsuba-agentes` no lo reconocería en otra carpeta (claude::MARCA).
    let bytes = fs::read(env!("CARGO_BIN_EXE_claude")).unwrap();
    let marca = b"tsuba:claude-minimo:9c1e";
    assert!(bytes.windows(marca.len()).any(|w| w == marca));
}

#[test]
fn a_loop_is_cut_even_if_the_mark_is_missed() {
    // Un `claude` falso que se reemplaza por el mínimo, en el mismo proceso: como un mínimo sin marca. Sale con 127,
    // no da vueltas.
    let raiz = scratch("vuelta");
    let app = raiz.join("app");
    tsuba(&app);
    let otro = raiz.join("bin/claude");
    fs::create_dir_all(otro.parent().unwrap()).unwrap();
    fs::write(
        &otro,
        format!(
            "#!/bin/sh\nexec '{}' \"$@\"\n",
            app.join("claude").display()
        ),
    )
    .unwrap();
    fs::set_permissions(&otro, fs::Permissions::from_mode(0o755)).unwrap();
    let out = claude(&raiz, &app, &[&app, otro.parent().unwrap()], &["-c"]);
    assert_eq!(out.status.code(), Some(127), "{out:?}");
    let _ = fs::remove_dir_all(&raiz);
}

#[test]
fn a_settings_file_is_joined_in_a_private_file() {
    // El archivo de la persona puede traer una llave: lo unido no va en los argumentos (cualquiera los ve con `ps`),
    // va en un archivo 0600 de la carpeta de estado de Tsuba, y el `--settings` sigue en su lugar.
    let raiz = scratch("archivo");
    let app = raiz.join("app");
    tsuba(&app);
    let real = raiz.join("bin/claude");
    falso(&real);
    fs::create_dir_all(raiz.join("proyecto")).unwrap();
    fs::write(
        raiz.join("proyecto/mio.json"),
        r#"{"env":{"ANTHROPIC_API_KEY":"sk-secreto"},"statusLine":{"type":"command","command":"echo yo"}}"#,
    )
    .unwrap();
    let args = [
        "-p",
        "--add-dir",
        "../lib",
        "--settings",
        "mio.json",
        "di hola",
    ];
    let out = claude(&raiz, &app, &[&app, real.parent().unwrap()], &args);
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    let ll = llamada(&raiz);
    assert!(!ll.iter().any(|a| a.contains("sk-secreto")), "{ll:?}");
    assert_eq!(ll[1..4], ["-p", "--add-dir", "../lib"]);
    assert_eq!(ll[4], "--settings");
    assert_eq!(ll[6], "di hola");
    let unido = PathBuf::from(&ll[5]);
    let dir = raiz.join("estado/agentes/claude");
    assert_eq!(unido.parent(), Some(dir.as_path()));
    let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((modo(&unido), modo(&dir)), (0o600, 0o700));
    let v: Value = serde_json::from_str(&fs::read_to_string(&unido).unwrap()).unwrap();
    assert_eq!(v["env"]["ANTHROPIC_API_KEY"], "sk-secreto");
    let command = v["statusLine"]["command"].as_str().unwrap();
    assert!(command.ends_with(" linea -- 'echo yo'"), "{command}");
    // Otra vez, el mismo archivo: no se acumulan.
    claude(&raiz, &app, &[&app, real.parent().unwrap()], &args);
    assert_eq!(llamada(&raiz)[5], ll[5]);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    // Nada en la carpeta de Claude.
    assert!(!raiz.join("claude").exists());
    let _ = fs::remove_dir_all(&raiz);
}

#[test]
fn the_setting_sources_reach_linea() {
    let raiz = scratch("fuentes");
    let app = raiz.join("app");
    tsuba(&app);
    let real = raiz.join("bin/claude");
    falso(&real);
    fs::create_dir_all(raiz.join("claude")).unwrap();
    fs::write(
        raiz.join("claude/settings.json"),
        r#"{"statusLine":{"type":"command","command":"printf global","padding":1}}"#,
    )
    .unwrap();
    fs::create_dir_all(raiz.join("proyecto/.claude")).unwrap();
    fs::write(
        raiz.join("proyecto/.claude/settings.json"),
        r#"{"statusLine":{"type":"command","command":"printf kiosko-api","padding":3}}"#,
    )
    .unwrap();
    let path = [app.as_path(), real.parent().unwrap()];
    let fuentes = || fs::read_to_string(raiz.join("fuentes")).unwrap();
    // Solo la de la persona: el `padding` es el de la global y `linea` sabe que solo busque ahí.
    let out = claude(&raiz, &app, &path, &["--setting-sources", "user", "-c"]);
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert_eq!(settings(&llamada(&raiz))["statusLine"]["padding"], 1);
    assert_eq!(fuentes(), "user");
    // Sin elegir, todas, aunque el entorno traiga las de una sesión de afuera.
    let out = claude_con(
        &raiz,
        &app,
        &path,
        &["-c"],
        &[("TSUBA_LINEA_FUENTES", "user")],
    );
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert_eq!(settings(&llamada(&raiz))["statusLine"]["padding"], 3);
    assert_eq!(fuentes(), "sin");
    let _ = fs::remove_dir_all(&raiz);
}

#[test]
fn without_a_state_folder_nothing_is_written_in_the_project() {
    // Sin `TSUBA_STATE_DIR`, `XDG_STATE_HOME` ni `HOME`, la carpeta de estado no es absoluta: la unión, que puede
    // traer llaves, no se escribe (quedaría dentro del proyecto) y los argumentos pasan tal cual.
    let raiz = scratch("sin-estado");
    let app = raiz.join("app");
    tsuba(&app);
    let real = raiz.join("bin/claude");
    falso(&real);
    let proyecto = raiz.join("proyecto");
    fs::create_dir_all(&proyecto).unwrap();
    fs::write(
        proyecto.join("mio.json"),
        r#"{"env":{"ANTHROPIC_API_KEY":"sk-secreto"}}"#,
    )
    .unwrap();
    let antes = snapshot(&proyecto);
    let out = Command::new(app.join("claude"))
        .args(["--settings", "mio.json", "-c"])
        .current_dir(&proyecto)
        .env_clear()
        .env(
            "PATH",
            std::env::join_paths([&app, &real.parent().unwrap().to_path_buf()]).unwrap(),
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(7), "{out:?}");
    assert_eq!(llamada(&raiz)[1..], ["--settings", "mio.json", "-c"]);
    assert_eq!(snapshot(&proyecto), antes);
    let _ = fs::remove_dir_all(&raiz);
}
