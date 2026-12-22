//! Ajustes → Lados (boceto `lados.html`, «Ajustes → Lados»): con qué cuenta trabaja cada proyecto. Por lado: su nombre
//! y su kanji, su carpeta, cuántos proyectos lo usan y la cuenta con que entra Claude; lo que dejó de compartirse, en
//! óxido. Codex se lee pero no se nombra mientras `lados::MOSTRAR_CODEX` sea falso.
//!
//! Al mostrarse la sección, `leer` corre en otro hilo: prepara las carpetas de cada lado (`lados::preparar`), que es
//! como se sabe qué dejó de compartirse, y lee las cuentas. De `.claude.json` solo se lee `oauthAccount` (el nombre y
//! el plan) y de `auth.json`, `auth_mode` y el plan: ningún token sale de ahí, y nada se guarda ni se escribe.

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use iced::alignment::{Horizontal, Vertical};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text::Wrapping;
use iced::widget::{
    Column, Row, column, container, mouse_area, row, scrollable, space, stack, text, text_input,
};
use iced::{Color, Element, Fill, Padding, Size, Task, mouse};
use serde::Deserialize;
use serde_json::Value;
use tsuba_plugin::Button;

use super::temas::{HOJA, Propio, con_fondo};
use super::vista::{BOTON_H, TITULO, VERSION, borde, boton_que};
use crate::app::{App, CONFIG_NOTICE, Message, one_line};
use crate::cajon::campo_estilo;
use crate::dossier::{cortados, desvanece, fila, linea, raya, rotulo};
use crate::header::cortar;
use crate::hojas::Pose;
use crate::idioma::t;
use crate::lados::{
    self, Herramienta, Lado, LadoId, Lados, MOSTRAR_CODEX, carpeta, nuevo_id, preparar, reenlazar,
    sembrar_claude_md,
};
use crate::look::{self, DISPLAY_FONT, GHOST_FONT, UI_FONT, UI_SIZE, fade};
use crate::preview::tilde;
use crate::proyectos::Proyectos;
use crate::tocable::{self, Estilo};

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
/// Los botones de un lado (`.acts`): el espacio arriba y entre ellos.
const ACTS_ARRIBA: f32 = 10.0;
const ACTS_GAP: f32 = 8.0;
/// La pregunta de quitar un lado y el nombre del lado nuevo: `[tamaño, alto]`.
const PREGUNTA: [f32; 2] = [11.5, 16.0];
/// Un kanji del lado nuevo: el lado de su caja y su letra.
const KANJI_CAJA: f32 = 30.0;
const KANJI_LETRA: f32 = 16.0;
/// «Volver a leer» y «+ Nuevo lado» (`.pie`): a cuánto del borde derecho y del de abajo.
const PIE: Padding = Padding {
    top: 0.0,
    right: 22.0,
    bottom: 20.0,
    left: 0.0,
};
/// Lo que la lista deja libre abajo para que el pie no la tape: el pie y su aire, menos el de la hoja.
const PIE_LIBRE: f32 = PIE.bottom + BOTON_H + ACTS_GAP - HOJA.bottom;
const RADIO: f32 = 6.0;
/// «Los proyectos nuevos nacen en», como el lado de la hoja «Nombre y cara» (`nombre_y_cara::lado`): cada botón, la
/// letra de su nombre, su margen y lo que va del rótulo a los botones.
const NACEN_H: f32 = 36.0;
const NACEN_SIZE: f32 = 12.0;
const NACEN_PAD: f32 = 13.0;
const NACEN_GAP: f32 = 8.0;
/// El grabado, como `vista::ARTE`, pero dentro de la ventana: el hoplita lleva la cara y el hombro a la derecha, y lo
/// que pasara del borde los cortaría. Más chico, y aun así se mete un poco bajo la derecha de la lista: ahí lo
/// desvanece `Fundido::hoja`.
pub(super) const ARTE: [f32; 3] = [0.66, -26.0, 0.0];
pub(super) const ARTE_ALPHA: f32 = 0.62;

/// Los kanji para elegir al crear un lado.
pub const KANJI_NUEVO: [char; 5] = ['私', '家', '学', '友', '外'];
/// El `text_input` del nombre del lado nuevo y el `scrollable` de los lados, que se corre hasta él.
const NOMBRE_ID: &str = "lados-nombre";
const LISTA_ID: &str = "lados-lista";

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
    /// Lo que en la carpeta del lado es un archivo de verdad en vez de un enlace (`lados::preparar`), con la herramienta
    /// de cuya carpeta es: los de Claude y, solo si `MOSTRAR_CODEX`, también los de Codex.
    pub rotos: Vec<(Herramienta, String)>,
    /// Los proyectos que apuntan a un lado que ya no está en la lista: abren en el de por omisión, que los cuenta en
    /// `proyectos` y lo dice. Cero en los demás.
    pub huerfanos: usize,
}

/// La sección: lo de la última lectura y lo que se está haciendo en ella.
#[derive(Debug, Default)]
pub struct Seccion {
    /// Lo de la última lectura (`leer`), vacía hasta la primera.
    pub filas: Vec<Fila>,
    /// El número de la última lectura que se pidió: una que vuelve de un pedido anterior se descarta.
    pub pedido: u64,
    /// El lado nuevo mientras se crea: lo escrito en su nombre y el kanji elegido.
    pub nuevo: Option<(String, char)>,
    /// El lado cuya quita se pregunta.
    pub quitar: Option<LadoId>,
    /// Donde nacen los proyectos nuevos, como se ve en el selector: el de la app (`Lados::nacen_en`).
    pub nacen: Option<LadoId>,
    /// El número de la última escritura de `lados.json` que se pidió y, compartido con los hilos que escriben, el de
    /// la última que se escribió: una que llega tarde, después de otra más nueva, ya no se escribe.
    escrituras: u64,
    escrita: Arc<Mutex<u64>>,
}

impl Seccion {
    /// Lo escrito en el nombre del lado nuevo.
    pub fn nombre_nuevo(&self) -> &str {
        self.nuevo.as_ref().map_or("", |(nombre, _)| nombre)
    }

    /// Si está abierto el lado nuevo o la pregunta de quitar uno: Esc los cierra antes que la ventana.
    pub fn abierta(&self) -> bool {
        self.nuevo.is_some() || self.quitar.is_some()
    }

    /// El nombre del lado por omisión como se ve: el de la primera fila o, sin él, el del catálogo.
    fn nombre_omision(&self, lang: &'static str) -> String {
        match self.filas.first().filter(|f| f.id.is_none()) {
            Some(f) if !f.nombre.trim().is_empty() => f.nombre.trim().to_owned(),
            _ => t(lang, "lado-omision").to_owned(),
        }
    }

    /// Cierra el lado nuevo y la pregunta de quitar uno.
    pub fn olvidar(&mut self) {
        self.nuevo = None;
        self.quitar = None;
    }
}

/// Con qué se edita el `CLAUDE.md` de un lado, de `$EDITOR` (`editor`): sin los espacios de las orillas, para que un
/// salto de línea al final no mande el comando sin el archivo; vacío o sin la variable, `nvim`.
pub fn editor(editor: Option<String>) -> String {
    editor
        .map(|e| e.trim().to_owned())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "nvim".to_owned())
}

/// Lo que se escribe en la terminal para entrar con `h`.
fn login(h: Herramienta) -> &'static str {
    match h {
        Herramienta::Claude => "claude auth login",
        Herramienta::Codex => "codex login",
    }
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
    let huerfanos = proyectos
        .todos
        .iter()
        .filter(|p| p.lado.as_ref().is_some_and(|l| lados.buscar(l).is_none()))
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
        huerfanos,
    }];
    for lado in &lados.otros {
        let rotos = match preparar(base, &lado.id, claude, codex) {
            Ok(rotos) => {
                let de = |h, nombres: Vec<String>| nombres.into_iter().map(move |n| (h, n));
                let mut todos: Vec<_> = de(Herramienta::Claude, rotos.claude).collect();
                if MOSTRAR_CODEX {
                    todos.extend(de(Herramienta::Codex, rotos.codex));
                }
                todos
            }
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
            huerfanos: 0,
        });
    }
    filas
}

