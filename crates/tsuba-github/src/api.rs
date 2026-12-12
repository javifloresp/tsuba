//! El cliente REST de GitHub: pedidos con ETag, el límite de cuota, los errores que la capa distingue y el candado de
//! «un pedido en curso por llave» (G3).

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use ureq::config::RedirectAuthHeaders;
use ureq::http::{HeaderMap, Method, Request};
use ureq::{Agent, Body};

/// Sin respuesta en este plazo, el pedido es `Offline` (de la conexión al último byte del cuerpo).
const PLAZO: Duration = Duration::from_secs(8);

/// Un 429 (o un límite secundario) sin `retry-after` ni `x-ratelimit-*`: GitHub pide esperar al menos un minuto.
const ESPERA_429: Duration = Duration::from_secs(60);

/// El agente de todos los `Api` con el plazo de omisión: es un `Arc` por dentro, así que compartirlo reusa las
/// conexiones TLS en lugar de abrir una por pedido.
static AGENTE: LazyLock<Agent> = LazyLock::new(|| agente(PLAZO));

/// Un token de GitHub. Sin `Debug` ni `Display`, para que no se imprima por accidente.
#[derive(Clone)]
pub struct Secret(pub String);

/// El cliente de la API de GitHub en `base`.
pub struct Api {
    base: String,
    token: Option<Secret>,
    plazo: Duration,
    agent: Agent,
}

/// Sin el token: solo si lo hay.
impl fmt::Debug for Api {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Api")
            .field("base", &self.base)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .field("plazo", &self.plazo)
            .finish_non_exhaustive()
    }
}
/// Lo que contestó GitHub, ya clasificado.
#[derive(Debug, PartialEq)]
pub enum Resp {
    /// Un 2xx: el cuerpo, su `ETag` y el `total_count` del cuerpo si lo trae (búsqueda).
    Fresh {
        body: Value,
        etag: Option<String>,
        total: Option<u32>,
    },
    /// Un 304: lo guardado sigue igual.
    Same,
    /// Sin cuota de `cuota` hasta `until`.
    Limited { until: SystemTime, cuota: Cuota },
    /// Un 401: el token ya no sirve.
    Unauthorized,
    /// Un 403 porque la org restringe las OAuth Apps.
    Restricted { org_url: String },
    /// Cualquier otro error, con el mensaje de GitHub.
    Rejected { status: u16, message: String },
    /// Sin conexión, sin DNS o sin respuesta en el plazo.
    Offline,
}

/// La cuota de GitHub que se agotó: la de las búsquedas (`/search/…`, unas 30 por minuto) va aparte de la de lo demás.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cuota {
    Core,
    Search,
}

impl Cuota {
    /// La cuota que gasta un pedido a `ruta`.
    pub fn de_ruta(ruta: &str) -> Cuota {
        if ruta.starts_with("/search/") {
            Cuota::Search
        } else {
            Cuota::Core
        }
    }

    /// La de `x-ratelimit-resource`: `search` es la de las búsquedas; sin el encabezado, u otro, la de lo demás.
    fn del_encabezado(headers: &HeaderMap) -> Cuota {
        match texto(headers, "x-ratelimit-resource") {
            Some(r) if r.trim() == "search" => Cuota::Search,
            _ => Cuota::Core,
        }
    }
}

impl Api {
    pub fn new(base: String, token: Option<Secret>) -> Api {
        Api {
            base,
            token,
            plazo: PLAZO,
            agent: AGENTE.clone(),
        }
    }

    /// El mismo cliente con otro plazo total por pedido; las pruebas no esperan 8 s.
    #[cfg(test)]
    pub fn con_plazo(self, plazo: Duration) -> Api {
        Api {
            plazo,
            agent: agente(plazo),
            ..self
        }
    }

    /// `GET base+path`; con `etag`, va como `If-None-Match` y un 304 es `Same`.
    pub fn get(&self, path: &str, etag: Option<&str>) -> Resp {
        let mut req = self.pedido(Method::GET, path);
        if let Some(etag) = etag {
            req = req.header("If-None-Match", etag);
        }
        match req.body(()) {
            Ok(req) => leer(self.agent.run(req)),
            Err(e) => mal_armado(&e),
        }
    }

