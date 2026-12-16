//! Los límites de Claude por cuenta, para Kandy (docs/plugins.md, «Lo que deja tsuba-agentes para otros»).
//!
//! El envoltorio de la línea de estado (lineas.rs), después de guardar la captura y antes del `exec`, anota los límites
//! de 5 h y 7 d de la cuenta con la que Claude Code tiene sesión en `agentes/cuentas/<accountUuid>.json`, con la forma
//! del archivo de Raccoon. Así sirve aunque la app esté cerrada. Kandy lee los de los dos y se queda con lo más nuevo
//! de cada cuenta. **Ese archivo es un contrato con Kandy:** ni su ruta ni su forma cambian sin avisarle.
//!
//! La cuenta sale del `.claude.json` de la sesión (`oauthAccount`). Una sesión dice los límites de su última respuesta,
//! así que tras un `/login` puede seguir diciendo los de la cuenta de antes. Se descartan (idea de Raccoon,
//! `AgentUsage.swift`):
//! - todo lo de una sesión que respondió antes del login;
//! - la ventana con la misma hora de reinicio que esa misma ventana de la cuenta que se fue.
//!
//! Para saberlo, `logins.json` guarda por cada `.claude.json` su cuenta, desde cuándo y la de antes.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::codex::Limit;
use crate::lineas::{Capture, file_name, read_upto, write_json};

/// Las cuentas, dentro de la carpeta de estado de Tsuba.
pub const DIR: &str = "agentes/cuentas";

/// `logins.json`, en la misma carpeta.
pub(crate) const LOGINS: &str = "logins";

/// El `.claude.json` guarda también el historial de cada proyecto (unos cientos de KB); uno más grande no se lee.
pub(crate) const MAX_CONFIG: u64 = 4 << 20;

/// Lo que escribe este módulo pesa unos cientos de bytes; un archivo más grande en la carpeta no es nuestro.
const MAX_KEPT: u64 = 64 << 10;

/// Una sesión cuya transcripción se escribió hasta este tiempo antes de la captura acaba de responder: lo que dice es
/// como están los límites ahora.
const CURRENT: f64 = 120.0;

/// El archivo de Claude Code con la cuenta de su sesión: `$CLAUDE_CONFIG_DIR/.claude.json` si la variable está, si no
/// `~/.claude.json`. Vacías son como si no estuvieran.
pub fn claude_json(config_dir: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let nonempty = |v: Option<&OsStr>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    nonempty(config_dir)
        .or_else(|| nonempty(home))
        .map(|dir| dir.join(".claude.json"))
}

/// La cuenta de la sesión de Claude Code. `since` es cuándo se hizo el login, en segundos: `profileFetchedAt` (en
/// milisegundos; el login lee el perfil en el mismo segundo), y `now` si no lo dice o si dice una hora que no ha llegado.
#[derive(Clone, Debug, PartialEq)]
pub struct Cuenta {
    pub uuid: String,
    pub name: String,
    pub since: f64,
}

/// Lo que se lee del `.claude.json`: solo `oauthAccount.{accountUuid, displayName, profileFetchedAt}`. El resto (el
/// correo, la organización, los proyectos) se salta sin guardarse.
#[derive(Deserialize)]
struct Config {
    #[serde(rename = "oauthAccount")]
    oauth: Option<OAuth>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OAuth {
    account_uuid: Option<String>,
    display_name: Option<Value>,
    profile_fetched_at: Option<Value>,
}

/// La cuenta de un `.claude.json`. Sin `oauthAccount` (sesión cerrada o clave de API) o con un `accountUuid` que no
/// sirve de nombre de archivo (el filtro de lineas.rs: letras, números, `-` y `_`; y no `logins`, que pisaría
/// `logins.json`), ninguna.
pub fn de_config(bytes: &[u8], now: f64) -> Option<Cuenta> {
    let oauth = serde_json::from_slice::<Config>(bytes).ok()?.oauth?;
    let uuid = file_name(oauth.account_uuid.as_deref()?)
        .filter(|u| *u != LOGINS)?
        .to_owned();
    let name = oauth
        .display_name
        .as_ref()
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let since = oauth
        .profile_fetched_at
        .as_ref()
        .and_then(Value::as_f64)
        .map_or(now, |ms| (ms / 1000.0).min(now));
    Some(Cuenta { uuid, name, since })
}

/// El archivo de una cuenta, con la forma del de Raccoon: `at` es la hora de la captura (segundos con decimales) y
/// `limits`, las ventanas ordenadas por `minutes`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guardada {
    pub at: f64,
    pub name: String,
    pub limits: Vec<Ventana>,
}

/// Una ventana: `minutes` es 300 o 10080, `resets` la hora de reinicio en segundos (si se sabe) y `used`, el porcentaje
/// usado tal como lo dice Claude Code, sin tope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ventana {
    pub minutes: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets: Option<u64>,
    pub used: f64,
}

