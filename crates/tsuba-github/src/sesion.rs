//! La sesión de GitHub: el device flow de OAuth, «Usar un token», «Usar la sesión de gh», el llavero del sistema (G2,
//! G7) y la sección GitHub de la ventana de ajustes. Todo lo que toca la red o un proceso corre en un hilo; el bucle solo
//! aplica lo que vuelve.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;
use tsuba_plugin::{Button, Dossier, FromPlugin, Tone};

use crate::api::{Api, Encurso, Resp, Secret};
use crate::gh;
use crate::idioma::t;
use crate::sesion::llavero::Sistema;

/// El `client_id` de la OAuth App de Tsuba. Vacío hasta que Javier la registre (G7): sin él no hay device flow y solo
/// funciona «Usar un token».
pub const CLIENT_ID: &str = "";
/// Los permisos que se piden (spec 5.1).
pub const SCOPES: &str = "repo read:org";
/// La web de GitHub, donde vive el device flow (R-14); la API va aparte.
pub const GITHUB: &str = "https://github.com";
/// El id de la sección en los ajustes.
pub const SECCION: &str = "github";
/// La capa con la que llegan los clics y lo escrito en la sección (R-13).
pub const CAPA: &str = "settings:github";
/// El campo donde se pega un token.
pub const CAMPO_TOKEN: &str = "token";

/// Los botones del dossier. El de «Usar un token» lo atiende la app, que abre el campo `token`.
const COPIAR: &str = "copiar";
const USAR_TOKEN: &str = "token";
/// «Usar la sesión de gh»: va seguido del login.
const USAR_GH: &str = "gh:";
/// «Desvincular» (R-42): borra el token del llavero y olvida la sesión.
pub const DESVINCULAR: &str = "desvincular";
pub const APROBACION: &str = "aprobacion";
/// Cada cuánto pregunta la capa por PR e issues (G3): el renglón «Pregunta cada».
pub const SONDEO_S: u64 = 5;
const SEGUNDO: Duration = Duration::from_secs(1);
/// Sin `interval`, el device flow pregunta cada 5 s (RFC 8628).
const INTERVALO: Duration = Duration::from_secs(5);
/// Lo que se suma al intervalo con un `slow_down`.
const MAS_LENTO: Duration = Duration::from_secs(5);

/// Por qué no empezó el device flow: el `error` de GitHub o el campo que faltó.
#[derive(Debug, PartialEq)]
pub struct Error(pub String);

/// Un device flow en curso, a partir de lo que contestó `POST /login/device/code`. `device_code` es la llave para
/// pedir el token: no se imprime.
#[derive(Clone)]
pub struct Flujo {
    pub user_code: String,
    pub verification_uri: String,
    device_code: String,
    pub expires_in: Duration,
    pub interval: Duration,
    desde: Instant,
}

/// Sin el `device_code`.
impl fmt::Debug for Flujo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Flujo")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// Lo que sigue tras preguntar por el token.
pub enum Paso {
    /// Todavía no: preguntar otra vez en ese plazo.
    Esperar(Duration),
    Listo(Secret),
    /// El código venció.
    Vencido,
    /// La persona no autorizó la app, o GitHub dio un error sin arreglo.
    Negado,
}

impl Flujo {
    pub fn empezar(resp: &Value, ahora: Instant) -> Result<Flujo, Error> {
        if let Some(e) = resp.get("error").and_then(Value::as_str) {
            return Err(Error(e.into()));
        }
        let texto = |k: &str| {
            resp.get(k)
                .and_then(Value::as_str)
                .map(String::from)
                .ok_or_else(|| Error(format!("falta {k}")))
        };
        let segundos = |k: &str| resp.get(k).and_then(Value::as_u64).map(Duration::from_secs);
        Ok(Flujo {
            user_code: texto("user_code")?,
            verification_uri: texto("verification_uri")?,
            device_code: texto("device_code")?,
            expires_in: segundos("expires_in").ok_or_else(|| Error("falta expires_in".into()))?,
            interval: segundos("interval").unwrap_or(INTERVALO),
            desde: ahora,
        })
    }

    /// Lo que sigue según `resp`, lo que contestó `POST /login/oauth/access_token`. `Value::Null` (sin red) es
    /// esperar, como `authorization_pending`.
    pub fn paso(&mut self, resp: &Value, ahora: Instant) -> Paso {
        if let Some(token) = resp.get("access_token").and_then(Value::as_str) {
            return Paso::Listo(Secret(token.into()));
        }
        match resp.get("error").and_then(Value::as_str) {
            Some("authorization_pending") | None => {}
            Some("slow_down") => self.interval += MAS_LENTO,
            Some("expired_token") => return Paso::Vencido,
            // `access_denied`, y los que no se arreglan preguntando otra vez.
            Some(_) => return Paso::Negado,
        }
        if self.queda(ahora).is_zero() {
            Paso::Vencido
        } else {
            Paso::Esperar(self.interval)
        }
    }

    /// Lo que le queda al código.
    pub fn queda(&self, ahora: Instant) -> Duration {
        self.expires_in
            .saturating_sub(ahora.saturating_duration_since(self.desde))
    }
}

/// Una org de la persona. `aprobada` es falso si restringe la OAuth App de Tsuba (R-15).
#[derive(Clone, Debug, PartialEq)]
pub struct Org {
    pub login: String,
    pub aprobada: bool,
    pub url: String,
}

/// En qué va el vínculo con GitHub.
#[derive(Debug)]
pub enum Sesion {
    SinVincular,
    Esperando(Flujo),
    Vinculada {
        login: String,
        orgs: Vec<Org>,
    },
    /// Sin `CLIENT_ID` no hay device flow; «Usar un token» sí funciona.
    FaltaApp,
}

/// Lo que salió mal en la última acción; la sección lo dice en lugar de su punto en vivo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aviso {
    TokenRechazado,
    NoContesto,
    Vencido,
    Negado,
    /// `gh` no dio el token de la cuenta elegida.
    GhSinToken,
    /// El token sirve, pero no se pudo guardar: vale hasta cerrar Tsuba.
    SinLlavero,
    /// Lo mismo, porque en Linux no está `secret-tool` (G2).
    SinSecretTool,
}

impl Aviso {
    fn texto(self, lang: &str) -> &'static str {
        let clave = match self {
            Aviso::TokenRechazado => "token-rechazado",
            Aviso::NoContesto => "no-contesto",
            Aviso::Vencido => "vencido",
            Aviso::Negado => "negado",
            Aviso::GhSinToken => "gh-sin-token",
            Aviso::SinLlavero => "sin-llavero",
            Aviso::SinSecretTool => "sin-secret-tool",
        };
        t(lang, clave)
    }

    /// Por qué no se guardó: en Linux, sin `secret-tool` el `spawn` da `NotFound`; lo demás (la colección bloqueada,
    /// un desbloqueo cancelado, un `security` que falla) es «no se pudo».
    fn de_guardar(e: &io::Error, sistema: Sistema) -> Aviso {
        if sistema == Sistema::Linux && e.kind() == io::ErrorKind::NotFound {
            Aviso::SinSecretTool
        } else {
            Aviso::SinLlavero
        }
    }
}

/// Dónde se guarda el token (G2): el llavero del sistema por sus herramientas, o uno en memoria en las pruebas.
pub trait Llavero: Send + Sync {
    /// Guarda el token de `login` en lugar del que hubiera.
    fn guardar(&self, login: &str, token: &Secret) -> io::Result<()>;
    /// El login y el token guardados.
    fn leer(&self) -> Option<(String, Secret)>;
    /// Lo olvida: un 401 desvincula.
    fn borrar(&self);
}

pub mod llavero {
    //! El llavero del sistema: Keychain con `security` en la Mac y Secret Service con `secret-tool` en Linux, con
    //! servicio `tsuba-github` y cuenta = el login (G2). El token va siempre por stdin, nunca en los argumentos.

    use std::io::{self, Write};
    use std::process::{Command, Output, Stdio};

    use super::{Llavero, Secret};

    const SERVICIO: &str = "tsuba-github";

