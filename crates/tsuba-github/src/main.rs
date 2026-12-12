//! `tsuba-github`: el plugin «github» de Tsuba (docs/plugins.md). Corre como un proceso aparte que solo habla el
//! protocolo; la app lo arranca.

mod acciones;
mod api;
mod datos;
mod gh;
mod idioma;
mod repo;
mod sesion;

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use tsuba_plugin::{FromPlugin, PaneRef, ToPlugin, VERSION, decode, encode};

use crate::api::Secret;
use crate::datos::{Datos, Llegada, Pestana, Pide};
use crate::repo::{Rama, Repo};
use crate::sesion::{CAMPO_TOKEN, CAPA, Cuenta, Entorno, Evento, SECCION};

/// La API de GitHub. Las pruebas le pasan a `run` la de un servidor falso.
const API: &str = "https://api.github.com";

fn main() {
    let entorno = Entorno {
        api: API.into(),
        github: sesion::GITHUB.into(),
        client_id: sesion::CLIENT_ID.into(),
        llavero: Arc::new(sesion::llavero::DelSistema),
        gh: gh::buscar(std::env::var_os("PATH").as_deref(), &gh::DE_SIEMPRE),
        sondeo: Duration::from_secs(sesion::SONDEO_S),
    };
    if let Err(err) = run(BufReader::new(io::stdin()), io::stdout().lock(), entorno) {
        eprintln!("github: la app ya no lee: {err}");
    }
}

/// Lo que le llega al bucle del plugin.
enum Input {
    Msg(ToPlugin),
    /// El stdin se acabó.
    End,
    /// El repositorio de GitHub de una carpeta y su rama, leídos en su hilo.
    Repo(PathBuf, Option<Repo>, Option<Rama>),
    /// Lo que terminó en un hilo de la sesión de GitHub.
    Sesion(Evento),
    /// Lo que contestó GitHub para la capa, o el tic del sondeo.
    Datos(Llegada),
}

/// El plugin: lee mensajes de `input` hasta `bye` o el fin del stdin, y escribe sus respuestas en `out`. `entorno`
/// dice dónde está GitHub, dónde se guarda el token y cada cuánto pregunta la capa. El repositorio del panel con foco,
/// la sesión (red, llavero), los pedidos de la capa y los del sondeo de segundo plano corren en otros hilos: este nunca
/// espera. Tras cada mensaje, la capa abierta, el pie del panel con foco y el panel del proyecto se mandan si
/// cambiaron.
fn run(
    input: impl BufRead + Send + 'static,
    mut out: impl Write,
    entorno: Entorno,
) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let reader = tx.clone();
    thread::spawn(move || read_input(input, &reader));
    let mut foco = Foco::default();
    let avisa = Mutex::new(tx.clone());
    let trae = Mutex::new(tx.clone());
    let mut datos = Datos::new(entorno.api.clone(), entorno.sondeo, move |ll| {
        let _ = trae
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send(Input::Datos(ll));
    });
    let mut cuenta = Cuenta::new(entorno, move |ev| {
        let _ = avisa
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send(Input::Sesion(ev));
    });
    let buscar_repo = |cwd: PathBuf| {
        let tx = tx.clone();
        thread::spawn(move || {
            let repo = repo::del_panel(&cwd);
            let rama = repo.as_ref().and_then(|_| repo::rama(&cwd));
            let _ = tx.send(Input::Repo(cwd, repo, rama));
        });
    };
    for got in rx {
        let mut replies = match got {
            Input::Msg(ToPlugin::Bye) | Input::End => break,
            Input::Msg(ToPlugin::Hello { lang, .. }) => {
                // Lo que manda el plugin va en el idioma de la app.
                let lang = idioma::del_hello(&lang);
                cuenta.lang = lang;
                datos.lang = lang;
                // Tras el `hello`: lo que encuentre en el llavero ya puede llegar a la app.
                cuenta.arrancar();
                datos.arrancar_fondo();
                vec![FromPlugin::Hello {
                    version: VERSION,
                    name: "github".into(),
                    shortcuts: vec!["github-prs".into(), "github-issues".into()],
                }]
            }
            Input::Msg(ToPlugin::SettingsOpened { id }) if id == SECCION => {
                cuenta.abrir();
                vec![cuenta.seccion(Instant::now())]
            }
            // «Desvincular» (R-42): la sesión y lo guardado se olvidan, y la sección vuelve a «sin vincular» (con la
            // app registrada, pide otro código, como al abrirla).
            Input::Msg(ToPlugin::Clicked { layer, button })
                if layer == CAPA && button == sesion::DESVINCULAR =>
            {
                if cuenta.desvincular_a_mano() {
                    datos.olvidar();
                    cuenta.abrir();
                    vec![cuenta.seccion(Instant::now())]
                } else {
                    Vec::new()
                }
            }
            Input::Msg(ToPlugin::Clicked { layer, button }) if layer == CAPA => {
                cuenta.clic(&button)
            }
            Input::Msg(ToPlugin::Typed { layer, field, text })
                if layer == CAPA && field == CAMPO_TOKEN =>
            {
                cuenta.token(&text);
                Vec::new()
            }
            Input::Sesion(ev) => {
                let vinculada = matches!(ev, Evento::Intento(_, Ok(_)));
                let cambio = cuenta.aplicar(ev);
                // Otra cuenta (o la misma con otro token): lo de la anterior no vale.
                if vinculada && cambio {
                    datos.olvidar();
                }
                // Recién vinculada, la capa abierta y el fondo ya pueden pedir.
                datos.pedir(cuenta.credencial(), false);
                datos.pedir_fondo(cuenta.credencial());
                if cambio {
                    vec![cuenta.seccion(Instant::now())]
                } else {
                    Vec::new()
                }
            }
            Input::Msg(ToPlugin::Shortcut { name }) if Pestana::del_atajo(&name).is_some() => {
                let cred = cuenta.credencial();
                let pestana = Pestana::del_atajo(&name).unwrap_or(Pestana::Prs);
                abrir_capa(&mut datos, pestana, foco.pedido.clone(), cred, &buscar_repo);
                Vec::new()
            }
            // El evento del pie lleva el nombre del atajo: su clic hace lo mismo.
            Input::Msg(ToPlugin::Clicked { layer, button })
                if layer == "footer" && Pestana::del_atajo(&button).is_some() =>
            {
                let cred = cuenta.credencial();
                let pestana = Pestana::del_atajo(&button).unwrap_or(Pestana::Prs);
                abrir_capa(&mut datos, pestana, foco.pedido.clone(), cred, &buscar_repo);
                Vec::new()
            }
            // La sección del panel del proyecto: «Ver todos», o un renglón, que abre la capa en su PR o su issue.
            Input::Msg(ToPlugin::Clicked { layer, button })
                if layer == datos::SECCION && button.starts_with(datos::VER) =>
            {
                if let Some(pestana) = datos.ver(&button) {
                    let cred = cuenta.credencial();
                    abrir_capa(&mut datos, pestana, foco.pedido.clone(), cred, &buscar_repo);
                }
                Vec::new()
            }
            Input::Msg(ToPlugin::ProjectOpened { root, dirs, pinned }) => {
                datos.abrir_proyecto(root, dirs, pinned);
                Vec::new()
            }
            Input::Msg(ToPlugin::Clicked { layer, button }) if layer == datos::CAPA => {
                if button == datos::APROBACION {
                    cuenta.clic(&button)
                } else {
                    datos.clic(&button, cuenta.credencial())
                }
            }
            Input::Msg(ToPlugin::LayerClosed { layer }) if layer == datos::CAPA => {
                datos.cerrar();
                Vec::new()
            }
            Input::Datos(llegada) => {
                let mut replies = Vec::new();
                let cambio = match datos.aplicar(llegada, cuenta.credencial()) {
                    Some(Pide::Desvincular) => {
                        let cambio = cuenta.desvincular();
                        if cambio {
                            datos.olvidar();
                        }
                        cambio
                    }
                    Some(Pide::Aprobacion { org, url }) => cuenta.restringida(&org, &url),
                    Some(Pide::Pestana(cwd)) => {
                        replies.push(FromPlugin::OpenTab {
                            cwd: Some(cwd),
                            text: None,
                        });
                        false
                    }
                    None => false,
                };
                if cambio {
                    replies.push(cuenta.seccion(Instant::now()));
                }
                replies
            }
            Input::Msg(msg) => {
                if let ToPlugin::PaneClosed { pane } = &msg {
                    datos.soltar_panel(pane);
                }
                if let Some(cwd) = foco.apply(&msg) {
                    buscar_repo(cwd);
                }
                Vec::new()
            }
            // Lo de una carpeta que ya no es la del foco se descarta.
            Input::Repo(cwd, repo, rama) => {
                if foco.pedido.as_ref() == Some(&cwd) {
                    // Otro repo, aunque ya estuviera guardado, se pone al día de inmediato.
                    let otro = datos.poner_repo(repo);
                    datos.poner_foco(cwd, rama);
                    datos.pedir(cuenta.credencial(), otro);
                    datos.pedir_fondo(cuenta.credencial());
                }
                Vec::new()
            }
        };
        let login = cuenta.credencial().map(|(_, login)| login);
        let reloj = SystemTime::now();
        replies.extend(datos.hoja(login, Instant::now(), reloj));
        let (pane, cwd) = (foco.focus.as_deref(), foco.pedido.as_deref());
        replies.extend(datos.fondo(pane, cwd, login, reloj));
        for reply in replies {
            out.write_all(encode(&reply).as_bytes())?;
        }
        out.flush()?;
    }
    Ok(())
}

