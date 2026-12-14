//! Ajustes → Lados (boceto `lados.html`, «Ajustes → Lados»): con qué cuenta trabaja cada proyecto. Por lado: su nombre
//! y su kanji, su carpeta, cuántos proyectos lo usan y la cuenta con que entra Claude; lo que dejó de compartirse, en
//! óxido. Codex se lee pero no se nombra mientras `lados::MOSTRAR_CODEX` sea falso.
//!
//! Al mostrarse la sección, `leer` corre en otro hilo: prepara las carpetas de cada lado (`lados::preparar`), que es
//! como se sabe qué dejó de compartirse, y lee las cuentas. De `.claude.json` solo se lee `oauthAccount` (el nombre y
//! el plan) y de `auth.json`, `auth_mode` y el plan: ningún token sale de ahí, y nada se guarda ni se escribe.

use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use iced::alignment::Vertical;
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{Column, column, container, row, scrollable, space};
use iced::{Color, Element, Fill, Size, Task};
use serde::Deserialize;
use serde_json::Value;

use super::temas::{HOJA, Propio, con_fondo};
use super::vista::{TITULO, VERSION};
use crate::app::{App, Message};
use crate::dossier::{cortados, desvanece, fila, linea, raya, rotulo};
use crate::header::cortar;
use crate::hojas::Pose;
use crate::idioma::t;
use crate::lados::{self, LadoId, Lados, MOSTRAR_CODEX, carpeta, preparar};
use crate::look::{self, DISPLAY_FONT, GHOST_FONT, UI_FONT, UI_SIZE, fade};
use crate::preview::tilde;
use crate::proyectos::Proyectos;

/// El id de la sección en `SECCIONES`.
pub const ID: &str = "lados";
/// La palabra fantasma y el kanji de fondo: la frontera.
pub const PALABRA: &str = "LIMES";
pub const KANJI: &str = "境";

/// Lo que dice `cuenta_codex` de una llave de API; la hoja lo pone en su idioma.
const LLAVE: &str = "llave de API";
/// El `.claude.json` guarda también el historial de cada proyecto (unos cientos de KB); uno más grande no se lee. El
/// `auth.json`, unos KB. Lo mismo que en `tsuba-agentes`.
const MAX_CONFIG: u64 = 4 << 20;
const MAX_AUTH: u64 = 64 << 10;

// Las medidas del boceto. `[tamaño, alto del renglón, espacio arriba]` en los textos.

/// La columna del texto (`.izq`): más angosta que en las demás, para que el grabado no la tape.
const IZQ: f32 = 320.0;
/// El subtítulo (`.sub`), como el de una sección de plugin.
const SUB: [f32; 3] = [16.0, 22.0, 8.0];
/// Un lado (`.lado`): el espacio arriba de su raya y entre la raya y su cabeza.
const LADO_ARRIBA: f32 = 20.0;
const LADO_RAYA: f32 = 14.0;
/// Su cabeza (`.lado-head`): el nombre, el kanji, «por omisión» y lo que hay entre ellos.
const NOMBRE: [f32; 2] = [30.0, 30.0];
const NOMBRE_KANJI: f32 = 16.0;
const ETIQUETA: [f32; 2] = [10.5, 11.0];
const CABEZA_GAP: f32 = 12.0;
/// Su carpeta (`.donde`): el espacio arriba y abajo.
const DONDE: [f32; 2] = [11.5, 14.0];
const DONDE_ARRIBA: f32 = 8.0;
const DONDE_ABAJO: f32 = 6.0;
/// Un renglón (`.data`): la etiqueta y el valor.
const DATO: [f32; 2] = [11.0, 13.0];
const VALOR: [f32; 2] = [12.5, 13.0];
/// Lo que dejó de compartirse.
const ROTO: [f32; 2] = [11.0, 16.0];

