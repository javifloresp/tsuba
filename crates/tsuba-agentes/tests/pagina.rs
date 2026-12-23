//! `tsuba-agentes pagina` de verdad, contra una app de mentira que escucha en su socket.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tsuba_plugin::pagina::{Pedido, Que, Respuesta, SOCK};

/// Una carpeta propia y corta: la ruta de un socket no pasa de 104 bytes en la Mac.
struct Casa(PathBuf);

impl Casa {
    fn nueva() -> Casa {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = PathBuf::from(format!("/tmp/tsp-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Casa(dir.canonicalize().unwrap())
    }

    /// La app contesta `respuesta` a lo que le pidan; da lo que le pidieron.
    fn contesta(&self, respuesta: Option<Respuesta>) -> thread::JoinHandle<Pedido> {
        let oye = UnixListener::bind(self.0.join(SOCK)).unwrap();
        thread::spawn(move || {
            let (mut conexion, _) = oye.accept().unwrap();
            let mut linea = String::new();
            BufReader::new(&conexion).read_line(&mut linea).unwrap();
            match respuesta {
                Some(r) => writeln!(conexion, "{}", serde_json::to_string(&r).unwrap()).unwrap(),
                // Nunca contesta.
                None => thread::sleep(Duration::from_secs(20)),
            }
            serde_json::from_str(&linea).unwrap()
        })
    }

    fn corre(&self, args: &[&str]) -> Output {
        self.comando(args).output().unwrap()
    }

    fn comando(&self, args: &[&str]) -> Command {
        let mut c = self.agentes("pagina");
        c.args(args);
        c
    }

    fn agentes(&self, sub: &str) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
        c.arg(sub)
            .current_dir(&self.0)
            .env_clear()
            .env("LANG", "es_MX.UTF-8")
            .env("HOME", &self.0)
            .env("TSUBA_STATE_DIR", &self.0)
            .env("TSUBA_PANE", "7-1");
        c
    }
}

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn texto(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn it_asks_for_its_own_pane_from_where_it_runs() {
    let casa = Casa::nueva();
    let app = casa.contesta(Some(Respuesta::Listo {
        dice: "hecho".into(),
    }));
    let salio = casa.corre(&["mocks/a.html"]);
    assert!(salio.status.success());
    assert_eq!(texto(&salio.stdout), "hecho\n");
    let que = Que::Abrir {
        que: "mocks/a.html".into(),
        desde: casa.0.clone(),
    };
    let pane = "7-1".to_owned();
    assert_eq!(app.join().unwrap(), Pedido { pane, que });
}

/// `ir` pide el panel que se le dice, no el suyo: lo corre la barra del escritorio, fuera de Tsuba.
#[test]
fn going_to_a_pane_asks_for_that_pane() {
    let casa = Casa::nueva();
    let ir = |args: &[&str]| {
        casa.agentes("ir")
            .env_remove("TSUBA_PANE")
            .args(args)
            .output()
    };
    assert_eq!(ir(&[]).unwrap().status.code(), Some(2));
    // Tsuba cerrada.
    assert_eq!(ir(&["9-4"]).unwrap().status.code(), Some(1));
    let app = casa.contesta(Some(Respuesta::Listo { dice: "ya".into() }));
    let salio = ir(&["9-4"]).unwrap();
    assert!(salio.status.success());
    assert_eq!(texto(&salio.stdout), "");
    let pane = "9-4".to_owned();
    assert_eq!(app.join().unwrap(), Pedido { pane, que: Que::Ir });
}

#[test]
fn the_capture_is_copied_by_the_command() {
    let casa = Casa::nueva();
    let ruta = casa.0.join("la-de-la-app.png");
    std::fs::write(&ruta, "png").unwrap();
    let app = casa.contesta(Some(Respuesta::Captura { ruta: ruta.clone() }));
    let salio = casa.corre(&["captura", "--a", "mia.png"]);
    assert_eq!(
        texto(&salio.stdout),
        format!("{}\n", casa.0.join("mia.png").display())
    );
    assert_eq!(std::fs::read(casa.0.join("mia.png")).unwrap(), b"png");
    assert_eq!(
        app.join().unwrap().que,
        Que::Captura,
        "a la app no se le dice dónde"
    );

    // Donde no puede escribir, dice dónde está la de la app.
    let casa = Casa::nueva();
    std::fs::write(casa.0.join("x.png"), "png").unwrap();
    let ruta = casa.0.join("x.png");
    casa.contesta(Some(Respuesta::Captura { ruta: ruta.clone() }));
    let salio = casa.corre(&["captura", "--a", "no-hay/mia.png"]);
    assert_eq!(salio.status.code(), Some(1));
    assert!(texto(&salio.stderr).contains(&*ruta.to_string_lossy()));
}

#[test]
fn it_says_when_the_text_was_cut_or_empty() {
    for (dice, cortado, sale, avisa) in [
        ("uno\ndos", true, "uno\ndos\n", "había más"),
        ("uno", false, "uno\n", ""),
        ("", false, "", "vacío"),
    ] {
        let casa = Casa::nueva();
        casa.contesta(Some(Respuesta::Texto {
            texto: dice.into(),
            cortado,
        }));
        let salio = casa.corre(&["consola"]);
        assert!(salio.status.success());
        assert_eq!(texto(&salio.stdout), sale);
        assert!(texto(&salio.stderr).contains(avisa));
    }
}

#[test]
fn every_failure_ends_and_says_what_to_do() {
    let falla = |salio: &Output, dice: &str| {
        let err = texto(&salio.stderr);
        assert_eq!(salio.status.code(), Some(1), "{err}");
        assert!(err.contains(dice), "{err}");
        assert!(salio.stdout.is_empty());
    };
    // Sin la app.
    let casa = Casa::nueva();
    falla(&casa.corre(&["a.html"]), "no está abierta");
    // Con un socket que dejó una que se cerró.
    drop(UnixListener::bind(casa.0.join(SOCK)).unwrap());
    falla(&casa.corre(&["a.html"]), "no está abierta");
    // Fuera de un panel.
    let salio = casa.comando(&["a.html"]).env_remove("TSUBA_PANE").output();
    falla(&salio.unwrap(), "dentro de un panel");
    // Lo que la app no deja.
    let casa = Casa::nueva();
    casa.contesta(Some(Respuesta::No {
        por: "es de la persona".into(),
    }));
    falla(&casa.corre(&["texto"]), "es de la persona");
    // Lo que no se entiende.
    assert_eq!(casa.corre(&[]).status.code(), Some(2));
}

#[test]
fn it_never_hangs() {
    let casa = Casa::nueva();
    casa.contesta(None);
    let desde = Instant::now();
    let salio = casa.corre(&["captura"]);
    assert_eq!(salio.status.code(), Some(1));
    assert!(texto(&salio.stderr).contains("no contestó a tiempo"));
    let tardo = desde.elapsed();
    assert!(tardo < Duration::from_secs(13), "{tardo:?}");
}
