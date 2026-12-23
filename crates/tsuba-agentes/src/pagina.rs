//! `tsuba-agentes pagina`: un agente abre algo en el explorador de su pestaña y ve cómo quedó. Se lo pide a la app por su
//! socket (`tsuba_plugin::pagina`), que decide qué puede abrir y qué puede ver. Siempre termina, y el error dice qué hacer.

use std::ffi::OsString;
use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tsuba_plugin::pagina::{CONTESTA, Pedido, Que, Respuesta};
use tsuba_plugin::socket::read_line;

/// Lo más que se espera en total: un poco más que lo que la app se da para contestar.
const ESPERA: Duration = Duration::from_secs(CONTESTA.as_secs() + 1);
/// La respuesta más larga: el texto de una página, con cada letra escapada.
const MAX_RESPUESTA: usize = 4 * 1024 * 1024;

/// Los textos del comando, en español y en inglés.
pub struct Textos {
    pub uso: &'static str,
    uso_ir: &'static str,
    fuera: &'static str,
    cerrada: &'static str,
    sin_permiso: &'static str,
    sin_respuesta: &'static str,
    cortado: &'static str,
    vacio: &'static str,
    sin_copiar: &'static str,
}

const ES: Textos = Textos {
    uso: "uso: tsuba-agentes pagina <archivo o dirección>
     tsuba-agentes pagina captura [--a ruta.png]
     tsuba-agentes pagina texto
     tsuba-agentes pagina consola
  abre algo en el explorador de tu pestaña, sin quitarle las teclas a la persona, y enseña cómo quedó
  <archivo>: una página .html o .htm, desde donde corres el comando; si se llama como una de esas palabras, ./captura
  <dirección>: con https:// o http://, o un servidor de esta Mac, como localhost:3000
  captura: imprime la ruta de un PNG con lo que se ve; con --a, lo copia ahí
  texto y consola: imprimen lo que se lee en la página y lo que escribió en su consola",
    uso_ir: "uso: tsuba-agentes ir <panel>\n  trae Tsuba al frente en ese panel, como 4127-3",
    fuera: "solo funciona dentro de un panel de Tsuba: falta TSUBA_PANE. Dale a la persona la ruta o la dirección",
    cerrada: "Tsuba no está abierta, o es de antes de este comando. Dale a la persona la ruta o la dirección",
    sin_permiso: "el sistema no me deja hablarle a Tsuba: casi siempre es el sandbox del agente. Pide permiso para correr \
                  este comando fuera de él",
    sin_respuesta: "Tsuba no contestó a tiempo. Vuelve a intentarlo",
    cortado: "(se cortó: había más)",
    vacio: "(vacío)",
    sin_copiar: "la captura está en {ruta}, pero no la pude copiar a {a}: {err}",
};

const EN: Textos = Textos {
    uso: "usage: tsuba-agentes pagina <file or address>
       tsuba-agentes pagina captura [--a path.png]
       tsuba-agentes pagina texto
       tsuba-agentes pagina consola
  opens something in your tab's browser, without taking the person's keyboard, and shows how it looks
  <file>: an .html or .htm page, from where you run the command; if it is named like one of those words, ./captura
  <address>: with https:// or http://, or a server on this Mac, like localhost:3000
  captura: prints the path of a PNG of what is in view; with --a, copies it there
  texto and consola: print what the page reads and what it wrote to its console",
    uso_ir: "usage: tsuba-agentes ir <pane>\n  brings Tsuba to the front at that pane, like 4127-3",
    fuera: "it only works inside a Tsuba pane: TSUBA_PANE is missing. Give the person the path or the address",
    cerrada: "Tsuba is not open, or is older than this command. Give the person the path or the address",
    sin_permiso: "the system does not let me talk to Tsuba: it is usually the agent's sandbox. Ask for permission to run \
                  this command outside it",
    sin_respuesta: "Tsuba did not answer in time. Try again",
    cortado: "(cut: there was more)",
    vacio: "(empty)",
    sin_copiar: "the capture is at {ruta}, but it could not be copied to {a}: {err}",
};

/// Los textos en el idioma de las variables, con la regla de la app: en español si empieza con «es».
pub fn textos(var: impl Fn(&str) -> Option<String>) -> &'static Textos {
    let dice = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| var(v).filter(|v| !v.is_empty()));
    if dice.is_some_and(|v| v.starts_with("es")) {
        &ES
    } else {
        &EN
    }
}

/// Lee `<archivo o dirección>`, `captura [--a <ruta>]`, `texto` o `consola`. `None` si no se entiende.
fn que(args: &[OsString], desde: &Path) -> Option<(Que, Option<PathBuf>)> {
    let sin_copia = |que| Some((que, None));
    match args {
        [una] if una == "captura" => sin_copia(Que::Captura),
        [una, a, ruta] if una == "captura" && a == "--a" => {
            Some((Que::Captura, Some(desde.join(ruta))))
        }
        [una] if una == "texto" => sin_copia(Que::Texto),
        [una] if una == "consola" => sin_copia(Que::Consola),
        [una] if !una.is_empty() && !una.to_string_lossy().starts_with("--") => {
            sin_copia(Que::Abrir {
                que: una.to_str()?.to_owned(),
                desde: desde.to_owned(),
            })
        }
        _ => None,
    }
}