/// Un lado como se ve en la sección. `id: None` es el lado por omisión, y su `nombre` vacío es el del catálogo
/// (`lado-omision`); `claude` o `codex` en `None` es «sin sesión».
#[derive(Clone, Debug, PartialEq)]
pub struct Fila {
    pub id: Option<LadoId>,
    pub nombre: String,
    pub kanji: char,
    /// Con `~` por la casa.
    pub carpeta: String,
    pub proyectos: usize,
    pub claude: Option<String>,
    /// Siempre `None` mientras `MOSTRAR_CODEX` sea falso (`cuenta_codex_si_se_ve`).
    pub codex: Option<String>,
    /// Lo que en la carpeta del lado es un archivo de verdad en vez de un enlace (`lados::preparar`): los de Claude y,
    /// solo si `MOSTRAR_CODEX`, también los de Codex.
    pub rotos: Vec<String>,
}

/// La carpeta con el `.claude.json` del lado por omisión, como la busca Claude Code (`cuentas::claude_json` de
/// `tsuba-agentes`): `$CLAUDE_CONFIG_DIR` si la variable está, si no la casa (`~/.claude.json`, no
/// `~/.claude/.claude.json`). Vacías son como si no estuvieran.
pub fn carpeta_de_cuenta(config_dir: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let nonempty = |v: Option<&OsStr>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    nonempty(config_dir).or_else(|| nonempty(home))
}

/// Los bytes de `path` si no pasan de `max`.
fn leer_hasta(path: &Path, max: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= max).then_some(bytes)
}

/// La cuenta de Claude Code en `<dir>/.claude.json`: «nombre · plan». Solo se lee `oauthAccount`; sin él no hay sesión.
pub fn cuenta_claude(dir: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct Config {
        #[serde(rename = "oauthAccount")]
        oauth: Option<OAuth>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct OAuth {
        display_name: Option<Value>,
        organization_type: Option<String>,
        organization_rate_limit_tier: Option<String>,
    }
    let bytes = leer_hasta(&dir.join(".claude.json"), MAX_CONFIG)?;
    let oauth = serde_json::from_slice::<Config>(&bytes).ok()?.oauth?;
    let nombre = oauth.display_name.as_ref().and_then(Value::as_str);
    let plan = plan_claude(
        oauth.organization_type.as_deref(),
        oauth.organization_rate_limit_tier.as_deref(),
    );
    let partes: Vec<&str> = [nombre, plan]
        .into_iter()
        .flatten()
        .filter(|s| !s.trim().is_empty())
        .collect();
    (!partes.is_empty()).then(|| partes.join(" · "))
}

/// El plan de una cuenta de Claude, como `ajustes::plan_claude` de `tsuba-agentes` (la segunda copia: la app no
/// depende de él; a la tercera, se junta), con «Team», que aquí sí sale.
fn plan_claude(org_type: Option<&str>, rate_tier: Option<&str>) -> Option<&'static str> {
    Some(match (org_type?, rate_tier) {
        ("claude_max", Some("default_claude_max_5x")) => "Max 5x",
        ("claude_max", Some("default_claude_max_20x")) => "Max 20x",
        ("claude_max", _) => "Max",
        ("claude_pro", _) => "Pro",
        ("claude_team", _) => "Team",
        _ => return None,
    })
}

/// La cuenta de Codex en `<dir>/auth.json`: «ChatGPT · plan» o «llave de API». De los tokens solo se lee el plan.
pub fn cuenta_codex(dir: &Path) -> Option<String> {
    #[derive(Deserialize)]
    struct Auth {
        auth_mode: String,
    }
    let bytes = leer_hasta(&dir.join("auth.json"), MAX_AUTH)?;
    match serde_json::from_slice::<Auth>(&bytes)
        .ok()?
        .auth_mode
        .as_str()
    {
        "chatgpt" => Some(match plan_chatgpt(&bytes) {
            Some(plan) => format!("ChatGPT · {plan}"),
            None => "ChatGPT".to_owned(),
        }),
        "apikey" => Some(LLAVE.to_owned()),
        _ => None,
    }
}

/// El plan de ChatGPT, con mayúscula inicial, de la parte del medio del `id_token` (un JWT), como `plan_chatgpt` de
/// `tsuba-agentes`. Está firmado, no cifrado, y la firma no se verifica: el plan solo se muestra.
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

/// `cuenta_codex`, solo si la interfaz nombra a Codex: mientras no, su `auth.json` ni se abre.
fn cuenta_codex_si_se_ve(dir: &Path) -> Option<String> {
    if MOSTRAR_CODEX {
        cuenta_codex(dir)
    } else {
        None
    }
}