/// Abre la capa en `pestana`, por su atajo, por el evento del pie o desde el panel del proyecto. El repo del foco (en
/// `cwd`) se vuelve a leer aunque la carpeta no haya cambiado: pudo ganar un `origin` desde la última vez.
fn abrir_capa(
    datos: &mut Datos,
    pestana: Pestana,
    cwd: Option<PathBuf>,
    cred: Option<(&Secret, &str)>,
    buscar_repo: &impl Fn(PathBuf),
) {
    datos.abrir(pestana);
    match cwd {
        Some(cwd) => buscar_repo(cwd),
        None => _ = datos.poner_repo(None),
    }
    // Lo guardado entra al instante y se pone al día ya, sin esperar al sondeo (spec 5.1).
    datos.pedir(cred, true);
}

/// La carpeta de cada panel y cuál tiene el foco (G6).
#[derive(Default)]
struct Foco {
    cwds: HashMap<PaneRef, PathBuf>,
    focus: Option<PaneRef>,
    /// La carpeta del panel con foco cuyo repositorio se pidió; `None` si ese panel no tiene carpeta.
    pedido: Option<PathBuf>,
}

impl Foco {
    /// Anota `msg`. Si la carpeta del panel con foco cambió, la devuelve para leer su repositorio.
    fn apply(&mut self, msg: &ToPlugin) -> Option<PathBuf> {
        match msg {
            ToPlugin::PaneOpened {
                pane,
                cwd: Some(cwd),
            }
            | ToPlugin::Cwd { pane, cwd } => {
                self.cwds.insert(pane.clone(), cwd.clone());
            }
            ToPlugin::PaneClosed { pane } => {
                self.cwds.remove(pane);
            }
            ToPlugin::Focus { pane } => self.focus = Some(pane.clone()),
            _ => return None,
        }
        let cwd = self.focus.as_ref().and_then(|p| self.cwds.get(p)).cloned();
        if cwd == self.pedido {
            return None;
        }
        self.pedido.clone_from(&cwd);
        cwd
    }
}

