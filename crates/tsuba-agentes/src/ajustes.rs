//! Lo que las secciones Claude y Codex de la ventana de ajustes dicen de cada cuenta. Solo archivos locales; nunca red.
//!
//! De Claude: la cuenta y el plan del `.claude.json` de la sesión, y los límites que anotó cuentas.rs. De Codex: los
//! límites y el modelo de su último rollout (codex.rs), y de `auth.json` solo `auth_mode` y `chatgpt_plan_type`: los
//! tokens y la llave de API no se guardan en ninguna parte.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Deserialize;
use tsuba_plugin::{Button, Dossier, FromPlugin, Tone};

use crate::codex::{self, CodexUsage, Limit, window_name};
use crate::cuentas::{Guardada, LOGINS, MAX_CONFIG, Ventana, de_config, guardada, segundos};
use crate::estado::{clock, local};
use crate::idioma::{DIAS, MESES, t};
use crate::lineas::{epoch, ratio, read_upto};

/// El `auth.json` de Codex pesa unos KB; uno más grande no se lee.
const MAX_AUTH: u64 = 64 << 10;

/// Lo que se sabe de Claude. `otras` son las demás cuentas anotadas, de la leída más recientemente a la más vieja.
#[derive(Clone, Debug, PartialEq)]
pub struct Claude {
    pub activa: Option<Activa>,
    pub otras: Vec<Guardada>,
}

/// La cuenta con la que Claude Code tiene sesión. Sin `limites`: todavía no se anota ninguno suyo.
#[derive(Clone, Debug, PartialEq)]
pub struct Activa {
    pub nombre: String,
    pub plan: Option<String>,
    pub limites: Option<Guardada>,
}

/// Con qué entra Codex: una cuenta de ChatGPT, con su plan si se sabe, o una llave de API. `Ninguna`: no se pudo saber.
#[derive(Clone, Debug, PartialEq)]
pub enum Cuenta {
    Chatgpt(Option<String>),
    Llave,
    Ninguna,
}

/// Lo que se sabe de Codex. `uso` es lo que dijo un rollout y cuándo se escribió.
#[derive(Clone, Debug, PartialEq)]
pub struct Codex {
    pub cuenta: Cuenta,
    pub uso: Option<(CodexUsage, SystemTime)>,
}

/// El plan como se dice: «Max 5x», «Max», «Pro». Lo que no se reconoce no se dice.
pub fn plan_claude(org_type: Option<&str>, rate_tier: Option<&str>) -> Option<String> {
    let plan = match (org_type?, rate_tier) {
        ("claude_max", Some("default_claude_max_5x")) => "Max 5x",
        ("claude_max", Some("default_claude_max_20x")) => "Max 20x",
        ("claude_max", _) => "Max",
        ("claude_pro", _) => "Pro",
        _ => return None,
    };
    Some(plan.into())
}

/// La cuenta del `.claude.json` en `config` y las anotadas en la carpeta `cuentas`. Un archivo que no se puede leer es
/// como si no estuviera.
pub fn leer_claude(config: &Path, cuentas: &Path, now: SystemTime) -> Claude {
    let config = read_upto(config, MAX_CONFIG).unwrap_or_default();
    let cuenta = de_config(&config, segundos(now));
    let activa = cuenta.as_ref().map(|c| c.uuid.as_str());
    let mut otras: Vec<Guardada> = fs::read_dir(cuentas)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let uuid = name.to_str()?.strip_suffix(".json")?;
            (uuid != LOGINS && Some(uuid) != activa).then(|| guardada(cuentas, uuid))?
        })
        .collect();
    otras.sort_by(|a, b| b.at.total_cmp(&a.at));
    Claude {
        activa: cuenta.map(|c| Activa {
            limites: guardada(cuentas, &c.uuid),
            nombre: c.name,
            plan: plan_de_config(&config),
        }),
        otras,
    }
}