/// Los lados como se ven en la sección: primero el de por omisión, luego los demás en su orden. Prepara la carpeta de
/// cada uno (`preparar`): así se sabe qué dejó de compartirse. `home` pone la `~`; `cuenta_omision` es donde está el
/// `.claude.json` del lado por omisión (`carpeta_de_cuenta`). Lee y escribe el disco: nunca en el hilo de la
/// interfaz.
pub fn leer(
    lados: &Lados,
    proyectos: &Proyectos,
    base: &Path,
    origenes: &(PathBuf, PathBuf),
    home: Option<&Path>,
    cuenta_omision: Option<&Path>,
) -> Vec<Fila> {
    let (claude, codex) = origenes;
    let carpeta_omision = if MOSTRAR_CODEX {
        format!("{} · {}", tilde(claude, home), tilde(codex, home))
    } else {
        tilde(claude, home)
    };
    // Un proyecto cuyo lado ya no está abre en el de por omisión (`App::spawn`).
    let en_omision = proyectos
        .todos
        .iter()
        .filter(|p| p.lado.as_ref().and_then(|l| lados.buscar(l)).is_none())
        .count();
    let mut filas = vec![Fila {
        id: None,
        nombre: lados.omision.nombre.clone(),
        kanji: lados.omision.kanji,
        carpeta: carpeta_omision,
        proyectos: en_omision,
        claude: cuenta_omision.and_then(cuenta_claude),
        codex: cuenta_codex_si_se_ve(codex),
        rotos: Vec::new(),
    }];
    for lado in &lados.otros {
        let rotos = match preparar(base, &lado.id, claude, codex) {
            Ok(rotos) if MOSTRAR_CODEX => [rotos.claude, rotos.codex].concat(),
            Ok(rotos) => rotos.claude,
            Err(err) => {
                eprintln!(
                    "tsuba: no se pudo preparar la carpeta del lado {:?}: {err}",
                    lado.id.0
                );
                Vec::new()
            }
        };
        let dir = carpeta(base, &lado.id);
        filas.push(Fila {
            id: Some(lado.id.clone()),
            nombre: lado.nombre.clone(),
            kanji: lado.kanji,
            carpeta: tilde(&dir, home),
            proyectos: proyectos.cuantos_en(&lado.id),
            claude: cuenta_claude(&dir.join("claude")),
            codex: cuenta_codex_si_se_ve(&dir.join("codex")),
            rotos,
        });
    }
    filas
}

impl App {
    /// Vuelve a leer los lados en otro hilo (`leer`). Mientras tanto se ve lo de antes.
    pub(super) fn leer_lados(&self) -> Task<Message> {
        let (lista, proyectos) = (self.lados.clone(), self.proyectos.clone());
        let (base, origenes) = (self.lados_base.clone(), self.origenes.clone());
        let (home, cuenta) = (self.home.clone(), self.claude_omision.clone());
        let leidos = move || {
            leer(
                &lista,
                &proyectos,
                &base,
                &origenes,
                home.as_deref(),
                cuenta.as_deref(),
            )
        };
        Task::future(async move { tokio::task::spawn_blocking(leidos).await }).then(|leidas| {
            leidas.map_or_else(|_| Task::none(), |f| Task::done(Message::LadosLeidos(f)))
        })
    }
}

/// La hoja de la sección en `pose`, de `caja`.
pub(super) fn hoja<'a>(
    filas: &'a [Fila],
    _propio: Propio,
    pose: Pose,
    _responde: bool,
    caja: Size,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let al = pose.alpha;
    let lista = Column::with_children(filas.iter().map(|f| lado(f, al, avance, lang))).width(IZQ);
    let lista = scrollable(lista)
        .direction(Direction::Vertical(Scrollbar::hidden()))
        .width(IZQ)
        .height(Fill);
    let izq = column![
        rotulo(format!("{KANJI} · {}", t(lang, "lados-rotulo")), al),
        space().height(TITULO[2]),
        linea(
            t(lang, ID),
            DISPLAY_FONT,
            TITULO[0],
            TITULO[1],
            look::tinta(),
            pose.grande,
        ),
        space().height(SUB[2]),
        linea(
            t(lang, "lados-sub"),
            DISPLAY_FONT,
            SUB[0],
            SUB[1],
            look::suave(),
            al
        ),
        desvanece(lista, fade(look::alzado(), al)),
    ]
    .width(IZQ)
    .height(Fill);
    let meta = [VERSION, t(lang, "cuentas"), t(lang, ID), lados::FILE].join(" · ");
    con_fondo(
        container(izq).padding(HOJA).height(caja.height).into(),
        PALABRA,
        KANJI,
        meta,
        pose,
        caja,
    )
}