    /// Lo que se le pide al llavero.
    #[derive(Clone, Copy)]
    pub enum Op<'a> {
        Guardar {
            login: &'a str,
            token: &'a Secret,
        },
        Leer,
        Borrar,
        /// Borra la de `login`, una vez guardada la de otro.
        BorrarCuenta(&'a str),
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Sistema {
        Mac,
        Linux,
    }

    impl Sistema {
        pub const ESTE: Sistema = if cfg!(target_os = "macos") {
            Sistema::Mac
        } else {
            Sistema::Linux
        };
    }

    /// El comando y sus argumentos para `op`, sin el token (va por stdin: ver `entrada`).
    pub fn comando(op: Op, sistema: Sistema) -> (String, Vec<String>) {
        let (cmd, args): (&str, Vec<&str>) = match (sistema, op) {
            // El modo interactivo lee el comando entero de stdin: el token no va en los argumentos (`-w` sin valor lo
            // pediría por la terminal, no por stdin).
            (Sistema::Mac, Op::Guardar { .. }) => ("security", vec!["-i"]),
            (Sistema::Mac, Op::Leer) => (
                "security",
                vec!["find-generic-password", "-s", SERVICIO, "-g"],
            ),
            (Sistema::Mac, Op::Borrar) => {
                ("security", vec!["delete-generic-password", "-s", SERVICIO])
            }
            (Sistema::Mac, Op::BorrarCuenta(login)) => (
                "security",
                vec!["delete-generic-password", "-s", SERVICIO, "-a", login],
            ),
            (Sistema::Linux, Op::Guardar { login, .. }) => (
                "secret-tool",
                vec![
                    "store",
                    "--label=Tsuba: GitHub",
                    "service",
                    SERVICIO,
                    "account",
                    login,
                ],
            ),
            (Sistema::Linux, Op::Leer) => (
                "secret-tool",
                vec!["search", "--unlock", "service", SERVICIO],
            ),
            (Sistema::Linux, Op::Borrar) => ("secret-tool", vec!["clear", "service", SERVICIO]),
            (Sistema::Linux, Op::BorrarCuenta(login)) => (
                "secret-tool",
                vec!["clear", "service", SERVICIO, "account", login],
            ),
        };
        (cmd.into(), args.into_iter().map(String::from).collect())
    }

    /// Lo que va por stdin: solo al guardar, con el token.
    pub fn entrada(op: Op, sistema: Sistema) -> io::Result<Vec<u8>> {
        let Op::Guardar { login, token } = op else {
            return Ok(Vec::new());
        };
        match sistema {
            // Una línea de `security -i`: el login y el token se revisan antes, para que no la rompan.
            Sistema::Mac => {
                let login_ok = login
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-');
                let token_ok = token
                    .0
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_');
                if login.is_empty() || token.0.is_empty() || !login_ok || !token_ok {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "un login o un token con caracteres que GitHub no usa",
                    ));
                }
                Ok(format!(
                    "add-generic-password -U -a \"{login}\" -s {SERVICIO} -w \"{}\"\n",
                    token.0
                )
                .into_bytes())
            }
            Sistema::Linux => Ok(token.0.clone().into_bytes()),
        }
    }

    /// El login y el token de lo que imprimió `Op::Leer`.
    pub fn de_la_salida(sistema: Sistema, stdout: &str, stderr: &str) -> Option<(String, Secret)> {
        let (login, token) = match sistema {
            // `find-generic-password -g`: los atributos en stdout y la contraseña en stderr.
            Sistema::Mac => {
                let entre = |texto: &str, antes: &str| {
                    texto.lines().find_map(|l| {
                        let resto = l.trim().strip_prefix(antes)?;
                        Some(resto.strip_suffix('"')?.to_string())
                    })
                };
                (
                    entre(stdout, "\"acct\"<blob>=\""),
                    entre(stderr, "password: \""),
                )
            }
            // `secret-tool search`: renglones `clave = valor`. De memoria, sin verificar (no hay secret-tool en la
            // Mac): se leen stdout y stderr.
            Sistema::Linux => {
                let todo = format!("{stdout}\n{stderr}");
                let valor = |clave: &str| {
                    todo.lines()
                        .find_map(|l| l.strip_prefix(clave))
                        .map(|v| v.trim().to_string())
                };
                (valor("attribute.account = "), valor("secret = "))
            }
        };
        let (login, token) = (login?, token?);
        (!login.is_empty() && !token.is_empty()).then_some((login, Secret(token)))
    }

    /// El llavero de esta máquina.
    pub struct DelSistema;

    impl Llavero for DelSistema {
        /// Nunca deja a la persona sin token: valida antes de tocar nada, escribe el nuevo (`-U` en la Mac y `store`
        /// en Linux reemplazan el de la misma cuenta) y solo después borra el de otro login.
        fn guardar(&self, login: &str, token: &Secret) -> io::Result<()> {
            let nueva = Op::Guardar { login, token };
            entrada(nueva, Sistema::ESTE)?;
            let anterior = self.leer().map(|(l, _)| l).filter(|l| l != login);
            let salida = correr(nueva, Sistema::ESTE)?;
            if !salida.status.success() {
                return Err(io::Error::other(format!(
                    "{} terminó con {}",
                    comando(nueva, Sistema::ESTE).0,
                    salida.status
                )));
            }
            if let Some(anterior) = anterior {
                let _ = correr(Op::BorrarCuenta(&anterior), Sistema::ESTE);
            }
            Ok(())
        }

        fn leer(&self) -> Option<(String, Secret)> {
            let salida = correr(Op::Leer, Sistema::ESTE)
                .ok()
                .filter(|s| s.status.success())?;
            de_la_salida(
                Sistema::ESTE,
                &String::from_utf8_lossy(&salida.stdout),
                &String::from_utf8_lossy(&salida.stderr),
            )
        }

        fn borrar(&self) {
            let _ = correr(Op::Borrar, Sistema::ESTE);
        }
    }

    /// Corre la herramienta con su entrada por stdin. Su stdout y su stderr se capturan y no llegan al registro: en la
    /// Mac, `-g` pone el token en stderr.
    fn correr(op: Op, sistema: Sistema) -> io::Result<Output> {
        let (cmd, args) = comando(op, sistema);
        let entrada = entrada(op, sistema)?;
        let mut hijo = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Al soltarse, stdin se cierra y la herramienta termina de leer.
        if let Some(mut stdin) = hijo.stdin.take()
            && let Err(e) = stdin.write_all(&entrada)
        {
            // Sin stdin el hijo termina; se recoge para no dejar un zombi.
            drop(stdin);
            let _ = hijo.wait();
            return Err(e);
        }
        hijo.wait_with_output()
    }

    /// Un llavero en memoria, para las pruebas: el del sistema no se toca.
    #[cfg(test)]
    #[derive(Default)]
    pub struct EnMemoria(pub std::sync::Mutex<Option<(String, String)>>);

    #[cfg(test)]
    impl Llavero for EnMemoria {
        fn guardar(&self, login: &str, token: &Secret) -> io::Result<()> {
            *self.0.lock().unwrap() = Some((login.into(), token.0.clone()));
            Ok(())
        }

        fn leer(&self) -> Option<(String, Secret)> {
            let guardado = self.0.lock().unwrap();
            guardado
                .clone()
                .map(|(login, token)| (login, Secret(token)))
        }

        fn borrar(&self) {
            *self.0.lock().unwrap() = None;
        }
    }
}

/// Dónde está GitHub y dónde se guarda el token. `main` usa los de verdad; las pruebas, un servidor falso y el llavero
/// en memoria.
#[derive(Clone)]
pub struct Entorno {
    /// La URL de la API.
    pub api: String,
    /// La de la web, para el device flow.
    pub github: String,
    pub client_id: String,
    pub llavero: Arc<dyn Llavero>,
    /// El `gh` de la persona, si lo tiene.
    pub gh: Option<PathBuf>,
    /// Cada cuánto pregunta la capa abierta (G3); las pruebas lo acortan.
    pub sondeo: Duration,
}

/// Un token que GitHub aceptó.
pub struct Vinculo {
    pub login: String,
    pub orgs: Vec<Org>,
    pub token: Secret,
    /// Salió del llavero: no hay que guardarlo.
    pub guardado: bool,
}