/// El login de un `.claude.json`: su cuenta, desde cuándo y la que tenía antes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Login {
    account: String,
    since: f64,
    outgoing: Option<String>,
}

/// Anota en `dir/<accountUuid>.json` los límites de `capture`, de la cuenta del `.claude.json` en `config`. `respondio`
/// es cuándo respondió la sesión por última vez (la hora de su transcripción), si se sabe. Devuelve si escribió.
///
/// No anota nada sin ventanas, sin cuenta, si la sesión respondió antes del login, ni si lo que dice ya está. No escribe
/// si `at` es menor que el guardado. Cada ventana sigue las reglas de `juntar`, y solo se escribe si alguna dicha
/// cambió algo o cambió el nombre (y entonces con el `at` de antes); nunca un archivo sin ventanas.
pub fn anotar(
    dir: &Path,
    config: &Path,
    capture: &Capture,
    respondio: Option<f64>,
    now: f64,
) -> io::Result<bool> {
    let dichas: Vec<Ventana> = [&capture.five_hour, &capture.seven_day]
        .into_iter()
        .flatten()
        .filter_map(ventana)
        .collect();
    if dichas.is_empty() {
        return Ok(false);
    }
    let Some(cuenta) = read_upto(config, MAX_CONFIG).and_then(|b| de_config(&b, now)) else {
        return Ok(false);
    };
    let login = login(dir, config, &cuenta)?;
    if respondio.is_some_and(|r| r < login.since) {
        return Ok(false);
    }
    let idas = login
        .outgoing
        .as_deref()
        .and_then(|o| guardada(dir, o))
        .map(|g| g.limits)
        .unwrap_or_default();
    let de_la_que_se_fue = |v: &Ventana| {
        v.resets.is_some()
            && idas
                .iter()
                .any(|i| i.minutes == v.minutes && i.resets == v.resets)
    };
    let at = segundos(capture.at);
    let antes = guardada(dir, &cuenta.uuid);
    if antes.as_ref().is_some_and(|g| at < g.at) {
        return Ok(false);
    }
    let current = respondio.is_some_and(|r| at - r < CURRENT);
    let dichas: Vec<Ventana> = dichas
        .into_iter()
        .filter(|v| !de_la_que_se_fue(v))
        .collect();
    let (limits, adoptada) = juntar(
        antes.as_ref().map_or(&[][..], |g| &g.limits),
        dichas,
        now,
        current,
    );
    // Quitar las vencidas no basta para escribir: un `at` nuevo haría que Kandy prefiriera este archivo al de Raccoon,
    // que pudo leer la ventana que empezó después. Se van con la próxima escritura por otra razón. Y nunca sin ventanas.
    let otro_nombre = antes.as_ref().is_some_and(|g| g.name != cuenta.name);
    if limits.is_empty() || !(adoptada || otro_nombre) {
        return Ok(false);
    }
    // Solo el nombre: se escribe con el `at` de antes, por la misma razón.
    let at = match &antes {
        Some(g) if !adoptada => g.at,
        _ => at,
    };
    let nueva = Guardada {
        at,
        name: cuenta.name,
        limits,
    };
    let bytes = serde_json::to_vec(&nueva).map_err(io::Error::other)?;
    write_json(dir, &cuenta.uuid, &bytes).map(|()| true)
}

/// Las ventanas que quedan, una por `minutes`, cuando se sabían `antes` y una sesión dice `dichas` (idea de Raccoon,
/// `mergedLimits` y `liveLimits`). Cada sesión dice los límites de su última respuesta, así que varias dicen la misma
/// ventana por turnos:
/// - una ventana que ya se reinició (`resets` ≤ `now`) no dice nada: la guardada se quita y la dicha no entra;
/// - con la misma hora de reinicio, o sin ella en alguna de las dos, queda la más usada, salvo que la sesión acabe de
///   responder (`current`): entonces lo que dice es lo que hay, aunque sea menos (un reinicio adelantado);
/// - con otra hora de reinicio (todavía por llegar), la dicha toma su lugar: es la ventana que volvió a empezar;
/// - una ventana que la sesión no dice se queda como estaba.
///
/// Dice también si alguna dicha cambió algo (entró o tomó el lugar de una distinta).
fn juntar(
    antes: &[Ventana],
    dichas: Vec<Ventana>,
    now: f64,
    current: bool,
) -> (Vec<Ventana>, bool) {
    let viva = |v: &Ventana| v.resets.is_none_or(|r| r as f64 > now);
    let mut limits: Vec<Ventana> = antes.iter().filter(|v| viva(v)).cloned().collect();
    let mut adoptada = false;
    for v in dichas.into_iter().filter(|v| viva(v)) {
        let Some(k) = limits.iter_mut().find(|k| k.minutes == v.minutes) else {
            limits.push(v);
            adoptada = true;
            continue;
        };
        let otra = matches!((v.resets, k.resets), (Some(a), Some(b)) if a != b);
        if (otra || current || v.used > k.used) && *k != v {
            *k = v;
            adoptada = true;
        }
    }
    limits.sort_by_key(|l| l.minutes);
    (limits, adoptada)
}