/// Un lado (`.lado`): la raya, su nombre con su kanji, su carpeta y sus renglones.
fn lado<'a>(f: &Fila, al: f32, avance: f32, lang: &'static str) -> Element<'a, Message> {
    let nombre = if f.nombre.is_empty() {
        t(lang, "lado-omision").to_owned()
    } else {
        f.nombre.clone()
    };
    let mut cabeza = row![
        container(linea(
            nombre,
            DISPLAY_FONT,
            NOMBRE[0],
            NOMBRE[1],
            look::tinta(),
            al
        ))
        .clip(true),
        linea(
            f.kanji.to_string(),
            GHOST_FONT,
            NOMBRE_KANJI,
            NOMBRE_KANJI,
            look::apagado(),
            al
        ),
        space().width(Fill),
    ]
    .spacing(CABEZA_GAP)
    .align_y(Vertical::Bottom)
    .width(IZQ);
    if f.id.is_none() {
        cabeza = cabeza.push(linea(
            t(lang, "lado-por-omision").to_uppercase(),
            UI_FONT,
            ETIQUETA[0],
            ETIQUETA[1],
            look::tenue(),
            al,
        ));
    }
    let donde = cortar(&f.carpeta, avance * DONDE[0] / UI_SIZE, IZQ);
    let sesion = |cuenta: &Option<String>| match cuenta.as_deref() {
        Some(LLAVE) => (t(lang, "llave-de-api").to_owned(), look::tinta()),
        Some(cuenta) => (cuenta.to_owned(), look::tinta()),
        None => (t(lang, "sin-sesion").to_owned(), look::oxido()),
    };
    let mut todo = column![
        space().height(LADO_ARRIBA),
        raya(Fill, 1.0, fade(look::linea_suave(), al)),
        space().height(LADO_RAYA),
        cabeza,
        space().height(DONDE_ARRIBA),
        linea(donde, UI_FONT, DONDE[0], DONDE[1], look::apagado(), al),
        space().height(DONDE_ABAJO),
        renglon(
            t(lang, "lado-proyectos"),
            (f.proyectos.to_string(), look::tinta()),
            al,
            avance
        ),
        renglon("Claude", sesion(&f.claude), al, avance),
    ]
    .width(IZQ);
    if MOSTRAR_CODEX {
        todo = todo.push(renglon("Codex", sesion(&f.codex), al, avance));
    }
    for roto in &f.rotos {
        let dice = t(lang, "lado-roto").replace("{nombre}", roto);
        let dice = cortar(&dice, avance * ROTO[0] / UI_SIZE, IZQ);
        todo = todo.push(linea(dice, UI_FONT, ROTO[0], ROTO[1], look::oxido(), al));
    }
    todo.into()
}

