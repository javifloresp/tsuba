//! `tsuba-agentes taisho`: el binario de verdad, con la casa y la carpeta de estado en una temporal. Nunca la de quien
//! corre las pruebas.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// Una carpeta propia y corta (la ruta de un socket no pasa de 104 bytes en la Mac).
struct Casa(PathBuf);

impl Casa {
    fn new(name: &str) -> Casa {
        let dir = PathBuf::from(format!("/tmp/tst-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Casa(dir)
    }

    /// Con el mando «kiosko» de la sesión «ana», que lleva el plan «uno». De ella y de las demás se sabe su contexto.
    fn con_mando(name: &str) -> Casa {
        let casa = Casa::new(name);
        for yo in ["ana", "beto", "caro"] {
            casa.captura(yo, Some(0.1));
        }
        bien(&casa.taisho("ana", &["--mando", "kiosko"], CONTRATO), "");
        casa
    }

    /// `tsuba-agentes <args>` de la sesión `yo`, en la carpeta de la casa y fuera de un panel de Tsuba, aunque las
    /// pruebas corran en uno.
    fn comando(&self, yo: &str, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
        cmd.args(args)
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .env("XDG_STATE_HOME", self.0.join("estado"))
            .env("CLAUDE_CONFIG_DIR", self.0.join("claude"))
            .env("CODEX_HOME", self.0.join("codex"))
            .env("CLAUDE_CODE_SESSION_ID", yo)
            .env_remove("TSUBA_PANE")
            .env_remove("TSUBA_STATE_DIR")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn lanza(&self, yo: &str, args: &[&str]) -> Child {
        let args: Vec<&str> = std::iter::once("taisho")
            .chain(args.iter().copied())
            .collect();
        self.comando(yo, &args).spawn().unwrap()
    }

    fn taisho(&self, yo: &str, args: &[&str], stdin: &str) -> Output {
        acaba(self.lanza(yo, args), stdin)
    }

    /// Lo que su línea de estado dejó de la sesión `yo`.
    fn captura(&self, yo: &str, usado: Option<f32>) {
        let dir = self.estado().join("agentes/lineas");
        fs::create_dir_all(&dir).unwrap();
        let c = json!({"session": yo, "model": "Opus", "ctx_used": usado});
        fs::write(dir.join(format!("{yo}.json")), c.to_string()).unwrap();
    }

    fn estado(&self) -> PathBuf {
        self.0.join("estado/tsuba")
    }

    fn mando(&self) -> Value {
        let path = self.estado().join("taisho/kiosko.json");
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }
}

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const CONTRATO: &str = r#"{"title":"Kiosko","plans":["uno"]}"#;

fn acaba(mut child: Child, stdin: &str) -> Output {
    let mut input = child.stdin.take().unwrap();
    // Solo una forma lee el stdin: las demás pueden haberse ido.
    let _ = input.write_all(stdin.as_bytes());
    drop(input);
    child.wait_with_output().unwrap()
}

fn texto(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Salió con 0, sin errores y diciendo `dice`.
fn bien(out: &Output, dice: &str) {
    assert_eq!(
        (out.status.code(), texto(&out.stderr), texto(&out.stdout)),
        (Some(0), String::new(), dice.to_owned())
    );
}

#[test]
fn the_command_writes_the_mando() {
    let casa = Casa::con_mando("crea");
    let m = casa.mando();
    assert_eq!(
        (&m["title"], &m["session"], &m["plans"]),
        (&json!("Kiosko"), &json!("ana"), &json!(["uno"]))
    );
    let root = fs::canonicalize(&casa.0).unwrap();
    assert_eq!(m["root"], json!(root));
    // Solo para su usuario.
    let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let dir = casa.estado().join("taisho");
    assert_eq!((modo(&dir.join("kiosko.json")), modo(&dir)), (0o600, 0o700));

    // Otra sesión no lo cambia.
    let out = casa.taisho("beto", &["--mando", "kiosko"], CONTRATO);
    assert_eq!(
        (out.status.code(), texto(&out.stdout)),
        (Some(1), String::new())
    );
    assert!(texto(&out.stderr).contains("ya es de otra sesión"));
    assert_eq!(casa.mando(), m);
}

#[test]
fn only_one_takes_the_command() {
    let casa = Casa::con_mando("uno-solo");
    fs::write(casa.0.join("t.md"), "").unwrap();
    let relevo = casa.lanza("ana", &["--mando", "kiosko", "--relevo", "t.md"]);
    espera(|| casa.mando()["relevo"].is_object());
    let salidas = thread::scope(|s| {
        ["beto", "caro"]
            .map(|yo| {
                let casa = &casa;
                s.spawn(move || casa.taisho(yo, &["--mando", "kiosko", "--tomar"], ""))
            })
            .map(|h| h.join().unwrap())
    });
    let mut codigos = salidas.each_ref().map(|o| o.status.code());
    codigos.sort();
    assert_eq!(codigos, [Some(0), Some(1)]);
    let m = casa.mando();
    assert_eq!(m["antes"], json!(["ana"]));
    let gano = usize::from(salidas[1].status.success());
    assert_eq!(m["session"], ["beto", "caro"][gano]);
    // Quien lo ofrecía se entera.
    bien(
        &acaba(relevo, ""),
        "El mando «kiosko» ya es de otra sesión. No sigas.\n",
    );
}

#[test]
fn the_offer_waits_for_a_choice() {
    let casa = Casa::con_mando("ofrece");
    fs::write(casa.0.join("t.md"), "# Sigue la tarea 3").unwrap();
    // Con una ruta relativa, la que se guarda es absoluta.
    let relevo = casa.lanza("ana", &["--mando", "kiosko", "--relevo", "t.md"]);
    espera(|| casa.mando()["relevo"].is_object());
    let m = casa.mando();
    let ruta = m["relevo"]["traspaso"].as_str().unwrap();
    assert!(
        Path::new(ruta).is_absolute() && ruta.ends_with("/t.md"),
        "{ruta}"
    );
    let dir = casa.estado().join("taisho/eleccion");
    fs::create_dir_all(&dir).unwrap();
    let e = json!({"desde": m["relevo"]["desde"], "at": m["relevo"]["desde"],
        "a": {"t": "agente", "session": "beto", "name": "barra", "dir": "/r/kiosko-api"}});
    // Entero o nada, como lo escribe el plugin.
    fs::write(dir.join("e.tmp"), e.to_string()).unwrap();
    fs::rename(dir.join("e.tmp"), dir.join("kiosko.json")).unwrap();
    bien(
        &acaba(relevo, ""),
        &format!(
            "Pásale el mando a «barra» con SendMessage:\nToma el mando kiosko con el skill tsuba:taisho. Traspaso: {ruta}\n"
        ),
    );
}

#[test]
fn with_nobody_free_the_offer_keeps_waiting() {
    let casa = Casa::con_mando("nadie-libre");
    fs::write(casa.0.join("t.md"), "").unwrap();
    let mut relevo = casa.lanza("ana", &["--mando", "kiosko", "--relevo", "t.md"]);
    espera(|| casa.mando()["relevo"].is_object());
    let m = casa.mando();
    // Lo que escribe el plugin si nadie puede tomarlo.
    let dir = casa.estado().join("taisho/eleccion");
    fs::create_dir_all(&dir).unwrap();
    let nadie =
        json!({"desde": m["relevo"]["desde"], "at": m["relevo"]["desde"], "a": {"t": "nadie"}});
    fs::write(dir.join("e.tmp"), nadie.to_string()).unwrap();
    fs::rename(dir.join("e.tmp"), dir.join("kiosko.json")).unwrap();
    espera(|| {
        relevo.try_wait().unwrap().is_some()
            || casa.mando()["relevo"]["desde"] != m["relevo"]["desde"]
    });
    assert!(relevo.try_wait().unwrap().is_none(), "terminó");
    assert!(!dir.join("kiosko.json").exists());
    // Sigue atento: otra sesión lo toma, y es lo único que dice.
    bien(
        &casa.taisho("beto", &["--mando", "kiosko", "--tomar"], ""),
        &format!(
            "Tienes el mando «kiosko». Traspaso: {}\n",
            m["relevo"]["traspaso"].as_str().unwrap()
        ),
    );
    bien(
        &acaba(relevo, ""),
        "El mando «kiosko» ya es de otra sesión. No sigas.\n",
    );
}

#[test]
fn the_watch_tells_what_it_saw() {
    let casa = Casa::con_mando("vigila");
    casa.captura("ana", Some(0.85));
    bien(
        &casa.taisho("ana", &["--mando", "kiosko", "--vigila"], ""),
        &format!(
            "Te queda 15 % de contexto. Escribe el traspaso en {}/taisho/kiosko.md y corre --relevo.\n",
            casa.estado().display()
        ),
    );
    // Con contexto de sobra sigue esperando.
    casa.captura("ana", Some(0.5));
    let mut child = casa.lanza("ana", &["--mando", "kiosko", "--vigila"]);
    thread::sleep(Duration::from_millis(500));
    let sigue = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    let _ = child.wait();
    assert!(sigue);
}

#[test]
fn without_a_status_line_it_says_the_watch_is_blind() {
    const AVISO: &str = "No sé cuánto contexto usa esta sesión, así que --vigila no te avisará cuando quede poco.\n\
        La persona lo arregla si abre Claude Code con `claude` en un panel de Tsuba.\n";
    let casa = Casa::new("a-ciegas");
    let guarda = || casa.taisho("ana", &["--mando", "kiosko"], CONTRATO);
    let toma = |yo: &str| casa.taisho(yo, &["--mando", "kiosko", "--tomar", "--sin-relevo"], "");
    bien(&guarda(), AVISO);
    // Cambiar el que ya es suyo no lo repite.
    bien(&guarda(), "");
    bien(
        &toma("beto"),
        &format!("Tienes el mando «kiosko».\n{AVISO}"),
    );
    // Tampoco sirve una que no se entiende.
    casa.captura("ana", None);
    let captura = casa.estado().join("agentes/lineas/ana.json");
    fs::write(&captura, "{").unwrap();
    bien(&toma("ana"), &format!("Tienes el mando «kiosko».\n{AVISO}"));
    // Una sesión recién abierta todavía no dice su contexto: es normal.
    casa.captura("ana", None);
    bien(&toma("ana"), "Tienes el mando «kiosko».\n");
    fs::remove_file(casa.estado().join("taisho/kiosko.json")).unwrap();
    bien(&guarda(), "");

    // Con un traspaso, el aviso va después de su ruta.
    fs::write(casa.0.join("t.md"), "").unwrap();
    let relevo = casa.lanza("ana", &["--mando", "kiosko", "--relevo", "t.md"]);
    espera(|| casa.mando()["relevo"].is_object());
    let m = casa.mando();
    let ruta = m["relevo"]["traspaso"].as_str().unwrap();
    bien(
        &casa.taisho("beto", &["--mando", "kiosko", "--tomar"], ""),
        &format!("Tienes el mando «kiosko». Traspaso: {ruta}\n{AVISO}"),
    );
    acaba(relevo, "");
}

#[test]
fn a_former_taisho_no_longer_reports() {
    let casa = Casa::con_mando("ya-no");
    let plan = r#"{"plans":[{"name":"Uno","tasks":[{"n":1,"state":"pending"}]}]}"#;
    let avance = |yo: &str, args: &[&str]| {
        let args: Vec<&str> = ["avance", "--plan"].iter().chain(args).copied().collect();
        acaba(casa.comando(yo, &args).spawn().unwrap(), plan)
    };
    let lee = |id: &str| fs::read_to_string(casa.estado().join(format!("avance/{id}.json")));
    bien(&avance("ana", &["uno"]), "");
    let toma = |yo: &str| {
        let out = casa.taisho(yo, &["--mando", "kiosko", "--tomar", "--sin-relevo"], "");
        bien(&out, "Tienes el mando «kiosko».\n");
    };
    toma("beto");
    let antes = lee("uno").unwrap();
    for args in [&["uno"][..], &["uno", "--n", "1", "--state", "approved"]] {
        let out = avance("ana", args);
        // Sale 0, como con todo lo que `avance` no puede.
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(
            texto(&out.stderr),
            "tsuba-agentes avance: El mando «kiosko» ya es de otra sesión. No sigas.\n"
        );
        assert_eq!(lee("uno").unwrap(), antes);
    }
    // Quien manda sí, y quien corre un plan sin haber mandado también. Y la de antes, en un plan que el mando no lleva.
    bien(&avance("beto", &["uno"]), "");
    bien(&avance("caro", &["uno"]), "");
    bien(&avance("ana", &["otro"]), "");
    // De vuelta al mando, también.
    toma("ana");
    bien(&avance("ana", &["uno"]), "");
    assert!(lee("uno").unwrap().contains("\"ana\""));
}

#[test]
fn an_id_never_leaves_its_folder() {
    let casa = Casa::new("id");
    for id in ["../x", "/tmp/x", "a/b", "..", "", "con espacio", "a.b"] {
        for forma in [&[][..], &["--vigila"], &["--tomar", "--sin-relevo"]] {
            let args: Vec<&str> = ["--mando", id].iter().chain(forma).copied().collect();
            let out = casa.taisho("ana", &args, CONTRATO);
            assert_eq!(out.status.code(), Some(2), "{args:?}");
            assert!(texto(&out.stderr).contains("--mando"), "{args:?}");
        }
    }
    assert_eq!(fs::read_dir(&casa.0).unwrap().count(), 0);
}

#[test]
fn arguments_it_does_not_understand_are_an_error() {
    let casa = Casa::new("argumentos");
    for args in [
        &[][..],
        &["--mando"],
        &["--vigila"],
        &["--mando", "a", "--relevo"],
        &["--mando", "a", "--sin-relevo"],
        &["--mando", "a", "--vigila", "--sin-relevo"],
        &["--mando", "a", "--vigila", "--tomar"],
        &["--mando", "a", "--otro"],
    ] {
        let out = casa.taisho("ana", args, CONTRATO);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            texto(&out.stderr).contains("uso: tsuba-agentes taisho"),
            "{args:?}"
        );
    }
    assert_eq!(fs::read_dir(&casa.0).unwrap().count(), 0);
}

#[test]
fn what_it_cannot_do_is_said_and_exits_with_one() {
    let casa = Casa::con_mando("no-puede");
    let antes = casa.mando();
    for (args, dice) in [
        (&["--mando", "nadie", "--vigila"][..], "«nadie»"),
        (&["--mando", "nadie", "--tomar"], "«nadie»"),
        (&["--mando", "kiosko"], "contrato"),
        (&["--mando", "kiosko", "--tomar"], "--sin-relevo"),
        (&["--mando", "kiosko", "--relevo", "nada.md"], "nada.md"),
    ] {
        let out = casa.taisho("ana", args, "no es json");
        assert_eq!(
            (out.status.code(), out.stdout.len()),
            (Some(1), 0),
            "{args:?}"
        );
        let err = texto(&out.stderr);
        assert!(err.contains(dice), "{args:?}: {err}");
    }
    // Sin la sesión de Claude Code no se sabe quién manda: ninguna forma sigue.
    for forma in [
        &[][..],
        &["--vigila"],
        &["--relevo", "t.md"],
        &["--tomar", "--sin-relevo"],
    ] {
        let args: Vec<&str> = ["taisho", "--mando", "kiosko"]
            .iter()
            .chain(forma)
            .copied()
            .collect();
        let vacia = casa.comando("", &args);
        let mut ninguna = casa.comando("", &args);
        ninguna.env_remove("CLAUDE_CODE_SESSION_ID");
        for mut cmd in [vacia, ninguna] {
            let out = acaba(cmd.spawn().unwrap(), CONTRATO);
            assert_eq!(out.status.code(), Some(1), "{args:?}");
            assert!(texto(&out.stderr).contains("CLAUDE_CODE_SESSION_ID"));
        }
    }
    assert_eq!(casa.mando(), antes);
}

#[test]
fn each_change_touches_the_socket() {
    use std::os::unix::net::UnixListener;

    let casa = Casa::new("toca");
    casa.captura("ana", None);
    let agentes = casa.estado().join("agentes");
    fs::create_dir_all(&agentes).unwrap();
    let listener = UnixListener::bind(agentes.join("avance.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    bien(&casa.taisho("ana", &["--mando", "kiosko"], CONTRATO), "");
    assert!(listener.accept().is_ok());
    casa.taisho(
        "beto",
        &["--mando", "kiosko", "--tomar", "--sin-relevo"],
        "",
    );
    assert!(listener.accept().is_ok());
    // Si no guardó nada, no hay qué releer.
    casa.taisho("ana", &["--mando", "kiosko"], CONTRATO);
    assert!(listener.accept().is_err());
}

/// Hasta que pase `algo`, sin esperar de más.
fn espera(mut algo: impl FnMut() -> bool) {
    let t = Instant::now();
    while !algo() {
        assert!(t.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(20));
    }
}