impl App {
    /// Vuelve a leer los lados en otro hilo (`leer`). Mientras tanto se ve lo de antes.
    pub(crate) fn leer_lados(&mut self) -> Task<Message> {
        self.ajustes.lados.pedido += 1;
        let pedido = self.ajustes.lados.pedido;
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
        Task::future(async move { tokio::task::spawn_blocking(leidos).await }).then(move |leidas| {
            leidas.map_or_else(
                |_| Task::none(),
                |f| Task::done(Message::LadosLeidos(pedido, f)),
            )
        })
    }

    /// Volvió una lectura: se ve solo si es la del último pedido. El nombre del lado por omisión es el de la app, no
    /// el que se leyó: pudo escribirse otro mientras se leía. Si lo que se ve en su campo es ese mismo con espacios
    /// (`renombrar_omision` guarda sin ellos), se queda como se escribió.
    pub(crate) fn lados_leidos(&mut self, pedido: u64, mut filas: Vec<Fila>) {
        if pedido != self.ajustes.lados.pedido {
            return;
        }
        let actual = &self.lados.omision.nombre;
        let escrito = self
            .ajustes
            .lados
            .filas
            .first()
            .filter(|f| f.id.is_none() && f.nombre.trim() == actual)
            .map(|f| f.nombre.clone());
        if let Some(f) = filas.first_mut().filter(|f| f.id.is_none()) {
            f.nombre = escrito.unwrap_or_else(|| actual.clone());
        }
        self.ajustes.lados.filas = filas;
        self.ajustes.lados.nacen = self.lados.nacen_en();
    }

    /// Si ya llegaron las listas que se leyeron al conectarse (`App::connected`): las dos llegan juntas, y solo si hay
    /// carpeta de estado, como el `Guardador` de los proyectos. Antes no se cambia `lados.json`: la lista que llega
    /// pisaría lo cambiado y, al quitar un lado, `Proyectos::juntar` le devolvería sus proyectos.
    fn listas_leidas(&self) -> bool {
        self.guardador.is_some()
    }

    /// Escribe en otro hilo: primero `obra` y luego, si hay, `lista` en `lados.json` (`lados::guardar`), en el orden en
    /// que se pidieron (`Seccion::escrita`). Al terminar, `Message::LadosEscritos` con `releer`. Sin carpeta de estado,
    /// nada.
    fn escribir_lados(
        &mut self,
        lista: Option<Lados>,
        releer: bool,
        obra: impl FnOnce() -> io::Result<()> + Send + 'static,
    ) -> Task<Message> {
        let Some(state) = self.proyectos_dir.clone() else {
            return Task::none();
        };
        let s = &mut self.ajustes.lados;
        s.escrituras += 1;
        let (n, escrita) = (s.escrituras, s.escrita.clone());
        let escribe = move || {
            let hecho = obra();
            if let Some(lista) = lista {
                let mut ultima = escrita.lock().unwrap_or_else(PoisonError::into_inner);
                if n > *ultima {
                    *ultima = n;
                    lados::guardar(&state, &lista)?;
                }
            }
            hecho
        };
        Task::future(async move { tokio::task::spawn_blocking(escribe).await }).map(move |hecho| {
            let err = match hecho {
                Ok(Ok(())) => None,
                Ok(Err(err)) => Some(err.to_string()),
                Err(err) => Some(err.to_string()),
            };
            Message::LadosEscritos(err, releer)
        })
    }

    /// Terminó lo que se escribió: si falló, lo dice el pie; con `releer`, vuelve a leer la sección si se ve.
    pub(crate) fn lados_escritos(&mut self, err: Option<String>, releer: bool) -> Task<Message> {
        if let Some(err) = err {
            eprintln!("tsuba: no se pudo cambiar los lados: {err}");
            let aviso = t(self.lang, "lado-no-se-guardo").replace("{err}", &one_line(&err));
            self.inform(aviso, CONFIG_NOTICE);
        }
        if releer && self.ajustes.ventana.is_some() && self.ajustes.seccion() == ID {
            return self.leer_lados();
        }
        Task::none()
    }

    /// «+ Nuevo lado»: el campo del nombre al final de la lista, que se corre hasta él, con el foco, y el primer kanji
    /// elegido.
    pub(crate) fn lado_nuevo(&mut self) -> Task<Message> {
        let s = &mut self.ajustes.lados;
        s.quitar = None;
        s.nuevo
            .get_or_insert_with(|| (String::new(), KANJI_NUEVO[0]));
        Task::batch([
            iced::widget::operation::snap_to_end(LISTA_ID),
            iced::widget::operation::focus(NOMBRE_ID),
        ])
    }

    /// «Crear»: en otro hilo se elige su id, que mira el disco para no reusar la carpeta de un lado quitado
    /// (`nuevo_id`), y se preparan sus carpetas, con un `CLAUDE.md` que importa el de siempre (`sembrar_claude_md`); luego `lado_creado` lo pone en la lista. Sin nombre, o antes de leer
    /// las listas (`listas_leidas`), nada.
    pub(crate) fn lado_crear(&mut self, nombre: &str, kanji: char) -> Task<Message> {
        let nombre = nombre.trim().to_owned();
        if nombre.is_empty() || !self.listas_leidas() {
            return Task::none();
        }
        self.ajustes.lados.nuevo = None;
        let lista = self.lados.clone();
        let base = self.lados_base.clone();
        let (claude, codex) = self.origenes.clone();
        let crea = move || {
            let id = nuevo_id(&nombre, &lista, &base);
            let hecho = preparar(&base, &id, &claude, &codex)
                .and_then(|_| sembrar_claude_md(&base, &id, &claude))
                .map_err(|err| err.to_string());
            (Lado { id, nombre, kanji }, hecho)
        };
        Task::future(async move { tokio::task::spawn_blocking(crea).await }).then(|creado| {
            creado.map_or_else(
                |_| Task::none(),
                |(lado, hecho)| Task::done(Message::LadoCreado(lado, hecho.err())),
            )
        })
    }

    /// Volvió el lado que se creó (`lado_crear`): entra a la lista, que se guarda en otro hilo. Si mientras tanto entró
    /// otro con el mismo id, se vuelve a elegir con la lista de ahora. Si no se pudo preparar su carpeta, lo dice el
    /// pie, como cuando no se puede guardar.
    pub(crate) fn lado_creado(&mut self, lado: Lado, err: Option<String>) -> Task<Message> {
        if self.lados.buscar(&lado.id).is_some() {
            return self.lado_crear(&lado.nombre, lado.kanji);
        }
        self.lados.otros.push(lado);
        let lista = self.lados.clone();
        self.escribir_lados(Some(lista), true, move || match err {
            None => Ok(()),
            Some(err) => Err(io::Error::other(err)),
        })
    }

    /// «Quitar», ya preguntado: sus proyectos pasan al de por omisión (los guarda el `Guardador`) y la lista sin él se
    /// guarda en otro hilo. Su carpeta se queda. Antes de leer las listas (`listas_leidas`) no hace nada: la pregunta
    /// sigue abierta y nada se rompe.
    pub(crate) fn lado_quitar(&mut self, id: &LadoId) -> Task<Message> {
        if !self.listas_leidas() || self.lados.buscar(id).is_none() {
            return Task::none();
        }
        self.ajustes.lados.quitar = None;
        self.lados.otros.retain(|l| &l.id != id);
        if self.lados.nacen.as_ref() == Some(id) {
            self.lados.nacen = None;
        }
        self.proyectos.sacar_de(id);
        self.proyectos_changed = true;
        let lista = self.lados.clone();
        self.escribir_lados(Some(lista), true, || Ok(()))
    }

    /// «Entrar a Claude» (o a Codex) o, con `pestana` en `lado-cambiar-pestana`, «Cambiar cuenta»: una pestaña de
    /// «Sueltas» en el lado `id` (`None`, el de por omisión, sin `CLAUDE_CONFIG_DIR`), con el login de la herramienta
    /// escrito.
    pub(crate) fn lado_entrar(
        &mut self,
        id: Option<LadoId>,
        h: Herramienta,
        pestana: &'static str,
    ) -> Task<Message> {
        let (kanji, nombre) = match &id {
            None => {
                let o = &self.lados.omision;
                let nombre = if o.nombre.is_empty() {
                    t(self.lang, "lado-omision").to_owned()
                } else {
                    o.nombre.clone()
                };
                (o.kanji, nombre)
            }
            Some(id) => {
                let Some(lado) = self.lados.buscar(id) else {
                    return Task::none();
                };
                (lado.kanji, lado.nombre.clone())
            }
        };
        let pestana = t(self.lang, pestana).replace("{herramienta}", h.nombre());
        let name = format!("{kanji} {nombre} · {pestana}");
        self.abrir_en_lado(None, name, id, login(h))
    }