/// «ETIQUETA ─── valor» (`.data`), con el valor en `color`.
fn renglon<'a>(
    etiqueta: &str,
    (valor, color): (String, Color),
    al: f32,
    avance: f32,
) -> Element<'a, Message> {
    let etiqueta = etiqueta.to_uppercase();
    let (etiqueta, valor) = cortados(avance, (&etiqueta, DATO[0]), (&valor, VALOR[0]), IZQ);
    fila(
        linea(etiqueta, UI_FONT, DATO[0], DATO[1], look::apagado(), al),
        linea(valor, UI_FONT, VALOR[0], VALOR[1], color, al),
        IZQ,
        al,
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::SECCIONES;
    use super::super::temas::tests::{lugar, primer_mensaje, textos};
    use super::super::tests::abierta;
    use super::*;
    use crate::app::App;
    use crate::app::tests::app;
    use crate::lados::{Lado, MOSTRAR_CODEX, carpeta};
    use crate::palette::tests::{fraunces, space_mono};
    use crate::panel_proyecto::tests::hay;
    use crate::proyecto::ProyectoId;

    /// Una carpeta temporal propia de la prueba `name`, vacía.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tsuba-ajustes-lados-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("carpeta temporal");
        dir
    }

    fn personal() -> LadoId {
        LadoId("personal".into())
    }

    /// Solo el de por omisión, sin nombre propio, y «Personal».
    fn dos_lados() -> Lados {
        Lados {
            otros: vec![Lado {
                id: personal(),
                nombre: "Personal".into(),
                kanji: '私',
            }],
            ..Lados::default()
        }
    }

    /// Una casa de prueba `home` con `.claude` y `.codex` (las carpetas de siempre), y la base de los lados dentro.
    struct Casa {
        home: PathBuf,
        base: PathBuf,
        origenes: (PathBuf, PathBuf),
    }

    fn casa(name: &str) -> Casa {
        let home = scratch(name);
        let origenes = (home.join(".claude"), home.join(".codex"));
        fs::create_dir_all(&origenes.0).unwrap();
        fs::create_dir_all(&origenes.1).unwrap();
        Casa {
            base: home.join(".local/share/tsuba/lados"),
            home,
            origenes,
        }
    }

    fn leer_en(c: &Casa, lados: &Lados, proyectos: &Proyectos) -> Vec<Fila> {
        leer(
            lados,
            proyectos,
            &c.base,
            &c.origenes,
            Some(&c.home),
            Some(&c.home),
        )
    }

    fn repo(name: &str) -> ProyectoId {
        ProyectoId::Repo(PathBuf::from("/Users/ana/Sites").join(name))
    }

    /// Un `.claude.json` con la cuenta `nombre` en `org` y lo que no se lee (el correo, los proyectos).
    fn claude_json(dir: &Path, nombre: &str, org: &str) {
        fs::create_dir_all(dir).unwrap();
        let config = serde_json::json!({
            "oauthAccount": {
                "accountUuid": "0f0f",
                "emailAddress": "ana@example.com",
                "displayName": nombre,
                "organizationType": org,
            },
            "projects": { "/Users/ana/Sites/tsuba": {} },
        });
        fs::write(dir.join(".claude.json"), config.to_string()).unwrap();
    }

    /// La ventana de ajustes de `app` abierta en Lados con `filas` y la hoja quieta.
    fn en_lados(app: &mut App, filas: Vec<Fila>) {
        space_mono();
        fraunces();
        let _ = abierta(app);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        let _ = app.update(Message::LadosLeidos(filas));
        app.ajustes.cambio = None;
    }

    /// Los textos de la hoja, sin los de la columna de la izquierda.
    fn de_la_hoja(app: &App) -> Vec<String> {
        textos(app)
            .into_iter()
            .filter(|(_, r)| r.x >= 300.0)
            .map(|(t, _)| t)
            .collect()
    }

    #[test]
    fn a_side_without_session_says_so() {
        let c = casa("sin-sesion");
        let filas = leer_en(&c, &dos_lados(), &Proyectos::default());
        let otro = &filas[1];
        assert_eq!(otro.id, Some(personal()));
        assert_eq!((&otro.claude, &otro.codex), (&None, &None));
        // La carpeta del lado se preparó: es donde entra cada herramienta.
        assert!(carpeta(&c.base, &personal()).join("claude").is_dir());
        let mut app = app();
        en_lados(&mut app, filas);
        let ts = textos(&app);
        assert!(hay(&ts, "sin sesión"), "{:?}", de_la_hoja(&app));
        assert!(hay(&ts, "Personal"));
    }

    #[test]
    fn reading_an_account() {
        let dir = scratch("cuenta");
        assert_eq!(cuenta_claude(&dir), None);
        claude_json(&dir, "Ana", "claude_max");
        assert_eq!(cuenta_claude(&dir).as_deref(), Some("Ana · Max"));
        for (org, plan) in [("claude_pro", "Ana · Pro"), ("claude_team", "Ana · Team")] {
            claude_json(&dir, "Ana", org);
            assert_eq!(cuenta_claude(&dir).as_deref(), Some(plan));
        }
        // Un plan que no se conoce deja el nombre.
        claude_json(&dir, "Ana", "otro");
        assert_eq!(cuenta_claude(&dir).as_deref(), Some("Ana"));
        // Sin `oauthAccount` no hay sesión.
        fs::write(dir.join(".claude.json"), r#"{"projects": {}}"#).unwrap();
        assert_eq!(cuenta_claude(&dir), None);

        assert_eq!(cuenta_codex(&dir), None);
        fs::write(dir.join("auth.json"), r#"{"auth_mode": "apikey"}"#).unwrap();
        assert_eq!(cuenta_codex(&dir).as_deref(), Some("llave de API"));
        // El plan de ChatGPT va en el `id_token`; sin él, solo «ChatGPT».
        let claims = r#"{"https://api.openai.com/auth":{"chatgpt_plan_type":"plus"}}"#;
        let token = format!("e30.{}.firma", base64url_de(claims.as_bytes()));
        let auth = serde_json::json!({ "auth_mode": "chatgpt", "tokens": { "id_token": token } });
        fs::write(dir.join("auth.json"), auth.to_string()).unwrap();
        assert_eq!(cuenta_codex(&dir).as_deref(), Some("ChatGPT · Plus"));
        fs::write(dir.join("auth.json"), r#"{"auth_mode": "chatgpt"}"#).unwrap();
        assert_eq!(cuenta_codex(&dir).as_deref(), Some("ChatGPT"));
        fs::write(dir.join("auth.json"), r#"{"auth_mode": "otro"}"#).unwrap();
        assert_eq!(cuenta_codex(&dir), None);
    }

    /// `bytes` en base64url sin relleno, como las partes de un JWT.
    fn base64url_de(bytes: &[u8]) -> String {
        const LETRAS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for trozo in bytes.chunks(3) {
            let n = trozo
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
            for i in 0..=trozo.len() {
                out.push(LETRAS[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        out
    }

    #[test]
    fn the_default_side_comes_first() {
        let c = casa("omision");
        claude_json(&c.home, "Javier", "claude_team");
        claude_json(
            &carpeta(&c.base, &personal()).join("claude"),
            "Ana",
            "claude_max",
        );
        let filas = leer_en(&c, &dos_lados(), &Proyectos::default());
        assert_eq!(filas.len(), 2);
        let omision = &filas[0];
        assert_eq!(omision.id, None);
        // El nombre vacío lo pone la hoja, en su idioma.
        assert_eq!((omision.nombre.as_str(), omision.kanji), ("", '公'));
        let donde = if MOSTRAR_CODEX {
            "~/.claude · ~/.codex"
        } else {
            "~/.claude"
        };
        assert_eq!(omision.carpeta, donde);
        assert_eq!(omision.claude.as_deref(), Some("Javier · Team"));
        assert!(omision.rotos.is_empty());
        let otro = &filas[1];
        assert_eq!(otro.carpeta, "~/.local/share/tsuba/lados/personal");
        assert_eq!(otro.claude.as_deref(), Some("Ana · Max"));
        // En la hoja, el de por omisión se llama como dice el catálogo y lo dice.
        let mut app = app();
        en_lados(&mut app, filas);
        let ts = textos(&app);
        assert!(hay(&ts, "Trabajo"), "{:?}", de_la_hoja(&app));
        assert!(hay(&ts, "POR OMISIÓN"));
        assert!(hay(&ts, "Javier · Team"));
        assert!(hay(&ts, "Ana · Max"));
    }

    #[test]
    fn the_default_account_file_follows_claude_code() {
        let os = |s: &'static str| Some(OsStr::new(s));
        // `$CLAUDE_CONFIG_DIR/.claude.json` si la app la tiene; si no, `~/.claude.json`.
        assert_eq!(
            carpeta_de_cuenta(os("/c"), os("/Users/ana")),
            Some(PathBuf::from("/c"))
        );
        assert_eq!(
            carpeta_de_cuenta(None, os("/Users/ana")),
            Some(PathBuf::from("/Users/ana"))
        );
        assert_eq!(
            carpeta_de_cuenta(os(""), os("/Users/ana")),
            Some(PathBuf::from("/Users/ana"))
        );
        assert_eq!(carpeta_de_cuenta(None, None), None);
        // Sin carpeta, el lado por omisión no tiene sesión que leer.
        let c = casa("sin-casa");
        let filas = leer(
            &Lados::default(),
            &Proyectos::default(),
            &c.base,
            &c.origenes,
            None,
            None,
        );
        assert_eq!(filas[0].claude, None);
    }

    #[test]
    fn projects_are_counted() {
        let c = casa("proyectos");
        let mut proyectos = Proyectos::default();
        for (nombre, lado) in [
            ("a", Some(personal())),
            ("b", Some(personal())),
            ("c", None),
            // Uno cuyo lado ya no está abre en el de por omisión.
            ("d", Some(LadoId("quitado".into()))),
        ] {
            proyectos.cambiar(&repo(nombre), None, None, None, None, lado);
        }
        let filas = leer_en(&c, &dos_lados(), &proyectos);
        assert_eq!(filas[0].proyectos, 2);
        assert_eq!(filas[1].proyectos, 2);
    }

    #[test]
    fn a_broken_link_is_shown() {
        let c = casa("roto");
        fs::write(c.origenes.0.join("settings.json"), "{}").unwrap();
        fs::write(c.origenes.0.join("history.jsonl"), "").unwrap();
        let claude = carpeta(&c.base, &personal()).join("claude");
        fs::create_dir_all(&claude).unwrap();
        fs::write(claude.join("settings.json"), "{}").unwrap();
        let filas = leer_en(&c, &dos_lados(), &Proyectos::default());
        assert_eq!(filas[1].rotos, ["settings.json"]);
        // Lo demás quedó enlazado.
        assert!(
            fs::symlink_metadata(claude.join("history.jsonl"))
                .unwrap()
                .is_symlink()
        );
        let mut app = app();
        en_lados(&mut app, filas);
        assert!(
            hay(&textos(&app), "settings.json dejó de compartirse"),
            "{:?}",
            de_la_hoja(&app)
        );
    }

    #[test]
    fn the_section_is_listed() {
        let i = lugar(ID);
        assert_eq!(SECCIONES[i - 1].0, "codex");
        assert_eq!(SECCIONES[i], (ID, "cuentas", '境'));
        assert_eq!(super::super::nombre(ID, "es"), "Lados");
        assert_eq!(super::super::nombre(ID, "en"), "Sides");
    }

    #[test]
    fn codex_is_not_named_while_hidden() {
        let fila = Fila {
            id: Some(personal()),
            nombre: "Personal".into(),
            kanji: '私',
            carpeta: "~/.local/share/tsuba/lados/personal".into(),
            proyectos: 2,
            claude: Some("Ana · Max".into()),
            codex: Some("ChatGPT · Plus".into()),
            rotos: Vec::new(),
        };
        let mut app = app();
        en_lados(&mut app, vec![fila]);
        let ts = de_la_hoja(&app);
        assert!(hay(&textos(&app), "Ana · Max"));
        let nombra = ts.iter().any(|t| t.to_lowercase().contains("codex"));
        assert_eq!(nombra, MOSTRAR_CODEX, "{ts:?}");
        assert_eq!(ts.iter().any(|t| t.contains("ChatGPT")), MOSTRAR_CODEX);
    }

    #[test]
    fn showing_the_section_reads_off_the_ui_thread() {
        let c = casa("mostrar");
        claude_json(&c.home, "Javier", "claude_team");
        let mut app = app();
        app.lados = dos_lados();
        app.lados_base.clone_from(&c.base);
        app.origenes.clone_from(&c.origenes);
        app.home = Some(c.home.clone());
        app.claude_omision = Some(c.home.clone());
        let _ = abierta(&mut app);
        let task = app.update(Message::AjustesElegir(lugar(ID)));
        // Nada se leyó todavía: la lectura va en la `Task`.
        assert!(app.ajustes.lados.is_empty());
        assert!(!c.base.exists());
        let leido = primer_mensaje(task).expect("lo leído");
        let Message::LadosLeidos(filas) = &leido else {
            panic!("{leido:?}");
        };
        assert_eq!(filas.len(), 2);
        assert_eq!(filas[0].claude.as_deref(), Some("Javier · Team"));
        let _ = app.update(leido);
        assert_eq!(app.ajustes.lados.len(), 2);
    }
}