/// Se lo pide a la app. El error es por qué no se pudo hablar con ella.
fn pedir(sock: &Path, pedido: &Pedido, t: &'static Textos) -> Result<Respuesta, &'static str> {
    let mut app = UnixStream::connect(sock).map_err(|err| match err.kind() {
        io::ErrorKind::PermissionDenied => t.sin_permiso,
        _ => t.cerrada,
    })?;
    let mut linea = serde_json::to_vec(pedido).map_err(|_| t.sin_respuesta)?;
    linea.push(b'\n');
    app.write_all(&linea).map_err(|_| t.cerrada)?;
    let dio = read_line(&mut app, MAX_RESPUESTA, Instant::now() + ESPERA);
    dio.and_then(|dio| serde_json::from_slice(&dio).ok())
        .ok_or(t.sin_respuesta)
}

/// `pedir` en otro hilo: hasta conectarse puede esperar, y el comando no se queda colgado por nada.
fn pedir_a_tiempo(
    state_dir: &Path,
    pedido: Pedido,
    t: &'static Textos,
) -> Result<Respuesta, &'static str> {
    let sock = state_dir.join(tsuba_plugin::pagina::SOCK);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(pedir(&sock, &pedido, t));
    });
    rx.recv_timeout(ESPERA).unwrap_or(Err(t.sin_respuesta))
}

/// `tsuba-agentes ir <panel>`: trae Tsuba al frente en ese panel. Sale con los códigos de `pagina`.
pub fn ir(args: &[OsString], state_dir: &Path, t: &'static Textos) -> i32 {
    let [pane] = args else {
        eprintln!("{}", t.uso_ir);
        return 2;
    };
    let pedido = Pedido {
        pane: pane.to_string_lossy().into_owned(),
        que: Que::Ir,
    };
    let por = match pedir_a_tiempo(state_dir, pedido, t) {
        Ok(Respuesta::No { por }) => por,
        Ok(_) => return 0,
        Err(por) => por.to_owned(),
    };
    eprintln!("tsuba-agentes ir: {por}");
    1
}

/// Corre el comando. Da con qué código sale: 2 si no se entiende lo que se pide y 1 si no se pudo.
pub fn pagina(
    args: &[OsString],
    pane: Option<String>,
    state_dir: &Path,
    desde: &Path,
    t: &'static Textos,
) -> i32 {
    let falla = |por: &str| {
        eprintln!("tsuba-agentes pagina: {por}");
        1
    };
    let Some((que, copia)) = que(args, desde) else {
        eprintln!("{}", t.uso);
        return 2;
    };
    let Some(pane) = pane.filter(|p| !p.is_empty()) else {
        return falla(t.fuera);
    };
    let respuesta = match pedir_a_tiempo(state_dir, Pedido { pane, que }, t) {
        Ok(respuesta) => respuesta,
        Err(por) => return falla(por),
    };
    match respuesta {
        Respuesta::Listo { dice } => println!("{dice}"),
        Respuesta::Captura { ruta } => {
            // La copia el comando, con sus permisos: la app no escribe donde un agente le diga.
            let esta = match copia {
                None => ruta,
                Some(a) => match std::fs::copy(&ruta, &a) {
                    Ok(_) => a,
                    Err(err) => {
                        let por = t.sin_copiar.replace("{ruta}", &ruta.to_string_lossy());
                        let por = por.replace("{a}", &a.to_string_lossy());
                        return falla(&por.replace("{err}", &err.to_string()));
                    }
                },
            };
            println!("{}", esta.display());
        }
        Respuesta::Texto { texto, cortado } => {
            if texto.trim().is_empty() {
                eprintln!("{}", t.vacio);
            } else {
                println!("{texto}");
            }
            if cortado {
                eprintln!("{}", t.cortado);
            }
        }
        Respuesta::No { por } => return falla(&por),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_are_orders_and_the_rest_is_opened() {
        let lee = |args: &[&str]| {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            que(&args, Path::new("/r"))
        };
        let abre = |que: &str| {
            let (que, desde) = (que.to_owned(), PathBuf::from("/r"));
            Some((Que::Abrir { que, desde }, None))
        };
        assert_eq!(lee(&["captura"]), Some((Que::Captura, None)));
        let copia = |a: &str| Some((Que::Captura, Some(PathBuf::from(a))));
        assert_eq!(lee(&["captura", "--a", "x.png"]), copia("/r/x.png"));
        assert_eq!(lee(&["captura", "--a", "/t/x.png"]), copia("/t/x.png"));
        assert_eq!(lee(&["texto"]), Some((Que::Texto, None)));
        assert_eq!(lee(&["consola"]), Some((Que::Consola, None)));
        assert_eq!(lee(&["./captura"]), abre("./captura"));
        assert_eq!(lee(&["mi boceto.html"]), abre("mi boceto.html"));
        for mal in [
            &[][..],
            &["captura", "--a"],
            &["captura", "x.png"],
            &["texto", "y"],
            &["a.html", "b.html"],
            &["--ayuda"],
            &[""],
        ] {
            assert_eq!(lee(mal), None, "{mal:?}");
        }
    }

    #[test]
    fn it_speaks_the_language_of_the_variables() {
        let con = |lc_all: &'static str, lang: &'static str| {
            let var = move |v: &str| match v {
                "LC_ALL" => Some(lc_all.to_owned()),
                "LANG" => Some(lang.to_owned()),
                _ => None,
            };
            textos(var).uso.starts_with("uso")
        };
        assert!(con("", "es_MX.UTF-8") && con("es_ES", "en_US"));
        assert!(!con("", "en_US.UTF-8") && !con("C", "es_MX") && !con("", ""));
    }
}