    /// «Editar CLAUDE.md»: una pestaña en la carpeta de Claude del lado (la de siempre, el de por omisión) con el editor
    /// (`App::editor`) escrito.
    pub(crate) fn lado_editar_md(&mut self, id: Option<LadoId>) -> Task<Message> {
        let (kanji, nombre, dir) = match &id {
            None => {
                let o = &self.lados.omision;
                let nombre = if o.nombre.is_empty() {
                    t(self.lang, "lado-omision").to_owned()
                } else {
                    o.nombre.clone()
                };
                (o.kanji, nombre, self.origenes.0.clone())
            }
            Some(id) => {
                let Some(lado) = self.lados.buscar(id) else {
                    return Task::none();
                };
                let dir = carpeta(&self.lados_base, id).join(Herramienta::Claude.sub());
                (lado.kanji, lado.nombre.clone(), dir)
            }
        };
        let texto = format!("{} CLAUDE.md", self.editor);
        self.abrir_en_lado(
            Some(dir),
            format!("{kanji} {nombre} · CLAUDE.md"),
            id,
            &texto,
        )
    }

    /// «Volver a compartir» `nombre` en la carpeta de `h` del lado `id` (`lados::reenlazar`), en otro hilo: lo que había
    /// va a `<estado>/agentes/respaldos/lados/<id>/<herramienta>`. Solo lo que `h` comparte.
    pub(crate) fn lado_reenlazar(
        &mut self,
        id: &LadoId,
        h: Herramienta,
        nombre: &str,
    ) -> Task<Message> {
        let Some(state) = self.proyectos_dir.as_deref() else {
            return Task::none();
        };
        if self.lados.buscar(id).is_none() || !h.comparte().contains(&nombre) {
            return Task::none();
        }
        let respaldos = state
            .join("agentes/respaldos/lados")
            .join(&id.0)
            .join(h.sub());
        let origen = match h {
            Herramienta::Claude => self.origenes.0.clone(),
            Herramienta::Codex => self.origenes.1.clone(),
        };
        let destino = carpeta(&self.lados_base, id).join(h.sub());
        let nombre = nombre.to_owned();
        self.escribir_lados(None, true, move || {
            reenlazar(&origen, &destino, &nombre, &respaldos)
        })
    }

    /// Un clic en «Los proyectos nuevos nacen en» (`None`, el de por omisión): se ve ya y se guarda en otro hilo, sin
    /// volver a leer. Un lado que no está en la lista, o antes de leer las listas, nada.
    pub(crate) fn lado_nacen(&mut self, id: Option<LadoId>) -> Task<Message> {
        if !self.listas_leidas()
            || id
                .as_ref()
                .is_some_and(|id| self.lados.buscar(id).is_none())
        {
            return Task::none();
        }
        self.ajustes.lados.nacen.clone_from(&id);
        self.lados.nacen = id;
        let lista = self.lados.clone();
        self.escribir_lados(Some(lista), false, || Ok(()))
    }

    /// Lo escrito en el nombre del lado por omisión: se ve ya, tal cual, y se guarda en otro hilo sin los espacios de
    /// las orillas (solo espacios es vacío: el del catálogo), sin volver a leer. Antes de leer las listas, nada: la que
    /// llega lo pisaría.
    pub(crate) fn renombrar_omision(&mut self, nombre: String) -> Task<Message> {
        if !self.listas_leidas() {
            return Task::none();
        }
        if let Some(f) = self
            .ajustes
            .lados
            .filas
            .first_mut()
            .filter(|f| f.id.is_none())
        {
            f.nombre.clone_from(&nombre);
        }
        self.lados.omision.nombre = nombre.trim().to_owned();
        let lista = self.lados.clone();
        self.escribir_lados(Some(lista), false, || Ok(()))
    }
}

/// La hoja de la sección en `pose`, de `caja`: los lados, «Los proyectos nuevos nacen en» si hay más de uno, el nuevo
/// mientras se crea y, abajo a la derecha, «Volver a leer» y «+ Nuevo lado».
#[allow(clippy::too_many_arguments)]
pub(super) fn hoja<'a>(
    s: &'a Seccion,
    _propio: Propio,
    pose: Pose,
    responde: bool,
    caja: Size,
    avance: f32,
    lang: &'static str,
    reducir: bool,
) -> Element<'a, Message> {
    let al = pose.alpha;
    let lados = s
        .filas
        .iter()
        .map(|f| lado(f, s, al, avance, responde, lang, reducir));
    let mut lista = Column::with_children(lados).width(IZQ);
    if s.filas.len() > 1 {
        lista = lista.push(nacen(s, al, responde, lang));
    }
    if let Some((nombre, kanji)) = &s.nuevo {
        lista = lista.push(nuevo(nombre, *kanji, al, avance, responde, lang, reducir));
    }
    let lista = scrollable(lista)
        .id(LISTA_ID)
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
        space().height(PIE_LIBRE),
    ]
    .width(IZQ)
    .height(Fill);
    let boton = |clave, clic| {
        let estilo = tocable::secundario();
        boton(
            t(lang, clave).to_owned(),
            estilo,
            al,
            avance,
            responde,
            reducir,
            clic,
        )
    };
    let pie = row![
        boton("volver-a-leer", Message::LadosReleer),
        boton("lado-nuevo", Message::LadoNuevo),
    ]
    .spacing(ACTS_GAP);
    let pie = container(pie)
        .padding(PIE)
        .width(Fill)
        .height(caja.height)
        .align_right(Fill)
        .align_bottom(caja.height);
    let meta = [VERSION, t(lang, "cuentas"), t(lang, ID), lados::FILE].join(" · ");
    con_fondo(
        stack![container(izq).padding(HOJA).height(caja.height), pie].into(),
        PALABRA,
        KANJI,
        meta,
        pose,
        caja,
    )
}

/// Un botón de la sección, como los del dossier (`vista::boton`), con su `Estilo`, que manda `clic`.
fn boton<'a>(
    texto: String,
    estilo: Estilo,
    al: f32,
    avance: f32,
    responde: bool,
    reducir: bool,
    clic: Message,
) -> Element<'a, Message> {
    let b = Button {
        text: texto,
        icon: String::new(),
        button: String::new(),
        primary: false,
        off: None,
        menu: Vec::new(),
    };
    boton_que(&b, estilo, al, avance, responde, reducir, clic)
}

/// Un texto de la sección que se parte en renglones.
fn parrafo<'a>(dice: String, color: Color, al: f32) -> Element<'a, Message> {
    text(dice)
        .font(UI_FONT)
        .size(PREGUNTA[0])
        .line_height(iced::widget::text::LineHeight::Absolute(PREGUNTA[1].into()))
        .wrapping(Wrapping::Word)
        .width(IZQ)
        .color(fade(color, al))
        .into()
}