/// Lo que se le pide al llavero, en orden y en su hilo.
enum Orden {
    Guardar(String, Secret),
    Borrar,
}

/// Lo que vuelve de los hilos de la sesión al bucle.
pub enum Evento {
    Codigo(Result<Flujo, Aviso>),
    /// Cómo acabó un intento de vincular, con su número (`Cuenta::intento`).
    Intento(u64, Result<Vinculo, Aviso>),
    Aviso(Aviso),
    /// Las cuentas con sesión en `gh`.
    Gh(Vec<String>),
    /// Pasó un segundo del flujo: «Vence en» y la onda cambian.
    Tic,
}

type Avisar = Arc<dyn Fn(Evento) + Send + Sync>;

/// La cuenta de GitHub del plugin: la sesión, el aviso de la última acción y el token.
pub struct Cuenta {
    pub sesion: Sesion,
    pub aviso: Option<Aviso>,
    /// El idioma de la sección, el del `hello` (`idioma::del_hello`); español hasta que llega.
    pub lang: &'static str,
    /// El token de la sesión, para la API.
    token: Option<Secret>,
    /// Las cuentas con sesión en `gh`, la última vez que se abrió la sección.
    gh: Vec<String>,
    entorno: Entorno,
    avisar: Avisar,
    encurso: Encurso,
    /// El número del último intento de vincular que empezó.
    ultimo: u64,
    /// Los intentos hasta este ya no cuentan: se vinculó con él o con uno posterior, o la persona desvinculó.
    piso: u64,
    /// La fila del llavero: así queda como lo último que decidió el bucle, sin importar cuánto tarde.
    llavero: Fila,
    /// El hilo del sondeo del flujo sigue mientras valga `true`.
    sondeo: Option<Arc<AtomicBool>>,
}

impl Cuenta {
    /// `avisar` lleva al bucle lo que termina en los hilos.
    pub fn new(entorno: Entorno, avisar: impl Fn(Evento) + Send + Sync + 'static) -> Cuenta {
        let avisar: Avisar = Arc::new(avisar);
        Cuenta {
            sesion: if entorno.client_id.is_empty() {
                Sesion::FaltaApp
            } else {
                Sesion::SinVincular
            },
            aviso: None,
            lang: "es",
            token: None,
            gh: Vec::new(),
            llavero: Fila::new(entorno.llavero.clone(), avisar.clone()),
            entorno,
            avisar,
            encurso: Encurso::default(),
            ultimo: 0,
            piso: 0,
            sondeo: None,
        }
    }

    /// Lee el llavero en un hilo: si ya hay token, la sesión queda vinculada, con sus orgs si GitHub contesta.
    pub fn arrancar(&mut self) {
        let (entorno, avisar) = (self.entorno.clone(), self.avisar.clone());
        let intento = self.intento();
        thread::spawn(move || {
            if let Some((login, token)) = entorno.llavero.leer() {
                let api = Api::new(entorno.api.clone(), Some(token.clone()));
                let orgs = orgs(&api, &entorno.github);
                avisar(Evento::Intento(
                    intento,
                    Ok(Vinculo {
                        login,
                        orgs,
                        token,
                        guardado: true,
                    }),
                ));
            }
        });
    }

    /// La sección se mostró: busca las cuentas de `gh` y, sin vincular, pide un código.
    pub fn abrir(&mut self) {
        self.buscar_gh();
        if matches!(self.sesion, Sesion::SinVincular) {
            self.pedir_codigo();
        }
    }

