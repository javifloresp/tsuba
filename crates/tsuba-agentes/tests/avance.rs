//! `tsuba-agentes avance`: el binario de verdad, con la casa y la carpeta de estado en una temporal. Nunca la de quien
//! corre las pruebas.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tsuba_plugin::{FromPlugin, PlanCard, ToPlugin, VERSION, decode, encode};

/// Una carpeta propia y corta (la ruta de un socket no pasa de 104 bytes en la Mac).
struct Casa(PathBuf);

impl Casa {
    fn new(name: &str) -> Casa {
        let dir = PathBuf::from(format!("/tmp/tsv-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Casa(dir)
    }

    /// `tsuba-agentes <args>` fuera de un panel de Tsuba y de una sesión de Claude Code, aunque las pruebas corran en
    /// ellos.
    fn comando(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
        cmd.args(args)
            .env("HOME", &self.0)
            .env("XDG_STATE_HOME", self.0.join("estado"))
            .env("CLAUDE_CONFIG_DIR", self.0.join("claude"))
            .env("CODEX_HOME", self.0.join("codex"))
            .env_remove("TSUBA_PANE")
            .env_remove("TSUBA_STATE_DIR")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }

    fn avance(&self, args: &[&str], stdin: &str) -> Output {
        let args: Vec<&str> = std::iter::once("avance")
            .chain(args.iter().copied())
            .collect();
        corre(self.comando(&args), stdin)
    }

    fn archivo(&self, id: &str) -> PathBuf {
        self.0.join(format!("estado/tsuba/avance/{id}.json"))
    }

    fn lee(&self, id: &str) -> Value {
        serde_json::from_slice(&fs::read(self.archivo(id)).unwrap()).unwrap()
    }

    /// Todo lo que hay bajo la casa.
    fn archivos(&self) -> Vec<PathBuf> {
        fn baja(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    baja(&e.path(), out);
                } else {
                    out.push(e.path());
                }
            }
        }
        let mut out = Vec::new();
        baja(&self.0, &mut out);
        out
    }
}

impl Drop for Casa {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn corre(mut cmd: Command, stdin: &str) -> Output {
    let mut child = cmd.spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    // Con un cambio de una tarea no lee el stdin: puede haberse ido.
    let _ = input.write_all(stdin.as_bytes());
    drop(input);
    child.wait_with_output().unwrap()
}

fn errores(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn bien(out: &Output) {
    assert_eq!(out.status.code(), Some(0));
    assert_eq!((errores(out).as_str(), out.stdout.len()), ("", 0));
}

const PLAN: &str = r#"{"title":"Uno","color":"rojo","plans":[{"name":"Uno","worktree":"/r/obra","branch":"obra",
    "tasks":[{"n":1,"title":"a","state":"pending","peso":3},{"n":2,"title":"b","state":"pending"}]}]}"#;

#[test]
fn without_the_plugin_the_command_writes_the_file() {
    let casa = Casa::new("sin-plugin");
    bien(&casa.avance(&["--plan", "2026-12-12-uno"], PLAN));
    let v = casa.lee("2026-12-12-uno");
    assert_eq!(v["plans"][0]["tasks"][0]["title"], "a");
    assert_eq!(v["color"], "rojo", "lo que Tsuba no conoce se queda");
    assert!(
        v["updated"].is_string() && v.get("session").is_none(),
        "{v}"
    );
    // Solo para su usuario, y sin restos.
    let modo = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let archivo = casa.archivo("2026-12-12-uno");
    assert_eq!(
        (modo(&archivo), modo(archivo.parent().unwrap())),
        (0o600, 0o700)
    );
    assert_eq!(casa.archivos(), [archivo]);
}