/// Un lado (`.lado`): la raya, su nombre con su kanji (el del de por omisión, un campo), su carpeta, sus renglones, lo
/// que dejó de compartirse con «Volver a compartir» y sus botones o, si se pregunta, la pregunta de quitarlo.
fn lado<'a>(
    f: &Fila,
    s: &Seccion,
    al: f32,
    avance: f32,
    responde: bool,
    lang: &'static str,
    reducir: bool,
) -> Element<'a, Message> {
    let omision = t(lang, "lado-omision");
    let nombre = if f.nombre.trim().is_empty() {
        omision.to_owned()
    } else {
        f.nombre.trim().to_owned()
    };
    let kanji = linea(
        f.kanji.to_string(),
        GHOST_FONT,
        NOMBRE_KANJI,
        NOMBRE_KANJI,
        look::apagado(),
        al,
    );
    let mut cabeza = if f.id.is_none() && responde {
        // El nombre del lado por omisión se escribe aquí mismo; vacío, se ve el del catálogo.
        let campo = text_input(omision, &f.nombre)
            .on_input(Message::LadoOmision)
            .on_paste(Message::LadoOmisionPegada)
            .font(DISPLAY_FONT)
            .size(NOMBRE[0])
            .padding(0)
            .width(Fill)
            .style(move |_, _| text_input::Style {
                placeholder: fade(look::tinta(), al),
                ..campo_estilo(al)
            });
        row![campo, kanji]
    } else {
        row![
            container(linea(
                nombre.clone(),
                DISPLAY_FONT,
                NOMBRE[0],
                NOMBRE[1],
                look::tinta(),
                al
            ))
            .clip(true),
            kanji,
            space().width(Fill),
        ]
    }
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
    if f.huerfanos > 0 {
        let clave = if f.huerfanos == 1 {
            "lado-huerfano"
        } else {
            "lado-huerfanos"
        };
        let dice = t(lang, clave).replace("{n}", &f.huerfanos.to_string());
        let dice = cortar(&dice, avance * ROTO[0] / UI_SIZE, IZQ);
        todo = todo.push(linea(dice, UI_FONT, ROTO[0], ROTO[1], look::oxido(), al));
    }
    let boton =
        |texto: String, estilo, clic| boton(texto, estilo, al, avance, responde, reducir, clic);
    for (h, roto) in &f.rotos {
        let dice = t(lang, "lado-roto").replace("{nombre}", roto);
        let dice = cortar(&dice, avance * ROTO[0] / UI_SIZE, IZQ);
        todo = todo.push(linea(dice, UI_FONT, ROTO[0], ROTO[1], look::oxido(), al));
        if let Some(id) = &f.id {
            let clic = Message::LadoReenlazar(id.clone(), *h, roto.clone());
            let reenlazar = t(lang, "lado-reenlazar").to_owned();
            todo = todo.push(boton(reenlazar, tocable::secundario(), clic));
        }
    }
    todo = todo.push(space().height(ACTS_ARRIBA));
    if let Some(id) = f.id.as_ref().filter(|id| s.quitar.as_ref() == Some(id)) {
        let clave = if f.proyectos == 1 {
            "lado-quitar-pregunta-uno"
        } else {
            "lado-quitar-pregunta"
        };
        let pregunta = t(lang, clave)
            .replace("{viejo}", &nombre)
            .replace("{n}", &f.proyectos.to_string())
            .replace("{nuevo}", &s.nombre_omision(lang));
        let si = boton(
            t(lang, "quitar").to_owned(),
            tocable::peligro(),
            Message::LadoQuitarSi(id.clone()),
        );
        let cancelar = t(lang, "cancelar").to_owned();
        let no = boton(cancelar, tocable::secundario(), Message::LadoCancelar);
        return todo
            .push(parrafo(pregunta, look::tinta(), al))
            .push(space().height(ACTS_GAP))
            .push(row![si, no].spacing(ACTS_GAP))
            .into();
    }
    // Sin cuenta, «Entrar a Claude», relleno; con cuenta, «Cambiar cuenta», que abre lo mismo.
    let entrar = |h: Herramienta| {
        let dice = t(lang, "lado-entrar").replace("{herramienta}", h.nombre());
        boton(
            dice,
            tocable::principal(),
            Message::LadoEntrar(f.id.clone(), h),
        )
    };
    let mut acts = Row::new().spacing(ACTS_GAP);
    acts = acts.push(if f.claude.is_none() {
        entrar(Herramienta::Claude)
    } else {
        let clic = Message::LadoCambiar(f.id.clone());
        let cambiar = t(lang, "lado-cambiar-cuenta").to_owned();
        boton(cambiar, tocable::secundario(), clic)
    });
    if MOSTRAR_CODEX && f.codex.is_none() {
        acts = acts.push(entrar(Herramienta::Codex));
    }
    let editar = Message::LadoEditarMd(f.id.clone());
    let dice = t(lang, "lado-editar-md").to_owned();
    acts = acts.push(boton(dice, tocable::secundario(), editar));
    if let Some(id) = &f.id {
        let quitar = Message::LadoQuitar(id.clone());
        let dice = t(lang, "lado-quitar").to_owned();
        acts = acts.push(boton(dice, tocable::peligro(), quitar));
    }
    todo.push(acts.wrap().vertical_spacing(ACTS_GAP)).into()
}

/// «Los proyectos nuevos nacen en», si hay lados creados: un botón por lado, como el lado de la hoja «Nombre y cara»
/// (`nombre_y_cara::lado`), dos lado a lado y más en lista, el elegido relleno de tinta.
fn nacen<'a>(s: &Seccion, al: f32, responde: bool, lang: &'static str) -> Element<'a, Message> {
    let dos = s.filas.len() == 2;
    let edge = fade(look::linea(), al);
    let raya = move |w: iced::Length, h: iced::Length| -> Element<'a, Message> {
        container(space())
            .width(w)
            .height(h)
            .style(move |_| container::Style::default().background(edge))
            .into()
    };
    let mut botones = Vec::new();
    for (i, f) in s.filas.iter().enumerate() {
        if i > 0 {
            botones.push(if dos {
                raya(1.0.into(), NACEN_H.into())
            } else {
                raya(Fill, 1.0.into())
            });
        }
        let on = s.nacen == f.id;
        let (fondo, color) = if on {
            (Some(fade(look::tinta(), al)), look::negro())
        } else {
            (None, look::suave())
        };
        let nombre = match f.id {
            None => s.nombre_omision(lang),
            Some(_) => f.nombre.trim().to_owned(),
        };
        let body = container(
            text(format!("{} {nombre}", f.kanji))
                .font(UI_FONT)
                .size(NACEN_SIZE)
                .wrapping(Wrapping::None)
                .color(fade(color, al)),
        )
        .width(Fill)
        .height(NACEN_H)
        .padding([0.0, NACEN_PAD])
        .align_x(if dos {
            Horizontal::Center
        } else {
            Horizontal::Left
        })
        .align_y(Vertical::Center)
        .clip(true)
        .style(move |_| container::Style {
            background: fondo.map(Into::into),
            ..container::Style::default()
        });
        botones.push(if responde {
            mouse_area(body)
                .on_press(Message::LadoNacen(f.id.clone()))
                .interaction(mouse::Interaction::Pointer)
                .into()
        } else {
            body.into()
        });
    }
    let control: Element<'a, Message> = if dos {
        row(botones).into()
    } else {
        column(botones).into()
    };
    column![
        space().height(LADO_ARRIBA),
        rotulo(t(lang, "lado-nacen").to_owned(), al),
        space().height(NACEN_GAP),
        container(control)
            .padding(1.0)
            .width(Fill)
            .style(move |_| container::Style::default().border(borde(edge, 0.0))),
    ]
    .width(IZQ)
    .into()
}