    /// Un clic en un botón de la sección.
    pub fn clic(&mut self, button: &str) -> Vec<FromPlugin> {
        if let Some(login) = button.strip_prefix(USAR_GH) {
            return self.usar_gh(login);
        }
        match (button, &self.sesion) {
            (COPIAR, Sesion::Esperando(f)) => vec![
                FromPlugin::Copy {
                    text: f.user_code.clone(),
                },
                FromPlugin::OpenUrl {
                    url: f.verification_uri.clone(),
                },
            ],
            // El código anterior venció o no llegó: otro.
            (COPIAR, Sesion::SinVincular) => {
                self.pedir_codigo();
                Vec::new()
            }
            // La página donde se pide la aprobación de las orgs (R-12); sin la app, la de la org.
            (APROBACION, Sesion::Vinculada { orgs, .. }) => {
                let url = if self.entorno.client_id.is_empty() {
                    orgs.iter().find(|o| !o.aprobada).map(|o| o.url.clone())
                } else {
                    Some(format!(
                        "{}/settings/connections/applications/{}",
                        self.entorno.github, self.entorno.client_id
                    ))
                };
                url.map(|url| FromPlugin::OpenUrl { url })
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// Lo escrito en el campo del token: se prueba con `GET /user` en un hilo.
    pub fn token(&mut self, texto: &str) {
        let token = Secret(texto.trim().into());
        self.intentar(move || Some(token));
    }

    /// El número de un intento de vincular que empieza.
    fn intento(&mut self) -> u64 {
        self.ultimo += 1;
        self.ultimo
    }

    /// Vincula con el token que dé `leer`, en un hilo.
    fn intentar(&mut self, leer: impl FnOnce() -> Option<Secret> + Send + 'static) {
        let (entorno, avisar) = (self.entorno.clone(), self.avisar.clone());
        let intento = self.intento();
        thread::spawn(move || {
            let acabo = leer()
                .ok_or(Aviso::GhSinToken)
                .and_then(|token| vincular(&entorno, token));
            avisar(Evento::Intento(intento, acabo));
        });
    }

    /// Lo que volvió de un hilo. `true` si la sección cambió.
    pub fn aplicar(&mut self, ev: Evento) -> bool {
        match ev {
            Evento::Codigo(Ok(flujo)) => {
                // Llegó tarde: ya hay un flujo o ya está vinculada.
                if !matches!(self.sesion, Sesion::SinVincular) {
                    return false;
                }
                let sigue = Arc::new(AtomicBool::new(true));
                self.sondeo = Some(sigue.clone());
                let (entorno, avisar) = (self.entorno.clone(), self.avisar.clone());
                let (copia, intento) = (flujo.clone(), self.intento());
                thread::spawn(move || sondear(copia, &entorno, &sigue, &avisar, intento));
                self.sesion = Sesion::Esperando(flujo);
                self.aviso = None;
            }
            Evento::Codigo(Err(aviso)) => self.aviso = Some(aviso),
            Evento::Intento(n, _) if n <= self.piso => return false,
            Evento::Intento(_, Err(aviso)) => self.aviso = Some(aviso),
            Evento::Intento(
                n,
                Ok(Vinculo {
                    login,
                    orgs,
                    token,
                    guardado,
                }),
            ) => {
                self.piso = n;
                self.parar_sondeo();
                if !guardado {
                    self.llavero
                        .pedir(Orden::Guardar(login.clone(), token.clone()));
                }
                self.sesion = Sesion::Vinculada { login, orgs };
                self.token = Some(token);
                self.aviso = None;
            }
            Evento::Aviso(aviso @ (Aviso::Vencido | Aviso::Negado)) => {
                if !matches!(self.sesion, Sesion::Esperando(_)) {
                    return false;
                }
                self.parar_sondeo();
                self.sesion = Sesion::SinVincular;
                self.aviso = Some(aviso);
            }
            Evento::Aviso(aviso) => self.aviso = Some(aviso),
            Evento::Gh(cuentas) => {
                let cambio = self.gh != cuentas;
                self.gh = cuentas;
                return cambio;
            }
            Evento::Tic => return matches!(self.sesion, Sesion::Esperando(_)),
        }
        true
    }

    /// El token y el login, si está vinculada: con ellos la capa le pide a la API.
    pub fn credencial(&self) -> Option<(&Secret, &str)> {
        match (&self.token, &self.sesion) {
            (Some(token), Sesion::Vinculada { login, .. }) => Some((token, login)),
            _ => None,
        }
    }

    /// «Desvincular» (R-42): además de lo que hace un 401, cancela lo que se esté vinculando.
    pub fn desvincular_a_mano(&mut self) -> bool {
        self.piso = self.ultimo;
        self.aviso = None;
        self.desvincular()
    }

    /// Un 401 o «Desvincular»: lo olvida, lo borra del llavero (en un hilo, sin escribir nada en el registro) y
    /// queda sin vincular. `false` si ya estaba sin token: varios 401 seguidos desvinculan una vez.
    pub fn desvincular(&mut self) -> bool {
        if self.token.take().is_none() {
            return false;
        }
        self.sesion = if self.entorno.client_id.is_empty() {
            Sesion::FaltaApp
        } else {
            Sesion::SinVincular
        };
        self.llavero.pedir(Orden::Borrar);
        true
    }

    /// Un repo de `org` dio `Restricted` (R-15): la org deja de estar aprobada y «Pedir aprobación» abre `url` si no
    /// hay `CLIENT_ID` (R-12). `true` si la sección cambió.
    pub fn restringida(&mut self, org: &str, url: &str) -> bool {
        let Sesion::Vinculada { orgs, .. } = &mut self.sesion else {
            return false;
        };
        match orgs.iter_mut().find(|o| o.login == org) {
            Some(o) if !o.aprobada => false,
            Some(o) => {
                o.aprobada = false;
                o.url = url.into();
                true
            }
            None => {
                orgs.push(Org {
                    login: org.into(),
                    aprobada: false,
                    url: url.into(),
                });
                true
            }
        }
    }

    /// La sección GitHub de los ajustes, como está ahora, en el idioma del `hello`.
    pub fn seccion(&self, ahora: Instant) -> FromPlugin {
        seccion(&self.sesion, self.aviso, &self.gh, self.lang, ahora)
    }

    /// Las cuentas con sesión en `gh`, en un hilo.
    fn buscar_gh(&self) {
        let Some(gh) = self.entorno.gh.clone() else {
            return;
        };
        let Some(guard) = self.encurso.tomar("gh") else {
            return;
        };
        let avisar = self.avisar.clone();
        thread::spawn(move || {
            let _guard = guard;
            avisar(Evento::Gh(gh::cuentas(&gh, gh::PLAZO)));
        });
    }

    /// Lee el token de `login` en `gh`, una vez, y sigue como uno pegado. Solo una cuenta que la sección ofreció. Quita
    /// el aviso de la vez anterior.
    fn usar_gh(&mut self, login: &str) -> Vec<FromPlugin> {
        let (Some(login), Some(gh)) = (
            self.gh.iter().find(|l| *l == login).cloned(),
            self.entorno.gh.clone(),
        ) else {
            return Vec::new();
        };
        self.intentar(move || gh::token(&gh, &login, gh::PLAZO));
        self.aviso = None;
        vec![self.seccion(Instant::now())]
    }

    fn parar_sondeo(&mut self) {
        if let Some(sigue) = self.sondeo.take() {
            sigue.store(false, Ordering::Relaxed);
        }
    }

    /// `POST /login/device/code` en un hilo, uno a la vez.
    fn pedir_codigo(&mut self) {
        let Some(guard) = self.encurso.tomar("codigo") else {
            return;
        };
        let (entorno, avisar) = (self.entorno.clone(), self.avisar.clone());
        thread::spawn(move || {
            let _guard = guard;
            let github = Api::new(entorno.github.clone(), None);
            let campos = [("client_id", entorno.client_id.as_str()), ("scope", SCOPES)];
            let codigo = match github.formulario("/login/device/code", &campos) {
                Resp::Fresh { body, .. } => Flujo::empezar(&body, Instant::now()).map_err(|e| {
                    eprintln!("github: GitHub no dio el código: {}", e.0);
                    Aviso::NoContesto
                }),
                otra => {
                    eprintln!("github: GitHub no dio el código: {otra:?}");
                    Err(Aviso::NoContesto)
                }
            };
            avisar(Evento::Codigo(codigo));
        });
    }
}

/// El hilo que guarda y borra en el llavero, en el orden en que se le pide. Si no puede guardar, avisa. Al soltarla se
/// espera lo pendiente: salir justo después de vincular o desvincular no lo pierde (la app le pone tope a la espera).
struct Fila {
    ordenes: Option<Sender<Orden>>,
    hilo: Option<JoinHandle<()>>,
}

impl Fila {
    fn new(llavero: Arc<dyn Llavero>, avisar: Avisar) -> Fila {
        let (tx, ordenes) = mpsc::channel();
        let hilo = thread::spawn(move || {
            for orden in ordenes {
                match orden {
                    Orden::Borrar => llavero.borrar(),
                    Orden::Guardar(login, token) => {
                        if let Err(e) = llavero.guardar(&login, &token) {
                            eprintln!("github: no se pudo guardar en el llavero: {e}");
                            avisar(Evento::Aviso(Aviso::de_guardar(&e, Sistema::ESTE)));
                        }
                    }
                }
            }
        });
        Fila {
            ordenes: Some(tx),
            hilo: Some(hilo),
        }
    }

    fn pedir(&self, orden: Orden) {
        if let Some(tx) = &self.ordenes {
            let _ = tx.send(orden);
        }
    }
}

impl Drop for Fila {
    fn drop(&mut self) {
        // Sin el `Sender`, el hilo termina lo que tenía y sale.
        self.ordenes = None;
        if let Some(hilo) = self.hilo.take() {
            let _ = hilo.join();
        }
    }
}

/// Pregunta por el token cada `interval` hasta que llegue, venza o lo nieguen. Entre pregunta y pregunta avisa cada
/// segundo, para que «Vence en» corra. Para en cuanto `sigue` es falso.
fn sondear(mut flujo: Flujo, entorno: &Entorno, sigue: &AtomicBool, avisar: &Avisar, intento: u64) {
    let github = Api::new(entorno.github.clone(), None);
    let campos = |flujo: &Flujo| {
        [
            ("client_id", entorno.client_id.clone()),
            ("device_code", flujo.device_code.clone()),
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:device_code".into(),
            ),
        ]
    };
    let mut falta = flujo.interval;
    loop {
        let dormir = falta.min(SEGUNDO);
        thread::sleep(dormir);
        falta -= dormir;
        if !sigue.load(Ordering::Relaxed) {
            return;
        }
        if !falta.is_zero() {
            avisar(Evento::Tic);
            continue;
        }
        let campos = campos(&flujo);
        let campos: Vec<(&str, &str)> = campos.iter().map(|(k, v)| (*k, v.as_str())).collect();
        // Sin red o con un error del servidor se pregunta otra vez, mientras el código no venza.
        let body = match github.formulario("/login/oauth/access_token", &campos) {
            Resp::Fresh { body, .. } => body,
            _ => Value::Null,
        };
        let paso = flujo.paso(&body, Instant::now());
        if !sigue.load(Ordering::Relaxed) {
            return;
        }
        match paso {
            Paso::Esperar(plazo) => {
                falta = plazo;
                avisar(Evento::Tic);
            }
            Paso::Listo(token) => {
                return avisar(Evento::Intento(intento, vincular(entorno, token)));
            }
            Paso::Vencido => return avisar(Evento::Aviso(Aviso::Vencido)),
            Paso::Negado => return avisar(Evento::Aviso(Aviso::Negado)),
        }
    }
}

/// Prueba `token` con `GET /user` y, si GitHub lo acepta, trae sus orgs.
fn vincular(entorno: &Entorno, token: Secret) -> Result<Vinculo, Aviso> {
    let api = Api::new(entorno.api.clone(), Some(token.clone()));
    // R-17: solo un 401 u otro 4xx ponen en duda el token. Sin red, sin cuota, con GitHub caído, una respuesta que no
    // es JSON o que no trae el login, «GitHub no contestó».
    let login = match api.get("/user", None) {
        Resp::Fresh { body, .. } => body.get("login").and_then(Value::as_str).map(String::from),
        Resp::Unauthorized | Resp::Restricted { .. } => return Err(Aviso::TokenRechazado),
        Resp::Rejected { status, .. } if (400..500).contains(&status) => {
            return Err(Aviso::TokenRechazado);
        }
        _ => None,
    };
    let login = login.ok_or(Aviso::NoContesto)?;
    let orgs = orgs(&api, &entorno.github);
    Ok(Vinculo {
        login,
        orgs,
        token,
        guardado: false,
    })
}

/// Las orgs de la persona, aprobadas hasta que un repo diga lo contrario (R-15). Sin respuesta, ninguna.
fn orgs(api: &Api, github: &str) -> Vec<Org> {
    let Resp::Fresh { body, .. } = api.get("/user/orgs?per_page=50", None) else {
        return Vec::new();
    };
    body.as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| o.get("login").and_then(Value::as_str))
        .map(|login| Org {
            login: login.into(),
            aprobada: true,
            url: format!("{github}/{login}"),
        })
        .collect()
}

/// La sección GitHub de los ajustes: «NEXUS» y 網 detrás, y el dossier.
pub fn seccion(
    s: &Sesion,
    aviso: Option<Aviso>,
    gh: &[String],
    lang: &str,
    ahora: Instant,
) -> FromPlugin {
    FromPlugin::SettingsSection {
        id: SECCION.into(),
        ghost: "NEXUS".into(),
        kanji: '網',
        title: "GitHub".into(),
        dossier: Box::new(dossier(s, aviso, gh, lang, ahora)),
    }
}

/// El dossier de la sección, con la copia del boceto, en `lang`. `aviso`, si lo hay, va en lugar del punto en vivo. Cada
/// cuenta de `gh` lleva su botón, menos la ya vinculada.
pub fn dossier(
    s: &Sesion,
    aviso: Option<Aviso>,
    gh: &[String],
    lang: &str,
    ahora: Instant,
) -> Dossier {
    let boton = |text: &str, icon: &str, button: &str, primary, off: Option<&str>| Button {
        text: text.into(),
        icon: icon.into(),
        button: button.into(),
        primary,
        off: off.map(String::from),
        menu: Vec::new(),
    };
    let copiar = |off| {
        boton(
            t(lang, "copiar-y-abrir"),
            "arrow-square-out",
            COPIAR,
            true,
            off,
        )
    };
    let token = boton(t(lang, "usar-token"), "", USAR_TOKEN, false, None);
    let vinculada = match s {
        Sesion::Vinculada { login, .. } => login.as_str(),
        _ => "",
    };
    let de_gh = gh
        .iter()
        .filter(|login| !login.eq_ignore_ascii_case(vinculada))
        .map(|login| {
            let texto = t(lang, "usar-gh").replace("{login}", login);
            boton(&texto, "", &format!("{USAR_GH}{login}"), false, None)
        });
    let sondeo = |n: u64| t(lang, "sondeo").replace("{n}", &n.to_string());
    let mut d = Dossier {
        label: format!("網 · {}", t(lang, "vinculo")),
        status: t(lang, "sin-vincular").into(),
        sub: t(lang, "sub").into(),
        rows: vec![
            (t(lang, "permisos").into(), "repo · read:org".into()),
            (
                t(lang, "se-guarda-en").into(),
                donde(Sistema::ESTE, lang).into(),
            ),
            (
                t(lang, "pregunta-cada").into(),
                t(lang, "cada-s").replace("{n}", &SONDEO_S.to_string()),
            ),
        ],
        image: Some("crisipo".into()),
        ..Dossier::default()
    };
    match s {
        Sesion::SinVincular => {
            d.live = Some((format!("網 · {}", t(lang, "pidiendo-codigo")), Tone::Dim));
            d.buttons = vec![copiar(None), token];
            d.buttons.extend(de_gh);
        }
        Sesion::FaltaApp => {
            d.buttons = vec![copiar(Some(t(lang, "falta-app"))), token];
            d.buttons.extend(de_gh);
        }
        Sesion::Esperando(f) => {
            let queda = f.queda(ahora);
            let donde = f
                .verification_uri
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            d.live = Some((format!("網 · {}", t(lang, "esperando-codigo")), Tone::Amber));
            d.data = vec![
                (
                    t(lang, "codigo").into(),
                    f.user_code.clone(),
                    t(lang, "escribelo-en").replace("{donde}", donde),
                ),
                (
                    t(lang, "vence-en").into(),
                    mm_ss(queda),
                    t(lang, "de-t").replace("{t}", &mm_ss(f.expires_in)),
                ),
            ];
            d.buttons = vec![copiar(None), token];
            d.buttons.extend(de_gh);
            d.wave =
                (!f.expires_in.is_zero()).then(|| queda.as_secs_f32() / f.expires_in.as_secs_f32());
            // Con los botones de `gh` no cabe en la ventana.
            d.barcode = gh.is_empty().then(|| format!("TSUBA-GH-{}", f.user_code));
            d.pulse = Some(sondeo(f.interval.as_secs()));
        }
        Sesion::Vinculada { login, orgs } => {
            d.status = t(lang, "conectado-como").replace("{login}", login);
            for o in orgs {
                let estado = if o.aprobada {
                    t(lang, "la-ve-tsuba")
                } else {
                    t(lang, "no-aprueba")
                };
                d.rows.push((o.login.clone(), estado.into()));
            }
            if orgs.iter().any(|o| !o.aprobada) {
                d.buttons.push(boton(
                    t(lang, "pedir-aprobacion"),
                    "arrow-square-out",
                    APROBACION,
                    true,
                    None,
                ));
            }
            d.buttons.push(token);
            d.buttons.extend(de_gh);
            d.buttons.push(boton(
                t(lang, "desvincular"),
                "sign-out",
                DESVINCULAR,
                false,
                None,
            ));
            d.pulse = Some(sondeo(SONDEO_S));
        }
    }
    if let Some(aviso) = aviso {
        d.live = Some((aviso.texto(lang).into(), Tone::Rust));
    }
    d
}

/// El renglón «Se guarda en».
fn donde(sistema: Sistema, lang: &str) -> &'static str {
    match sistema {
        Sistema::Mac => t(lang, "llavero-mac"),
        Sistema::Linux => t(lang, "llavero-linux"),
    }
}