#[test]
fn a_task_change_updates_one_task() {
    let casa = Casa::new("una-tarea");
    bien(&casa.avance(&["--plan", "a"], PLAN));
    let cambia = |args: &[&str], sesion: Option<&str>| {
        let todos: Vec<&str> = ["avance", "--plan", "a"]
            .iter()
            .chain(args)
            .copied()
            .collect();
        let mut cmd = casa.comando(&todos);
        if let Some(s) = sesion {
            cmd.env("CLAUDE_CODE_SESSION_ID", s);
        }
        bien(&corre(cmd, ""));
        casa.lee("a")
    };
    let v = cambia(&["--n", "1", "--state", "implementing"], Some("s-1"));
    let tarea = &v["plans"][0]["tasks"][0];
    assert_eq!(
        (&tarea["state"], &tarea["peso"]),
        (&json!("implementing"), &json!(3))
    );
    assert!(
        tarea["started"].is_string() && tarea.get("finished").is_none(),
        "{v}"
    );
    assert_eq!(
        (&v["session"], &v["color"]),
        (&json!("s-1"), &json!("rojo"))
    );
    let empezo = tarea["started"].clone();
    assert_eq!(
        v["plans"][0]["tasks"][1],
        json!({"n": 2, "title": "b", "state": "pending"})
    );

    // Detenida, con su nota. Otra sesión (tras un `/clear`) toma el plan.
    let v = cambia(
        &["--n", "1", "--state", "blocked", "--note", "¿A o B?"],
        Some("s-2"),
    );
    assert_eq!(v["plans"][0]["tasks"][0]["note"], "¿A o B?");
    assert_eq!(v["session"], "s-2");

    // Aprobada: su hora y su SHA; la nota se va, y cuándo empezó se queda. Sin sesión, la que tenía.
    let v = cambia(
        &["--n", "1", "--state", "approved", "--sha", "c3d13a1"],
        None,
    );
    let tarea = &v["plans"][0]["tasks"][0];
    assert_eq!(
        (&tarea["started"], &tarea["sha"]),
        (&empezo, &json!("c3d13a1"))
    );
    assert!(
        tarea["finished"].is_string() && tarea.get("note").is_none(),
        "{v}"
    );
    assert_eq!(v["session"], "s-2");

    // Decirlo otra vez no mueve la hora en que terminó.
    let mut viejo = v.clone();
    viejo["plans"][0]["tasks"][0]["finished"] = json!("2026-12-12T10:00:00-07:00");
    fs::write(casa.archivo("a"), viejo.to_string()).unwrap();
    let v = cambia(&["--n", "1", "--state", "approved"], None);
    let tarea = &v["plans"][0]["tasks"][0];
    assert_eq!(tarea["finished"], "2026-12-12T10:00:00-07:00");
    assert_eq!(tarea["sha"], "c3d13a1");

    // Si vuelve a arreglarse, ya no terminó.
    let v = cambia(&["--n", "1", "--state", "fixing"], None);
    assert!(v["plans"][0]["tasks"][0].get("finished").is_none(), "{v}");

    // De vuelta en la fila, tampoco ha empezado; y una hora nula es como no tenerla.
    let mut v = cambia(&["--n", "1", "--state", "pending"], None);
    assert!(v["plans"][0]["tasks"][0].get("started").is_none(), "{v}");
    v["plans"][0]["tasks"][0]["started"] = Value::Null;
    fs::write(casa.archivo("a"), v.to_string()).unwrap();
    let v = cambia(&["--n", "1", "--state", "implementing"], None);
    assert!(v["plans"][0]["tasks"][0]["started"].is_string(), "{v}");
}

#[test]
fn sending_the_whole_plan_again_keeps_its_hours() {
    let casa = Casa::new("otra-vez");
    let plan = |tareas: Value| json!({"plans": [{"name": "Uno", "tasks": tareas}]}).to_string();
    let manda = |tareas: Value| {
        bien(&casa.avance(&["--plan", "a"], &plan(tareas)));
        casa.lee("a")["plans"][0]["tasks"].clone()
    };
    let (a, b, c) = (
        "2026-12-12T09:00:00-07:00",
        "2026-12-12T09:40:00-07:00",
        "2026-12-12T09:50:00-07:00",
    );
    // Las horas que trae se respetan.
    let con_horas = json!([
        {"n": 1, "state": "approved", "started": a, "finished": b, "sha": "c3d13a1"},
        {"n": 2, "state": "implementing", "started": c},
        {"n": 3, "state": "pending"},
    ]);
    assert_eq!(manda(con_horas.clone()), con_horas);
    // Otra vez, sin ellas y con una tarea más en medio: son las que ya tenía.
    let t = manda(json!([
        {"n": 1, "state": "approved"},
        {"n": 4, "state": "pending"},
        {"n": 2, "state": "approved"},
        {"n": 3, "state": "implementing"},
    ]));
    assert_eq!(t[0], con_horas[0]);
    assert_eq!(t[1], json!({"n": 4, "state": "pending"}));
    // La que terminó o empezó entre los dos, ahora.
    assert_eq!(t[2]["started"], c);
    assert!(
        t[2]["finished"].is_string() && t[3]["started"].is_string(),
        "{t}"
    );
    // De una que ya estaba hecha no se sabe cuánto tardó: no se inventa.
    let v = {
        bien(&casa.avance(
            &["--plan", "b"],
            &plan(json!([{"n": 1, "state": "approved"}])),
        ));
        casa.lee("b")
    };
    assert_eq!(
        v["plans"][0]["tasks"][0],
        json!({"n": 1, "state": "approved"})
    );
    // Una sin estado tampoco ha empezado.
    bien(&casa.avance(&["--plan", "c"], &plan(json!([{"n": 1}]))));
    assert_eq!(casa.lee("c")["plans"][0]["tasks"][0], json!({"n": 1}));
    // Ni de una que se aprueba sin haber empezado.
    bien(&casa.avance(&["--plan", "a", "--n", "4", "--state", "approved"], ""));
    let t = &casa.lee("a")["plans"][0]["tasks"][1];
    assert!(
        t.get("started").is_none() && t["finished"].is_string(),
        "{t}"
    );
}