/// El plan de la cuenta de un `.claude.json`.
fn plan_de_config(bytes: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Config {
        #[serde(rename = "oauthAccount")]
        oauth: OAuth,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct OAuth {
        organization_type: Option<String>,
        organization_rate_limit_tier: Option<String>,
    }
    let oauth = serde_json::from_slice::<Config>(bytes).ok()?.oauth;
    plan_claude(
        oauth.organization_type.as_deref(),
        oauth.organization_rate_limit_tier.as_deref(),
    )
}

/// La cuenta de un `auth.json` de Codex. Un `id_token` raro solo pierde el plan.
pub fn cuenta_codex(auth_json: &[u8]) -> Cuenta {
    #[derive(Deserialize)]
    struct Auth {
        auth_mode: String,
    }
    match serde_json::from_slice::<Auth>(auth_json) {
        Ok(a) if a.auth_mode == "chatgpt" => Cuenta::Chatgpt(plan_chatgpt(auth_json)),
        Ok(a) if a.auth_mode == "apikey" => Cuenta::Llave,
        _ => Cuenta::Ninguna,
    }
}

/// El plan de ChatGPT, con mayúscula inicial: va en la parte del medio del `id_token`, un JWT. Está firmado, no
/// cifrado, y la firma no se verifica: el plan solo se muestra.
fn plan_chatgpt(auth_json: &[u8]) -> Option<String> {
    #[derive(Deserialize)]
    struct Auth {
        tokens: Tokens,
    }
    #[derive(Deserialize)]
    struct Tokens {
        id_token: String,
    }
    #[derive(Deserialize)]
    struct Claims {
        #[serde(rename = "https://api.openai.com/auth")]
        auth: Plan,
    }
    #[derive(Deserialize)]
    struct Plan {
        chatgpt_plan_type: String,
    }
    let token = serde_json::from_slice::<Auth>(auth_json)
        .ok()?
        .tokens
        .id_token;
    let [_, claims, _] = token.split('.').collect::<Vec<_>>()[..] else {
        return None;
    };
    let claims: Claims = serde_json::from_slice(&base64url(claims)?).ok()?;
    let mut plan = claims.auth.chatgpt_plan_type.chars();
    let first = plan.next()?;
    Some(first.to_uppercase().chain(plan).collect())
}

/// Los bytes de un base64url sin relleno, como el de un JWT.
fn base64url(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for b in text.bytes() {
        let six = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        acc = acc << 6 | u32::from(six);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// La cuenta y el uso de Codex en `home` (`~/.codex` o `CODEX_HOME`). El uso es el del rollout más nuevo que diga
/// límites; si ninguno los dice, el del más nuevo, por su modelo. Con una llave de API siempre es el más nuevo: sus
/// límites no se dibujan.
pub fn leer_codex(home: &Path) -> Codex {
    let cuenta = read_upto(&home.join("auth.json"), MAX_AUTH)
        .map_or(Cuenta::Ninguna, |bytes| cuenta_codex(&bytes));
    let mut uso = None;
    for (path, at) in codex::ultimos_rollouts(&home.join("sessions")) {
        let mut dicho = CodexUsage::default();
        for ev in &codex::read_tail(&path, 0).0 {
            dicho.sumar(ev);
        }
        if cuenta == Cuenta::Llave || !dicho.limits.is_empty() {
            uso = Some((dicho, at));
            break;
        }
        uso.get_or_insert((dicho, at));
    }
    Codex { cuenta, uso }
}

/// La carpeta de Claude Code, su `.claude.json` y la carpeta de Codex. Sin `HOME` no se sabe dónde están. Y la carpeta
/// de la casa y este tsuba-agentes, para la sección Agentes.
#[derive(Clone, Debug, Default)]
pub struct Rutas {
    pub claude: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub codex: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub me: Option<PathBuf>,
}

/// Los ids de las dos secciones en la ventana de ajustes.
const CLAUDE: &str = "claude";
const CODEX: &str = "codex";

/// La capa de los clics de una sección: `settings:<id>`.
pub const CAPA: &str = "settings:";

/// Los botones de las dos secciones.
pub const ABRIR: &str = "abrir";
pub const RELEER: &str = "releer";

impl Rutas {
    /// La carpeta que nombra la sección `id`, y que abre su botón.
    pub fn carpeta(&self, id: &str) -> Option<&Path> {
        match id {
            CLAUDE => self.claude.as_deref(),
            CODEX => self.codex.as_deref(),
            _ => None,
        }
    }

    /// La sección `id` con lo que dicen los archivos ahora; `cuentas` es la carpeta de cuentas.rs. Ninguna si no se
    /// sabe su carpeta, o si es de otro plugin.
    pub fn seccion(&self, id: &str, cuentas: &Path, lang: &str) -> Option<FromPlugin> {
        let dir = self.carpeta(id)?;
        let (home, now) = (self.home.as_deref(), SystemTime::now());
        let existe = dir.is_dir();
        let (ghost, kanji, title, dossier) = if id == CLAUDE {
            let c = leer_claude(self.config.as_deref()?, cuentas, now);
            let d = dossier_claude(&c, dir, existe, home, lang, now);
            ("LOGOS", '言', "Claude", d)
        } else {
            let d = dossier_codex(&leer_codex(dir), dir, existe, home, lang, now);
            ("SIGNUM", '符', "Codex", d)
        };
        Some(FromPlugin::SettingsSection {
            id: id.into(),
            ghost: ghost.into(),
            kanji,
            title: title.into(),
            dossier: Box::new(dossier),
        })
    }
}

/// Los renglones de otras cuentas que caben en la ventana. Con todos ocupados, la onda ya no cabe.
const OTRAS: usize = 3;

const SEMANA: u32 = 7 * 24 * 60;

/// El dossier de Claude: los límites de la cuenta activa, y las otras en renglones. `existe` dice si `dir` está en el
/// disco: si no, «Abrir» va apagado.
pub fn dossier_claude(
    c: &Claude,
    dir: &Path,
    existe: bool,
    home: Option<&Path>,
    lang: &str,
    now: SystemTime,
) -> Dossier {
    let edad = |g: &Guardada| hace((segundos(now) - g.at).max(0.0) as u64, lang);
    let anotados = c
        .activa
        .as_ref()
        .and_then(|a| a.limites.as_ref())
        .filter(|g| !g.limits.is_empty());
    let limits: Vec<Limit> = anotados
        .iter()
        .flat_map(|g| &g.limits)
        .map(limite)
        .collect();
    let cuenta = match &c.activa {
        None => t(lang, "sin-sesion-claude").into(),
        Some(a) => {
            let partes = [a.nombre.as_str(), a.plan.as_deref().unwrap_or_default()];
            match partes.map(str::trim) {
                // Un renglón sin valor se dibuja como título.
                ["", ""] => t(lang, "sin-nombre").into(),
                ["", uno] | [uno, ""] => uno.to_owned(),
                [nombre, plan] => format!("{nombre} · {plan}"),
            }
        }
    };
    let mut rows = vec![(t(lang, "cuenta").into(), cuenta)];
    rows.extend(de_donde(&con_casa(dir, home), lang));
    if !c.otras.is_empty() {
        rows.push((t(lang, "otras-cuentas").into(), String::new()));
    }
    let caben = if c.otras.len() > OTRAS {
        OTRAS - 1
    } else {
        OTRAS
    };
    for g in c.otras.iter().take(caben) {
        let semana = g.limits.iter().find(|v| v.minutes == SEMANA).map(limite);
        let dice = match semana {
            Some(l) if !vivo(&l, now) => format!("— · {}", reinicio(&l, lang, now, true)),
            Some(l) => {
                let usado = t(lang, "semana").replace("{n}", &entero(l.used));
                format!("{usado} · {}", edad(g))
            }
            None => format!("— · {}", edad(g)),
        };
        let nombre = match g.name.trim() {
            "" => t(lang, "sin-nombre"),
            nombre => nombre,
        };
        rows.push((nombre.into(), dice));
    }
    if c.otras.len() > caben {
        // A la derecha: sin valor sería un título.
        let resto = (c.otras.len() - caben).to_string();
        rows.push((String::new(), t(lang, "y-mas").replace("{n}", &resto)));
    }
    let semana = limits.iter().find(|l| l.window_minutes == SEMANA);
    Dossier {
        status: match anotados {
            Some(g) => {
                let leido = t(lang, "leido").replace("{t}", &edad(g));
                format!("Claude Code · {leido}")
            }
            None => "Claude Code".into(),
        },
        sub: t(lang, "sub-claude").into(),
        live: Some((format!("言 · {}", t(lang, "leyendo-locales")), Tone::Ink)),
        rows,
        wave: onda(semana, now).filter(|_| c.otras.len() < OTRAS),
        ..base('言', &limits, &con_casa(dir, home), existe, lang, now)
    }
}

/// El dossier de Codex: los límites y el modelo de un rollout. Con una llave de API no hay límites: los de un rollout
/// viejo serían de otra cuenta. `existe`, como en `dossier_claude`.
pub fn dossier_codex(
    c: &Codex,
    dir: &Path,
    existe: bool,
    home: Option<&Path>,
    lang: &str,
    now: SystemTime,
) -> Dossier {
    let carpeta = con_casa(dir, home);
    let limits = match &c.uso {
        Some((uso, _)) if c.cuenta != Cuenta::Llave => &uso.limits[..],
        _ => &[],
    };
    let cuenta = match &c.cuenta {
        Cuenta::Chatgpt(Some(plan)) => format!("ChatGPT · {plan}"),
        Cuenta::Chatgpt(None) => "ChatGPT".into(),
        Cuenta::Llave => t(lang, "llave").into(),
        Cuenta::Ninguna => t(lang, "sin-datos").into(),
    };
    let mut rows = vec![(t(lang, "cuenta").into(), cuenta)];
    if let Some((uso, _)) = &c.uso
        && !uso.model.is_empty()
    {
        rows.push((t(lang, "modelo").into(), uso.model.clone()));
    }
    rows.extend(de_donde(&carpeta, lang));
    let la_mas_larga = limits.iter().max_by_key(|l| l.window_minutes);
    let leyendo = t(lang, "leyendo").replace("{dir}", &carpeta);
    Dossier {
        status: match &c.uso {
            Some((_, at)) => {
                let edad = hace(now.duration_since(*at).unwrap_or_default().as_secs(), lang);
                let rollout = t(lang, "ultimo-rollout").replace("{t}", &edad);
                format!("Codex · {rollout}")
            }
            None => "Codex".into(),
        },
        sub: t(lang, "sub-codex").into(),
        live: Some((format!("符 · {leyendo}"), Tone::Ink)),
        rows,
        wave: onda(la_mas_larga, now),
        ..base('符', limits, &carpeta, existe, lang, now)
    }
}

/// Lo que las dos secciones dicen igual; lo demás va vacío.
fn base(
    kanji: char,
    limits: &[Limit],
    carpeta: &str,
    existe: bool,
    lang: &str,
    now: SystemTime,
) -> Dossier {
    let boton = |text: String, button: &str, primary| Button {
        text,
        icon: String::new(),
        button: button.into(),
        primary,
        off: None,
        menu: Vec::new(),
    };
    Dossier {
        label: format!("{kanji} · {}", t(lang, "cuenta-y-limites")),
        data: datos(limits, lang, now),
        buttons: vec![
            Button {
                off: (!existe).then(|| t(lang, "sin-carpeta").replace("{dir}", carpeta)),
                ..boton(t(lang, "abrir").replace("{dir}", carpeta), ABRIR, true)
            },
            boton(t(lang, "releer").into(), RELEER, false),
        ],
        pulse: Some(t(lang, "sin-red").into()),
        image: Some("crisipo".into()),
        still: true,
        ..Dossier::default()
    }
}

/// Los renglones «Se lee de» y «Consulta en línea».
fn de_donde(carpeta: &str, lang: &str) -> [(String, String); 2] {
    [
        (t(lang, "se-lee-de").into(), carpeta.into()),
        (t(lang, "consulta").into(), t(lang, "nunca").into()),
    ]
}

/// Una ventana anotada, como las de Codex. Una hora que no cabe en un `SystemTime` es como si no la dijera.
fn limite(v: &Ventana) -> Limit {
    Limit {
        used: v.used as f32,
        window_minutes: v.minutes,
        resets_at: v.resets.and_then(epoch),
    }
}

/// Los datos grandes, de la ventana más corta a la más larga. De una que ya se reinició no se sabe cuánto lleva.
fn datos(limits: &[Limit], lang: &str, now: SystemTime) -> Vec<(String, String, String)> {
    if limits.is_empty() {
        let sin_datos = t(lang, "sin-datos");
        return vec![(t(lang, "limites").into(), "—".into(), sin_datos.into())];
    }
    let mut limits: Vec<&Limit> = limits.iter().collect();
    limits.sort_by_key(|l| l.window_minutes);
    limits
        .into_iter()
        .map(|l| {
            let nombre = if l.window_minutes == SEMANA {
                t(lang, "esta-semana").into()
            } else {
                t(lang, "limite-de").replace("{v}", &window_name(l.window_minutes))
            };
            let usado = if vivo(l, now) {
                t(lang, "por-ciento").replace("{n}", &entero(l.used))
            } else {
                "—".into()
            };
            (nombre, usado, reinicio(l, lang, now, false))
        })
        .collect()
}

/// Lo que le queda a una ventana, de 0 a 1, si no se ha reiniciado. Claude usa la semana; Codex, la más larga.
fn onda(l: Option<&Limit>, now: SystemTime) -> Option<f32> {
    l.filter(|l| vivo(l, now))
        .map(|l| ratio((100.0 - l.used) / 100.0))
}

/// Si la ventana no se ha reiniciado desde que se leyó.
pub fn vivo(l: &Limit, now: SystemTime) -> bool {
    l.resets_at.is_none_or(|at| at > now)
}

/// «se reinicia a las 18:40» o «se reinició el lunes», con la fecha `corta` o no (`cuando`); vacío si no se sabe.
pub fn reinicio(l: &Limit, lang: &str, now: SystemTime, corta: bool) -> String {
    let clave = if vivo(l, now) {
        "se-reinicia"
    } else {
        "se-reinicio"
    };
    l.resets_at
        .map(|at| cuando(at, now, lang, corta))
        .filter(|cuando| !cuando.is_empty())
        .map_or_else(String::new, |cuando| t(lang, clave).replace("{t}", &cuando))
}

/// Un porcentaje sin decimales.
pub fn entero(used: f32) -> String {
    (used.round() as u64).to_string()
}

/// Cuándo es `at`, en hora local y según qué tan lejos queda de `now`: hoy o a menos de 12 h, «a las 18:40»; a menos de
/// 7 días, «el lunes»; más lejos, «el 24 de noviembre» o, `corta`, «el 24 nov». El día de la semana de hoy no se dice
/// por su nombre: «el viernes» de un viernes parece hoy. Vacío si `at` no tiene fecha local (su año no cabe en un
/// `tm`).
pub fn cuando(at: SystemTime, now: SystemTime, lang: &str, corta: bool) -> String {
    const HORA: f64 = 3600.0;
    let lejos = (segundos(at) - segundos(now)).abs();
    let (Some(tm), Some(hoy)) = (local(at), local(now)) else {
        return String::new();
    };
    if lejos < 12.0 * HORA || (tm.tm_year, tm.tm_yday) == (hoy.tm_year, hoy.tm_yday) {
        t(lang, "a-las").replace("{t}", &clock(at))
    } else if lejos < 7.0 * 24.0 * HORA && tm.tm_wday != hoy.tm_wday {
        t(lang, "el-dia").replace("{dia}", t(lang, DIAS[tm.tm_wday as usize]))
    } else {
        let mes = t(lang, MESES[tm.tm_mon as usize]);
        // Un mes corto son sus tres primeras letras, en los dos idiomas.
        let (clave, mes) = if corta {
            ("el-fecha-corta", &mes[..3])
        } else {
            ("el-fecha", mes)
        };
        t(lang, clave)
            .replace("{n}", &tm.tm_mday.to_string())
            .replace("{mes}", mes)
    }
}

/// Una antigüedad de `secs` segundos: «hace 12 s», «hace 3 h», «hace 2 días».
fn hace(secs: u64, lang: &str) -> String {
    let (clave, n) = match secs {
        0..60 => ("hace-s", secs),
        60..3600 => ("hace-min", secs / 60),
        3600..86_400 => ("hace-h", secs / 3600),
        86_400..172_800 => ("hace-dia", 1),
        _ => ("hace-dias", secs / 86_400),
    };
    t(lang, clave).replace("{n}", &n.to_string())
}

/// `dir` con `~` en lugar de la carpeta de la persona.
pub fn con_casa(dir: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| dir.strip_prefix(h).ok()) {
        Some(resto) => Path::new("~").join(resto).display().to_string(),
        None => dir.display().to_string(),
    }
}

#[cfg(test)]
pub mod tests {
    use std::fs::File;
    use std::time::Duration;

    use serde_json::json;

    use super::*;

    /// Una carpeta propia y vacía: las pruebas corren en paralelo.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-ajustes-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn at(secs: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }

    /// El archivo de una cuenta, con la forma que escribe cuentas.rs.
    fn anotada(dir: &Path, uuid: &str, name: &str, at: f64) -> Guardada {
        let g = Guardada {
            at,
            name: name.into(),
            limits: vec![Ventana {
                minutes: 10080,
                resets: Some(1_795_330_800),
                used: 41.0,
            }],
        };
        fs::write(
            dir.join(format!("{uuid}.json")),
            serde_json::to_vec(&g).unwrap(),
        )
        .unwrap();
        g
    }

    /// Un `.claude.json` con la sesión de `acc-1`.
    fn config(dir: &Path) -> PathBuf {
        let path = dir.join(".claude.json");
        let text = json!({
            "numStartups": 12,
            "oauthAccount": {
                "accountUuid": "acc-1",
                "emailAddress": "ana@ejemplo.mx",
                "displayName": "Ana",
                "organizationType": "claude_max",
                "organizationRateLimitTier": "default_claude_max_5x"
            }
        });
        fs::write(&path, text.to_string()).unwrap();
        path
    }

    /// La carpeta de cuentas con tres cuentas, `acc-1` entre ellas, y `logins.json`.
    fn cuentas(dir: &Path) -> (PathBuf, [Guardada; 3]) {
        let dir = dir.join("cuentas");
        fs::create_dir_all(&dir).unwrap();
        let guardadas = [
            anotada(&dir, "acc-1", "Ana", 3000.0),
            anotada(&dir, "acc-2", "Beto", 1000.0),
            anotada(&dir, "acc-3", "Caro", 2000.5),
        ];
        let logins =
            json!({"/c/.claude.json": {"account": "acc-1", "since": 1.0, "outgoing": null}});
        fs::write(dir.join("logins.json"), logins.to_string()).unwrap();
        (dir, guardadas)
    }

    /// `text` en base64url sin relleno, como las partes de un JWT.
    fn en_base64url(text: &str) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        text.as_bytes()
            .chunks(3)
            .flat_map(|c| {
                let n = c.iter().fold(0, |n, b| n << 8 | usize::from(*b)) << (8 * (3 - c.len()));
                (0..=c.len()).map(move |i| char::from(ABC[n >> (18 - 6 * i) & 63]))
            })
            .collect()
    }

    /// Un JWT con `claims`.
    fn jwt(claims: &str) -> String {
        let (head, sign) = (en_base64url(r#"{"alg":"RS256"}"#), "FIRMA-SECRETA");
        format!("{head}.{}.{sign}", en_base64url(claims))
    }

    const PLUS: &str = r#"{"email":"ana@ejemplo.mx","https://api.openai.com/auth":{"chatgpt_plan_type":"plus","chatgpt_user_id":"user-1"}}"#;

    /// Un `auth.json` de ChatGPT como el de Codex.
    fn chatgpt(id_token: &str) -> String {
        json!({
            "auth_mode": "chatgpt",
            "OPENAI_API_KEY": null,
            "tokens": {
                "id_token": id_token,
                "access_token": "ACCESO-SECRETO",
                "refresh_token": "REFRESCO-SECRETO",
                "account_id": "cuenta-1"
            },
            "last_refresh": "2026-12-11T10:00:00Z"
        })
        .to_string()
    }

    /// Un rollout de hoy en `home`, escrito por última vez en `mtime`.
    fn rollout(home: &Path, name: &str, lines: &[&str], mtime: SystemTime) {
        let dir = home.join("sessions/2026/12/11");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("rollout-{name}.jsonl"));
        fs::write(&path, lines.join("\n") + "\n").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    }

    const MODEL: &str = r#"{"type":"turn_context","payload":{"model":"gpt-5-codex"}}"#;
    const OTHER_MODEL: &str = r#"{"type":"turn_context","payload":{"model":"gpt-5-mini"}}"#;
    const FREE: &str = r#"{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":12.5,"window_minutes":43200,"resets_at":1767225600},"secondary":null}}}"#;
    const NO_LIMITS: &str =
        r#"{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":null}}"#;

    #[test]
    fn the_plan_reads_like_people_say_it() {
        let max = Some("claude_max");
        assert_eq!(
            plan_claude(max, Some("default_claude_max_5x")).as_deref(),
            Some("Max 5x")
        );
        assert_eq!(
            plan_claude(max, Some("default_claude_max_20x")).as_deref(),
            Some("Max 20x")
        );
        assert_eq!(plan_claude(max, None).as_deref(), Some("Max"));
        assert_eq!(plan_claude(max, Some("otro")).as_deref(), Some("Max"));
        assert_eq!(
            plan_claude(Some("claude_pro"), None).as_deref(),
            Some("Pro")
        );
        assert_eq!(
            plan_claude(Some("claude_pro"), Some("default_claude_ai")).as_deref(),
            Some("Pro")
        );
        // Lo que no se reconoce no se dice.
        assert_eq!(plan_claude(Some("claude_otro"), None), None);
        assert_eq!(plan_claude(None, Some("default_claude_max_5x")), None);
    }

    #[test]
    fn reads_the_active_account_and_the_others() {
        let dir = scratch("activa");
        let (cuentas, [ana, beto, caro]) = cuentas(&dir);
        // Uno a medias no tumba a los demás.
        fs::write(cuentas.join("acc-4.json"), r#"{"at": 1"#).unwrap();
        assert_eq!(
            leer_claude(&config(&dir), &cuentas, at(4000)),
            Claude {
                activa: Some(Activa {
                    nombre: "Ana".into(),
                    plan: Some("Max 5x".into()),
                    limites: Some(ana),
                }),
                otras: vec![caro, beto],
            }
        );
    }

    #[test]
    fn an_account_without_a_file_has_no_limits() {
        let dir = scratch("sin-archivo");
        assert_eq!(
            leer_claude(&config(&dir), &dir.join("no-existe"), at(4000)),
            Claude {
                activa: Some(Activa {
                    nombre: "Ana".into(),
                    plan: Some("Max 5x".into()),
                    limites: None,
                }),
                otras: Vec::new(),
            }
        );
    }

    #[test]
    fn no_claude_session_still_reads() {
        let dir = scratch("sin-sesion");
        let (cuentas, [ana, beto, caro]) = cuentas(&dir);
        let nadie = Claude {
            activa: None,
            otras: vec![ana, caro, beto],
        };
        let path = dir.join(".claude.json");
        assert_eq!(leer_claude(&path, &cuentas, at(4000)), nadie);
        // Una clave de API o una sesión cerrada.
        fs::write(&path, r#"{"numStartups": 12}"#).unwrap();
        assert_eq!(leer_claude(&path, &cuentas, at(4000)), nadie);
    }

    #[test]
    fn reads_the_chatgpt_plan_from_the_id_token() {
        assert_eq!(
            cuenta_codex(chatgpt(&jwt(PLUS)).as_bytes()),
            Cuenta::Chatgpt(Some("Plus".into()))
        );
        // Las dos letras que el base64 de siempre escribe `+` y `/`.
        assert_eq!(base64url("-_-_"), Some(vec![0xfb, 0xff, 0xbf]));
    }

    #[test]
    fn a_bad_id_token_drops_only_the_plan() {
        let sin_plan = Cuenta::Chatgpt(None);
        // Sin `id_token`, o sin `tokens`.
        for auth in [
            r#"{"auth_mode":"chatgpt","tokens":{"access_token":"a"}}"#,
            r#"{"auth_mode":"chatgpt","tokens":{"id_token":7}}"#,
            r#"{"auth_mode":"chatgpt"}"#,
        ] {
            assert_eq!(cuenta_codex(auth.as_bytes()), sin_plan, "{auth}");
        }
        let claims = en_base64url(PLUS);
        for token in [
            // De dos partes.
            format!("{claims}.{claims}"),
            // Base64 inválido.
            format!("a.{claims}*.c"),
            // Un JSON sin el campo, o con él vacío.
            jwt(r#"{"email":"ana@ejemplo.mx"}"#),
            jwt(r#"{"https://api.openai.com/auth":{"chatgpt_plan_type":""}}"#),
        ] {
            assert_eq!(
                cuenta_codex(chatgpt(&token).as_bytes()),
                sin_plan,
                "{token}"
            );
        }
    }

    #[test]
    fn an_api_key_is_a_key() {
        assert_eq!(
            cuenta_codex(br#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-SECRETA"}"#),
            Cuenta::Llave
        );
        // Otro modo, o algo que no se lee.
        for auth in [&br#"{"auth_mode":"otro"}"#[..], b"{}", b"no es json", b""] {
            assert_eq!(cuenta_codex(auth), Cuenta::Ninguna);
        }
        assert_eq!(
            leer_codex(&scratch("sin-codex")),
            Codex {
                cuenta: Cuenta::Ninguna,
                uso: None,
            }
        );
    }

    #[test]
    fn no_secret_leaves_auth_json() {
        let home = scratch("secretos");
        rollout(&home, "a", &[MODEL, FREE], at(1000));
        let token = jwt(PLUS);
        let llave = r#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-SECRETA"}"#;
        for (auth, cuenta) in [
            (chatgpt(&token), Cuenta::Chatgpt(Some("Plus".into()))),
            (llave.into(), Cuenta::Llave),
        ] {
            fs::write(home.join("auth.json"), auth).unwrap();
            let codex = leer_codex(&home);
            assert_eq!(codex.cuenta, cuenta);
            let debug = format!("{codex:?}");
            let secretos = ["SECRET", "ejemplo.mx", "user-1", "cuenta-1"];
            for secreto in secretos.into_iter().chain(token.split('.')) {
                assert!(!debug.contains(secreto), "{secreto} en {debug}");
            }
        }
    }

    #[test]
    fn the_newest_rollout_with_limits_wins() {
        let home = scratch("con-limites");
        // Ninguno trae límites: queda el modelo del más nuevo.
        rollout(&home, "nuevo", &[OTHER_MODEL, NO_LIMITS], at(3000));
        rollout(&home, "viejo", &[MODEL, NO_LIMITS], at(1000));
        let (uso, hora) = leer_codex(&home).uso.unwrap();
        assert_eq!((uso.model.as_str(), hora), ("gpt-5-mini", at(3000)));
        assert!(uso.limits.is_empty());

        // El de en medio sí: el más nuevo no lo tapa, y la hora es la suya.
        rollout(&home, "medio", &[MODEL, FREE, NO_LIMITS], at(2000));
        let (uso, hora) = leer_codex(&home).uso.unwrap();
        assert_eq!((uso.model.as_str(), hora), ("gpt-5-codex", at(2000)));
        assert_eq!(uso.limits.len(), 1);
    }

    #[test]
    fn an_api_key_reads_only_the_newest_rollout() {
        // Los límites de uno más viejo no se dibujan: no se busca atrás.
        let home = scratch("llave");
        fs::write(home.join("auth.json"), r#"{"auth_mode":"apikey"}"#).unwrap();
        rollout(&home, "nuevo", &[OTHER_MODEL, NO_LIMITS], at(3000));
        rollout(&home, "viejo", &[MODEL, FREE], at(1000));
        let (uso, hora) = leer_codex(&home).uso.unwrap();
        assert_eq!((uso.model.as_str(), hora), ("gpt-5-mini", at(3000)));
    }

    #[test]
    fn a_free_plan_has_one_long_window() {
        let home = scratch("free");
        rollout(&home, "a", &[MODEL, FREE], at(1000));
        let (uso, _) = leer_codex(&home).uso.unwrap();
        let [ventana] = &uso.limits[..] else {
            panic!("una sola ventana: {:?}", uso.limits);
        };
        assert_eq!((ventana.used, ventana.window_minutes), (12.5, 43200));
        assert_eq!(ventana.resets_at, Some(at(1_767_225_600)));
    }

    /// Las `h:mi` del día `d` del mes `m` de 2026, hora local: las pruebas no dependen de la zona.
    pub fn local_at(m: i32, d: i32, h: i32, mi: i32) -> SystemTime {
        let mut tm = local(at(0)).unwrap();
        (tm.tm_year, tm.tm_mon, tm.tm_mday) = (126, m - 1, d);
        (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (h, mi, 0, -1);
        // SAFETY: `mktime` solo lee y normaliza `tm`, que vive durante la llamada.
        let secs = unsafe { libc::mktime(&mut tm) };
        at(u64::try_from(secs).unwrap())
    }

    /// El ahora de los dossiers: el viernes 11 de diciembre a las 18:00.
    pub fn viernes() -> SystemTime {
        local_at(12, 11, 18, 0)
    }

    const HORA: Duration = Duration::from_secs(3600);

    fn ventana(window_minutes: u32, used: f32, resets_at: SystemTime) -> Limit {
        Limit {
            used,
            window_minutes,
            resets_at: Some(resets_at),
        }
    }

    /// Lo anotado de la cuenta `name` en `at`, con `limits`.
    fn de_cuenta(name: &str, at: SystemTime, limits: &[Limit]) -> Guardada {
        Guardada {
            at: segundos(at),
            name: name.into(),
            limits: limits
                .iter()
                .map(|l| Ventana {
                    minutes: l.window_minutes,
                    resets: l.resets_at.map(|at| segundos(at) as u64),
                    used: f64::from(l.used),
                })
                .collect(),
        }
    }

    /// «norte», al 41 % de una semana que se reinicia el lunes, leída hace 2 días.
    fn norte() -> Guardada {
        let semana = ventana(10080, 41.0, local_at(12, 14, 9, 0));
        de_cuenta("norte", viernes() - 49 * HORA, &[semana])
    }

    /// La cuenta del boceto, con `otras`.
    fn claude(otras: Vec<Guardada>) -> Claude {
        let limits = [
            ventana(300, 38.0, local_at(12, 11, 18, 40)),
            ventana(10080, 61.0, local_at(12, 14, 9, 0)),
        ];
        let hace_12_s = viernes() - Duration::from_secs(12);
        Claude {
            activa: Some(Activa {
                nombre: "personal".into(),
                plan: Some("Max".into()),
                limites: Some(de_cuenta("personal", hace_12_s, &limits)),
            }),
            otras,
        }
    }

    fn de_claude(c: &Claude, lang: &str) -> Dossier {
        let (dir, home) = (Path::new("/Users/ana/.claude"), Path::new("/Users/ana"));
        dossier_claude(c, dir, true, Some(home), lang, viernes())
    }

    /// El Codex del boceto, con `limits` en un rollout de hace 3 horas.
    fn codex_con(limits: Vec<Limit>) -> Codex {
        let uso = CodexUsage {
            model: "gpt-5-codex".into(),
            limits,
            ..CodexUsage::default()
        };
        Codex {
            cuenta: Cuenta::Chatgpt(Some("Plus".into())),
            uso: Some((uso, viernes() - 3 * HORA)),
        }
    }

    fn codex_del_boceto() -> Codex {
        codex_con(vec![
            ventana(300, 22.0, local_at(12, 11, 19, 10)),
            ventana(10080, 47.0, local_at(12, 17, 9, 0)),
        ])
    }

    fn de_codex(c: &Codex, lang: &str) -> Dossier {
        let (dir, home) = (Path::new("/Users/ana/.codex"), Path::new("/Users/ana"));
        dossier_codex(c, dir, true, Some(home), lang, viernes())
    }

    fn tres(data: &[[&str; 3]]) -> Vec<(String, String, String)> {
        data.iter()
            .map(|[a, b, c]| ((*a).into(), (*b).into(), (*c).into()))
            .collect()
    }

    fn pares(rows: &[[&str; 2]]) -> Vec<(String, String)> {
        rows.iter()
            .map(|[a, b]| ((*a).into(), (*b).into()))
            .collect()
    }

    /// Los botones del dossier: «Abrir», el principal, y «Volver a leer».
    fn los_dos(abrir: &str, releer: &str) -> Vec<Button> {
        [(abrir, ABRIR, true), (releer, RELEER, false)]
            .into_iter()
            .map(|(text, button, primary)| Button {
                text: text.into(),
                icon: String::new(),
                button: button.into(),
                primary,
                off: None,
                menu: Vec::new(),
            })
            .collect()
    }

    #[test]
    fn claude_reads_like_the_mock() {
        assert_eq!(
            de_claude(&claude(vec![norte()]), "es"),
            Dossier {
                label: "言 · Cuenta y límites".into(),
                status: "Claude Code · leído hace 12 s".into(),
                sub: "Tu cuenta y tus límites, sin preguntarle a nadie.".into(),
                live: Some(("言 · Leyendo archivos locales".into(), Tone::Ink)),
                data: tres(&[
                    ["Límite de 5 h", "38 %", "se reinicia a las 18:40"],
                    ["Esta semana", "61 %", "se reinicia el lunes"],
                ]),
                buttons: los_dos("Abrir ~/.claude", "Volver a leer"),
                rows: pares(&[
                    ["Cuenta", "personal · Max"],
                    ["Se lee de", "~/.claude"],
                    ["Consulta en línea", "nunca"],
                    ["Otras cuentas · lo último que se leyó", ""],
                    ["norte", "semana 41 % · hace 2 días"],
                ]),
                wave: Some(0.39),
                pulse: Some("SIN RED".into()),
                image: Some("crisipo".into()),
                still: true,
                ..Dossier::default()
            }
        );
        // Sin otras cuentas, su título no sale.
        assert_eq!(de_claude(&claude(Vec::new()), "es").rows.len(), 3);
    }

    #[test]
    fn the_section_speaks_english() {
        assert_eq!(
            de_claude(&claude(vec![norte()]), "en"),
            Dossier {
                label: "言 · Account and limits".into(),
                status: "Claude Code · read 12s ago".into(),
                sub: "Your account and your limits, without asking anyone.".into(),
                live: Some(("言 · Reading local files".into(), Tone::Ink)),
                data: tres(&[
                    ["5 h limit", "38%", "resets at 18:40"],
                    ["This week", "61%", "resets on Monday"],
                ]),
                buttons: los_dos("Open ~/.claude", "Read again"),
                rows: pares(&[
                    ["Account", "personal · Max"],
                    ["Read from", "~/.claude"],
                    ["Online lookup", "never"],
                    ["Other accounts · last read", ""],
                    ["norte", "week 41% · 2 days ago"],
                ]),
                wave: Some(0.39),
                pulse: Some("NO NETWORK".into()),
                image: Some("crisipo".into()),
                still: true,
                ..Dossier::default()
            }
        );
        let d = de_codex(&codex_del_boceto(), "en");
        assert_eq!(d.status, "Codex · last rollout 3h ago");
        assert_eq!(d.sub, "Your Codex limits, from its own files.");
        assert_eq!(d.live, Some(("符 · Reading ~/.codex".into(), Tone::Ink)));
    }

    #[test]
    fn a_reset_week_is_not_shown_as_current() {
        let el_lunes = local_at(12, 7, 9, 0);
        let mut c = claude(vec![de_cuenta(
            "norte",
            viernes() - 120 * HORA,
            &[ventana(10080, 41.0, el_lunes)],
        )]);
        if let Some(g) = c.activa.as_mut().and_then(|a| a.limites.as_mut()) {
            g.limits[1].resets = Some(segundos(el_lunes) as u64);
        }
        let d = de_claude(&c, "es");
        assert_eq!(
            d.data,
            tres(&[
                ["Límite de 5 h", "38 %", "se reinicia a las 18:40"],
                ["Esta semana", "—", "se reinició el lunes"],
            ])
        );
        assert_eq!(
            d.rows.last(),
            pares(&[["norte", "— · se reinició el lunes"]]).last()
        );
        // La semana se reinició: no hay onda, aunque la de 5 h siga viva.
        assert_eq!(d.wave, None);
        // La hora exacta del reinicio ya es después.
        assert_eq!(
            datos(&[ventana(300, 9.0, viernes())], "es", viernes()),
            tres(&[["Límite de 5 h", "—", "se reinició a las 18:00"]])
        );
    }

    #[test]
    fn claude_without_a_week_has_no_wave() {
        // La onda es lo que le queda a la semana: la de 5 h no toma su lugar.
        let mut c = claude(Vec::new());
        if let Some(g) = c.activa.as_mut().and_then(|a| a.limites.as_mut()) {
            g.limits.truncate(1);
        }
        let d = de_claude(&c, "es");
        assert_eq!(
            d.data,
            tres(&[["Límite de 5 h", "38 %", "se reinicia a las 18:40"]])
        );
        assert_eq!(d.wave, None);
    }

    #[test]
    fn another_account_without_a_week_says_only_its_age() {
        let corta = ventana(300, 12.0, local_at(12, 11, 18, 40));
        let otra = de_cuenta("norte", viernes() - 49 * HORA, &[corta]);
        let d = de_claude(&claude(vec![otra]), "es");
        assert_eq!(d.rows[4], pares(&[["norte", "— · hace 2 días"]])[0]);
    }

    #[test]
    fn no_claude_session_still_draws() {
        let nadie = Claude {
            activa: None,
            otras: vec![norte()],
        };
        let d = de_claude(&nadie, "es");
        assert_eq!(d.status, "Claude Code");
        assert_eq!(d.data, tres(&[["Límites", "—", "sin datos aún"]]));
        assert_eq!(
            d.rows[0],
            ("Cuenta".to_owned(), "sin sesión de Claude".to_owned())
        );
        assert_eq!(d.rows.len(), 5);
        assert_eq!(d.wave, None);
    }

    #[test]
    fn an_account_without_a_name_says_its_plan() {
        let cuenta = |nombre: &str, plan: Option<&str>| {
            let mut c = claude(Vec::new());
            c.activa = Some(Activa {
                nombre: nombre.into(),
                plan: plan.map(Into::into),
                limites: None,
            });
            de_claude(&c, "es").rows[0].1.clone()
        };
        assert_eq!(cuenta("", Some("Max 5x")), "Max 5x");
        assert_eq!(cuenta("Ana", None), "Ana");
        // Nunca vacío: un renglón sin valor es un título.
        assert_eq!(cuenta("", None), "sin nombre");
        for (name, dice) in [
            ("", "sin nombre"),
            ("  ", "sin nombre"),
            (" norte ", "norte"),
        ] {
            let otra = Guardada {
                name: name.into(),
                ..norte()
            };
            let d = de_claude(&claude(vec![otra]), "es");
            assert_eq!(d.rows[4].0, dice, "{name:?}");
        }
    }

    #[test]
    fn more_than_three_accounts_are_summed_up() {
        let con = |n: usize| {
            let otras = (1..=n)
                .map(|i| Guardada {
                    name: format!("cuenta {i}"),
                    ..norte()
                })
                .collect();
            de_claude(&claude(otras), "es")
        };
        let semana = "semana 41 % · hace 2 días";
        let d = con(3);
        assert_eq!(
            d.rows[4..],
            pares(&[
                ["cuenta 1", semana],
                ["cuenta 2", semana],
                ["cuenta 3", semana]
            ])
        );
        assert_eq!(d.wave, None);
        let d = con(5);
        assert_eq!(
            d.rows[4..],
            pares(&[["cuenta 1", semana], ["cuenta 2", semana], ["", "y 3 más"]])
        );
        assert_eq!(d.wave, None);
        assert_eq!(con(2).wave, Some(0.39));
    }

    #[test]
    fn codex_reads_like_the_mock() {
        let mut c = codex_del_boceto();
        assert_eq!(
            de_codex(&c, "es"),
            Dossier {
                label: "符 · Cuenta y límites".into(),
                status: "Codex · último rollout hace 3 h".into(),
                sub: "Tus límites de Codex, de sus propios archivos.".into(),
                live: Some(("符 · Leyendo ~/.codex".into(), Tone::Ink)),
                data: tres(&[
                    ["Límite de 5 h", "22 %", "se reinicia a las 19:10"],
                    ["Esta semana", "47 %", "se reinicia el jueves"],
                ]),
                buttons: los_dos("Abrir ~/.codex", "Volver a leer"),
                rows: pares(&[
                    ["Cuenta", "ChatGPT · Plus"],
                    ["Modelo", "gpt-5-codex"],
                    ["Se lee de", "~/.codex"],
                    ["Consulta en línea", "nunca"],
                ]),
                wave: Some(0.53),
                pulse: Some("SIN RED".into()),
                image: Some("crisipo".into()),
                still: true,
                ..Dossier::default()
            }
        );
        // Sin modelo, su renglón no va.
        c.uso.as_mut().unwrap().0.model.clear();
        assert_eq!(
            de_codex(&c, "es").rows,
            pares(&[
                ["Cuenta", "ChatGPT · Plus"],
                ["Se lee de", "~/.codex"],
                ["Consulta en línea", "nunca"],
            ])
        );
    }

    #[test]
    fn a_codex_without_limits_keeps_its_model_and_age() {
        let sin_datos = tres(&[["Límites", "—", "sin datos aún"]]);
        let d = de_codex(&codex_con(Vec::new()), "es");
        assert_eq!((&d.data, d.wave), (&sin_datos, None));
        assert_eq!(d.status, "Codex · último rollout hace 3 h");
        assert_eq!(d.rows[1].1, "gpt-5-codex");
        // Sin rollouts ni cuenta.
        let d = de_codex(
            &Codex {
                cuenta: Cuenta::Ninguna,
                uso: None,
            },
            "es",
        );
        assert_eq!((&d.data, d.wave), (&sin_datos, None));
        assert_eq!(d.status, "Codex");
        assert_eq!(d.rows[0], ("Cuenta".to_owned(), "sin datos aún".to_owned()));
    }

    #[test]
    fn an_unread_codex_account_keeps_its_limits() {
        // Sin un `auth.json` que se lea no se sabe la cuenta, pero lo que dice el rollout sigue siendo cierto.
        let mut c = codex_del_boceto();
        c.cuenta = Cuenta::Ninguna;
        let d = de_codex(&c, "es");
        assert_eq!(d.rows[0], pares(&[["Cuenta", "sin datos aún"]])[0]);
        assert_eq!(d.data, de_codex(&codex_del_boceto(), "es").data);
        assert_eq!(d.wave, Some(0.53));
    }

    #[test]
    fn an_api_key_has_no_limits() {
        // Los de un rollout de cuando entraba con ChatGPT no son de la llave.
        let mut c = codex_del_boceto();
        c.cuenta = Cuenta::Llave;
        let d = de_codex(&c, "es");
        assert_eq!(d.data, tres(&[["Límites", "—", "sin datos aún"]]));
        assert_eq!(d.wave, None);
        assert_eq!(d.status, "Codex · último rollout hace 3 h");
        assert_eq!(d.rows[0].1, "llave de API");
        assert_eq!(d.rows[1].1, "gpt-5-codex");
    }

    #[test]
    fn a_reset_codex_limit_shows_a_dash() {
        let d = de_codex(
            &codex_con(vec![
                ventana(300, 22.0, local_at(12, 11, 16, 10)),
                ventana(10080, 47.0, local_at(12, 17, 9, 0)),
            ]),
            "es",
        );
        assert_eq!(
            d.data,
            tres(&[
                ["Límite de 5 h", "—", "se reinició a las 16:10"],
                ["Esta semana", "47 %", "se reinicia el jueves"],
            ])
        );
        assert_eq!(d.wave, Some(0.53));
    }

    #[test]
    fn codex_names_its_own_windows() {
        // El plan gratis: una sola ventana, y la onda es suya.
        let mes = ventana(43200, 12.5, local_at(12, 30, 9, 0));
        let d = de_codex(&codex_con(vec![mes.clone()]), "es");
        assert_eq!(
            d.data,
            tres(&[["Límite de 30 d", "13 %", "se reinicia el 30 de diciembre"]])
        );
        assert_eq!(d.wave, Some(0.875));
        // De la más corta a la más larga, vengan como vengan. Sin hora de reinicio, sin nota.
        let corta = Limit {
            resets_at: None,
            ..ventana(300, 22.0, viernes())
        };
        let d = de_codex(&codex_con(vec![mes, corta]), "es");
        assert_eq!(
            d.data,
            tres(&[
                ["Límite de 5 h", "22 %", ""],
                ["Límite de 30 d", "13 %", "se reinicia el 30 de diciembre"],
            ])
        );
        assert_eq!(d.wave, Some(0.875));
    }

    #[test]
    fn the_reset_says_the_hour_the_day_or_the_date() {
        let now = viernes();
        for (at, es, en) in [
            (local_at(12, 11, 18, 40), "a las 18:40", "at 18:40"),
            (local_at(12, 12, 5, 59), "a las 05:59", "at 05:59"),
            (local_at(12, 11, 6, 1), "a las 06:01", "at 06:01"),
            // Hoy, aunque quede a más de 12 h.
            (local_at(12, 11, 1, 0), "a las 01:00", "at 01:00"),
            (local_at(12, 12, 6, 0), "el sábado", "on Saturday"),
            (local_at(12, 14, 9, 0), "el lunes", "on Monday"),
            (local_at(12, 17, 17, 59), "el jueves", "on Thursday"),
            (local_at(12, 5, 9, 0), "el sábado", "on Saturday"),
            // «El viernes» de un viernes sería hoy.
            (
                local_at(12, 18, 17, 59),
                "el 18 de diciembre",
                "on December 18",
            ),
            (local_at(12, 4, 18, 1), "el 4 de diciembre", "on December 4"),
            (
                local_at(12, 18, 18, 0),
                "el 18 de diciembre",
                "on December 18",
            ),
            (
                local_at(11, 24, 9, 0),
                "el 24 de noviembre",
                "on November 24",
            ),
        ] {
            assert_eq!(cuando(at, now, "es", false), es);
            assert_eq!(cuando(at, now, "en", false), en);
        }
    }

    #[test]
    fn another_account_says_its_date_short() {
        let reinicio = local_at(11, 24, 9, 0);
        let otra = |at| {
            let mut c = claude(vec![de_cuenta(
                "Javier Flores",
                viernes() - 500 * HORA,
                &[ventana(10080, 41.0, at)],
            )]);
            if let Some(g) = c.activa.as_mut().and_then(|a| a.limites.as_mut()) {
                g.limits[1].resets = Some(segundos(at) as u64);
            }
            c
        };
        let c = otra(reinicio);
        for (lang, corta, larga) in [
            (
                "es",
                "— · se reinició el 24 nov",
                "se reinició el 24 de noviembre",
            ),
            ("en", "— · reset on Nov 24", "reset on November 24"),
        ] {
            let d = de_claude(&c, lang);
            assert_eq!(d.rows[4], ("Javier Flores".to_owned(), corta.to_owned()));
            // La nota del dato grande, con el mismo reinicio, la dice larga.
            assert_eq!(d.data[1].2, larga);
        }
        // La hora no cambia; el día de la semana, en `a_reset_week_is_not_shown_as_current`.
        let d = de_claude(&otra(local_at(12, 11, 9, 5)), "es");
        assert_eq!(d.rows[4].1, "— · se reinició a las 09:05");
    }

    #[test]
    fn the_age_reads_in_its_unit() {
        for (secs, es, en) in [
            (0, "hace 0 s", "0s ago"),
            (59, "hace 59 s", "59s ago"),
            (60, "hace 1 min", "1 min ago"),
            (3600, "hace 1 h", "1h ago"),
            (86_400, "hace 1 día", "1 day ago"),
            (20 * 86_400, "hace 20 días", "20 days ago"),
        ] {
            assert_eq!(hace(secs, "es"), es);
            assert_eq!(hace(secs, "en"), en);
        }
    }

    #[test]
    fn a_strange_file_does_not_bring_it_down() {
        // Horas que no caben en un `SystemTime`, o de mañana: sin nota y «hace 0 s».
        let mut c = claude(Vec::new());
        if let Some(g) = c.activa.as_mut().and_then(|a| a.limites.as_mut()) {
            g.at = 1e300;
            g.limits[0].resets = Some(u64::MAX);
        }
        let d = de_claude(&c, "es");
        assert_eq!(d.status, "Claude Code · leído hace 0 s");
        assert_eq!(d.data[0], tres(&[["Límite de 5 h", "38 %", ""]])[0]);
    }

    #[test]
    fn an_hour_without_a_local_date_has_no_note() {
        // Cabe en un `SystemTime`, pero su año no cabe en un `tm`.
        let mut c = claude(Vec::new());
        if let Some(g) = c.activa.as_mut().and_then(|a| a.limites.as_mut()) {
            g.limits[0].resets = Some(100_000_000_000_000_000);
        }
        let d = de_claude(&c, "es");
        assert_eq!(d.data[0], tres(&[["Límite de 5 h", "38 %", ""]])[0]);
    }

    #[test]
    fn the_folder_is_said_with_a_tilde_inside_home() {
        let home = Some(Path::new("/Users/ana"));
        assert_eq!(con_casa(Path::new("/Users/ana/.claude"), home), "~/.claude");
        assert_eq!(con_casa(Path::new("/opt/claude"), home), "/opt/claude");
        assert_eq!(
            con_casa(Path::new("/Users/ana/.claude"), None),
            "/Users/ana/.claude"
        );
    }

    #[test]
    fn the_button_of_a_missing_folder_is_off() {
        let home = Path::new("/Users/ana");
        let (claude, codex) = (claude(Vec::new()), codex_del_boceto());
        for (lang, de_claude, de_codex) in [
            ("es", "No existe ~/.claude", "No existe ~/.codex"),
            ("en", "~/.claude doesn't exist", "~/.codex doesn't exist"),
        ] {
            let off = |existe| {
                let (a, b) = (home.join(".claude"), home.join(".codex"));
                let a = dossier_claude(&claude, &a, existe, Some(home), lang, viernes());
                let b = dossier_codex(&codex, &b, existe, Some(home), lang, viernes());
                // «Abrir» y «Volver a leer», que siempre responde.
                [a, b].map(|d| d.buttons.into_iter().map(|b| b.off).collect::<Vec<_>>())
            };
            assert_eq!(off(true), [[None, None], [None, None]]);
            assert_eq!(
                off(false),
                [
                    [Some(de_claude.into()), None],
                    [Some(de_codex.into()), None]
                ]
            );
        }
    }

    #[test]
    fn a_section_without_its_folder_is_not_sent() {
        let dir = scratch("sin-carpeta");
        for id in [CLAUDE, CODEX, "github"] {
            assert_eq!(Rutas::default().seccion(id, &dir, "es"), None);
        }
    }
}