    /// `method base+path` con `body` como JSON: para escribir (aprobar, fusionar). Con `body` nulo va sin cuerpo (el
    /// `DELETE` de una rama).
    pub fn send(&self, method: &str, path: &str, body: Value) -> Resp {
        let method = match Method::from_bytes(method.as_bytes()) {
            Ok(m) => m,
            Err(e) => return mal_armado(&e),
        };
        let req = if body.is_null() {
            self.pedido(method, path).body(String::new())
        } else {
            self.pedido(method, path)
                .header("Content-Type", "application/json")
                .body(body.to_string())
        };
        match req {
            Ok(req) => leer(self.agent.run(req)),
            Err(e) => mal_armado(&e),
        }
    }

    /// `POST base+path` con `campos` como formulario y `Accept: application/json`: el device flow de github.com, que
    /// sin ese `Accept` contesta en form-urlencoded (R-14).
    pub fn formulario(&self, path: &str, campos: &[(&str, &str)]) -> Resp {
        let cuerpo: Vec<String> = campos
            .iter()
            .map(|(k, v)| format!("{}={}", cifrar(k), cifrar(v)))
            .collect();
        let req = Request::builder()
            .method(Method::POST)
            .uri(format!("{}{path}", self.base))
            .header("Accept", "application/json")
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(cuerpo.join("&"));
        match req {
            Ok(req) => leer(self.agent.run(req)),
            Err(e) => mal_armado(&e),
        }
    }

    /// Un pedido con los encabezados que GitHub pide, y el token si lo hay. El token va solo en `Authorization`.
    fn pedido(&self, method: Method, path: &str) -> ureq::http::request::Builder {
        let req = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.base))
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        match &self.token {
            Some(Secret(t)) => req.header("Authorization", format!("Bearer {t}")),
            None => req,
        }
    }
}

/// Un agente que lee el status y los encabezados de cualquier respuesta, con `plazo` para todo el pedido. El
/// `User-Agent` es el del producto y su versión, sin datos de la persona. Una redirección en el mismo host (un repo
/// renombrado o transferido contesta 301) conserva `Authorization`; a otro host, no.
fn agente(plazo: Duration) -> Agent {
    Agent::config_builder()
        .http_status_as_error(false)
        .redirect_auth_headers(RedirectAuthHeaders::SameHost)
        .timeout_global(Some(plazo))
        .user_agent(concat!("tsuba-github/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// `texto` para un formulario o un tramo de una ruta: lo que no es letra, dígito ni `-._~` va como `%XX`.
pub(crate) fn cifrar(texto: &str) -> String {
    let mut fuera = String::new();
    for b in texto.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            fuera.push(char::from(b));
        } else {
            fuera.push_str(&format!("%{b:02X}"));
        }
    }
    fuera
}

/// Un pedido que ni se pudo armar (un método o una ruta inválidos): es un error del plugin, no de GitHub.
fn mal_armado(e: &dyn fmt::Display) -> Resp {
    Resp::Rejected {
        status: 0,
        message: e.to_string(),
    }
}

/// La respuesta, clasificada. Sin conexión, sin DNS o sin respuesta a tiempo es `Offline`; los demás errores de
/// transporte (TLS, protocolo) son `Rejected` con status 0 y el texto de `ureq`, que no lleva encabezados.
fn leer(got: Result<ureq::http::Response<Body>, ureq::Error>) -> Resp {
    let (parts, mut body) = match got {
        Ok(r) => r.into_parts(),
        Err(e) => return transporte(e),
    };
    let (status, headers) = (parts.status.as_u16(), &parts.headers);
    if status == 304 {
        return Resp::Same;
    }
    let body = match body.read_to_vec() {
        Ok(b) => b,
        Err(e) => return transporte(e),
    };
    // Un cuerpo vacío (un 204) es `Null`.
    let json = if body.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_slice::<Value>(&body)
    };
    match status {
        200..=299 => match json {
            Ok(body) => Resp::Fresh {
                total: body
                    .get("total_count")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok()),
                etag: texto(headers, "etag").map(String::from),
                body,
            },
            Err(_) => Resp::Rejected {
                status,
                message: "la respuesta no es JSON".into(),
            },
        },
        401 => Resp::Unauthorized,
        _ => {
            let body = json.unwrap_or(Value::Null);
            let message = body.get("message").and_then(Value::as_str).unwrap_or("");
            if let Some(until) = limite(status, headers, message) {
                let cuota = Cuota::del_encabezado(headers);
                return Resp::Limited { until, cuota };
            }
            if status == 403 && message.contains("OAuth App access restrictions") {
                return Resp::Restricted {
                    org_url: de_la_org(&body, message),
                };
            }
            // Sin `message` (un 502 en HTML), el nombre del status.
            let message = match message {
                "" => parts.status.canonical_reason().unwrap_or("").to_string(),
                m => mensaje(&body, m),
            };
            Resp::Rejected { status, message }
        }
    }
}