/// `872 s` → `14:32`.
fn mm_ss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}", s / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::mpsc::Receiver;

    use serde_json::json;

    use super::llavero::{EnMemoria, Op, comando, de_la_salida, entrada};
    use super::*;

    fn flujo(ahora: Instant) -> Flujo {
        Flujo::empezar(
            &json!({
                "device_code": "3584d83530557fdd1f46af8289938c8ef79f9dc5",
                "user_code": "WDJB-MJHT",
                "verification_uri": "https://github.com/login/device",
                "expires_in": 900,
                "interval": 5
            }),
            ahora,
        )
        .unwrap()
    }

    fn esperar(paso: Paso) -> Duration {
        match paso {
            Paso::Esperar(d) => d,
            _ => panic!("tenía que esperar"),
        }
    }

    #[test]
    fn pending_waits_the_interval() {
        let t0 = Instant::now();
        let mut f = flujo(t0);
        assert_eq!(f.user_code, "WDJB-MJHT");
        assert_eq!(f.verification_uri, "https://github.com/login/device");
        assert_eq!(f.expires_in, Duration::from_secs(900));
        let pendiente = json!({"error": "authorization_pending"});
        assert_eq!(
            esperar(f.paso(&pendiente, t0 + Duration::from_secs(5))),
            Duration::from_secs(5)
        );
        // Sin red no hay respuesta: también se espera.
        assert_eq!(
            esperar(f.paso(&Value::Null, t0 + Duration::from_secs(10))),
            Duration::from_secs(5)
        );
        // Una respuesta sin código no empieza nada.
        assert_eq!(
            Flujo::empezar(&json!({"error": "device_flow_disabled"}), t0).unwrap_err(),
            Error("device_flow_disabled".into())
        );
        assert!(Flujo::empezar(&json!({"user_code": "X"}), t0).is_err());
    }

    #[test]
    fn slow_down_adds_five_seconds() {
        let t0 = Instant::now();
        let mut f = flujo(t0);
        let lento = json!({"error": "slow_down"});
        assert_eq!(esperar(f.paso(&lento, t0)), Duration::from_secs(10));
        // El intervalo nuevo se queda para las siguientes.
        let pendiente = json!({"error": "authorization_pending"});
        assert_eq!(esperar(f.paso(&pendiente, t0)), Duration::from_secs(10));
        assert_eq!(esperar(f.paso(&lento, t0)), Duration::from_secs(15));
    }

    #[test]
    fn expired_and_denied_end_the_flow() {
        let t0 = Instant::now();
        let mut f = flujo(t0);
        assert!(matches!(
            f.paso(&json!({"error": "expired_token"}), t0),
            Paso::Vencido
        ));
        assert!(matches!(
            f.paso(&json!({"error": "access_denied"}), t0),
            Paso::Negado
        ));
        // Pasado `expires_in`, aunque GitHub siga diciendo que espere.
        let pendiente = json!({"error": "authorization_pending"});
        assert!(matches!(
            f.paso(&pendiente, t0 + Duration::from_secs(900)),
            Paso::Vencido
        ));
        // Un error sin arreglo (un `device_code` que no existe) también termina.
        assert!(matches!(
            f.paso(&json!({"error": "incorrect_device_code"}), t0),
            Paso::Negado
        ));
    }

    #[test]
    fn a_token_ends_the_flow() {
        let t0 = Instant::now();
        let mut f = flujo(t0);
        let resp = json!({"access_token": "gho_16C7e42F292c", "token_type": "bearer", "scope": "repo,read:org"});
        match f.paso(&resp, t0 + Duration::from_secs(30)) {
            Paso::Listo(Secret(t)) => assert_eq!(t, "gho_16C7e42F292c"),
            _ => panic!("el token termina el flujo"),
        }
        // `device_code` es una llave: no se imprime.
        let visto = format!("{f:?}");
        assert!(!visto.contains("3584d835"), "{visto}");
    }

    #[test]
    fn the_keychain_command_never_carries_the_token() {
        let token = Secret("ghp_SECRETO123".into());
        for sistema in [Sistema::Mac, Sistema::Linux] {
            for op in [
                Op::Guardar {
                    login: "ana",
                    token: &token,
                },
                Op::Leer,
                Op::Borrar,
            ] {
                let (cmd, args) = comando(op, sistema);
                assert!(!cmd.contains("SECRETO"), "{sistema:?}: {cmd}");
                assert!(
                    args.iter().all(|a| !a.contains("SECRETO")),
                    "{sistema:?}: {args:?}"
                );
                assert!(
                    args.iter().any(|a| a == "tsuba-github") || args == ["-i"],
                    "{sistema:?}: {args:?}"
                );
            }
            // El token va por stdin, y solo al guardar.
            let guardar = Op::Guardar {
                login: "ana",
                token: &token,
            };
            let stdin = String::from_utf8(entrada(guardar, sistema).unwrap()).unwrap();
            assert!(stdin.contains("ghp_SECRETO123"), "{sistema:?}");
            assert!(entrada(Op::Leer, sistema).unwrap().is_empty());
        }
        assert_eq!(
            comando(Op::Leer, Sistema::Mac),
            (
                "security".to_string(),
                vec![
                    "find-generic-password".to_string(),
                    "-s".into(),
                    "tsuba-github".into(),
                    "-g".into()
                ]
            )
        );
        assert_eq!(comando(Op::Borrar, Sistema::Linux).0, "secret-tool");
        // La línea exacta de `security -i`: actualiza (`-U`) la cuenta del login en el servicio de Tsuba.
        let guardar = Op::Guardar {
            login: "ana",
            token: &token,
        };
        assert_eq!(
            String::from_utf8(entrada(guardar, Sistema::Mac).unwrap()).unwrap(),
            "add-generic-password -U -a \"ana\" -s tsuba-github -w \"ghp_SECRETO123\"\n"
        );
        assert_eq!(
            comando(Op::BorrarCuenta("beto"), Sistema::Mac).1,
            [
                "delete-generic-password",
                "-s",
                "tsuba-github",
                "-a",
                "beto"
            ]
        );
        assert_eq!(
            comando(Op::BorrarCuenta("beto"), Sistema::Linux).1,
            ["clear", "service", "tsuba-github", "account", "beto"]
        );
        // En la Mac la línea de `security -i` no admite comillas ni saltos: un token raro no se guarda.
        let raro = Secret("ghp_x\"\ndelete-keychain".into());
        let guardar = Op::Guardar {
            login: "ana",
            token: &raro,
        };
        assert!(entrada(guardar, Sistema::Mac).is_err());
        // Y `guardar` lo rechaza antes de tocar el llavero (en la Mac; en Linux la entrada no se valida).
        if Sistema::ESTE == Sistema::Mac {
            let e = llavero::DelSistema.guardar("ana", &raro).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn a_failed_save_says_why() {
        let no_esta = io::Error::from(io::ErrorKind::NotFound);
        let bloqueada = io::Error::other("secret-tool terminó con 1");
        assert_eq!(
            Aviso::de_guardar(&no_esta, Sistema::Linux),
            Aviso::SinSecretTool
        );
        assert_eq!(
            Aviso::de_guardar(&bloqueada, Sistema::Linux),
            Aviso::SinLlavero
        );
        assert_eq!(Aviso::de_guardar(&no_esta, Sistema::Mac), Aviso::SinLlavero);
        assert_eq!(
            Aviso::SinLlavero.texto("es"),
            "No se pudo guardar en el llavero"
        );
    }

    #[test]
    fn a_github_outage_is_not_a_bad_token() {
        let (base, _rx) = crate::api::tests::servidor(vec![
            ("HTTP/1.1 502 Bad Gateway", String::new()),
            (
                "HTTP/1.1 401 Unauthorized",
                r#"{"message":"Bad credentials"}"#.into(),
            ),
            // R-17: un 2xx que no es JSON, uno sin login y una respuesta que ni es HTTP no ponen en duda el token.
            ("HTTP/1.1 200 OK", "<html>portal cautivo</html>".into()),
            ("HTTP/1.1 200 OK", "{}".into()),
            ("NADA", String::new()),
            // Otro 4xx sí.
            (
                "HTTP/1.1 403 Forbidden",
                r#"{"message":"Resource not accessible by personal access token"}"#.into(),
            ),
        ]);
        let entorno = Entorno {
            api: base.clone(),
            github: base,
            client_id: String::new(),
            llavero: Arc::new(EnMemoria::default()),
            gh: None,
            sondeo: Duration::from_secs(60),
        };
        let token = || Secret("ghp_x".into());
        assert!(matches!(
            vincular(&entorno, token()),
            Err(Aviso::NoContesto)
        ));
        assert!(matches!(
            vincular(&entorno, token()),
            Err(Aviso::TokenRechazado)
        ));
        for _ in 0..3 {
            assert!(matches!(
                vincular(&entorno, token()),
                Err(Aviso::NoContesto)
            ));
        }
        assert!(matches!(
            vincular(&entorno, token()),
            Err(Aviso::TokenRechazado)
        ));
    }

    #[test]
    fn unlinking_forgets_the_token_once() {
        let (mut cuenta, _rx) = cuenta("");
        assert!(!cuenta.desvincular());
        let llavero = cuenta.entorno.llavero.clone();
        llavero.guardar("ana", &Secret("ghp_x".into())).unwrap();
        let n = cuenta.intento();
        cuenta.aplicar(Evento::Intento(n, vinculo("ana", "ghp_x")));
        let (Secret(t), login) = cuenta.credencial().unwrap();
        assert_eq!((t.as_str(), login), ("ghp_x", "ana"));
        assert!(cuenta.desvincular());
        assert!(cuenta.credencial().is_none());
        assert!(matches!(cuenta.sesion, Sesion::FaltaApp));
        // El llavero se borra en un hilo.
        let t0 = Instant::now();
        while llavero.leer().is_some() && t0.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(llavero.leer().is_none());
        assert!(!cuenta.desvincular());
    }

    #[test]
    fn a_restricted_org_stops_being_approved() {
        let org = |login: &str| Org {
            login: login.into(),
            aprobada: true,
            url: format!("https://github.com/{login}"),
        };
        let (mut cuenta, _rx) = cuenta("");
        assert!(!cuenta.restringida("o", "https://github.com/o"));
        cuenta.sesion = Sesion::Vinculada {
            login: "ana".into(),
            orgs: vec![org("o")],
        };
        assert!(cuenta.restringida("o", "https://docs.github.com/x"));
        assert!(!cuenta.restringida("o", "https://docs.github.com/x"));
        // Una org que `/user/orgs` no listó también entra.
        assert!(cuenta.restringida("otra", "https://github.com/otra"));
        let Sesion::Vinculada { orgs, .. } = &cuenta.sesion else {
            panic!("sigue vinculada");
        };
        assert_eq!(
            orgs.iter()
                .map(|o| (o.login.as_str(), o.aprobada, o.url.as_str()))
                .collect::<Vec<_>>(),
            [
                ("o", false, "https://docs.github.com/x"),
                ("otra", false, "https://github.com/otra")
            ]
        );
    }

    #[test]
    fn the_keychain_output_is_read() {
        // Lo que imprime `security find-generic-password -s … -g` (copiado de una prueba en un llavero de juguete).
        let stdout = "keychain: \"/Users/ana/Library/Keychains/login.keychain-db\"\nclass: \"genp\"\nattributes:\n    \
                      0x00000007 <blob>=\"tsuba-github\"\n    \"acct\"<blob>=\"ana\"\n    \"svce\"<blob>=\"tsuba-github\"\n";
        let stderr = "password: \"gho_abc123\"\n";
        let (login, Secret(token)) = de_la_salida(Sistema::Mac, stdout, stderr).unwrap();
        assert_eq!((login.as_str(), token.as_str()), ("ana", "gho_abc123"));
        assert!(de_la_salida(Sistema::Mac, "", "").is_none());
        // `secret-tool search` (de memoria: no hay secret-tool en esta Mac).
        let stdout = "[/org/freedesktop/secrets/collection/login/1]\nlabel = Tsuba: GitHub\nsecret = gho_abc123\n\
                      created = 2026-12-11 10:00:00\nattribute.account = ana\nattribute.service = tsuba-github\n";
        let (login, Secret(token)) = de_la_salida(Sistema::Linux, stdout, "").unwrap();
        assert_eq!((login.as_str(), token.as_str()), ("ana", "gho_abc123"));
    }

    #[test]
    fn the_memory_keychain_keeps_one_account() {
        let llavero = EnMemoria::default();
        assert!(llavero.leer().is_none());
        llavero.guardar("ana", &Secret("t1".into())).unwrap();
        llavero.guardar("beto", &Secret("t2".into())).unwrap();
        let (login, Secret(token)) = llavero.leer().unwrap();
        assert_eq!((login.as_str(), token.as_str()), ("beto", "t2"));
        llavero.borrar();
        assert!(llavero.leer().is_none());
    }

    fn botones(d: &Dossier) -> Vec<(&str, Option<&str>)> {
        d.buttons
            .iter()
            .map(|b| (b.text.as_str(), b.off.as_deref()))
            .collect()
    }

    /// Una cuenta sin red de verdad: lo que avisan sus hilos llega por el canal.
    fn cuenta(client_id: &str) -> (Cuenta, Receiver<Evento>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let entorno = Entorno {
            api: "http://127.0.0.1:9".into(),
            github: "http://127.0.0.1:9".into(),
            client_id: client_id.into(),
            llavero: Arc::new(EnMemoria::default()),
            gh: None,
            sondeo: Duration::from_secs(60),
        };
        let cuenta = Cuenta::new(entorno, move |ev| {
            let _ = tx.lock().unwrap().send(ev);
        });
        (cuenta, rx)
    }

    #[test]
    fn no_client_id_disables_the_device_flow() {
        assert_eq!(CLIENT_ID, "");
        let (mut cuenta, rx) = cuenta(CLIENT_ID);
        assert!(matches!(cuenta.sesion, Sesion::FaltaApp));
        let d = dossier(&cuenta.sesion, None, &[], "es", Instant::now());
        assert_eq!(
            botones(&d),
            [
                (
                    "Copiar y abrir GitHub",
                    Some("Falta registrar la app de Tsuba")
                ),
                ("Usar un token", None)
            ]
        );
        assert_eq!(d.status, "sin vincular");
        // Ni abrir la sección ni el clic piden un código.
        cuenta.abrir();
        assert!(cuenta.clic(COPIAR).is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn the_dossier_shows_the_code_and_what_is_left() {
        let t0 = Instant::now();
        let s = Sesion::Esperando(flujo(t0));
        let d = dossier(&s, None, &[], "es", t0 + Duration::from_secs(28));
        assert_eq!(d.label, "網 · Vínculo de cuenta");
        assert_eq!(d.status, "sin vincular");
        assert_eq!(d.sub, "Tus PR, issues y CI, sin salir de la terminal.");
        assert_eq!(
            d.live,
            Some(("網 · Esperando el código".into(), Tone::Amber))
        );
        assert_eq!(
            d.data,
            [
                (
                    "Código".into(),
                    "WDJB-MJHT".into(),
                    "escríbelo en github.com/login/device".into()
                ),
                ("Vence en".into(), "14:32".into(), "de 15:00".into()),
            ]
        );
        let wave = d.wave.unwrap();
        assert!((wave - 0.969).abs() < 0.001, "{wave}");
        assert_eq!(
            botones(&d),
            [("Copiar y abrir GitHub", None), ("Usar un token", None)]
        );
        assert!(d.buttons[0].primary);
        assert_eq!(d.buttons[0].icon, "arrow-square-out");
        assert_eq!(
            d.rows,
            [
                ("Permisos".into(), "repo · read:org".into()),
                ("Se guarda en".into(), donde(Sistema::ESTE, "es").into()),
                ("Pregunta cada".into(), "5 s, con ETag".into()),
            ]
        );
        assert_eq!(donde(Sistema::Mac, "es"), "el llavero de macOS");
        assert_eq!(donde(Sistema::Linux, "es"), "el llavero (Secret Service)");
        assert_eq!(d.barcode.as_deref(), Some("TSUBA-GH-WDJB-MJHT"));
        assert_eq!(d.pulse.as_deref(), Some("SONDEO 5 S"));
        assert_eq!(d.image.as_deref(), Some("crisipo"));
        let FromPlugin::SettingsSection {
            id, ghost, kanji, ..
        } = seccion(&s, None, &[], "es", t0)
        else {
            panic!("es una sección de ajustes");
        };
        assert_eq!(
            (id.as_str(), ghost.as_str(), kanji),
            ("github", "NEXUS", '網')
        );
        // Un aviso va en lugar del punto en vivo.
        let d = dossier(&s, Some(Aviso::TokenRechazado), &[], "es", t0);
        assert_eq!(
            d.live,
            Some(("GitHub no aceptó ese token".into(), Tone::Rust))
        );
    }

    #[test]
    fn linked_shows_the_login_and_its_orgs() {
        let org = |login: &str, aprobada| Org {
            login: login.into(),
            aprobada,
            url: format!("https://github.com/{login}"),
        };
        let s = Sesion::Vinculada {
            login: "javier".into(),
            orgs: vec![org("estudio-ana", true)],
        };
        let d = dossier(&s, None, &[], "es", Instant::now());
        assert_eq!(d.status, "Conectado como @javier");
        assert!(
            d.rows
                .contains(&("estudio-ana".into(), "la ve Tsuba".into()))
        );
        assert_eq!(
            botones(&d),
            [("Usar un token", None), ("Desvincular", None)]
        );
        let desvincular = d.buttons.last().unwrap();
        assert_eq!(
            (desvincular.icon.as_str(), desvincular.button.as_str()),
            ("sign-out", DESVINCULAR)
        );
        assert_eq!(
            botones(&dossier(&s, None, &[], "en", Instant::now())),
            [("Use a token", None), ("Unlink", None)]
        );
        assert_eq!(d.image.as_deref(), Some("crisipo"));
        assert!(d.data.is_empty() && d.wave.is_none() && d.barcode.is_none());
        // Una org que no aprobó la app: «Pedir aprobación».
        let s = Sesion::Vinculada {
            login: "javier".into(),
            orgs: vec![org("estudio-ana", true), org("kiosko", false)],
        };
        let d = dossier(&s, None, &[], "es", Instant::now());
        assert!(
            d.rows
                .contains(&("kiosko".into(), "todavía no aprueba la app".into()))
        );
        assert_eq!(
            botones(&d),
            [
                ("Pedir aprobación", None),
                ("Usar un token", None),
                ("Desvincular", None)
            ]
        );
        // Sin la app registrada, abre la página de la org.
        let (mut cuenta, _rx) = cuenta("");
        cuenta.sesion = s;
        assert_eq!(
            cuenta.clic(APROBACION),
            [FromPlugin::OpenUrl {
                url: "https://github.com/kiosko".into()
            }]
        );
    }

    #[test]
    fn each_gh_account_has_its_button() {
        let gh = ["ana".to_string(), "beto".into()];
        let ahora = Instant::now();
        let d = dossier(&Sesion::FaltaApp, None, &gh, "es", ahora);
        assert_eq!(
            botones(&d)[1..],
            [
                ("Usar un token", None),
                ("Usar la sesión de gh · @ana", None),
                ("Usar la sesión de gh · @beto", None),
            ]
        );
        let d = dossier(&Sesion::SinVincular, None, &gh[..1], "en", ahora);
        assert_eq!(
            botones(&d)[1..],
            [("Use a token", None), ("Use gh's session · @ana", None)]
        );
        // Ya vinculada: la otra, para cambiar de cuenta. La suya sobra.
        let s = Sesion::Vinculada {
            login: "Ana".into(),
            orgs: Vec::new(),
        };
        assert_eq!(
            botones(&dossier(&s, None, &gh, "es", ahora)),
            [
                ("Usar un token", None),
                ("Usar la sesión de gh · @beto", None),
                ("Desvincular", None),
            ]
        );
    }

    #[test]
    fn only_a_listed_gh_account_is_asked_for() {
        let (mut cuenta, rx) = cuenta("");
        cuenta.entorno.gh = Some(crate::gh::tests::falso("listadas"));
        // Un clic con un login que la sección no ofreció no corre nada.
        assert!(cuenta.clic("gh:ana").is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        cuenta.abrir();
        let ev = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(cuenta.aplicar(ev), "la sección cambió");
        assert_eq!(cuenta.gh, ["ana", "beto"]);
        // Otra vez las mismas: no cambió.
        assert!(!cuenta.aplicar(Evento::Gh(vec!["ana".into(), "beto".into()])));
        // `gh` no tiene el token de `beto`: la sección lo dice.
        cuenta.clic("gh:beto");
        let ev = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(cuenta.aplicar(ev));
        assert_eq!(cuenta.aviso, Some(Aviso::GhSinToken));
        assert_eq!(
            Aviso::GhSinToken.texto("es"),
            "gh no dio el token de esa cuenta"
        );
    }

    #[test]
    fn the_last_attempt_wins() {
        let (base, _rx) = crate::api::tests::servidor_rutas(|ruta| {
            let cuerpo = if ruta == "/user" {
                r#"{"login":"beto"}"#
            } else {
                "[]"
            };
            ("HTTP/1.1 200 OK".into(), cuerpo.into())
        });
        let (mut cuenta, rx) = cuenta("");
        cuenta.entorno.api = base;
        cuenta.entorno.gh = Some(crate::gh::tests::lento("gana"));
        cuenta.gh = vec!["beto".into()];
        cuenta.aviso = Some(Aviso::GhSinToken);
        // El clic quita el aviso de la vez anterior.
        let capa = cuenta.clic("gh:beto");
        assert!(matches!(&capa[..], [FromPlugin::SettingsSection { .. }]));
        assert_eq!(cuenta.aviso, None);
        // Antes de que `gh` conteste, pega un token: ese es el que queda, aunque `gh` termine después.
        cuenta.token("ghp_pegado");
        while let Ok(ev) = rx.recv_timeout(Duration::from_secs(3)) {
            cuenta.aplicar(ev);
        }
        assert_eq!(cuenta.credencial().unwrap().0.0, "ghp_pegado");
        assert_eq!(cuenta.entorno.llavero.leer().unwrap().1.0, "ghp_pegado");
    }

    #[test]
    fn the_barcode_gives_way_to_the_gh_buttons() {
        // Con los botones de `gh` no cabe en una ventana de 620 px, la de una pantalla chica.
        let t0 = Instant::now();
        let s = Sesion::Esperando(flujo(t0));
        let d = dossier(&s, None, &["ana".into()], "es", t0);
        assert_eq!(d.barcode, None);
        assert!(d.wave.is_some());
    }

    fn vinculo(login: &str, token: &str) -> Result<Vinculo, Aviso> {
        Ok(Vinculo {
            login: login.into(),
            orgs: Vec::new(),
            token: Secret(token.into()),
            guardado: false,
        })
    }

    /// El token de la sesión y el del llavero, que al soltar la cuenta ya está al día.
    fn tokens(cuenta: Cuenta) -> (Option<String>, Option<String>) {
        let sesion = cuenta.credencial().map(|(t, _)| t.0.clone());
        let llavero = cuenta.entorno.llavero.clone();
        drop(cuenta);
        (sesion, llavero.leer().map(|(_, t)| t.0))
    }

    fn los_dos(token: &str) -> (Option<String>, Option<String>) {
        (Some(token.into()), Some(token.into()))
    }

    #[test]
    fn a_failed_attempt_does_not_cancel_a_good_one() {
        // El del arranque (o uno que GitHub tarda en contestar) sigue valiendo si el de después falla.
        let (mut cuenta, _rx) = cuenta("");
        let (bueno, malo) = (cuenta.intento(), cuenta.intento());
        cuenta.aplicar(Evento::Intento(malo, Err(Aviso::TokenRechazado)));
        assert!(cuenta.aplicar(Evento::Intento(bueno, vinculo("ana", "ghp_bueno"))));
        assert_eq!(cuenta.aviso, None);
        assert_eq!(tokens(cuenta), los_dos("ghp_bueno"));
    }

    #[test]
    fn an_older_attempt_never_replaces_a_newer_one() {
        let (mut cuenta, _rx) = cuenta("");
        let (viejo, nuevo) = (cuenta.intento(), cuenta.intento());
        cuenta.aplicar(Evento::Intento(nuevo, vinculo("beto", "ghp_nuevo")));
        assert!(!cuenta.aplicar(Evento::Intento(viejo, vinculo("ana", "ghp_viejo"))));
        // Ni su aviso.
        assert!(!cuenta.aplicar(Evento::Intento(viejo, Err(Aviso::NoContesto))));
        assert_eq!(cuenta.aviso, None);
        assert_eq!(tokens(cuenta), los_dos("ghp_nuevo"));
    }

    #[test]
    fn a_401_of_the_old_token_keeps_the_new_one() {
        let (mut cuenta, _rx) = cuenta("");
        let n = cuenta.intento();
        cuenta.aplicar(Evento::Intento(n, vinculo("ana", "ghp_vencido")));
        // Mientras se prueba el nuevo llega el 401 del vencido.
        let n = cuenta.intento();
        assert!(cuenta.desvincular());
        assert!(cuenta.aplicar(Evento::Intento(n, vinculo("ana", "ghp_nuevo"))));
        assert_eq!(tokens(cuenta), los_dos("ghp_nuevo"));
    }

    #[test]
    fn unlinking_by_hand_cancels_every_attempt() {
        let (mut cuenta, _rx) = cuenta("");
        let n = cuenta.intento();
        cuenta.aplicar(Evento::Intento(n, vinculo("ana", "ghp_x")));
        let n = cuenta.intento();
        assert!(cuenta.desvincular_a_mano());
        assert!(!cuenta.aplicar(Evento::Intento(n, vinculo("beto", "ghp_y"))));
        assert_eq!(tokens(cuenta), (None, None));
    }

    #[test]
    fn the_token_read_at_startup_is_not_written_again() {
        let (mut cuenta, _rx) = cuenta("");
        let n = cuenta.intento();
        let leido = vinculo("ana", "ghp_x").map(|v| Vinculo {
            guardado: true,
            ..v
        });
        assert!(cuenta.aplicar(Evento::Intento(n, leido)));
        assert_eq!(tokens(cuenta), (Some("ghp_x".into()), None));
    }
}