#[test]
fn the_command_touches_the_socket() {
    use std::os::unix::net::UnixListener;

    let casa = Casa::new("toca");
    let agentes = casa.0.join("estado/tsuba/agentes");
    fs::create_dir_all(&agentes).unwrap();
    let listener = UnixListener::bind(agentes.join("avance.sock")).unwrap();
    listener.set_nonblocking(true).unwrap();
    for args in [
        &["--plan", "a"][..],
        &["--plan", "a", "--n", "1", "--state", "approved"],
    ] {
        bien(&casa.avance(args, PLAN));
        assert!(listener.accept().is_ok(), "{args:?}");
    }
    // Si no guardó nada, no hay qué releer.
    casa.avance(&["--plan", "a"], "no es json");
    assert!(listener.accept().is_err());
}

#[test]
fn it_never_saves_more_than_it_reads() {
    let casa = Casa::new("enorme");
    bien(&casa.avance(&["--plan", "a"], PLAN));
    let antes = casa.lee("a");
    // Cabe en el stdin, pero guardado con sus sangrías ya no se leería.
    let nulos = vec!["0"; 300_000].join(",");
    let grande = format!(r#"{{"plans":[{{"name":"Uno"}}],"x":[{nulos}]}}"#);
    assert!(grande.len() < 1 << 20);
    let out = casa.avance(&["--plan", "a"], &grande);
    assert_eq!(out.status.code(), Some(0));
    assert!(errores(&out).contains("1 MiB"), "{}", errores(&out));
    assert_eq!(casa.lee("a"), antes);
}

#[test]
fn what_it_cannot_do_is_said_and_touches_nothing() {
    let casa = Casa::new("no-puede");
    let dos = r#"{"plans":[{"name":"Uno","tasks":[{"n":1}]},{"name":"Dos","tasks":[{"n":1}]}]}"#;
    bien(&casa.avance(&["--plan", "dos"], dos));
    bien(&casa.avance(&["--plan", "uno"], PLAN));
    let antes = (casa.lee("dos"), casa.lee("uno"));
    for (args, stdin, dice) in [
        (
            &["--plan", "dos", "--n", "1", "--state", "approved"][..],
            "",
            "varios planes",
        ),
        (
            &["--plan", "uno", "--n", "9", "--state", "approved"],
            "",
            "tarea 9",
        ),
        (
            &["--plan", "nadie", "--n", "1", "--state", "approved"],
            "",
            "nadie",
        ),
        (&["--plan", "uno"], "no es json", "contrato"),
        (&["--plan", "uno"], r#"{"title":"sin planes"}"#, "contrato"),
        (&["--plan", "uno"], "", "contrato"),
    ] {
        let out = casa.avance(args, stdin);
        // Sale 0: el agente no se detiene por esto.
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert!(errores(&out).contains(dice), "{args:?}: {}", errores(&out));
        assert_eq!((casa.lee("dos"), casa.lee("uno")), antes, "{args:?}");
    }
    assert_eq!(casa.archivos().len(), 2);
}

#[test]
fn a_socket_nobody_answers_does_not_stop_it() {
    use std::os::unix::net::UnixListener;

    let casa = Casa::new("sordo");
    let agentes = casa.0.join("estado/tsuba/agentes");
    fs::create_dir_all(&agentes).unwrap();
    let sock = agentes.join("avance.sock");
    // Uno que escucha pero no atiende, con su cola llena; y luego el archivo que queda cuando su plugin se muere.
    let listener = UnixListener::bind(&sock).unwrap();
    // En Linux, conectarse a una cola llena espera: ahí basta con que nadie atienda.
    let llena = if cfg!(target_os = "macos") { 200 } else { 1 };
    let mut cola: Vec<_> = (0..llena)
        .filter_map(|_| std::os::unix::net::UnixStream::connect(&sock).ok())
        .collect();
    for n in ["1", "2"] {
        let t = std::time::Instant::now();
        bien(&casa.avance(&["--plan", n], PLAN));
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        assert_eq!(casa.lee(n)["title"], "Uno");
        cola.clear();
    }
    drop(listener);
    assert!(sock.exists());
    bien(&casa.avance(&["--plan", "3"], PLAN));
    assert_eq!(casa.lee("3")["title"], "Uno");
}

#[test]
fn an_id_never_leaves_its_folder() {
    let casa = Casa::new("id");
    for id in [
        "../fuera",
        "/tmp/fuera",
        "a/b",
        "..",
        ".oculto",
        "",
        "con espacio",
        "a.b",
    ] {
        let out = casa.avance(&["--plan", id], PLAN);
        assert_eq!(out.status.code(), Some(2), "{id:?}");
        assert!(
            errores(&out).contains("--plan"),
            "{id:?}: {}",
            errores(&out)
        );
        assert!(casa.archivos().is_empty(), "{id:?}");
    }
}

#[test]
fn arguments_it_does_not_understand_are_an_error() {
    let casa = Casa::new("argumentos");
    for args in [
        &[][..],
        &["--plan"],
        &["--n", "1", "--state", "approved"],
        &["--plan", "a", "--n", "1"],
        &["--plan", "a", "--state", "approved"],
        &["--plan", "a", "--n", "uno", "--state", "approved"],
        &["--plan", "a", "--n", "1", "--state", "lista"],
        &["--plan", "a", "--note", "sin tarea"],
        &["--plan", "a", "--otro", "x"],
    ] {
        let out = casa.avance(args, PLAN);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(errores(&out).contains("tsuba-agentes avance"), "{args:?}");
    }
    assert!(casa.archivos().is_empty());
}

#[test]
fn the_state_folder_is_the_one_of_the_pane() {
    // En un panel de una build de desarrollo, la suya y no la de la app instalada.
    let casa = Casa::new("carpeta");
    let mut cmd = casa.comando(&["avance", "--plan", "a"]);
    cmd.env("TSUBA_STATE_DIR", casa.0.join("tsuba-dev"));
    bien(&corre(cmd, PLAN));
    assert_eq!(casa.archivos(), [casa.0.join("tsuba-dev/avance/a.json")]);
}

#[test]
fn two_changes_at_once_both_stay() {
    let casa = Casa::new("a-la-vez");
    let tareas: Vec<Value> = (1..=12)
        .map(|n| json!({"n": n, "state": "pending"}))
        .collect();
    let plan = json!({"plans": [{"name": "Uno", "tasks": tareas}]}).to_string();
    bien(&casa.avance(&["--plan", "a"], &plan));
    thread::scope(|s| {
        for n in 1..=12 {
            let casa = &casa;
            s.spawn(move || {
                let n = n.to_string();
                bien(&casa.avance(&["--plan", "a", "--n", &n, "--state", "approved"], ""));
            });
        }
    });
    let v = casa.lee("a");
    for t in v["plans"][0]["tasks"].as_array().unwrap() {
        assert_eq!(t["state"], "approved", "{v}");
    }
}

/// Los bloques `sh` de `texto` que llaman a `tsuba-agentes avance`, por el `PATH` o por `$TSUBA_AGENTES`.
fn ejemplos(texto: &str) -> Vec<&str> {
    texto
        .split("```sh\n")
        .skip(1)
        .filter_map(|resto| resto.split("```").next())
        .filter(|bloque| {
            bloque.contains("tsuba-agentes avance")
                || bloque.contains("\"${TSUBA_AGENTES:-tsuba-agentes}\" avance")
        })
        .collect()
}

#[test]
fn the_examples_of_the_docs_run() {
    for (que, texto) in [
        (
            "el skill",
            include_str!("../../../paneles/tsuba/skills/avance/SKILL.md"),
        ),
        ("docs/plugins.md", include_str!("../../../docs/plugins.md")),
    ] {
        let casa = Casa::new("ejemplos");
        let bloques = ejemplos(texto);
        assert!(bloques.len() >= 2, "{que}: {bloques:?}");
        let binario = Path::new(env!("CARGO_BIN_EXE_tsuba-agentes"));
        // El skill llama al de `$TSUBA_AGENTES`, el de la Tsuba del panel: con la variable puesta, el binario no tiene
        // que estar en el `PATH`. Los documentos lo llaman por el `PATH`.
        let del_skill = que == "el skill";
        let path = if del_skill {
            std::env::var("PATH").unwrap()
        } else {
            format!(
                "{}:{}",
                binario.parent().unwrap().display(),
                std::env::var("PATH").unwrap()
            )
        };
        for bloque in bloques {
            let mut cmd = Command::new("sh");
            if del_skill {
                let a_secas = bloque.lines().any(|l| l.starts_with("tsuba-agentes "));
                assert!(!a_secas, "{bloque}");
                cmd.env("TSUBA_AGENTES", binario);
            } else {
                cmd.env_remove("TSUBA_AGENTES");
            }
            cmd.args(["-euc", bloque])
                .env("PATH", &path)
                .env("HOME", &casa.0)
                .env("TSUBA_STATE_DIR", casa.0.join("estado/tsuba"))
                .env("CLAUDE_CODE_SESSION_ID", "s-1")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{que}: {bloque}\n{}", errores(&out));
            assert_eq!(errores(&out), "", "{que}: {bloque}");
        }
        // Lo que quedó se lee como un plan, con algo en curso o hecho.
        let plugin = Plugin::en(&casa, "/Users/ana/Sites/tsuba-barra");
        let card = plugin.siguiente();
        assert!(
            card.total >= 2 && card.number.as_deref() == Some("7"),
            "{card:?}"
        );
        assert!(!card.finished.is_empty(), "{que}: {card:?}");
    }
}

/// El plugin de verdad, corriendo, y las tarjetas que manda.
struct Plugin {
    child: Child,
    tarjetas: mpsc::Receiver<Option<PlanCard>>,
}

impl Plugin {
    fn new(casa: &Casa) -> Plugin {
        Plugin::en(casa, "/r/obra")
    }

    /// Con Claude Code en un panel de la carpeta `cwd`.
    fn en(casa: &Casa, cwd: &str) -> Plugin {
        let mut child = casa.comando(&[]).spawn().unwrap();
        let (tx, tarjetas) = mpsc::channel();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        thread::spawn(move || {
            for linea in stdout.lines().map_while(Result::ok) {
                if let Ok(FromPlugin::PlanCard { card, .. }) = decode(&linea) {
                    let _ = tx.send(card.map(|c| *c));
                }
            }
        });
        let stdin = child.stdin.as_mut().unwrap();
        for m in [
            ToPlugin::Hello {
                version: VERSION,
                state_dir: casa.0.join("estado/tsuba"),
                lang: "es".into(),
            },
            ToPlugin::PaneOpened {
                pane: "1-1".into(),
                cwd: Some(cwd.into()),
            },
            ToPlugin::Foreground {
                pane: "1-1".into(),
                program: Some("claude".into()),
            },
        ] {
            stdin.write_all(encode(&m).as_bytes()).unwrap();
        }
        Plugin { child, tarjetas }
    }

    fn siguiente(&self) -> PlanCard {
        let card = self.tarjetas.recv_timeout(Duration::from_secs(20));
        card.expect("una tarjeta").expect("con un plan")
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        // Con su stdin cerrado se va solo.
        drop(self.child.stdin.take());
        let _ = self.child.wait();
    }
}

#[test]
fn the_command_reaches_the_plugin() {
    let casa = Casa::new("al-plugin");
    // Lo que se avisó con Tsuba cerrada ya está al abrir.
    bien(&casa.avance(&["--plan", "a"], PLAN));
    let plugin = Plugin::new(&casa);
    let card = plugin.siguiente();
    assert_eq!(
        (card.name.as_str(), card.total, card.current),
        ("Uno", 2, None)
    );
    bien(&casa.avance(&["--plan", "a", "--n", "1", "--state", "implementing"], ""));
    assert_eq!(plugin.siguiente().current.map(|t| t.n), Some(1));
    bien(&casa.avance(&["--plan", "a", "--n", "1", "--state", "approved"], ""));
    let card = plugin.siguiente();
    assert_eq!((card.finished.len(), card.current), (1, None));
    // El socket es solo de su usuario.
    let sock = casa.0.join("estado/tsuba/agentes/avance.sock");
    let modo = fs::metadata(sock).unwrap().permissions().mode() & 0o777;
    assert_eq!(modo, 0o600);
}