fn transporte(e: ureq::Error) -> Resp {
    match e {
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed
        | ureq::Error::BodyStalled => Resp::Offline,
        e => mal_armado(&e),
    }
}

/// Hasta cuándo no hay cuota, para un 403 o un 429: `retry-after` (s desde ahora) manda; si no,
/// `x-ratelimit-remaining: 0` con `x-ratelimit-reset` (epoch en s). Un 429 sin nada de eso espera un minuto, y también
/// un 403 cuyo `message` dice que es el límite secundario.
fn limite(status: u16, headers: &HeaderMap, message: &str) -> Option<SystemTime> {
    if status != 403 && status != 429 {
        return None;
    }
    let num = |name| texto(headers, name).and_then(|v| v.trim().parse::<u64>().ok());
    if let Some(s) = num("retry-after") {
        return Some(SystemTime::now() + Duration::from_secs(s));
    }
    if num("x-ratelimit-remaining") == Some(0)
        && let Some(reset) = num("x-ratelimit-reset")
    {
        return Some(UNIX_EPOCH + Duration::from_secs(reset));
    }
    let secundario = status == 403
        && message
            .to_ascii_lowercase()
            .contains("secondary rate limit");
    (status == 429 || secundario).then(|| SystemTime::now() + ESPERA_429)
}

/// A dónde mandar a pedir la aprobación de la org. GitHub no trae la URL de la org: la nombra entre comillas
/// invertidas en el `message` («the \`org\` organization has enabled OAuth App access restrictions»). Sin el nombre,
/// el `documentation_url` del cuerpo, que explica cómo aprobar la app; sin él, las apps autorizadas de la persona.
fn de_la_org(body: &Value, message: &str) -> String {
    let org = message
        .split('`')
        .nth(1)
        .filter(|o| !o.is_empty() && o.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    if let Some(org) = org {
        return format!("https://github.com/{org}");
    }
    body.get("documentation_url")
        .and_then(Value::as_str)
        .unwrap_or("https://github.com/settings/applications")
        .into()
}

/// El `message` de GitHub y, tras «: », los de `errors` (un 422 dice «Validation Failed» y el porqué va ahí).
fn mensaje(body: &Value, message: &str) -> String {
    let detalles: Vec<&str> = body
        .get("errors")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("message").and_then(Value::as_str))
        .collect();
    if detalles.is_empty() {
        message.into()
    } else {
        format!("{message}: {}", detalles.join("; "))
    }
}

fn texto<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Las llaves con un pedido en curso. Se clona para el hilo del pedido: las copias comparten las llaves.
#[derive(Clone, Default)]
pub struct Encurso(Arc<Mutex<HashSet<String>>>);

/// La llave tomada; se libera al soltarse.
pub struct Guard {
    encurso: Encurso,
    llave: String,
}