/// El login de `config` ahora que su cuenta es `cuenta`, y `logins.json` al día. Con la misma cuenta se queda el que
/// había: un perfil que se vuelve a leer no es un login nuevo. Con otra, empieza en `cuenta.since` y la de antes es
/// `outgoing`.
fn login(dir: &Path, config: &Path, cuenta: &Cuenta) -> io::Result<Login> {
    let mut logins: BTreeMap<String, Login> =
        read_upto(&dir.join(format!("{LOGINS}.json")), MAX_KEPT)
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
    let key = config.to_string_lossy().into_owned();
    let antes = logins.get(&key);
    if let Some(l) = antes.filter(|l| l.account == cuenta.uuid) {
        return Ok(l.clone());
    }
    let login = Login {
        account: cuenta.uuid.clone(),
        since: cuenta.since,
        outgoing: antes.map(|l| l.account.clone()),
    };
    logins.insert(key, login.clone());
    let bytes = serde_json::to_vec(&logins).map_err(io::Error::other)?;
    write_json(dir, LOGINS, &bytes)?;
    Ok(login)
}

/// Lo guardado de la cuenta `uuid`, si se puede leer. Un `uuid` que no sirve de nombre de archivo no tiene archivo.
pub(crate) fn guardada(dir: &Path, uuid: &str) -> Option<Guardada> {
    let uuid = file_name(uuid)?;
    let bytes = read_upto(&dir.join(format!("{uuid}.json")), MAX_KEPT)?;
    serde_json::from_slice(&bytes).ok()
}

/// Una ventana de la captura. `used` llega como `f32`: se escribe con sus cifras («12.3», no «12.300000190734863»).
fn ventana(l: &Limit) -> Option<Ventana> {
    let used = l.used.to_string().parse::<f64>().ok()?;
    used.is_finite().then(|| Ventana {
        minutes: l.window_minutes,
        resets: l.resets_at.map(|at| {
            at.duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        }),
        used,
    })
}