/// El lado nuevo: su nombre, los cinco kanji para elegir, «Crear» y «Cancelar». Enter en el nombre también crea.
fn nuevo<'a>(
    nombre: &str,
    elegido: char,
    al: f32,
    avance: f32,
    responde: bool,
    lang: &'static str,
    reducir: bool,
) -> Element<'a, Message> {
    let crear = Message::LadoCrear(nombre.to_owned(), elegido);
    let campo: Element<'a, Message> = if responde {
        text_input(t(lang, "lado-nombre"), nombre)
            .id(NOMBRE_ID)
            .on_input(Message::LadoNombre)
            .on_paste(Message::LadoNombrePegado)
            .on_submit(crear.clone())
            .font(DISPLAY_FONT)
            .size(NOMBRE[0])
            .padding(0)
            .style(move |_, _| campo_estilo(al))
            .into()
    } else {
        linea(
            nombre.to_owned(),
            DISPLAY_FONT,
            NOMBRE[0],
            NOMBRE[1],
            look::tinta(),
            al,
        )
    };
    let kanjis = KANJI_NUEVO.map(|k| {
        let on = k == elegido;
        let tinta = if on { look::tinta() } else { look::apagado() };
        let linea_k = fade(if on { look::tinta() } else { look::borde() }, al);
        let caja = container(linea(
            k.to_string(),
            GHOST_FONT,
            KANJI_LETRA,
            KANJI_LETRA,
            tinta,
            al,
        ))
        .center(KANJI_CAJA)
        .style(move |_| container::Style::default().border(borde(linea_k, RADIO)));
        if responde {
            iced::widget::mouse_area(caja)
                .on_press(Message::LadoKanji(k))
                .interaction(mouse::Interaction::Pointer)
                .into()
        } else {
            caja.into()
        }
    });
    let boton = |texto: &str, estilo, clic| {
        boton(
            texto.to_owned(),
            estilo,
            al,
            avance,
            responde,
            reducir,
            clic,
        )
    };
    let acts = row![
        boton(t(lang, "crear"), tocable::principal(), crear),
        boton(
            t(lang, "cancelar"),
            tocable::secundario(),
            Message::LadoCancelar
        ),
    ]
    .spacing(ACTS_GAP);
    column![
        space().height(LADO_ARRIBA),
        raya(Fill, 1.0, fade(look::linea_suave(), al)),
        space().height(LADO_RAYA),
        campo,
        space().height(DONDE_ARRIBA),
        Row::from_iter(kanjis).spacing(ACTS_GAP),
        space().height(ACTS_ARRIBA),
        acts,
    ]
    .width(IZQ)
    .into()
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

    use super::super::temas::tests::{BAJA, eventos, lugar, primer_mensaje, rueda, textos};
    use super::super::tests::{CHICA, abierta, vista_de};
    use super::super::{SECCIONES, TAMANO};
    use super::*;
    use crate::app::App;
    use crate::app::tests::app;
    use crate::header::tests::{is, px, render};
    use crate::lados::{Herramienta, Lado, MOSTRAR_CODEX, carpeta};
    use crate::palette::tests::{fraunces, space_mono};
    use crate::panel_proyecto::tests::{donde, hay};
    use crate::proyecto::ProyectoId;
    use iced::Vector;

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
        let pedido = app.ajustes.lados.pedido;
        let _ = app.update(Message::LadosLeidos(pedido, filas));
        app.ajustes.cambio = None;
    }

    /// Lo que se ve en los campos de la ventana: lo escrito o, sin nada, lo que dicen vacíos.
    fn campos(app: &App) -> Vec<String> {
        use iced::advanced::widget::{Id, Operation, Tree, operation};
        use iced::advanced::{Layout, layout::Limits};
        struct Campos(Vec<String>);
        impl Operation for Campos {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
                operate(self);
            }
            fn text_input(
                &mut self,
                _: Option<&Id>,
                _: iced::Rectangle,
                state: &mut dyn operation::TextInput,
            ) {
                self.0.push(state.text().to_owned());
            }
        }
        let renderer = crate::header::tests::headless();
        let mut element = vista_de(app);
        let mut tree = Tree::new(element.as_widget());
        let limits = Limits::new(Size::ZERO, TAMANO);
        let node = element
            .as_widget_mut()
            .layout(&mut tree, &renderer, &limits);
        let mut campos = Campos(Vec::new());
        element
            .as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut campos);
        campos.0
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
        // Su nombre es un campo: vacío, dice el del catálogo.
        assert_eq!(campos(&app), ["Trabajo"], "{:?}", de_la_hoja(&app));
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
        assert_eq!(
            filas[1].rotos,
            [(Herramienta::Claude, "settings.json".to_owned())]
        );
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
            huerfanos: 0,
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
        assert!(app.ajustes.lados.filas.is_empty());
        assert!(!c.base.exists());
        let leido = primer_mensaje(task).expect("lo leído");
        let Message::LadosLeidos(_, filas) = &leido else {
            panic!("{leido:?}");
        };
        assert_eq!(filas.len(), 2);
        assert_eq!(filas[0].claude.as_deref(), Some("Javier · Team"));
        let _ = app.update(leido);
        assert_eq!(app.ajustes.lados.filas.len(), 2);
    }

    /// Una app con la casa `c`, la carpeta de estado `<home>/estado` y las listas ya leídas: `proyectos` y los lados
    /// `lados`, como al conectarse.
    fn conectada(c: &Casa, lados: Lados, proyectos: Proyectos) -> App {
        let mut app = app();
        app.lados = lados;
        app.lados_base.clone_from(&c.base);
        app.origenes.clone_from(&c.origenes);
        app.home = Some(c.home.clone());
        app.claude_omision = Some(c.home.clone());
        app.proyectos_dir = Some(c.home.join("estado"));
        app.proyectos_leidos(proyectos);
        app
    }

    /// Corre `task`, que escribe, y lo que pide al terminar, hasta la lectura de la sección; deja lo leído en `app`.
    fn hasta_leer(app: &mut App, task: Task<Message>) {
        let mut task = task;
        for _ in 0..4 {
            let Some(m) = primer_mensaje(task) else {
                return;
            };
            let leidos = matches!(m, Message::LadosLeidos(..));
            task = app.update(m);
            if leidos {
                return;
            }
        }
        panic!("la sección no se volvió a leer");
    }

    /// Lo que mandan los widgets de la ventana con un clic en el texto `t`: apretar y soltar.
    fn clic_en(app: &App, t: &str) -> Vec<Message> {
        let r = donde(&textos(app), t);
        let sube = mouse::Event::ButtonReleased(mouse::Button::Left);
        eventos(app, &[(BAJA, r.center()), (sube, r.center())])
    }

    fn es_enlace(p: &Path) -> bool {
        fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
    }

    #[test]
    fn creating_a_side_prepares_it() {
        let c = casa("crear");
        fs::write(c.origenes.0.join("settings.json"), "{}").unwrap();
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        en_lados(&mut app, Vec::new());
        // «+ Nuevo lado» abre el campo y los cinco kanji.
        let manda = clic_en(&app, "+ Nuevo lado");
        assert!(
            matches!(manda.as_slice(), [Message::LadoNuevo]),
            "{manda:?}"
        );
        let _ = app.update(Message::LadoNuevo);
        let ts = textos(&app);
        for k in KANJI_NUEVO {
            assert!(hay(&ts, &k.to_string()), "{k}");
        }
        let task = app.update(Message::LadoCrear("Personal".into(), '私'));
        // Nada se escribió todavía: va en la `Task`.
        assert!(!c.home.join("estado").join(lados::FILE).exists());
        hasta_leer(&mut app, task);
        let guardados = lados::leer(&c.home.join("estado"));
        assert_eq!(
            guardados.otros,
            [Lado {
                id: personal(),
                nombre: "Personal".into(),
                kanji: '私',
            }]
        );
        assert!(es_enlace(
            &carpeta(&c.base, &personal()).join("claude/settings.json")
        ));
        assert_eq!(app.lados, guardados);
        // La sección ya lo muestra, y el campo se cerró.
        assert_eq!(app.ajustes.lados.filas.len(), 2);
        assert_eq!(app.ajustes.lados.nuevo, None);
        // Otro con el mismo nombre no pisa al primero.
        let task = app.update(Message::LadoCrear("Personal".into(), '家'));
        hasta_leer(&mut app, task);
        let ids: Vec<_> = lados::leer(&c.home.join("estado"))
            .otros
            .into_iter()
            .map(|l| l.id.0)
            .collect();
        assert_eq!(ids, ["personal", "personal-2"]);
    }

    #[test]
    fn creating_skips_the_folder_of_a_removed_side() {
        let c = casa("crear-sobre-quitado");
        // «Personal» se quitó antes; su carpeta se quedó con su CLAUDE.md.
        let vieja = carpeta(&c.base, &personal()).join("claude");
        fs::create_dir_all(&vieja).unwrap();
        fs::write(vieja.join("CLAUDE.md"), "viejo").unwrap();
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        en_lados(&mut app, Vec::new());
        let task = app.update(Message::LadoCrear("Personal".into(), '私'));
        // Elegir el id mira el disco: va en la `Task`.
        assert!(app.lados.otros.is_empty());
        hasta_leer(&mut app, task);
        let ids: Vec<_> = app.lados.otros.iter().map(|l| l.id.0.clone()).collect();
        assert_eq!(ids, ["personal-2"]);
        assert_eq!(lados::leer(&c.home.join("estado")), app.lados);
        assert_eq!(
            fs::read_to_string(vieja.join("CLAUDE.md")).unwrap(),
            "viejo"
        );
        let nueva = carpeta(&c.base, &LadoId("personal-2".into())).join("claude");
        assert!(nueva.is_dir());
        // El nuevo no hereda el CLAUDE.md del quitado: el suyo importa el de siempre.
        let suyo = fs::read_to_string(nueva.join("CLAUDE.md")).unwrap();
        assert!(
            suyo.starts_with('@') && suyo.ends_with("/CLAUDE.md\n"),
            "{suyo:?}"
        );
    }

    #[test]
    fn removing_a_side_keeps_its_folder() {
        let c = casa("quitar");
        let mut proyectos = Proyectos::default();
        proyectos.cambiar(&repo("a"), None, None, None, None, Some(personal()));
        let mut app = conectada(&c, dos_lados(), proyectos);
        lados::guardar(&c.home.join("estado"), &dos_lados()).unwrap();
        let filas = leer_en(&c, &dos_lados(), &app.proyectos);
        en_lados(&mut app, filas);
        // «Quitar lado» pregunta en la misma sección.
        let manda = clic_en(&app, "Quitar lado");
        assert!(
            matches!(manda.as_slice(), [Message::LadoQuitar(l)] if *l == personal()),
            "{manda:?}"
        );
        let _ = app.update(Message::LadoQuitar(personal()));
        assert!(
            hay(
                &textos(&app),
                "¿Quitar Personal? 1 proyecto pasa a Trabajo. Su carpeta se queda."
            ),
            "{:?}",
            de_la_hoja(&app)
        );
        let manda = clic_en(&app, "Quitar");
        assert!(
            matches!(manda.as_slice(), [Message::LadoQuitarSi(l)] if *l == personal()),
            "{manda:?}"
        );
        let task = app.update(Message::LadoQuitarSi(personal()));
        assert_eq!(app.proyectos.lado(&repo("a")), None);
        hasta_leer(&mut app, task);
        assert!(lados::leer(&c.home.join("estado")).otros.is_empty());
        assert!(carpeta(&c.base, &personal()).join("claude").is_dir());
        assert_eq!(app.ajustes.lados.filas.len(), 1);
        assert_eq!(app.ajustes.lados.quitar, None);
    }

    #[test]
    fn removing_waits_for_the_projects() {
        // Antes de leer `proyectos.json`, quitar no hace nada: al llegar, `juntar` devolvería sus proyectos al lado.
        let c = casa("quitar-antes");
        let mut app = app();
        app.lados = dos_lados();
        app.proyectos_dir = Some(c.home.join("estado"));
        let task = app.update(Message::LadoQuitarSi(personal()));
        assert_eq!(primer_mensaje(task).map(|m| format!("{m:?}")), None);
        assert_eq!(app.lados, dos_lados());
        // Crear tampoco: la lista que llega pisaría la de la app.
        let _ = app.update(Message::LadoCrear("Casa".into(), '家'));
        assert_eq!(app.lados, dos_lados());
    }

    #[test]
    fn the_default_side_cannot_be_removed() {
        let c = casa("omision-se-queda");
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        let filas = leer_en(&c, &Lados::default(), &Proyectos::default());
        en_lados(&mut app, filas);
        let ts = textos(&app);
        assert!(hay(&ts, "Editar CLAUDE.md"), "{:?}", de_la_hoja(&app));
        assert!(!hay(&ts, "Quitar lado"));
    }

    #[test]
    fn entering_opens_a_tab_in_the_side() {
        let c = casa("entrar");
        let mut app = conectada(&c, dos_lados(), Proyectos::default());
        crate::tab_life::tests::ready(&mut app);
        let _ = app.update(Message::LadoEntrar(Some(personal()), Herramienta::Codex));
        let tab = app.tabs.last().expect("la pestaña");
        assert_eq!(tab.name.as_deref(), Some("私 Personal · entrar a Codex"));
        assert_eq!(tab.proyecto, ProyectoId::Sueltas);
        assert_eq!(app.panes[&tab.focus].lado, Some(personal()));
        let escrito = &app.por_escribir[&tab.focus].texto;
        assert_eq!(escrito, "codex login");
        let _ = app.update(Message::LadoEntrar(Some(personal()), Herramienta::Claude));
        let tab = app.tabs.last().unwrap();
        assert_eq!(tab.name.as_deref(), Some("私 Personal · entrar a Claude"));
        assert_eq!(app.por_escribir[&tab.focus].texto, "claude auth login");
        // El de por omisión, sin lado: su pestaña abre sin `CLAUDE_CONFIG_DIR`.
        let _ = app.update(Message::LadoEntrar(None, Herramienta::Claude));
        let tab = app.tabs.last().unwrap();
        assert_eq!(tab.name.as_deref(), Some("公 Trabajo · entrar a Claude"));
        assert_eq!(tab.proyecto, ProyectoId::Sueltas);
        assert_eq!(app.panes[&tab.focus].lado, None);
        assert_eq!(app.por_escribir[&tab.focus].texto, "claude auth login");
        // «Cambiar cuenta» escribe lo mismo, con su nombre.
        let _ = app.update(Message::LadoCambiar(None));
        let tab = app.tabs.last().unwrap();
        assert_eq!(
            tab.name.as_deref(),
            Some("公 Trabajo · cambiar cuenta de Claude")
        );
        assert_eq!(app.panes[&tab.focus].lado, None);
        assert_eq!(app.por_escribir[&tab.focus].texto, "claude auth login");
        let _ = app.update(Message::LadoCambiar(Some(personal())));
        let tab = app.tabs.last().unwrap();
        assert_eq!(
            tab.name.as_deref(),
            Some("私 Personal · cambiar cuenta de Claude")
        );
        assert_eq!(app.panes[&tab.focus].lado, Some(personal()));
        assert_eq!(app.por_escribir[&tab.focus].texto, "claude auth login");
    }

    #[test]
    fn entering_or_switching_follows_the_session() {
        // Sin cuenta, «Entrar a Claude», también en el de por omisión.
        let c = casa("entrar-boton");
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        en_lados(
            &mut app,
            leer_en(&c, &Lados::default(), &Proyectos::default()),
        );
        assert!(!hay(&textos(&app), "Cambiar cuenta"));
        let manda = clic_en(&app, "Entrar a Claude");
        assert!(
            matches!(
                manda.as_slice(),
                [Message::LadoEntrar(None, Herramienta::Claude)]
            ),
            "{manda:?}"
        );
        // Con cuenta, «Cambiar cuenta», que hace lo mismo; el lado sin cuenta sigue con «Entrar a Claude».
        claude_json(&c.home, "Javier", "claude_team");
        let mut app = conectada(&c, dos_lados(), Proyectos::default());
        en_lados(&mut app, leer_en(&c, &dos_lados(), &Proyectos::default()));
        let ts = textos(&app);
        assert_eq!(ts.iter().filter(|(t, _)| t == "Cambiar cuenta").count(), 1);
        let manda = clic_en(&app, "Cambiar cuenta");
        assert!(
            matches!(manda.as_slice(), [Message::LadoCambiar(None)]),
            "{manda:?}"
        );
        let manda = clic_en(&app, "Entrar a Claude");
        assert!(
            matches!(manda.as_slice(), [Message::LadoEntrar(Some(l), Herramienta::Claude)] if *l == personal()),
            "{manda:?}"
        );
        // Con las dos cuentas, ya nadie dice «Entrar a Claude».
        claude_json(
            &carpeta(&c.base, &personal()).join("claude"),
            "Ana",
            "claude_max",
        );
        en_lados(&mut app, leer_en(&c, &dos_lados(), &Proyectos::default()));
        let ts = textos(&app);
        assert!(!hay(&ts, "Entrar a Claude"));
        let cambiar: Vec<_> = ts.iter().filter(|(t, _)| t == "Cambiar cuenta").collect();
        assert_eq!(cambiar.len(), 2);
        let sube = mouse::Event::ButtonReleased(mouse::Button::Left);
        let en = cambiar[1].1.center();
        let manda = eventos(&app, &[(BAJA, en), (sube, en)]);
        assert!(
            matches!(manda.as_slice(), [Message::LadoCambiar(Some(l))] if *l == personal()),
            "{manda:?}"
        );
        // «Volver a leer» vuelve a leer la sección.
        let manda = clic_en(&app, "Volver a leer");
        assert!(
            matches!(manda.as_slice(), [Message::LadosReleer]),
            "{manda:?}"
        );
    }

    #[test]
    fn editing_claude_md_opens_the_side_folder() {
        let c = casa("editar");
        let mut app = conectada(&c, dos_lados(), Proyectos::default());
        app.editor = "vi".into();
        crate::tab_life::tests::ready(&mut app);
        let _ = leer_en(&c, &dos_lados(), &Proyectos::default());
        let _ = app.update(Message::LadoEditarMd(Some(personal())));
        let tab = app.tabs.last().expect("la pestaña");
        let claude = carpeta(&c.base, &personal()).join("claude");
        let en = |app: &App, pane| app.cwd_of(pane).and_then(|d| fs::canonicalize(d).ok());
        assert_eq!(en(&app, tab.focus), fs::canonicalize(&claude).ok());
        assert_eq!(app.panes[&tab.focus].lado, Some(personal()));
        assert_eq!(app.por_escribir[&tab.focus].texto, "vi CLAUDE.md");
        // El de por omisión, en la carpeta de Claude de siempre y sin lado.
        let _ = app.update(Message::LadoEditarMd(None));
        let tab = app.tabs.last().unwrap();
        assert_eq!(en(&app, tab.focus), fs::canonicalize(&c.origenes.0).ok());
        assert_eq!(app.panes[&tab.focus].lado, None);
    }

    #[test]
    fn relinking_backs_up() {
        let c = casa("reenlazar");
        fs::write(c.origenes.0.join("settings.json"), "{}").unwrap();
        let claude = carpeta(&c.base, &personal()).join("claude");
        fs::create_dir_all(&claude).unwrap();
        fs::write(claude.join("settings.json"), "propio").unwrap();
        let mut app = conectada(&c, dos_lados(), Proyectos::default());
        let filas = leer_en(&c, &dos_lados(), &Proyectos::default());
        assert_eq!(
            filas[1].rotos,
            [(Herramienta::Claude, "settings.json".to_owned())]
        );
        en_lados(&mut app, filas);
        let manda = clic_en(&app, "Volver a compartir");
        assert!(
            matches!(
                manda.as_slice(),
                [Message::LadoReenlazar(l, Herramienta::Claude, n)] if *l == personal() && n == "settings.json"
            ),
            "{manda:?}"
        );
        let task = app.update(Message::LadoReenlazar(
            personal(),
            Herramienta::Claude,
            "settings.json".into(),
        ));
        hasta_leer(&mut app, task);
        assert!(es_enlace(&claude.join("settings.json")));
        let respaldos = c
            .home
            .join("estado/agentes/respaldos/lados/personal/claude");
        let guardado: Vec<_> = fs::read_dir(&respaldos).unwrap().flatten().collect();
        assert_eq!(guardado.len(), 1);
        assert_eq!(fs::read_to_string(guardado[0].path()).unwrap(), "propio");
        assert!(app.ajustes.lados.filas[1].rotos.is_empty());
        // Una cuenta no se comparte, ni algo de Codex desde la carpeta de Claude.
        for nombre in [".claude.json", "config.toml"] {
            let task = app.update(Message::LadoReenlazar(
                personal(),
                Herramienta::Claude,
                nombre.into(),
            ));
            assert_eq!(primer_mensaje(task).map(|m| format!("{m:?}")), None);
            assert!(fs::symlink_metadata(claude.join(nombre)).is_err());
        }
    }

    #[test]
    fn choosing_where_new_projects_are_born() {
        let c = casa("nacen");
        // Sin otros lados no hay qué elegir.
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        let filas = leer_en(&c, &Lados::default(), &Proyectos::default());
        en_lados(&mut app, filas);
        assert!(!hay(&textos(&app), "LOS PROYECTOS NUEVOS NACEN EN"));
        // Con «Personal», el selector, con Trabajo elegido.
        let mut app = conectada(&c, dos_lados(), Proyectos::default());
        lados::guardar(&c.home.join("estado"), &dos_lados()).unwrap();
        let filas = leer_en(&c, &dos_lados(), &Proyectos::default());
        en_lados(&mut app, filas);
        let ts = textos(&app);
        assert!(
            hay(&ts, "LOS PROYECTOS NUEVOS NACEN EN"),
            "{:?}",
            de_la_hoja(&app)
        );
        assert!(hay(&ts, "公 Trabajo"));
        assert_eq!(app.ajustes.lados.nacen, None);
        // Va después de los lados: se llega corriendo la lista hasta el fondo.
        let (vista, adentro, _) = rueda(&app, Task::none());
        let corre = Vector::new(0.0, (adentro.height - vista.height).max(0.0));
        let abajo = mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels {
                x: 0.0,
                y: -10_000.0,
            },
        };
        let r = donde(&ts, "私 Personal");
        let manda = eventos(&app, &[(abajo, vista.center()), (BAJA, r.center() - corre)]);
        assert!(
            matches!(manda.as_slice(), [Message::LadoNacen(Some(l))] if *l == personal()),
            "{manda:?}"
        );
        let task = app.update(Message::LadoNacen(Some(personal())));
        assert_eq!(app.lados.nacen, Some(personal()));
        assert_eq!(app.ajustes.lados.nacen, Some(personal()));
        let _ = primer_mensaje(task);
        assert_eq!(lados::leer(&c.home.join("estado")).nacen, Some(personal()));
        // Uno que no está en la lista no se elige.
        let _ = app.update(Message::LadoNacen(Some(LadoId("borrado".into()))));
        assert_eq!(app.lados.nacen, Some(personal()));
        // Volver a Trabajo también se guarda.
        let task = app.update(Message::LadoNacen(None));
        assert_eq!(app.lados.nacen, None);
        assert_eq!(app.ajustes.lados.nacen, None);
        let _ = primer_mensaje(task);
        assert_eq!(lados::leer(&c.home.join("estado")).nacen, None);
        let task = app.update(Message::LadoNacen(Some(personal())));
        let _ = primer_mensaje(task);
        assert_eq!(lados::leer(&c.home.join("estado")).nacen, Some(personal()));
        // Quitar el elegido vuelve a Trabajo.
        let task = app.update(Message::LadoQuitarSi(personal()));
        assert_eq!(app.lados.nacen, None);
        hasta_leer(&mut app, task);
        assert_eq!(lados::leer(&c.home.join("estado")).nacen, None);
        assert_eq!(app.ajustes.lados.nacen, None);
    }

    #[test]
    fn the_side_selector_lays_out_by_count() {
        // Con dos lados, los botones van lado a lado; con tres o más, en lista.
        let c = casa("nacen-forma");
        let mut app = conectada(&c, dos_lados(), Proyectos::default());
        en_lados(&mut app, leer_en(&c, &dos_lados(), &Proyectos::default()));
        let ts = textos(&app);
        let (trabajo, personal) = (donde(&ts, "公 Trabajo"), donde(&ts, "私 Personal"));
        assert_eq!(trabajo.center_y(), personal.center_y());
        assert!(trabajo.x < personal.x);
        let mut tres = dos_lados();
        tres.otros.push(Lado {
            id: LadoId("casa".into()),
            nombre: "Casa".into(),
            kanji: '家',
        });
        let mut app = conectada(&c, tres.clone(), Proyectos::default());
        en_lados(&mut app, leer_en(&c, &tres, &Proyectos::default()));
        let ts = textos(&app);
        let rs = ["公 Trabajo", "私 Personal", "家 Casa"].map(|t| donde(&ts, t));
        assert!(rs.iter().all(|r| r.x == rs[0].x), "{rs:?}");
        assert!(rs[0].y < rs[1].y && rs[1].y < rs[2].y, "{rs:?}");
    }

    #[test]
    fn renaming_the_default_side() {
        let c = casa("renombrar");
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        let filas = leer_en(&c, &Lados::default(), &Proyectos::default());
        en_lados(&mut app, filas);
        let task = app.update(Message::LadoOmision("Oficina".into()));
        assert_eq!(app.lados.omision.nombre, "Oficina");
        assert_eq!(app.ajustes.lados.filas[0].nombre, "Oficina");
        let _ = primer_mensaje(task);
        assert_eq!(
            lados::leer(&c.home.join("estado")).omision.nombre,
            "Oficina"
        );
    }

    #[test]
    fn an_older_read_never_overwrites_a_newer_one() {
        let c = casa("lecturas");
        let mut app = conectada(&c, dos_lados(), Proyectos::default());
        let _ = abierta(&mut app);
        let primera = app.update(Message::AjustesElegir(lugar(ID)));
        let segunda = app.update(Message::LadosReleer);
        let nueva = primer_mensaje(segunda).expect("la segunda");
        let vieja = primer_mensaje(primera).expect("la primera");
        let _ = app.update(nueva);
        assert_eq!(app.ajustes.lados.filas.len(), 2);
        let pedido = app.ajustes.lados.pedido;
        let _ = app.update(Message::LadosLeidos(pedido - 1, Vec::new()));
        assert_eq!(app.ajustes.lados.filas.len(), 2);
        let _ = app.update(vieja);
        assert_eq!(app.ajustes.lados.filas.len(), 2);
    }

    #[test]
    fn projects_on_a_missing_side_are_told() {
        let c = casa("huerfanos");
        let mut proyectos = Proyectos::default();
        for (nombre, lado) in [
            ("a", Some(personal())),
            ("b", None),
            ("c", Some(LadoId("quitado".into()))),
            ("d", Some(LadoId("otro-quitado".into()))),
        ] {
            proyectos.cambiar(&repo(nombre), None, None, None, None, lado);
        }
        let filas = leer_en(&c, &dos_lados(), &proyectos);
        // Abren en el de por omisión, y ahí se cuentan y se dice.
        assert_eq!((filas[0].proyectos, filas[0].huerfanos), (3, 2));
        assert_eq!(filas[1].huerfanos, 0);
        let mut app = app();
        en_lados(&mut app, filas.clone());
        assert!(
            hay(
                &textos(&app),
                "2 proyectos apuntan a un lado que ya no está"
            ),
            "{:?}",
            de_la_hoja(&app)
        );
        app.lang = "en";
        en_lados(&mut app, filas.clone());
        assert!(
            hay(&textos(&app), "2 projects point to a side that's gone"),
            "{:?}",
            de_la_hoja(&app)
        );
        // Con uno, en singular; sin ninguno, nada.
        let mut uno = filas.clone();
        uno[0].huerfanos = 1;
        app.lang = "es";
        en_lados(&mut app, uno);
        assert!(hay(
            &textos(&app),
            "1 proyecto apunta a un lado que ya no está"
        ));
        app.lang = "en";
        let mut uno = filas.clone();
        uno[0].huerfanos = 1;
        en_lados(&mut app, uno);
        assert!(hay(&textos(&app), "1 project points to a side that's gone"));
        let mut ninguno = filas;
        ninguno[0].huerfanos = 0;
        app.lang = "es";
        en_lados(&mut app, ninguno);
        assert!(!de_la_hoja(&app).iter().any(|t| t.contains("ya no está")));
    }

    #[test]
    fn removing_a_side_is_a_danger_button() {
        let fila = Fila {
            id: Some(personal()),
            nombre: "Personal".into(),
            kanji: '私',
            carpeta: "~/.local/share/tsuba/lados/personal".into(),
            proyectos: 1,
            claude: Some("Ana".into()),
            codex: None,
            rotos: Vec::new(),
            huerfanos: 0,
        };
        let mut app = app();
        en_lados(&mut app, vec![fila]);
        // El borde izquierdo de un botón, a media altura: 13 px antes de su texto.
        let borde = |app: &App, t: &str| {
            let r = donde(&textos(app), t);
            px(
                &render(vista_de(app), TAMANO),
                TAMANO.width,
                r.x - 13.0,
                r.center_y(),
            )
        };
        let oxido = look::sobre(look::oxido(), 0.55, look::alzado());
        let quitar = borde(&app, "Quitar lado");
        assert!(is(quitar, oxido), "{quitar:?}");
        // Y el «Quitar» de la pregunta también, junto a «Cancelar».
        app.ajustes.lados.quitar = Some(personal());
        let si = borde(&app, "Quitar");
        assert!(is(si, oxido), "{si:?}");
    }

    #[test]
    fn the_removal_question_is_singular_with_one_project() {
        let fila = |proyectos| Fila {
            id: Some(personal()),
            nombre: "Personal".into(),
            kanji: '私',
            carpeta: "~/.local/share/tsuba/lados/personal".into(),
            proyectos,
            claude: None,
            codex: None,
            rotos: Vec::new(),
            huerfanos: 0,
        };
        let mut app = app();
        for (lang, n, dice) in [
            (
                "es",
                1,
                "¿Quitar Personal? 1 proyecto pasa a Trabajo. Su carpeta se queda.",
            ),
            (
                "es",
                2,
                "¿Quitar Personal? 2 proyectos pasan a Trabajo. Su carpeta se queda.",
            ),
            (
                "en",
                1,
                "Remove Personal? 1 project moves to Work. Its folder stays.",
            ),
            (
                "en",
                2,
                "Remove Personal? 2 projects move to Work. Its folder stays.",
            ),
        ] {
            app.lang = lang;
            en_lados(&mut app, vec![fila(n)]);
            app.ajustes.lados.quitar = Some(personal());
            assert!(hay(&textos(&app), dice), "{:?}", de_la_hoja(&app));
        }
    }

    #[test]
    fn a_read_in_flight_keeps_what_was_typed() {
        let c = casa("lectura-y-nombre");
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        let _ = abierta(&mut app);
        // La lectura salió con el nombre de antes; mientras vuelve, se escribe otro.
        let lectura = app.update(Message::AjustesElegir(lugar(ID)));
        let leido = primer_mensaje(lectura).expect("lo leído");
        let _ = app.update(Message::LadoOmision("Oficina".into()));
        let _ = app.update(leido);
        assert_eq!(app.ajustes.lados.filas[0].nombre, "Oficina");
        app.ajustes.cambio = None;
        assert_eq!(campos(&app), ["Oficina"]);
        // A media palabra: el espacio que se acaba de escribir no se pierde, aunque se guarde sin él.
        let _ = app.update(Message::LadoOmision("Mi ".into()));
        let lectura = app.update(Message::LadosReleer);
        let leido = primer_mensaje(lectura).expect("lo leído");
        let _ = app.update(leido);
        assert_eq!(app.ajustes.lados.filas[0].nombre, "Mi ");
    }

    #[test]
    fn the_default_sides_name_is_trimmed_when_saved() {
        let c = casa("recorte");
        let mut app = conectada(&c, Lados::default(), Proyectos::default());
        let filas = leer_en(&c, &Lados::default(), &Proyectos::default());
        en_lados(&mut app, filas);
        let task = app.update(Message::LadoOmision("  Oficina ".into()));
        assert_eq!(app.lados.omision.nombre, "Oficina");
        let _ = primer_mensaje(task);
        let estado = c.home.join("estado");
        assert_eq!(lados::leer(&estado).omision.nombre, "Oficina");
        // Solo espacios es como vacío: se llama como dice el catálogo.
        let task = app.update(Message::LadoOmision("   ".into()));
        assert_eq!(app.lados.omision.nombre, "");
        let _ = primer_mensaje(task);
        assert_eq!(lados::leer(&estado).omision.nombre, "");
        assert_eq!(app.ajustes.lados.nombre_omision("es"), "Trabajo");
    }

    #[test]
    fn the_editor_is_trimmed() {
        assert_eq!(editor(Some("vi\n".into())), "vi");
        assert_eq!(editor(Some("  code -w ".into())), "code -w");
        assert_eq!(editor(Some(" \n".into())), "nvim");
        assert_eq!(editor(None), "nvim");
    }

    #[test]
    fn the_hoplite_stays_whole() {
        // El grabado no llega al borde derecho de la ventana: ahí se cortaba la figura.
        let c = casa("hoplita-entero");
        let mut app = app();
        en_lados(&mut app, leer_en(&c, &dos_lados(), &Proyectos::default()));
        for tamano in [TAMANO, CHICA] {
            app.ajustes.tamano = tamano;
            let pixels = render(vista_de(&app), tamano);
            // Debajo de la palabra fantasma y sobre el borde de abajo.
            for x in tamano.width as u32 - 20..tamano.width as u32 - 1 {
                for y in 160..tamano.height as u32 - 1 {
                    let p = px(&pixels, tamano.width, x as f32, y as f32);
                    assert!(is(p, look::ALZADO), "{tamano:?} ({x}, {y}): {p:?}");
                }
            }
        }
    }

    /// `TSUBA_TEMA=aztlan TSUBA_LADOS_PNG=lados.png cargo test -p tsuba paints_the_sides -- --ignored`: la sección con
    /// dos lados, Trabajo con cuenta y Personal sin ella, y ese tema.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_sides() {
        let _hueso = crate::look::tests::Hueso;
        let out = std::env::var("TSUBA_LADOS_PNG").expect("falta TSUBA_LADOS_PNG");
        let c = casa("pinta");
        claude_json(&c.home, "Javier", "claude_team");
        let filas = leer_en(&c, &dos_lados(), &Proyectos::default());
        let mut app = app();
        en_lados(&mut app, filas);
        if let Ok(nombre) = std::env::var("TSUBA_TEMA") {
            let todos = crate::tema::tests::los_14();
            let (_, tema) = todos.iter().find(|t| t.0 == nombre).expect("hay tal tema");
            app.cambiar_tema(*tema);
        }
        let tamano = TAMANO;
        ::image::save_buffer(
            out,
            &render(vista_de(&app), tamano),
            tamano.width as u32,
            tamano.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