/// Cada línea del stdin, como mensaje; las que no se entienden se anotan y se saltan.
fn read_input(mut input: impl BufRead, tx: &Sender<Input>) {
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => match decode::<ToPlugin>(&String::from_utf8_lossy(&line)) {
                Ok(msg) => {
                    if tx.send(Input::Msg(msg)).is_err() {
                        return;
                    }
                }
                // Sin la línea: podría traer texto de un panel.
                Err(_) => eprintln!("github: una línea de la app que no entiendo"),
            },
        }
    }
    let _ = tx.send(Input::End);
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;

    use super::*;
    use crate::sesion::Llavero;

    /// La salida del plugin, mensaje por mensaje, mientras corre en otro hilo.
    struct Lines(Sender<Vec<u8>>);

    impl Write for Lines {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let _ = self.0.send(buf.to_vec());
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Lo que va escribiendo el plugin, ya leído.
    struct Heard {
        rx: Receiver<Vec<u8>>,
        pending: Vec<u8>,
    }

    impl Heard {
        /// El siguiente mensaje, o `None` si no llega en `wait`.
        fn next(&mut self, wait: Duration) -> Option<FromPlugin> {
            loop {
                if let Some(end) = self.pending.iter().position(|&b| b == b'\n') {
                    let line: Vec<u8> = self.pending.drain(..=end).collect();
                    return Some(decode(&String::from_utf8(line).unwrap()).unwrap());
                }
                let more = self.rx.recv_timeout(wait).ok()?;
                self.pending.extend(more);
            }
        }
    }

    /// Un entorno contra `base` (un servidor falso) con el llavero en memoria, que se devuelve para mirarlo.
    fn entorno(base: &str, client_id: &str) -> (Entorno, Arc<sesion::llavero::EnMemoria>) {
        let llavero = Arc::new(sesion::llavero::EnMemoria::default());
        let entorno = Entorno {
            api: base.into(),
            github: base.into(),
            client_id: client_id.into(),
            llavero: llavero.clone(),
            gh: None,
            sondeo: Duration::from_secs(60),
        };
        (entorno, llavero)
    }

    /// Un repo git de prueba en una carpeta temporal, con `origin` si se da. Su raíz, como la da git.
    fn repo_de_prueba(nombre: &str, origin: Option<&str>) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tsuba-github-{nombre}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        if let Some(url) = origin {
            git(&dir, &["remote", "add", "origin", url]);
        }
        std::fs::canonicalize(&dir).unwrap()
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    /// El panel `p` en `dir`, con el foco.
    fn enfocar(send: &mut impl FnMut(ToPlugin), dir: &std::path::Path) {
        send(ToPlugin::PaneOpened {
            pane: "p".into(),
            cwd: Some(dir.to_path_buf()),
        });
        send(ToPlugin::Focus { pane: "p".into() });
    }

    /// La siguiente capa de GitHub que cumpla `quiere`, saltando lo demás.
    fn capa_que(
        heard: &mut Heard,
        quiere: impl Fn(&tsuba_plugin::Sheet) -> bool,
    ) -> tsuba_plugin::Sheet {
        loop {
            match heard.next(Duration::from_secs(10)) {
                Some(FromPlugin::Layer { id, sheet, .. }) if id == "github" && quiere(&sheet) => {
                    return sheet;
                }
                Some(_) => {}
                None => panic!("no llegó la capa"),
            }
        }
    }

    fn conn_de(sheet: &tsuba_plugin::Sheet) -> &str {
        sheet.split.as_ref().map_or("", |s| s.conn.text.as_str())
    }

    /// La sección de ajustes que cumpla `quiere`.
    fn dossier_que(
        heard: &mut Heard,
        mut quiere: impl FnMut(&tsuba_plugin::Dossier) -> bool,
    ) -> tsuba_plugin::Dossier {
        loop {
            let d = dossier(heard);
            if quiere(&d) {
                return d;
            }
        }
    }

    /// Un llavero con el token de `ana`, y el plugin ya vinculado con él.
    fn vinculado(
        entorno: Entorno,
        llavero: &sesion::llavero::EnMemoria,
    ) -> (
        impl FnMut(ToPlugin),
        Heard,
        thread::JoinHandle<io::Result<()>>,
    ) {
        llavero
            .guardar("ana", &api::Secret("ghp_viejo".into()))
            .unwrap();
        let (mut send, mut heard, hilo) = plugin(entorno);
        send(hello());
        dossier_que(&mut heard, |d| d.status == "Conectado como @ana");
        (send, heard, hilo)
    }

    /// Lo guardado en el llavero, en cuanto llegue: la fila lo guarda después de que la sección dice «Conectado».
    fn guardado(llavero: &sesion::llavero::EnMemoria) -> Option<(String, String)> {
        let t0 = Instant::now();
        while llavero.leer().is_none() && t0.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        llavero.leer().map(|(login, t)| (login, t.0))
    }

    fn rutas(pedidos: &Receiver<String>) -> Vec<String> {
        pedidos
            .try_iter()
            .map(|p| p.split(' ').nth(1).unwrap_or("").to_string())
            .collect()
    }

    #[test]
    fn a_401_unlinks_once() {
        let (base, pedidos) = api::tests::servidor_rutas(|ruta| {
            if ruta.starts_with("/user/orgs") {
                ("HTTP/1.1 200 OK".into(), "[]".into())
            } else {
                (
                    "HTTP/1.1 401 Unauthorized".into(),
                    r#"{"message":"Bad credentials"}"#.into(),
                )
            }
        });
        let (mut entorno, llavero) = entorno(&base, "");
        entorno.sondeo = Duration::from_millis(50);
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        let dir = repo_de_prueba("capa-401", Some("git@github.com:o/r.git"));
        enfocar(&mut send, &dir);
        send(ToPlugin::Shortcut {
            name: "github-prs".into(),
        });
        let s = capa_que(&mut heard, |s| conn_de(s) == "sin vincular");
        let split = s.split.unwrap();
        assert_eq!(
            split.detail.blocks,
            [tsuba_plugin::Block::Say {
                text: "Vincular en Ajustes".into()
            }]
        );
        let t0 = Instant::now();
        while llavero.leer().is_some() && t0.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(llavero.leer().is_none());
        // Lo que se pidió antes del primer 401: las dos listas del sondeo de segundo plano; la de la capa es una de ellas
        // y no se repite mientras está en curso. Salen juntas, cada una en su hilo, así que la segunda puede llegarle al
        // servidor cuando el 401 de la primera ya desvinculó: se esperan las dos antes de contar.
        let a_la_api = |plazo| loop {
            let pedido = pedidos.recv_timeout(plazo).ok()?;
            let ruta = pedido.split(' ').nth(1).unwrap_or("").to_string();
            if !ruta.starts_with("/user/orgs") {
                return Some(ruta);
            }
        };
        for _ in 0..2 {
            assert!(a_la_api(Duration::from_secs(5)).is_some());
        }
        // Con el sondeo cada 50 ms, nada más llega a GitHub.
        assert_eq!(a_la_api(Duration::from_millis(400)), None);
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unlinking_by_hand_forgets_everything() {
        // R-42: «Desvincular» en los ajustes borra el token del llavero, olvida la sesión y lo guardado, y todo vuelve
        // a «sin vincular». El token no sale en nada de lo que manda el plugin.
        let (base, _pedidos) = api::tests::servidor_rutas(|ruta| {
            if ruta.starts_with("/user/orgs") {
                ("HTTP/1.1 200 OK".into(), "[]".into())
            } else {
                datos::tests::github(ruta)
            }
        });
        let (entorno, llavero) = entorno(&base, "");
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        let dir = repo_de_prueba("desvincular", Some("git@github.com:o/r.git"));
        enfocar(&mut send, &dir);
        send(ToPlugin::Shortcut {
            name: "github-prs".into(),
        });
        capa_que(&mut heard, |s| conn_de(s).starts_with("en vivo"));
        send(ToPlugin::SettingsOpened {
            id: "github".into(),
        });
        let d = dossier_que(&mut heard, |d| d.status == "Conectado como @ana");
        let boton = d
            .buttons
            .iter()
            .find(|b| b.text == "Desvincular")
            .expect("el botón «Desvincular»");
        assert_eq!(
            (boton.icon.as_str(), boton.off.as_ref()),
            ("sign-out", None)
        );
        send(ToPlugin::Clicked {
            layer: CAPA.into(),
            button: boton.button.clone(),
        });
        // Lo que manda el plugin desde el clic, hasta que la sección y la capa digan «sin vincular».
        let mut oido = Vec::new();
        let (mut seccion, mut capa) = (false, false);
        while !(seccion && capa) {
            let m = heard.next(Duration::from_secs(10)).expect("sin vincular");
            match &m {
                FromPlugin::SettingsSection { dossier, .. } => {
                    seccion |= dossier.status == "sin vincular";
                }
                FromPlugin::Layer { sheet, .. } => {
                    capa |= sheet.split.as_ref().is_some_and(|s| {
                        s.conn.text == "sin vincular"
                            && s.detail.blocks
                                == [tsuba_plugin::Block::Say {
                                    text: "Vincular en Ajustes".into(),
                                }]
                    });
                }
                _ => {}
            }
            oido.push(encode(&m));
        }
        assert!(!oido.iter().any(|l| l.contains("ghp_viejo")), "{oido:?}");
        // El llavero queda vacío (se borra en un hilo).
        let t0 = Instant::now();
        while llavero.leer().is_some() && t0.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(llavero.leer().is_none());
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn org_restrictions_offer_approval() {
        let restringida = serde_json::json!({
            "message": "Although you appear to have the correct authorization credentials, the `o` organization has \
                enabled OAuth App access restrictions, meaning that data access to third-parties is limited.",
            "documentation_url": "https://docs.github.com/articles/restricting-access-to-your-organization-s-data/"
        })
        .to_string();
        let (base, pedidos) = api::tests::servidor_rutas(move |ruta| {
            if ruta.starts_with("/user/orgs") {
                ("HTTP/1.1 200 OK".into(), r#"[{"login":"o"}]"#.into())
            } else if ruta == "/user" {
                ("HTTP/1.1 200 OK".into(), r#"{"login":"ana"}"#.into())
            } else {
                ("HTTP/1.1 403 Forbidden".into(), restringida.clone())
            }
        });
        let (entorno, llavero) = entorno(&base, "");
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        let dir = repo_de_prueba("capa-org", Some("git@github.com:o/r.git"));
        enfocar(&mut send, &dir);
        send(ToPlugin::Shortcut {
            name: "github-prs".into(),
        });
        let d = dossier_que(&mut heard, |d| {
            d.buttons.iter().any(|b| b.text == "Pedir aprobación")
        });
        assert!(
            d.rows
                .contains(&("o".into(), "todavía no aprueba la app".into()))
        );
        let s = capa_que(&mut heard, |s| conn_de(s) == "o todavía no aprueba la app");
        let botones: Vec<String> = s
            .split
            .unwrap()
            .detail
            .buttons
            .into_iter()
            .map(|b| b.text)
            .collect();
        assert_eq!(botones, ["Pedir aprobación", "Reintentar"]);
        // Sin la app registrada, «Pedir aprobación» abre la org (R-12).
        send(ToPlugin::Clicked {
            layer: "github".into(),
            button: "aprobacion".into(),
        });
        loop {
            match heard.next(Duration::from_secs(10)) {
                Some(FromPlugin::OpenUrl { url }) => {
                    assert_eq!(url, "https://github.com/o");
                    break;
                }
                Some(_) => {}
                None => panic!("no abrió la org"),
            }
        }
        // «Usar un token» (uno personal, que la org no restringe): la capa vuelve a preguntar por ese repo.
        let a_la_capa = |pedidos: &Receiver<String>| {
            rutas(pedidos)
                .into_iter()
                .filter(|r| r.starts_with("/search/issues"))
                .count()
        };
        assert_eq!(a_la_capa(&pedidos), 1);
        send(ToPlugin::Typed {
            layer: "settings:github".into(),
            field: "token".into(),
            text: "ghp_personal".into(),
        });
        let t0 = Instant::now();
        let mut otra = 0;
        while otra == 0 && t0.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(20));
            otra = a_la_capa(&pedidos);
        }
        assert_eq!(otra, 1);
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reopening_and_refocusing_refresh_at_once() {
        let issues = r#"[{"number":304,"title":"Reembolsos parciales","created_at":"2026-12-08T09:00:00Z","labels":[],"body":""}]"#;
        let (base, pedidos) = api::tests::servidor_rutas(move |ruta| {
            if ruta.starts_with("/user/orgs") {
                ("HTTP/1.1 200 OK".into(), "[]".into())
            } else {
                ("HTTP/1.1 200 OK\r\netag: \"e1\"".into(), issues.into())
            }
        });
        // El sondeo no llega en la prueba: lo que se pida es por abrir o por cambiar de foco.
        let (entorno, llavero) = entorno(&base, "");
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        let a = repo_de_prueba("refresca-a", Some("git@github.com:o/r.git"));
        let b = repo_de_prueba("refresca-b", Some("git@github.com:o/s.git"));
        enfocar(&mut send, &a);
        let atajo = || ToPlugin::Shortcut {
            name: "github-issues".into(),
        };
        // Los pedidos de los issues de `repo`, en cuanto llega uno (con un plazo de 5 s, sin depender de cuánto tarda
        // la máquina).
        let de = |pedidos: &Receiver<String>, repo: &str| -> Vec<String> {
            let mut vistos = Vec::new();
            let t0 = Instant::now();
            while vistos.is_empty() && t0.elapsed() < Duration::from_secs(5) {
                if let Ok(p) = pedidos.recv_timeout(Duration::from_millis(50))
                    && p.contains(&format!(" /repos/o/{repo}/issues"))
                {
                    vistos.push(p);
                }
            }
            vistos
        };
        send(atajo());
        capa_que(&mut heard, |s| conn_de(s) == "en vivo");
        assert_eq!(de(&pedidos, "r").len(), 1);
        // Reabrir: lo guardado se pone al día de inmediato, con su ETag.
        send(ToPlugin::LayerClosed {
            layer: "github".into(),
        });
        send(atajo());
        let otra_vez = de(&pedidos, "r");
        assert_eq!(otra_vez.len(), 1, "{otra_vez:?}");
        assert!(
            otra_vez[0].contains("if-none-match: \"e1\"\r\n"),
            "{}",
            otra_vez[0]
        );
        // Al pasar el foco a otro repo y volver, el que ya estaba guardado también.
        send(ToPlugin::PaneOpened {
            pane: "q".into(),
            cwd: Some(b.clone()),
        });
        send(ToPlugin::Focus { pane: "q".into() });
        capa_que(&mut heard, |s| {
            s.split.as_ref().is_some_and(|s| s.name == "s")
        });
        send(ToPlugin::Focus { pane: "p".into() });
        capa_que(&mut heard, |s| {
            s.split.as_ref().is_some_and(|s| s.name == "r")
        });
        assert_eq!(de(&pedidos, "r").len(), 1);
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn no_duplicate_requests() {
        let (base, pedidos) = api::tests::servidor_rutas(|ruta| {
            let issues = r#"[{"number":304,"title":"Reembolsos parciales","created_at":"2026-12-08T09:00:00Z","labels":[],"body":""}]"#;
            if ruta.starts_with("/user/orgs") {
                ("HTTP/1.1 200 OK".into(), "[]".into())
            } else if ruta.starts_with("/repos/o/r/issues") {
                ("HTTP/1.1 200 OK".into(), issues.into())
            } else {
                (
                    "HTTP/1.1 200 OK".into(),
                    r#"{"total_count":0,"items":[]}"#.into(),
                )
            }
        });
        let (entorno, llavero) = entorno(&base, "");
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        let dir = repo_de_prueba("capa-dup", Some("git@github.com:o/r.git"));
        enfocar(&mut send, &dir);
        send(ToPlugin::Shortcut {
            name: "github-prs".into(),
        });
        capa_que(&mut heard, |s| conn_de(s).starts_with("en vivo"));
        let issues = || ToPlugin::Clicked {
            layer: "github".into(),
            button: "tab:issues".into(),
        };
        send(issues());
        send(issues());
        send(issues());
        capa_que(&mut heard, |s| {
            s.split
                .as_ref()
                .is_some_and(|s| s.list.items.iter().any(|i| i.number == "#304"))
        });
        thread::sleep(Duration::from_millis(300));
        let de_issues: Vec<String> = rutas(&pedidos)
            .into_iter()
            .filter(|r| r.starts_with("/repos/o/r/issues"))
            .collect();
        assert_eq!(de_issues.len(), 1, "{de_issues:?}");
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_the_layer_reads_the_repo_again() {
        let (mut send, mut heard, hilo) = plugin(entorno("http://127.0.0.1:9", "").0);
        send(hello());
        let dir = repo_de_prueba("capa-remoto", None);
        enfocar(&mut send, &dir);
        send(ToPlugin::Shortcut {
            name: "github-issues".into(),
        });
        capa_que(&mut heard, |s| s.title == "Este proyecto no está en GitHub");
        // Alguien agrega el remoto en la misma carpeta: al abrir otra vez, la capa lo ve.
        git(&dir, &["remote", "add", "origin", "git@github.com:o/r.git"]);
        send(ToPlugin::LayerClosed {
            layer: "github".into(),
        });
        send(ToPlugin::Shortcut {
            name: "github-issues".into(),
        });
        let s = capa_que(&mut heard, |s| s.split.is_some());
        let split = s.split.unwrap();
        assert_eq!((split.owner.as_str(), split.name.as_str()), ("o", "r"));
        assert!(split.tabs[1].active);
        // Sin sesión: «sin vincular».
        assert_eq!(split.conn.text, "sin vincular");
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_footer_and_the_project_panel_follow_github() {
        let (base, _pedidos) = api::tests::servidor_rutas(|ruta| {
            if ruta.starts_with("/user/orgs") {
                ("HTTP/1.1 200 OK".into(), "[]".into())
            } else {
                datos::tests::github_del_fondo(ruta)
            }
        });
        let (entorno, llavero) = entorno(&base, "");
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        let dir = repo_de_prueba("pie", Some("git@github.com:o/r.git"));
        enfocar(&mut send, &dir);
        // El pie del panel con foco: lo que espera tu revisión, con su botón.
        let boton = loop {
            match heard.next(Duration::from_secs(10)) {
                Some(FromPlugin::Status { pane, fields }) if pane == "p" && !fields.is_empty() => {
                    let evento = fields.iter().find_map(|f| match f {
                        tsuba_plugin::Field::Event { text, button, .. } => {
                            Some((text.clone(), button.clone()))
                        }
                        _ => None,
                    });
                    let (text, button) = evento.expect("el evento del pie");
                    assert_eq!(text, "PR #318 espera tu revisión");
                    break button;
                }
                Some(_) => {}
                None => panic!("no llegó el pie"),
            }
        };
        // Su clic abre la capa en PR.
        send(ToPlugin::Clicked {
            layer: "footer".into(),
            button: boton,
        });
        let s = capa_que(&mut heard, |s| s.split.is_some());
        assert!(s.split.unwrap().tabs[0].active);
        // El panel del proyecto: su sección de GitHub y la insignia de cada worktree.
        send(ToPlugin::ProjectOpened {
            root: dir.clone(),
            dirs: vec![dir.clone()],
            pinned: false,
        });
        let (rows, _) = seccion_que(&mut heard, &dir, |rows| !botones(rows).is_empty());
        assert_eq!(botones(&rows), ["ver:o/r:f:revision:318"]);
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Los botones de los renglones de la sección de GitHub.
    fn botones(rows: &[tsuba_plugin::Row]) -> Vec<String> {
        rows.iter()
            .filter_map(|r| match r {
                tsuba_plugin::Row::Item { button, .. } => button.clone(),
                _ => None,
            })
            .collect()
    }

    /// La siguiente sección de GitHub de `dir` cuyos renglones cumplan `quiere`, y su acción.
    fn seccion_que(
        heard: &mut Heard,
        dir: &std::path::Path,
        quiere: impl Fn(&[tsuba_plugin::Row]) -> bool,
    ) -> (Vec<tsuba_plugin::Row>, Option<(String, String)>) {
        loop {
            match heard.next(Duration::from_secs(10)) {
                Some(FromPlugin::ProjectSection {
                    root,
                    id,
                    rows,
                    action,
                    ..
                }) => {
                    assert_eq!((root.as_path(), id.as_str()), (dir, "github"));
                    if quiere(&rows) {
                        return (rows, action);
                    }
                }
                Some(_) => {}
                None => panic!("no llegó la sección con sus renglones"),
            }
        }
    }

    #[test]
    fn see_all_opens_the_layer() {
        let (base, _pedidos) = api::tests::servidor_rutas(|ruta| {
            let cuerpo = if ruta.starts_with("/search/issues?q=is:pr+is:open+review-requested") {
                r#"{"total_count":2,"items":[{"number":318,"title":"Recibos"},{"number":309,"title":"Webhooks"}]}"#
            } else if ruta.starts_with("/repos/o/r/issues?") {
                r#"[{"number":304,"title":"Reembolsos"}]"#
            } else if ruta.starts_with("/repos/o/r/pulls?") {
                r#"[{"number":321,"title":"Vendedores"},{"number":318,"title":"Recibos"}]"#
            } else {
                "[]"
            };
            ("HTTP/1.1 200 OK".into(), cuerpo.into())
        });
        let (entorno, llavero) = entorno(&base, "");
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        let dir = repo_de_prueba("todos", Some("git@github.com:o/r.git"));
        enfocar(&mut send, &dir);
        send(ToPlugin::ProjectOpened {
            root: dir.clone(),
            dirs: vec![dir.clone()],
            pinned: false,
        });
        let (rows, action) = seccion_que(&mut heard, &dir, |rows| rows.len() == 3);
        let botones = botones(&rows);
        let mut clic = |button: &str| {
            send(ToPlugin::LayerClosed {
                layer: "github".into(),
            });
            send(ToPlugin::Clicked {
                layer: "github".into(),
                button: button.into(),
            });
        };
        // La pestaña y lo elegido de la capa, cuando ya llegó su lista.
        let mut abierta = |quiere: &str| {
            let s = capa_que(&mut heard, |s| {
                let elegido = |s: &tsuba_plugin::Split| {
                    s.list
                        .items
                        .iter()
                        .any(|i| i.selected && i.number == quiere)
                };
                s.split.as_ref().is_some_and(|s| elegido(s))
            });
            s.split.unwrap().tabs.iter().position(|t| t.active)
        };
        // «Ver todos»: la capa en PR, con todos y no solo los que esperan tu revisión.
        let (dice, boton) = action.expect("la acción");
        assert_eq!(dice, "Ver todos");
        clic(&boton);
        assert_eq!(abierta("#321"), Some(0));
        // Un renglón: la capa en su PR, o en su issue.
        clic(&botones[1]);
        assert_eq!(abierta("#309"), Some(0));
        clic(&botones[2]);
        assert_eq!(abierta("#304"), Some(1));
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// El plugin corriendo en un hilo: lo que se le manda y lo que contesta.
    fn plugin(
        entorno: Entorno,
    ) -> (
        impl FnMut(ToPlugin),
        Heard,
        thread::JoinHandle<io::Result<()>>,
    ) {
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let hilo = thread::spawn(move || run(BufReader::new(input), Lines(out), entorno));
        let send = move |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        (
            send,
            Heard {
                rx,
                pending: Vec::new(),
            },
            hilo,
        )
    }

    fn hello() -> ToPlugin {
        ToPlugin::Hello {
            version: VERSION,
            state_dir: std::env::temp_dir().join("tsuba-github-pruebas/hola"),
            lang: "es".into(),
        }
    }

    #[test]
    fn english_comes_with_the_hello() {
        // Sin cuenta nada va a la red: la URL no se usa.
        let (entorno, _) = entorno("http://127.0.0.1:9", "");
        let (mut send, mut heard, hilo) = plugin(entorno);
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: std::env::temp_dir().join("tsuba-github-pruebas/hola"),
            lang: "en".into(),
        });
        send(ToPlugin::SettingsOpened {
            id: "github".into(),
        });
        let d = dossier(&mut heard);
        assert_eq!(d.label, "網 · Account link");
        assert_eq!(d.status, "not linked");
        let botones: Vec<_> = d.buttons.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(botones, ["Copy and open GitHub", "Use a token"]);
        assert_eq!(
            d.buttons[0].off.as_deref(),
            Some("Tsuba's app isn't registered yet")
        );
        // La capa, también.
        let dir = repo_de_prueba("ingles", Some("git@github.com:o/r.git"));
        enfocar(&mut send, &dir);
        send(ToPlugin::Shortcut {
            name: "github-prs".into(),
        });
        let s = capa_que(&mut heard, |s| s.split.is_some()).split.unwrap();
        assert_eq!(s.conn.text, "not linked");
        let pestanas: Vec<_> = s.tabs.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(pestanas, ["PRs", "Issues"]);
        let filtros: Vec<_> = s.list.filters.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(filtros, ["Awaiting your review", "Yours", "All"]);
        assert_eq!(
            s.detail.blocks,
            [tsuba_plugin::Block::Say {
                text: "Link it in Settings".into()
            }]
        );
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// El dossier de la siguiente `SettingsSection` que llegue, saltando lo demás.
    fn dossier(heard: &mut Heard) -> tsuba_plugin::Dossier {
        loop {
            match heard.next(Duration::from_secs(10)) {
                Some(FromPlugin::SettingsSection { dossier, .. }) => return *dossier,
                Some(_) => {}
                None => panic!("no llegó la sección"),
            }
        }
    }

    #[test]
    fn the_gh_session_links_like_a_pasted_token() {
        // Como la cuenta de Javier: `admin:org` sin `read:org`, que GitHub incluye.
        let (base, pedidos) = api::tests::servidor_rutas(|ruta| {
            let cuerpo = match ruta {
                "/user" => r#"{"login":"ana"}"#,
                r if r.starts_with("/user/orgs") => r#"[{"login":"estudio-ana"}]"#,
                _ => "[]",
            };
            (
                "HTTP/1.1 200 OK\r\nx-oauth-scopes: admin:org, gist, repo".into(),
                cuerpo.into(),
            )
        });
        let (mut entorno, llavero) = entorno(&base, "");
        entorno.gh = Some(gh::tests::falso("vincula"));
        let (mut send, mut heard, hilo) = plugin(entorno);
        let mut oido = Vec::new();
        send(hello());
        send(ToPlugin::SettingsOpened {
            id: "github".into(),
        });
        let mut hasta = |heard: &mut Heard, quiere: &dyn Fn(&tsuba_plugin::Dossier) -> bool| {
            dossier_que(heard, |d| {
                oido.push(format!("{d:?}"));
                quiere(d)
            })
        };
        let con_gh = |d: &tsuba_plugin::Dossier, login: &str| {
            let texto = format!("Usar la sesión de gh · @{login}");
            let b = d.buttons.iter().find(|b| b.text == texto);
            b.map(|b| b.button.clone())
        };
        let d = hasta(&mut heard, &|d| con_gh(d, "ana").is_some());
        send(ToPlugin::Clicked {
            layer: CAPA.into(),
            button: con_gh(&d, "ana").unwrap(),
        });
        let d = hasta(&mut heard, &|d| d.status == "Conectado como @ana");
        assert!(
            d.rows
                .contains(&("estudio-ana".into(), "la ve Tsuba".into()))
        );
        assert_eq!(con_gh(&d, "ana"), None, "la vinculada ya no se ofrece");
        assert!(con_gh(&d, "beto").is_some());
        // Quedó en el llavero de Tsuba y la API se llamó con él; no salió en la sección.
        assert_eq!(
            guardado(&llavero),
            Some(("ana".into(), "gho_de_ana".into()))
        );
        assert!(
            pedidos
                .try_iter()
                .all(|p| p.contains("authorization: bearer gho_de_ana"))
        );
        assert!(!oido.iter().any(|d| d.contains("gho_de_ana")), "{oido:?}");
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
    }

    #[test]
    fn unlinking_cancels_the_link_in_progress() {
        let (base, _pedidos) = api::tests::servidor_rutas(|ruta| {
            let cuerpo = match ruta {
                "/user" => r#"{"login":"beto"}"#,
                _ => "[]",
            };
            ("HTTP/1.1 200 OK".into(), cuerpo.into())
        });
        let (mut entorno, llavero) = entorno(&base, "");
        entorno.gh = Some(gh::tests::lento("cancela"));
        let (mut send, mut heard, hilo) = vinculado(entorno, &llavero);
        send(ToPlugin::SettingsOpened {
            id: "github".into(),
        });
        dossier_que(&mut heard, |d| {
            d.buttons.iter().any(|b| b.button == "gh:beto")
        });
        // `gh` tarda un segundo en dar el token de beto; mientras, «Desvincular».
        for button in ["gh:beto", sesion::DESVINCULAR] {
            send(ToPlugin::Clicked {
                layer: CAPA.into(),
                button: button.into(),
            });
        }
        dossier_que(&mut heard, |d| d.status == "sin vincular");
        while let Some(m) = heard.next(Duration::from_secs(3)) {
            if let FromPlugin::SettingsSection { dossier, .. } = m {
                assert_eq!(dossier.status, "sin vincular", "se volvió a vincular");
            }
        }
        assert!(llavero.leer().is_none(), "quedó un token guardado");
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
    }

    /// El llavero en memoria, que tarda en guardar y en borrar.
    struct Lento(Arc<sesion::llavero::EnMemoria>);

    impl Llavero for Lento {
        fn guardar(&self, login: &str, token: &Secret) -> io::Result<()> {
            thread::sleep(Duration::from_millis(150));
            self.0.guardar(login, token)
        }

        fn leer(&self) -> Option<(String, Secret)> {
            self.0.leer()
        }

        fn borrar(&self) {
            thread::sleep(Duration::from_millis(150));
            self.0.borrar();
        }
    }

    #[test]
    fn leaving_waits_for_the_keychain() {
        let (base, _pedidos) = api::tests::servidor_rutas(|ruta| {
            let cuerpo = match ruta {
                "/user" => r#"{"login":"ana"}"#,
                _ => "[]",
            };
            ("HTTP/1.1 200 OK".into(), cuerpo.into())
        });
        // Vincular y salir: el token quedó guardado.
        let (mut e, llavero) = entorno(&base, "");
        e.llavero = Arc::new(Lento(llavero.clone()));
        let (mut send, mut heard, hilo) = plugin(e.clone());
        send(hello());
        send(ToPlugin::Typed {
            layer: CAPA.into(),
            field: CAMPO_TOKEN.into(),
            text: "ghp_x".into(),
        });
        dossier_que(&mut heard, |d| d.status == "Conectado como @ana");
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        assert_eq!(llavero.leer().map(|(l, _)| l).as_deref(), Some("ana"));
        // Desvincular y salir: se borró.
        let (mut send, mut heard, hilo) = plugin(e);
        send(hello());
        dossier_que(&mut heard, |d| d.status == "Conectado como @ana");
        send(ToPlugin::Clicked {
            layer: CAPA.into(),
            button: sesion::DESVINCULAR.into(),
        });
        dossier_que(&mut heard, |d| d.status == "sin vincular");
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
        assert!(llavero.leer().is_none(), "el token sigue guardado");
    }

    #[test]
    fn a_token_links_and_goes_to_the_keychain() {
        let (base, pedidos) = api::tests::servidor(vec![
            (
                "HTTP/1.1 401 Unauthorized",
                r#"{"message":"Bad credentials"}"#.into(),
            ),
            ("HTTP/1.1 200 OK", r#"{"login":"ana"}"#.into()),
            ("HTTP/1.1 200 OK", r#"[{"login":"estudio-ana"}]"#.into()),
        ]);
        let (entorno, llavero) = entorno(&base, "");
        let (mut send, mut heard, hilo) = plugin(entorno);
        send(hello());
        assert!(matches!(
            heard.next(Duration::from_secs(10)),
            Some(FromPlugin::Hello { .. })
        ));
        send(ToPlugin::SettingsOpened {
            id: "github".into(),
        });
        assert_eq!(dossier(&mut heard).status, "sin vincular");
        let typed = |text: &str| ToPlugin::Typed {
            layer: "settings:github".into(),
            field: "token".into(),
            text: text.into(),
        };
        send(typed("ghp_malo"));
        let d = dossier(&mut heard);
        assert_eq!(d.live.unwrap().0, "GitHub no aceptó ese token");
        assert!(llavero.leer().is_none());
        send(typed(" ghp_bueno\n"));
        let d = dossier(&mut heard);
        assert_eq!(d.status, "Conectado como @ana");
        assert!(
            d.rows
                .contains(&("estudio-ana".into(), "la ve Tsuba".into()))
        );
        let (login, token) = guardado(&llavero).unwrap();
        assert_eq!((login.as_str(), token.as_str()), ("ana", "ghp_bueno"));
        let pedidos: Vec<String> = pedidos.try_iter().collect();
        assert!(
            pedidos[1].starts_with("get /user http/1.1"),
            "{}",
            pedidos[1]
        );
        assert!(pedidos[1].contains("authorization: bearer ghp_bueno\r\n"));
        assert!(pedidos[2].starts_with("get /user/orgs"), "{}", pedidos[2]);
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
    }

    #[test]
    fn the_device_flow_polls_until_the_token() {
        let codigo = r#"{"device_code":"dc123","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":0}"#;
        let (base, pedidos) = api::tests::servidor(vec![
            ("HTTP/1.1 200 OK", codigo.into()),
            (
                "HTTP/1.1 200 OK",
                r#"{"error":"authorization_pending"}"#.into(),
            ),
            (
                "HTTP/1.1 200 OK",
                r#"{"access_token":"gho_nuevo","token_type":"bearer"}"#.into(),
            ),
            ("HTTP/1.1 200 OK", r#"{"login":"ana"}"#.into()),
            ("HTTP/1.1 200 OK", "[]".into()),
        ]);
        let (entorno, llavero) = entorno(&base, "Iv1.prueba");
        let (mut send, mut heard, hilo) = plugin(entorno);
        send(hello());
        heard.next(Duration::from_secs(10));
        send(ToPlugin::SettingsOpened {
            id: "github".into(),
        });
        // Primero «pidiendo el código», luego el código y, al final, vinculada.
        let mut visto = Vec::new();
        loop {
            let d = dossier(&mut heard);
            visto.push(d.data.first().map(|(_, v, _)| v.clone()));
            if d.status == "Conectado como @ana" {
                break;
            }
        }
        assert!(visto.contains(&Some("WDJB-MJHT".into())), "{visto:?}");
        let (login, token) = guardado(&llavero).unwrap();
        assert_eq!((login.as_str(), token.as_str()), ("ana", "gho_nuevo"));
        let pedidos: Vec<String> = pedidos.try_iter().collect();
        assert!(
            pedidos[0].starts_with("post /login/device/code"),
            "{}",
            pedidos[0]
        );
        assert!(
            pedidos[0].ends_with("client_id=Iv1.prueba&scope=repo%20read%3Aorg"),
            "{}",
            pedidos[0]
        );
        assert!(
            pedidos[1].starts_with("post /login/oauth/access_token"),
            "{}",
            pedidos[1]
        );
        assert!(pedidos[1].contains("device_code=dc123"), "{}", pedidos[1]);
        assert!(pedidos[3].contains("authorization: bearer gho_nuevo\r\n"));
        send(ToPlugin::Bye);
        hilo.join().unwrap().unwrap();
    }

    #[test]
    fn copy_and_open_sends_the_code() {
        let mut cuenta = Cuenta::new(entorno("http://127.0.0.1:9", "Iv1.prueba").0, |_| {});
        let flujo = sesion::Flujo::empezar(
            &serde_json::json!({"device_code":"dc","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5}),
            Instant::now(),
        )
        .unwrap();
        cuenta.sesion = sesion::Sesion::Esperando(flujo);
        assert_eq!(
            cuenta.clic("copiar"),
            [
                FromPlugin::Copy {
                    text: "WDJB-MJHT".into()
                },
                FromPlugin::OpenUrl {
                    url: "https://github.com/login/device".into()
                },
            ]
        );
    }

    #[test]
    fn hello_names_its_shortcuts() {
        let (input, mut app) = io::pipe().unwrap();
        let (out, rx) = mpsc::channel();
        let plugin = thread::spawn(move || {
            run(
                BufReader::new(input),
                Lines(out),
                entorno("http://127.0.0.1:9", "").0,
            )
        });
        let mut heard = Heard {
            rx,
            pending: Vec::new(),
        };
        let mut send = |m: ToPlugin| app.write_all(encode(&m).as_bytes()).unwrap();
        send(ToPlugin::Hello {
            version: VERSION,
            state_dir: std::env::temp_dir().join("tsuba-github-pruebas/hola"),
            lang: "es".into(),
        });
        assert_eq!(
            heard.next(Duration::from_secs(10)),
            Some(FromPlugin::Hello {
                version: VERSION,
                name: "github".into(),
                shortcuts: vec!["github-prs".into(), "github-issues".into()],
            })
        );
        send(ToPlugin::Bye);
        plugin.join().unwrap().unwrap();
    }

    #[test]
    fn the_focused_pane_is_looked_up_when_its_folder_changes() {
        let mut foco = Foco::default();
        let opened = |pane: &str, cwd: Option<&str>| ToPlugin::PaneOpened {
            pane: pane.into(),
            cwd: cwd.map(PathBuf::from),
        };
        let focus = |pane: &str| ToPlugin::Focus { pane: pane.into() };
        // Sin foco, nada; con foco, la carpeta de ese panel, una vez.
        assert_eq!(foco.apply(&opened("a", Some("/x"))), None);
        assert_eq!(foco.apply(&opened("b", Some("/y"))), None);
        assert_eq!(foco.apply(&focus("a")), Some(PathBuf::from("/x")));
        assert_eq!(foco.apply(&focus("a")), None);
        // La carpeta de otro panel no cambia el proyecto; la del que tiene el foco, sí.
        let cd = |pane: &str, cwd: &str| ToPlugin::Cwd {
            pane: pane.into(),
            cwd: cwd.into(),
        };
        assert_eq!(foco.apply(&cd("b", "/z")), None);
        assert_eq!(
            foco.apply(&cd("a", "/x/sub")),
            Some(PathBuf::from("/x/sub"))
        );
        assert_eq!(foco.apply(&focus("b")), Some(PathBuf::from("/z")));
        // Un panel sin carpeta: lo que vuelva de la anterior ya no es del foco.
        assert_eq!(foco.apply(&opened("c", None)), None);
        assert_eq!(foco.apply(&focus("c")), None);
        assert_eq!(foco.pedido, None);
        assert_eq!(foco.apply(&focus("b")), Some(PathBuf::from("/z")));
    }
}