/// Segundos desde 1970, con decimales.
pub fn segundos(t: SystemTime) -> f64 {
    t.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, SystemTime};

    use serde_json::{Value, json};

    use super::*;
    use crate::codex::Limit;

    /// Una carpeta propia y vacía: las pruebas corren en paralelo.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-cuentas-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Un `.claude.json` como el de Claude Code, con claves que no se leen (el correo, la organización, los proyectos).
    fn config(path: &Path, uuid: &str, name: &str, fetched_ms: u64) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = json!({
            "numStartups": 12,
            "oauthAccount": {
                "accountUuid": uuid,
                "emailAddress": "ana@ejemplo.mx",
                "organizationUuid": "org-1",
                "organizationName": "Taller",
                "displayName": name,
                "profileFetchedAt": fetched_ms
            },
            "projects": {"/r": {"allowedTools": []}}
        });
        fs::write(path, text.to_string()).unwrap();
        path.to_owned()
    }

    /// Una captura en `at` (segundos) con las ventanas `(usado, reinicio)` que se den.
    fn capture(at: f64, five: Option<(f32, u64)>, seven: Option<(f32, u64)>) -> Capture {
        let limit = |w: Option<(f32, u64)>, minutes| {
            w.map(|(used, resets)| Limit {
                used,
                window_minutes: minutes,
                resets_at: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(resets)),
            })
        };
        Capture {
            session: "s-1".into(),
            pane: Some("4127-3".into()),
            model: "Opus 5.5".into(),
            model_id: String::new(),
            ctx_used: Some(0.5),
            ctx_size: None,
            cost_usd: Some(1.0),
            duration: None,
            five_hour: limit(five, 300),
            seven_day: limit(seven, 10080),
            transcript: None,
            cwd: None,
            config: None,
            version: String::new(),
            at: SystemTime::UNIX_EPOCH + Duration::from_secs_f64(at),
        }
    }

    fn ventana(minutes: u32, resets: u64, used: f64) -> Ventana {
        Ventana {
            minutes,
            resets: Some(resets),
            used,
        }
    }

    fn leida(dir: &Path, uuid: &str) -> Option<Guardada> {
        let bytes = fs::read(dir.join(format!("{uuid}.json"))).ok()?;
        Some(serde_json::from_slice(&bytes).unwrap())
    }

    fn logins(dir: &Path) -> Value {
        serde_json::from_slice(&fs::read(dir.join("logins.json")).unwrap()).unwrap()
    }

    /// Reinicios que no han llegado en ninguna prueba (todas corren con `now` antes de ellos).
    const R5: u64 = 1_795_050_000;
    const R7: u64 = 1_795_330_800;

    #[test]
    fn the_config_follows_claude_config_dir() {
        let os = |s: &'static str| Some(OsStr::new(s));
        assert_eq!(
            claude_json(os("/c"), os("/Users/ana")),
            Some(PathBuf::from("/c/.claude.json"))
        );
        assert_eq!(
            claude_json(None, os("/Users/ana")),
            Some(PathBuf::from("/Users/ana/.claude.json"))
        );
        // Vacía es como si no estuviera, como en `claude_dir`.
        assert_eq!(
            claude_json(os(""), os("/Users/ana")),
            Some(PathBuf::from("/Users/ana/.claude.json"))
        );
        assert_eq!(claude_json(None, None), None);
        assert_eq!(claude_json(os(""), os("")), None);
    }

    #[test]
    fn the_account_comes_from_oauth_account() {
        let dir = scratch("de-config");
        let path = config(&dir.join(".claude.json"), "acc-1", "Ana", 1_765_000_000_123);
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            de_config(&bytes, 1_800_000_000.0),
            Some(Cuenta {
                uuid: "acc-1".into(),
                name: "Ana".into(),
                since: 1_765_000_000.123,
            })
        );
        // Un perfil que dice venir del futuro empieza ahora.
        assert_eq!(de_config(&bytes, 1000.0).unwrap().since, 1000.0);
        // Sin hora ni nombre: desde ahora, y sin nombre.
        let bare = br#"{"oauthAccount":{"accountUuid":"acc-2"}}"#;
        assert_eq!(
            de_config(bare, 50.5),
            Some(Cuenta {
                uuid: "acc-2".into(),
                name: String::new(),
                since: 50.5,
            })
        );
        // Sesión cerrada, clave de API, un uuid que no sirve de nombre de archivo o algo que no es JSON: nada.
        for bad in [
            &b"{}"[..],
            br#"{"oauthAccount":null}"#,
            br#"{"primaryApiKey":"sk-x"}"#,
            br#"{"oauthAccount":{"accountUuid":"../x"}}"#,
            br#"{"oauthAccount":{"accountUuid":"a/b"}}"#,
            br#"{"oauthAccount":{"accountUuid":""}}"#,
            br#"{"oauthAccount":{"accountUuid":7}}"#,
            br#"{"oauthAccount":"acc-1"}"#,
            b"no es json",
        ] {
            assert_eq!(
                de_config(bad, 10.0),
                None,
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[test]
    fn limits_are_kept_per_account() {
        let dir = scratch("por-cuenta");
        let out = dir.join("estado/agentes/cuentas");
        let a = config(&dir.join("a/.claude.json"), "acc-a", "Ana", 1_000_000);
        let b = config(&dir.join("b/.claude.json"), "acc-b", "Beto", 1_000_000);
        let at_a = capture(2000.5, Some((10.0, R5)), Some((60.0, R7)));
        let at_b = capture(2001.0, Some((40.0, R5 + 3600)), None);
        assert!(anotar(&out, &a, &at_a, None, 3000.0).unwrap());
        assert!(anotar(&out, &b, &at_b, None, 3000.0).unwrap());
        assert_eq!(
            leida(&out, "acc-a"),
            Some(Guardada {
                at: 2000.5,
                name: "Ana".into(),
                limits: vec![ventana(300, R5, 10.0), ventana(10080, R7, 60.0)],
            })
        );
        assert_eq!(
            leida(&out, "acc-b"),
            Some(Guardada {
                at: 2001.0,
                name: "Beto".into(),
                limits: vec![ventana(300, R5 + 3600, 40.0)],
            })
        );
        // Una captura sin ventanas no tiene nada que anotar, y un `.claude.json` que no existe tampoco.
        assert!(!anotar(&out, &a, &capture(2500.0, None, None), None, 3000.0).unwrap());
        let nadie = dir.join("nadie/.claude.json");
        let _ = anotar(&out, &nadie, &at_a, None, 3000.0);
        let mut names: Vec<_> = fs::read_dir(&out)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["acc-a.json", "acc-b.json", "logins.json"]);
    }

    #[test]
    fn the_file_reads_like_raccoons() {
        let dir = scratch("como-raccoon");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1_000_000);
        let mut c = capture(1_795_035_639.377_048, Some((12.3, R5)), Some((69.0, R7)));
        assert!(anotar(&out, &path, &c, None, 1_795_035_640.0).unwrap());
        let file = out.join("acc-a.json");
        let text = fs::read_to_string(&file).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        let keys =
            |v: &Value| -> BTreeSet<String> { v.as_object().unwrap().keys().cloned().collect() };
        assert_eq!(
            keys(&v),
            BTreeSet::from(["at".into(), "name".into(), "limits".into()])
        );
        // La hora de la captura, en segundos y con decimales.
        let at =
            c.at.duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs_f64();
        assert!((v["at"].as_f64().unwrap() - 1_795_035_639.377_048).abs() < 1e-5);
        assert_eq!(v["at"], json!(at));
        assert_eq!(v["name"], json!("Ana"));
        let limits = v["limits"].as_array().unwrap();
        assert_eq!(limits.len(), 2);
        for l in limits {
            assert_eq!(
                keys(l),
                BTreeSet::from(["minutes".into(), "resets".into(), "used".into()])
            );
        }
        assert_eq!(
            limits[0],
            json!({"minutes": 300, "resets": R5, "used": 12.3})
        );
        assert_eq!(
            limits[1],
            json!({"minutes": 10080, "resets": R7, "used": 69.0})
        );
        assert!(text.contains(r#""used":12.3"#), "sin ruido de f32: {text}");
        // Ni el correo ni otra clave de `oauthAccount`, en ningún archivo.
        for name in ["acc-a.json", "logins.json"] {
            let text = fs::read_to_string(out.join(name)).unwrap();
            for secret in ["email", "ana@ejemplo.mx", "org-1", "Taller", "organization"] {
                assert!(!text.contains(secret), "{name}: {text}");
            }
        }
        // El archivo es 0600 y la carpeta 0700.
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&out).unwrap().permissions().mode() & 0o777,
            0o700
        );
        // `logins.json`: la cuenta de cada `.claude.json`, desde cuándo, y la que se fue.
        assert_eq!(
            logins(&out),
            json!({path.to_string_lossy(): {"account": "acc-a", "since": 1000.0, "outgoing": null}})
        );
        // Una ventana sin hora de reinicio no dice `resets` (de una sesión que acaba de responder: toma su lugar).
        c.at += Duration::from_secs(1);
        c.five_hour.as_mut().unwrap().resets_at = None;
        let respondio = Some(segundos(c.at));
        assert!(anotar(&out, &path, &c, respondio, 1_795_035_640.0).unwrap());
        let v: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(v["limits"][0], json!({"minutes": 300, "used": 12.3}));
        // Sin temporales.
        let left = fs::read_dir(&out)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
            .count();
        assert_eq!(left, 0);
    }

    #[test]
    fn the_newest_reading_wins() {
        let dir = scratch("la-mas-nueva");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        assert!(
            anotar(
                &out,
                &path,
                &capture(20.0, Some((30.0, R5)), Some((60.0, R7))),
                None,
                100.0
            )
            .unwrap()
        );
        // Una lectura de antes (otra sesión que tardó) no pisa la de 20.
        assert!(
            !anotar(
                &out,
                &path,
                &capture(10.0, Some((5.0, R5)), Some((1.0, R7))),
                None,
                100.0
            )
            .unwrap()
        );
        assert_eq!(
            leida(&out, "acc-a").unwrap(),
            Guardada {
                at: 20.0,
                name: "Ana".into(),
                limits: vec![ventana(300, R5, 30.0), ventana(10080, R7, 60.0)],
            }
        );
        // Lo mismo otra vez, más tarde, no escribe: nada cambió.
        assert!(
            !anotar(
                &out,
                &path,
                &capture(25.0, Some((30.0, R5)), Some((60.0, R7))),
                None,
                100.0
            )
            .unwrap()
        );
        assert_eq!(leida(&out, "acc-a").unwrap().at, 20.0);
        // Una captura sin la de 7 d conserva la de antes.
        assert!(
            anotar(
                &out,
                &path,
                &capture(30.0, Some((35.0, R5)), None),
                None,
                100.0
            )
            .unwrap()
        );
        assert_eq!(
            leida(&out, "acc-a").unwrap(),
            Guardada {
                at: 30.0,
                name: "Ana".into(),
                limits: vec![ventana(300, R5, 35.0), ventana(10080, R7, 60.0)],
            }
        );
        // La misma hora también cuenta como la más nueva.
        assert!(
            anotar(
                &out,
                &path,
                &capture(30.0, Some((36.0, R5)), None),
                None,
                100.0
            )
            .unwrap()
        );
        assert_eq!(leida(&out, "acc-a").unwrap().limits[0].used, 36.0);
        // Más nueva no es más cierta: una sesión que no ha respondido dice lo de su última respuesta, con menos usado.
        assert!(
            !anotar(
                &out,
                &path,
                &capture(40.0, Some((20.0, R5)), None),
                None,
                100.0
            )
            .unwrap()
        );
        assert_eq!(leida(&out, "acc-a").unwrap().at, 30.0);
    }

    #[test]
    fn a_session_from_before_the_login_says_nothing() {
        let dir = scratch("antes-del-login");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-b", "Beto", 100_000);
        let c = capture(120.0, Some((10.0, R5)), None);
        // Respondió en 90, antes del login en 100: lo que dice es de la cuenta de antes.
        assert!(!anotar(&out, &path, &c, Some(90.0), 1000.0).unwrap());
        assert_eq!(leida(&out, "acc-b"), None);
        // En 110 ya es de esta.
        assert!(anotar(&out, &path, &c, Some(110.0), 1000.0).unwrap());
        assert_eq!(
            leida(&out, "acc-b").unwrap().limits,
            [ventana(300, R5, 10.0)]
        );
        // Sin la hora de la transcripción no se puede saber: se anota.
        let later = capture(130.0, Some((11.0, R5)), None);
        assert!(anotar(&out, &path, &later, None, 1000.0).unwrap());
        assert_eq!(
            leida(&out, "acc-b").unwrap().limits,
            [ventana(300, R5, 11.0)]
        );
    }

    #[test]
    fn the_outgoing_accounts_windows_are_dropped() {
        let dir = scratch("la-que-se-fue");
        let out = dir.join("cuentas");
        let path = dir.join(".claude.json");
        config(&path, "acc-a", "Ana", 50_000);
        assert!(
            anotar(
                &out,
                &path,
                &capture(60.0, Some((10.0, R5)), Some((20.0, R7))),
                None,
                1000.0
            )
            .unwrap()
        );
        // `/login` a B: una sesión que todavía dice la de 5 h de A (la misma hora de reinicio) no se la pasa a B.
        config(&path, "acc-b", "Beto", 100_000);
        let t = R7 + 86_400;
        assert!(
            anotar(
                &out,
                &path,
                &capture(120.0, Some((11.0, R5)), Some((5.0, t))),
                None,
                1000.0
            )
            .unwrap()
        );
        assert_eq!(
            leida(&out, "acc-b").unwrap(),
            Guardada {
                at: 120.0,
                name: "Beto".into(),
                limits: vec![ventana(10080, t, 5.0)],
            }
        );
        assert_eq!(
            logins(&out)[path.to_string_lossy().as_ref()],
            json!({"account": "acc-b", "since": 100.0, "outgoing": "acc-a"})
        );
        // A se queda como estaba.
        assert_eq!(
            leida(&out, "acc-a").unwrap().limits,
            [ventana(300, R5, 10.0), ventana(10080, R7, 20.0)]
        );
        // Una ventana de 5 h propia de B (otro reinicio) sí entra.
        assert!(
            anotar(
                &out,
                &path,
                &capture(130.0, Some((2.0, R5 + 7200)), None),
                None,
                1000.0
            )
            .unwrap()
        );
        assert_eq!(
            leida(&out, "acc-b").unwrap().limits,
            [ventana(300, R5 + 7200, 2.0), ventana(10080, t, 5.0)]
        );
    }

    #[test]
    fn a_refetched_profile_is_not_a_new_login() {
        let dir = scratch("perfil-releido");
        let out = dir.join("cuentas");
        let path = dir.join(".claude.json");
        let key = path.to_string_lossy().into_owned();
        // Cada captura con su propia hora de reinicio: ninguna es una ventana de la cuenta que se fue.
        let c = |at: f64, used: f32| capture(at, Some((used, R5 + at as u64)), None);
        config(&path, "acc-a", "Ana", 50_000);
        anotar(&out, &path, &c(60.0, 1.0), None, 1000.0).unwrap();
        config(&path, "acc-a", "Ana", 80_000);
        anotar(&out, &path, &c(90.0, 2.0), None, 1000.0).unwrap();
        assert_eq!(
            logins(&out)[&key],
            json!({"account": "acc-a", "since": 50.0, "outgoing": null})
        );
        config(&path, "acc-b", "Beto", 100_000);
        anotar(&out, &path, &c(110.0, 3.0), None, 1000.0).unwrap();
        config(&path, "acc-b", "Beto", 150_000);
        anotar(&out, &path, &c(160.0, 4.0), None, 1000.0).unwrap();
        assert_eq!(
            logins(&out)[&key],
            json!({"account": "acc-b", "since": 100.0, "outgoing": "acc-a"})
        );
        // Un `since` releído en 150 dejaría fuera a una sesión que respondió en 120; con el de 100, entra.
        assert!(anotar(&out, &path, &c(170.0, 5.0), Some(120.0), 1000.0).unwrap());
    }

    /// Anota en `out` lo que dice `c`, con la cuenta de `path` y `now` = 10 000.
    fn dice(out: &Path, path: &Path, c: &Capture, respondio: Option<f64>) -> bool {
        anotar(out, path, c, respondio, 10_000.0).unwrap()
    }

    fn cinco(out: &Path) -> Ventana {
        leida(out, "acc-a").unwrap().limits[0].clone()
    }

    #[test]
    fn two_panes_on_one_account_keep_the_most_used() {
        let dir = scratch("dos-paneles");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        // El panel activo acaba de responder: 40 %.
        assert!(dice(
            &out,
            &path,
            &capture(9000.0, Some((40.0, R5)), None),
            Some(8990.0)
        ));
        // El otro, quieto desde hace rato, vuelve a correr su línea con lo de su última respuesta: 20 %. No pisa.
        let quieto = capture(9100.0, Some((20.0, R5)), None);
        assert!(!dice(&out, &path, &quieto, Some(5000.0)));
        assert!(
            !dice(&out, &path, &quieto, None),
            "sin saber cuándo respondió, tampoco"
        );
        assert_eq!(cinco(&out), ventana(300, R5, 40.0));
        // Pasados 120 s ya no se cuenta como recién respondida.
        assert!(!dice(
            &out,
            &path,
            &capture(9200.0, Some((30.0, R5)), None),
            Some(9080.0)
        ));
        // El activo responde otra vez y dice menos (un reinicio adelantado, con la misma hora de fin): eso es lo que hay.
        assert!(dice(
            &out,
            &path,
            &capture(9300.0, Some((10.0, R5)), None),
            Some(9299.0)
        ));
        assert_eq!(cinco(&out), ventana(300, R5, 10.0));
        // Más usado gana aunque no sea reciente.
        assert!(dice(
            &out,
            &path,
            &capture(9400.0, Some((15.0, R5)), None),
            None
        ));
        assert_eq!(cinco(&out), ventana(300, R5, 15.0));
    }

    #[test]
    fn a_window_that_resets_at_another_time_is_another_window() {
        let dir = scratch("otra-ventana");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        assert!(dice(
            &out,
            &path,
            &capture(9000.0, Some((80.0, 20_000)), None),
            None
        ));
        // La ventana volvió a empezar (otro reinicio, por llegar): toma su lugar aunque diga menos y nadie haya respondido.
        assert!(dice(
            &out,
            &path,
            &capture(9100.0, Some((5.0, 38_000)), None),
            None
        ));
        assert_eq!(cinco(&out), ventana(300, 38_000, 5.0));
        // Una que ya se reinició (de una sesión que no ha respondido desde entonces) no entra, aunque diga más.
        assert!(!dice(
            &out,
            &path,
            &capture(9200.0, Some((99.0, 9_000)), None),
            None
        ));
        assert!(
            !dice(
                &out,
                &path,
                &capture(9300.0, Some((99.0, 10_000)), None),
                None
            ),
            "justo en `now` ya pasó"
        );
        assert_eq!(cinco(&out), ventana(300, 38_000, 5.0));
    }

    #[test]
    fn expired_windows_are_pruned() {
        let dir = scratch("vencidas");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        let c = capture(100.0, Some((50.0, 5_000)), Some((20.0, 50_000)));
        assert!(anotar(&out, &path, &c, None, 1000.0).unwrap());
        // A las 10 000 la de 5 h ya se reinició: se quita, aunque la captura solo hable de la de 7 d.
        assert!(dice(
            &out,
            &path,
            &capture(9000.0, None, Some((25.0, 50_000))),
            None
        ));
        assert_eq!(
            leida(&out, "acc-a").unwrap(),
            Guardada {
                at: 9000.0,
                name: "Ana".into(),
                limits: vec![ventana(10080, 50_000, 25.0)],
            }
        );
        // Y una dicha que ya pasó no se escribe, ni en un archivo nuevo.
        let otra = config(&dir.join("b/.claude.json"), "acc-b", "Beto", 1000);
        assert!(!dice(
            &out,
            &otra,
            &capture(9000.0, Some((50.0, 5_000)), None),
            None
        ));
        assert_eq!(leida(&out, "acc-b"), None);
    }

    #[test]
    fn a_window_without_resets_keeps_the_most_used_unless_current() {
        let dir = scratch("sin-reinicio");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        let sin = |at: f64, used: f32| {
            let mut c = capture(at, Some((used, 0)), None);
            c.five_hour.as_mut().unwrap().resets_at = None;
            c
        };
        let sin_reinicio = |used| Ventana {
            minutes: 300,
            resets: None,
            used,
        };
        assert!(dice(&out, &path, &sin(9000.0, 50.0), None));
        assert!(!dice(&out, &path, &sin(9100.0, 30.0), None));
        assert_eq!(cinco(&out), sin_reinicio(50.0));
        assert!(dice(&out, &path, &sin(9200.0, 60.0), None));
        assert_eq!(cinco(&out), sin_reinicio(60.0));
        // Una sesión que acaba de responder dice lo que hay.
        assert!(dice(&out, &path, &sin(9300.0, 10.0), Some(9250.0)));
        assert_eq!(cinco(&out), sin_reinicio(10.0));
        // Una guardada con reinicio contra una dicha sin él: lo mismo.
        assert!(dice(
            &out,
            &path,
            &capture(9400.0, Some((20.0, R5)), None),
            None
        ));
        assert!(!dice(&out, &path, &sin(9500.0, 15.0), None));
        assert_eq!(cinco(&out), ventana(300, R5, 20.0));
    }

    #[test]
    fn an_account_called_logins_is_not_an_account() {
        // Su archivo sería `logins.json`, el de los logins.
        assert_eq!(
            de_config(br#"{"oauthAccount":{"accountUuid":"logins"}}"#, 1.0),
            None
        );
        let dir = scratch("logins");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "logins", "Ana", 1000);
        assert!(!dice(
            &out,
            &path,
            &capture(9000.0, Some((50.0, R5)), None),
            None
        ));
        assert!(!out.exists());
    }

    #[test]
    fn pruning_alone_does_not_rewrite_the_file() {
        let dir = scratch("solo-podar");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        let c = capture(100.0, Some((50.0, 5_000)), Some((20.0, 50_000)));
        assert!(anotar(&out, &path, &c, None, 1000.0).unwrap());
        let file = out.join("acc-a.json");
        let before = fs::read(&file).unwrap();
        // A las 10 000 la de 5 h ya se reinició. Una sesión quieta vuelve a decir lo de su última respuesta: la de 5 h
        // vencida y la de 7 d con lo mismo o menos. No se adopta nada: el archivo no cambia, ni su `at`, aunque la de
        // 5 h guardada ya venció (Kandy se queda con el `at` más nuevo de cada cuenta).
        for quieta in [
            capture(9000.0, Some((60.0, 5_000)), Some((10.0, 50_000))),
            capture(9100.0, Some((60.0, 5_000)), Some((20.0, 50_000))),
            capture(9200.0, None, Some((19.0, 50_000))),
        ] {
            assert!(!dice(&out, &path, &quieta, Some(100.0)));
            assert_eq!(fs::read(&file).unwrap(), before);
        }
        assert_eq!(leida(&out, "acc-a").unwrap().at, 100.0);
        // Cuando sí se adopta una (la de 7 d sube), la vencida se va con esa escritura.
        assert!(dice(
            &out,
            &path,
            &capture(9300.0, None, Some((21.0, 50_000))),
            None
        ));
        assert_eq!(
            leida(&out, "acc-a").unwrap(),
            Guardada {
                at: 9300.0,
                name: "Ana".into(),
                limits: vec![ventana(10080, 50_000, 21.0)],
            }
        );
    }

    #[test]
    fn a_new_name_alone_keeps_the_old_at() {
        let dir = scratch("solo-nombre");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        let c = capture(100.0, Some((50.0, R5)), Some((20.0, R7)));
        assert!(anotar(&out, &path, &c, None, 1000.0).unwrap());
        // Solo cambia el nombre: se escribe, pero con el `at` de antes. Un `at` nuevo haría que Kandy prefiriera estos
        // límites, que no cambiaron, a los que Raccoon pudo leer después.
        config(&path, "acc-a", "Ana María", 1000);
        assert!(dice(
            &out,
            &path,
            &capture(9000.0, Some((50.0, R5)), Some((20.0, R7))),
            None
        ));
        assert_eq!(
            leida(&out, "acc-a").unwrap(),
            Guardada {
                at: 100.0,
                name: "Ana María".into(),
                limits: vec![ventana(300, R5, 50.0), ventana(10080, R7, 20.0)],
            }
        );
        // Con una ventana adoptada, el `at` sí es el de la captura.
        assert!(dice(
            &out,
            &path,
            &capture(9100.0, Some((55.0, R5)), Some((20.0, R7))),
            None
        ));
        assert_eq!(leida(&out, "acc-a").unwrap().at, 9100.0);
    }

    #[test]
    fn an_empty_file_is_never_written() {
        let dir = scratch("nunca-vacio");
        let out = dir.join("cuentas");
        let path = config(&dir.join(".claude.json"), "acc-a", "Ana", 1000);
        assert!(
            anotar(
                &out,
                &path,
                &capture(100.0, Some((50.0, 5_000)), None),
                None,
                1000.0
            )
            .unwrap()
        );
        let file = out.join("acc-a.json");
        let before = fs::read(&file).unwrap();
        // Lo único guardado ya venció, y lo dicho también: no queda nada que decir.
        assert!(!dice(
            &out,
            &path,
            &capture(9000.0, Some((60.0, 5_000)), None),
            Some(8999.0)
        ));
        // Ni aunque cambie el nombre.
        config(&path, "acc-a", "Ana María", 1000);
        assert!(!dice(
            &out,
            &path,
            &capture(9100.0, Some((60.0, 5_000)), None),
            None
        ));
        assert_eq!(fs::read(&file).unwrap(), before);
        assert!(
            !String::from_utf8(before)
                .unwrap()
                .contains(r#""limits":[]"#)
        );
    }
}