impl Encurso {
    /// Toma `llave`; `None` si ya hay un pedido de esa llave en curso.
    pub fn tomar(&self, llave: &str) -> Option<Guard> {
        let nueva = self.llaves().insert(llave.into());
        nueva.then(|| Guard {
            encurso: self.clone(),
            llave: llave.into(),
        })
    }

    /// Si no hay ningún pedido en curso.
    #[cfg(test)]
    pub fn vacio(&self) -> bool {
        self.llaves().is_empty()
    }

    /// Si un hilo entró en pánico con el candado tomado, el conjunto sigue siendo válido y se usa igual.
    fn llaves(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.encurso.llaves().remove(&self.llave);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;
    use std::time::{Instant, UNIX_EPOCH};

    use serde_json::json;

    use super::*;

    /// Un servidor falso en `127.0.0.1`: contesta `respuesta` (la respuesta HTTP entera, sin el `content-length`, que
    /// se agrega) a cada pedido y manda el pedido, en minúsculas, por el canal. Las pruebas de la sesión también lo usan.
    pub(crate) fn servidor(respuestas: Vec<(&'static str, String)>) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for (cabeza, cuerpo) in respuestas {
                let (mut stream, _) = listener.accept().unwrap();
                let pedido = leer_pedido(&mut BufReader::new(stream.try_clone().unwrap()));
                let _ = tx.send(pedido);
                let _ = write!(
                    stream,
                    "{cabeza}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{cuerpo}",
                    cuerpo.len()
                );
            }
        });
        (base, rx)
    }

    /// Un servidor falso que contesta según la ruta: `responder` recibe la ruta del pedido (en minúsculas) y da la
    /// cabeza y el cuerpo. Atiende hasta que termina la prueba y manda cada pedido, en minúsculas, por el canal.
    pub(crate) fn servidor_rutas(
        responder: impl Fn(&str) -> (String, String) + Send + 'static,
    ) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let pedido = leer_pedido(&mut BufReader::new(stream.try_clone().unwrap()));
                let ruta = pedido.split(' ').nth(1).unwrap_or("").to_string();
                let (cabeza, cuerpo) = responder(&ruta);
                let _ = tx.send(pedido);
                let _ = write!(
                    stream,
                    "{cabeza}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{cuerpo}",
                    cuerpo.len()
                );
            }
        });
        (base, rx)
    }

    /// La cabeza y el cuerpo de un pedido, con la cabeza en minúsculas.
    fn leer_pedido(r: &mut impl BufRead) -> String {
        let mut cabeza = String::new();
        let mut largo = 0;
        loop {
            let mut linea = String::new();
            if r.read_line(&mut linea).unwrap() == 0 || linea == "\r\n" {
                break;
            }
            let linea = linea.to_ascii_lowercase();
            if let Some(n) = linea.strip_prefix("content-length:") {
                largo = n.trim().parse().unwrap();
            }
            cabeza.push_str(&linea);
        }
        let mut cuerpo = vec![0; largo];
        r.read_exact(&mut cuerpo).unwrap();
        cabeza + &String::from_utf8(cuerpo).unwrap()
    }

    fn token() -> Option<Secret> {
        Some(Secret("ghp_secreto123".into()))
    }

    #[test]
    fn a_304_is_same_and_sends_the_etag() {
        let (base, rx) = servidor(vec![("HTTP/1.1 304 Not Modified", String::new())]);
        let api = Api::new(base, token());
        assert_eq!(api.get("/repos/o/r/pulls", Some("\"abc\"")), Resp::Same);
        let pedido = rx.recv().unwrap();
        assert!(
            pedido.starts_with("get /repos/o/r/pulls http/1.1\r\n"),
            "{pedido}"
        );
        for cabecera in [
            "if-none-match: \"abc\"\r\n",
            "accept: application/vnd.github+json\r\n",
            "x-github-api-version: 2022-11-28\r\n",
            "authorization: bearer ghp_secreto123\r\n",
            &format!("user-agent: tsuba-github/{}\r\n", env!("CARGO_PKG_VERSION")),
        ] {
            assert!(pedido.contains(cabecera), "falta {cabecera:?} en {pedido}");
        }
    }

    #[test]
    fn a_200_is_fresh_with_its_etag_and_total() {
        let (base, rx) = servidor(vec![
            (
                "HTTP/1.1 200 OK\r\netag: W/\"e1\"\r\ncontent-type: application/json",
                r#"{"total_count":120,"items":[]}"#.into(),
            ),
            ("HTTP/1.1 200 OK", r#"[{"number":7}]"#.into()),
        ]);
        // Sin token, sin `Authorization` ni `If-None-Match`.
        let api = Api::new(base, None);
        assert_eq!(
            api.get("/search/issues?q=x", None),
            Resp::Fresh {
                body: json!({"total_count": 120, "items": []}),
                etag: Some("W/\"e1\"".into()),
                total: Some(120),
            }
        );
        let pedido = rx.recv().unwrap();
        assert!(!pedido.contains("authorization:"), "{pedido}");
        assert!(!pedido.contains("if-none-match:"), "{pedido}");
        assert_eq!(
            api.get("/repos/o/r/pulls", None),
            Resp::Fresh {
                body: json!([{"number": 7}]),
                etag: None,
                total: None,
            }
        );
    }

    #[test]
    fn rate_limit_reads_the_reset() {
        let (base, _rx) = servidor(vec![
            (
                "HTTP/1.1 403 Forbidden\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: 1765450800",
                r#"{"message":"API rate limit exceeded"}"#.into(),
            ),
            (
                "HTTP/1.1 403 Forbidden\r\nx-ratelimit-resource: search\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: 1765450800",
                r#"{"message":"API rate limit exceeded"}"#.into(),
            ),
            (
                "HTTP/1.1 429 Too Many Requests\r\nx-ratelimit-resource: core\r\nretry-after: 60",
                String::new(),
            ),
            ("HTTP/1.1 429 Too Many Requests", String::new()),
        ]);
        let api = Api::new(base, token());
        // Sin `x-ratelimit-resource`, la cuota de lo demás.
        assert_eq!(
            api.get("/user", None),
            Resp::Limited {
                until: UNIX_EPOCH + Duration::from_secs(1_765_450_800),
                cuota: Cuota::Core,
            }
        );
        assert_eq!(
            api.get("/search/issues?q=x", None),
            Resp::Limited {
                until: UNIX_EPOCH + Duration::from_secs(1_765_450_800),
                cuota: Cuota::Search,
            }
        );
        // `retry-after` cuenta desde ahora.
        let antes = SystemTime::now();
        let Resp::Limited {
            until,
            cuota: Cuota::Core,
        } = api.get("/user", None)
        else {
            panic!("un 429 con retry-after es un límite");
        };
        let despues = SystemTime::now();
        let minuto = Duration::from_secs(60);
        assert!(until >= antes + minuto && until <= despues + minuto);
        // Un 429 sin encabezados de límite espera un minuto, como pide GitHub.
        let antes = SystemTime::now();
        let Resp::Limited { until, .. } = api.get("/user", None) else {
            panic!("un 429 siempre es un límite");
        };
        assert!(until >= antes + minuto && until <= SystemTime::now() + minuto);
    }

    #[test]
    fn each_route_spends_its_quota() {
        assert_eq!(Cuota::de_ruta("/search/issues?q=x"), Cuota::Search);
        assert_eq!(Cuota::de_ruta("/repos/o/r/pulls"), Cuota::Core);
    }

    #[test]
    fn a_same_host_redirect_keeps_the_token() {
        // Un repo renombrado o transferido contesta 301 a su ruta nueva, en el mismo host: el token sigue.
        let (base, rx) = servidor(vec![
            (
                "HTTP/1.1 301 Moved Permanently\r\nlocation: /repos/o/nuevo/pulls",
                r#"{"message":"Moved Permanently"}"#.into(),
            ),
            ("HTTP/1.1 200 OK", "[]".into()),
        ]);
        let api = Api::new(base, token());
        assert_eq!(
            api.get("/repos/o/viejo/pulls", None),
            Resp::Fresh {
                body: json!([]),
                etag: None,
                total: None,
            }
        );
        let _ = rx.recv().unwrap();
        let segundo = rx.recv().unwrap();
        assert!(
            segundo.starts_with("get /repos/o/nuevo/pulls http/1.1\r\n"),
            "{segundo}"
        );
        assert!(
            segundo.contains("authorization: bearer ghp_secreto123\r\n"),
            "{segundo}"
        );
    }

    #[test]
    fn a_secondary_limit_is_limited() {
        let secundario = r#"{"message":"You have exceeded a secondary rate limit. Please wait a few minutes before you try again."}"#;
        let (base, _rx) = servidor(vec![
            ("HTTP/1.1 403 Forbidden", secundario.into()),
            (
                "HTTP/1.1 403 Forbidden\r\nretry-after: 120",
                secundario.into(),
            ),
        ]);
        let api = Api::new(base, token());
        // Sin `retry-after`, un minuto, como el 429.
        let antes = SystemTime::now();
        let Resp::Limited { until, .. } = api.get("/user", None) else {
            panic!("un límite secundario es un límite");
        };
        let minuto = Duration::from_secs(60);
        assert!(until >= antes + minuto && until <= SystemTime::now() + minuto);
        let antes = SystemTime::now();
        let Resp::Limited { until, .. } = api.get("/user", None) else {
            panic!("un límite secundario es un límite");
        };
        let dos = Duration::from_secs(120);
        assert!(until >= antes + dos && until <= SystemTime::now() + dos);
    }

    #[test]
    fn a_401_is_unauthorized() {
        let (base, _rx) = servidor(vec![(
            "HTTP/1.1 401 Unauthorized",
            r#"{"message":"Bad credentials"}"#.into(),
        )]);
        assert_eq!(
            Api::new(base, token()).get("/user", None),
            Resp::Unauthorized
        );
    }

    #[test]
    fn org_restriction_is_restricted() {
        // Un cuerpo representativo del 403 de GitHub cuando la org restringe las OAuth Apps: la org va entre
        // comillas invertidas en el `message` y el enlace es a la documentación, no a la org.
        let cuerpo = json!({
            "message": "Although you appear to have the correct authorization credentials, the `estudio-ana` \
                organization has enabled OAuth App access restrictions, meaning that data access to third-parties \
                is limited. For more information on these policies, including how to enable this app, visit \
                https://docs.github.com/articles/restricting-access-to-your-organization-s-data/",
            "documentation_url": "https://docs.github.com/articles/restricting-access-to-your-organization-s-data/"
        });
        // Sin el nombre de la org, el enlace de la documentación.
        let sin_org = json!({
            "message": "This organization has enabled OAuth App access restrictions.",
            "documentation_url": "https://docs.github.com/x"
        });
        let (base, _rx) = servidor(vec![
            ("HTTP/1.1 403 Forbidden", cuerpo.to_string()),
            ("HTTP/1.1 403 Forbidden", sin_org.to_string()),
            (
                "HTTP/1.1 403 Forbidden",
                r#"{"message":"Resource not accessible"}"#.into(),
            ),
        ]);
        let api = Api::new(base, token());
        assert_eq!(
            api.get("/repos/estudio-ana/x/pulls", None),
            Resp::Restricted {
                org_url: "https://github.com/estudio-ana".into()
            }
        );
        assert_eq!(
            api.get("/repos/o/x/pulls", None),
            Resp::Restricted {
                org_url: "https://docs.github.com/x".into()
            }
        );
        // Otro 403 es un rechazo.
        assert_eq!(
            api.get("/repos/o/x/pulls", None),
            Resp::Rejected {
                status: 403,
                message: "Resource not accessible".into()
            }
        );
    }

    #[test]
    fn a_422_is_rejected_with_its_message() {
        let (base, rx) = servidor(vec![(
            "HTTP/1.1 422 Unprocessable Entity",
            json!({
                "message": "Validation Failed",
                "errors": [{"resource": "PullRequestReview", "code": "custom", "message": "Can not approve your own pull request"}]
            })
            .to_string(),
        )]);
        let api = Api::new(base, token());
        assert_eq!(
            api.send(
                "POST",
                "/repos/o/r/pulls/7/reviews",
                json!({"event": "APPROVE"})
            ),
            Resp::Rejected {
                status: 422,
                message: "Validation Failed: Can not approve your own pull request".into()
            }
        );
        let pedido = rx.recv().unwrap();
        assert!(
            pedido.starts_with("post /repos/o/r/pulls/7/reviews http/1.1\r\n"),
            "{pedido}"
        );
        assert!(
            pedido.contains("content-type: application/json\r\n"),
            "{pedido}"
        );
        assert!(pedido.ends_with(r#"{"event":"APPROVE"}"#), "{pedido}");
    }

    #[test]
    fn a_dead_server_is_offline() {
        // Un puerto cerrado.
        let cerrado = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", cerrado.local_addr().unwrap());
        drop(cerrado);
        assert_eq!(Api::new(base, token()).get("/user", None), Resp::Offline);

        // Un servidor que acepta y no contesta: `Offline` al vencer el plazo, que por omisión es de 8 s.
        assert_eq!(Api::new(String::new(), None).plazo, Duration::from_secs(8));
        let mudo = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", mudo.local_addr().unwrap());
        let (fin, espera) = mpsc::channel::<()>();
        thread::spawn(move || {
            let (_stream, _) = mudo.accept().unwrap();
            let _ = espera.recv();
        });
        let api = Api::new(base, token()).con_plazo(Duration::from_millis(300));
        let t = Instant::now();
        assert_eq!(api.get("/user", None), Resp::Offline);
        let tardo = t.elapsed();
        assert!(
            tardo >= Duration::from_millis(300) && tardo < Duration::from_secs(5),
            "{tardo:?}"
        );
        drop(fin);
    }

    #[test]
    fn a_form_posts_with_accept_json() {
        let (base, rx) = servidor(vec![(
            "HTTP/1.1 200 OK",
            r#"{"error":"authorization_pending"}"#.into(),
        )]);
        // El device flow no lleva token: va a github.com, no a la API.
        let github = Api::new(base, None);
        assert_eq!(
            github.formulario(
                "/login/device/code",
                &[("client_id", "Iv1.abc"), ("scope", "repo read:org")]
            ),
            Resp::Fresh {
                body: json!({"error": "authorization_pending"}),
                etag: None,
                total: None,
            }
        );
        let pedido = rx.recv().unwrap();
        assert!(
            pedido.starts_with("post /login/device/code http/1.1\r\n"),
            "{pedido}"
        );
        assert!(pedido.contains("accept: application/json\r\n"), "{pedido}");
        assert!(
            pedido.contains("content-type: application/x-www-form-urlencoded\r\n"),
            "{pedido}"
        );
        assert!(!pedido.contains("authorization:"), "{pedido}");
        assert!(
            pedido.ends_with("\r\nclient_id=Iv1.abc&scope=repo%20read%3Aorg"),
            "{pedido}"
        );
    }

    #[test]
    fn the_token_never_shows() {
        let api = Api::new("http://127.0.0.1:9".into(), token());
        let visto = format!("{api:?}");
        assert!(!visto.contains("ghp_secreto123"), "{visto}");
        assert!(visto.contains("127.0.0.1:9"), "{visto}");
    }

    #[test]
    fn one_request_per_key() {
        let encurso = Encurso::default();
        let primero = encurso.tomar("pulls").unwrap();
        assert!(encurso.tomar("pulls").is_none());
        // Otra llave no espera; y la copia que va a otro hilo ve las mismas llaves.
        let otra = encurso.tomar("issues").unwrap();
        assert!(encurso.clone().tomar("issues").is_none());
        drop(primero);
        assert!(encurso.tomar("pulls").is_some());
        drop(otra);
    }
}
