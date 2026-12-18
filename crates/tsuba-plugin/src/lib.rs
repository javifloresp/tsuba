//! El protocolo de plugins de Tsuba: un plugin es un proceso aparte que habla con la app por líneas JSON en
//! stdin y stdout. Cada línea es un mensaje con su tipo en `"t"`. Lo explica `docs/plugins.md`.
//!
//! Los nombres en JSON van en `snake_case`: los tipos de mensaje (`"t"`), `RunState`, `BlockedKind`, `Anchor`,
//! `Tone`, `Slot`, `Load`, `Block`, `Clase`, `AgentKind` y `Way`.

pub mod agente;
pub mod pagina;
pub mod paneles;
pub mod socket;

use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// La versión del protocolo. Va en el primer mensaje de cada lado (`Hello`); si no coincide, la app apaga el plugin.
pub const VERSION: u32 = 1;

/// Una línea de más de 1 MiB (sin contar el fin de línea) se descarta.
pub const MAX_LINE: usize = 1 << 20;

/// De un `Block::Md`, la app dibuja hasta 64 KiB; lo demás lo corta.
pub const MAX_MD: usize = 64 * 1024;

/// El panel, como lo ve el plugin: el `TSUBA_PANE` de su entorno. Texto opaco que no se repite.
pub type PaneRef = String;
/// El id de una capa, que elige el plugin. `"footer"` está reservado: es el del pie (ver `ToPlugin::Clicked`).
pub type LayerId = String;
/// El id de un botón, que elige el plugin y vuelve en `ToPlugin::Clicked`.
pub type ButtonId = String;

/// La capa de los avisos, que dibuja la app: el clic en un botón de un aviso vuelve como `ToPlugin::Clicked` con este
/// `layer`.
pub const AVISOS: &str = "avisos";

/// `[avisos] esperar` de fábrica, en segundos: lo que un permiso o una pregunta esperan en su aviso antes de soltarse a
/// la terminal (`Aviso::vence`). Lo usa la app, que se lo pasa a cada panel en `ESPERAR_ENV`, y el hook de
/// `tsuba-agentes` no espera mucho más.
pub const ESPERAR: f32 = 60.0;
/// Los `[avisos] esperar` aceptados; fuera de aquí vale `ESPERAR`. Menos de 10 s no da para leer el aviso.
pub const ESPERAR_RANGO: std::ops::RangeInclusive<f32> = 10.0..=300.0;
/// La variable con el `[avisos] esperar` que usa la app, en el entorno de cada panel: el hook la prefiere al archivo.
pub const ESPERAR_ENV: &str = "TSUBA_AVISOS_ESPERAR";

// Lo que cada panel sabe de Tsuba (`paneles.rs`). La función `paneles` y el módulo comparten nombre: uno es valor y el
// otro tipo, así que `tsuba_plugin::paneles(bin)` y `tsuba_plugin::paneles::…` se leen igual de bien.
pub use paneles::{
    AGENTES_ENV, BIN_ENV, CLAUDE_MINIMO, PLUGIN_DIRS_ENV, PLUGIN_ENV, ZDOTDIR_ENV, paneles,
    plugin_dirs,
};

/// El estado de un programa en un panel (OSC 7501). En JSON: `"idle"`, `"working"`, `"done"`, `"blocked"`, `"error"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

/// Qué espera un programa en `Blocked` (OSC 7501). En JSON: `"none"`, `"permission"`, `"question"`, `"auth"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockedKind {
    #[default]
    None,
    Permission,
    Question,
    Auth,
}

/// Lo que la app le manda al plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToPlugin {
    /// El primer mensaje. `state_dir` es la carpeta de estado de Tsuba y `lang`, el idioma de la app (`"es"`,
    /// `"en"`). Una app de antes de `lang` no lo manda: es español.
    Hello {
        version: u32,
        state_dir: PathBuf,
        #[serde(default = "spanish")]
        lang: String,
    },
    PaneOpened {
        pane: PaneRef,
        cwd: Option<PathBuf>,
    },
    PaneClosed {
        pane: PaneRef,
    },
    Cwd {
        pane: PaneRef,
        cwd: PathBuf,
    },
    Foreground {
        pane: PaneRef,
        program: Option<String>,
    },
    /// El panel con foco cambió.
    Focus {
        pane: PaneRef,
    },
    /// OSC 7501. `app` es el programa que lo manda, como `"claude-code"`.
    ProgramStatus {
        pane: PaneRef,
        id: String,
        app: String,
        state: RunState,
        kind: BlockedKind,
        progress: Option<u8>,
        title: String,
        message: String,
    },
    ProgramStatusClear {
        pane: PaneRef,
        id: String,
    },
    /// OSC 9 y OSC 777.
    Notify {
        pane: PaneRef,
        title: String,
        body: String,
    },
    /// OSC 133;D.
    CommandEnd {
        pane: PaneRef,
        exit: Option<i32>,
    },
    /// Un atajo de la app: `"agent-panel"` (⌘J), `"usage"` (⌘⇧U), `"github-prs"` (Ctrl+⌘P) o `"github-issues"`
    /// (Ctrl+⌘I).
    Shortcut {
        name: String,
    },
    /// Un clic en un botón. Los del pie llegan con `layer: "footer"`.
    Clicked {
        layer: LayerId,
        button: ButtonId,
    },
    /// La capa dejó de estar abierta sin que el plugin lo pidiera: Esc, un clic fuera u otra capa encima. Nunca
    /// tras un `CloseLayer` o un `Layer` del mismo plugin.
    LayerClosed {
        layer: LayerId,
    },
    /// La app se va a cerrar.
    Bye,
    /// Se abrió el panel del proyecto de `root`. `dirs` son la raíz y sus worktrees vivos. `pinned`: el panel está
    /// fijado; mientras siga así, la app lo vuelve a mandar cada 30 s. Una app de antes de `pinned` no lo manda.
    ProjectOpened {
        root: PathBuf,
        dirs: Vec<PathBuf>,
        #[serde(default)]
        pinned: bool,
    },
    /// La sección `id` de la ventana de ajustes se mostró: el plugin manda su `SettingsSection` fresca.
    SettingsOpened {
        id: String,
    },
    /// Lo que la persona escribió en el campo `field` de la capa, al confirmarlo con Enter. Nunca letra por letra.
    Typed {
        layer: LayerId,
        field: String,
        text: String,
    },
    /// Se abrió el vistazo `id` del plugin, el de una pieza del pie de `pane`. `dirs` son las carpetas del proyecto de
    /// la pestaña, como en `ProjectOpened` (la raíz y los worktrees que la app ya leyó); fuera de un proyecto, la carpeta
    /// de la pestaña, si se sabe, o ninguna.
    Vistazo {
        pane: PaneRef,
        id: String,
        dirs: Vec<PathBuf>,
    },
}

/// El idioma de un `hello` que no trae `lang`: el español, el único de la app de antes.
fn spanish() -> String {
    "es".into()
}

/// Lo que el plugin le manda a la app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromPlugin {
    /// El primer mensaje. `shortcuts` son los atajos que el plugin atiende.
    Hello {
        version: u32,
        name: String,
        shortcuts: Vec<String>,
    },
    /// La ranura de la ficha del panel; `None` la deja vacía.
    Badge {
        pane: PaneRef,
        state: Option<RunState>,
    },
    /// Los campos del pie cuando ese panel tiene el foco. Una lista vacía quita los de este plugin; los de otro plugin
    /// para el mismo panel se quedan, junto a estos.
    Status {
        pane: PaneRef,
        fields: Vec<Field>,
    },
    /// Abre la capa o reemplaza la que tiene ese id.
    Layer {
        id: LayerId,
        anchor: Anchor,
        sheet: Sheet,
    },
    CloseLayer {
        id: LayerId,
    },
    /// Abre la vista previa de un archivo.
    Preview {
        path: PathBuf,
        line: Option<u32>,
    },
    OpenUrl {
        url: String,
    },
    /// Una pestaña nueva en `cwd`, con `text` escrito en su terminal y sin Enter: nada se ejecuta solo.
    OpenTab {
        cwd: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// Una línea para el registro del plugin.
    Log {
        text: String,
    },
    /// Una sección del panel del proyecto de `root`. Otra con el mismo `id` del mismo plugin la reemplaza.
    ProjectSection {
        root: PathBuf,
        id: String,
        slot: Slot,
        title: String,
        /// Su renglón en el resumen.
        #[serde(default)]
        summary: Option<Summary>,
        #[serde(default)]
        rows: Vec<Row>,
        /// Lo que se puede hacer con la sección entera, `(texto, botón)`, en la línea de su título: «Ver todos». Su
        /// clic llega como el de un renglón.
        #[serde(default)]
        action: Option<(String, ButtonId)>,
    },
    /// Cómo se relanza el programa del panel; `None` borra la que había.
    Relaunch {
        pane: PaneRef,
        command: Option<String>,
    },
    /// Pone `text` en el portapapeles.
    Copy {
        text: String,
    },
    /// La sección `id` de la ventana de ajustes (`"github"`, `"claude"`, `"codex"`). Otra con el mismo `id` la
    /// reemplaza. `ghost` es la palabra grande del fondo y `kanji`, el de su encabezado. El `dossier` va en una caja,
    /// como `Sheet::split`.
    SettingsSection {
        id: String,
        ghost: String,
        kanji: char,
        title: String,
        dossier: Box<Dossier>,
    },
    /// Una marca por worktree en el panel del proyecto de `root`: `(carpeta, texto, tono)`, como «PR #321 · CI pasa».
    /// Otra con la misma `root` reemplaza a esta entera.
    WorktreeBadges {
        root: PathBuf,
        badges: Vec<(PathBuf, String, Tone)>,
    },
    /// El plan que corre el agente de un panel, o el de su carpeta; `None` lo quita. En una caja: así no agranda cada
    /// `FromPlugin`.
    PlanCard {
        pane: PaneRef,
        card: Option<Box<PlanCard>>,
    },
    /// El tablero de los planes que dirige el agente de un panel; `None` lo quita.
    TaishoCard {
        pane: PaneRef,
        card: Option<Box<TaishoCard>>,
    },
    /// La lista entera de avisos del plugin; otra la reemplaza. Vacía, ninguno.
    Avisos {
        avisos: Vec<Aviso>,
    },
    /// Lo que abren las piezas del pie de ese panel: otra lista del mismo plugin reemplaza a esta entera, y una vacía
    /// quita las suyas. Los de otro plugin para el mismo panel se quedan.
    Vistazos {
        pane: PaneRef,
        vistazos: Vec<Vistazo>,
    },
}

/// De qué es un aviso. En JSON: `"permiso"`, `"pregunta"`, `"termino"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clase {
    Permiso,
    Pregunta,
    Termino,
}

/// Un aviso flotante: un agente que pide permiso, que pregunta o que terminó.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Aviso {
    /// Estable mientras sea el mismo: `"<pane>:<clase>:<desde>"`, y `":<n>"` al final si espera la respuesta a la
    /// pregunta `n`.
    pub id: String,
    pub pane: PaneRef,
    pub clase: Clase,
    pub titulo: String,
    /// Lo que «Sí» aprueba, entero.
    #[serde(default)]
    pub detalle: Vec<String>,
    /// Las líneas que agrega y las que quita: «+14 −3».
    #[serde(default)]
    pub cambio: Option<(u32, u32)>,
    /// En Terminó: lo último que dijo.
    #[serde(default)]
    pub nota: Option<String>,
    /// `"claude"` o `"codex"`.
    #[serde(default)]
    pub agente: String,
    /// Desde cuándo, en segundos desde la época (UTC).
    pub desde: u64,
    #[serde(default)]
    pub botones: Vec<BotonAviso>,
    /// El botón que suelta la pregunta a la terminal («Ir ›», o que la persona pase a verla).
    #[serde(default)]
    pub soltar: Option<ButtonId>,
    /// El botón que la suelta a la terminal si no se contesta desde el aviso: a los `[avisos] esperar` segundos de
    /// llegar, o con «–».
    #[serde(default)]
    pub vence: Option<ButtonId>,
}

/// Un botón de un aviso.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BotonAviso {
    pub texto: String,
    pub id: ButtonId,
    /// Aprueba lo que dice `detalle`: la app lo quita si el detalle no cabe entero.
    #[serde(default)]
    pub aprueba: bool,
    /// El único con relleno: «Sí», «Aprobar» o la opción recomendada.
    #[serde(default)]
    pub relleno: bool,
}

/// Un plan y en qué va. Las horas van en segundos desde la época (UTC): la app dice cuánto hace con su propio reloj.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanCard {
    /// El mismo en todos los paneles donde sale: esconderlo o cerrarlo es para todos.
    pub id: String,
    /// «7», «6c».
    #[serde(default)]
    pub number: Option<String>,
    pub name: String,
    pub branch: String,
    #[serde(default)]
    pub started: Option<u64>,
    /// Cuándo cambió por última vez.
    pub updated: u64,
    /// Cuántas tareas tiene.
    pub total: u32,
    /// La que corre.
    #[serde(default)]
    pub current: Option<PlanTask>,
    /// Las que ya se hicieron y las que volvieron a arreglarse mientras corre otra, en el orden del plan.
    #[serde(default)]
    pub finished: Vec<PlanDone>,
    /// Las demás, las que faltan, en el orden del plan. Una que corre a la vez que `current` también va aquí.
    #[serde(default)]
    pub pending: Vec<PlanTask>,
    /// El panel de su agente: ahí va el clic en la tarea.
    #[serde(default)]
    pub agent: Option<PaneRef>,
    /// Si su agente trabaja.
    #[serde(default)]
    pub working: bool,
    /// Por qué está parado.
    #[serde(default)]
    pub stuck: Option<Stuck>,
    /// Los agentes que lo trabajan por dentro, como en `TaishoPlan`.
    #[serde(default)]
    pub agents: Vec<PlanAgent>,
    /// Lo que se dicen, como en `TaishoPlan`.
    #[serde(default)]
    pub thread: Vec<ThreadMsg>,
}

/// La tarea que corre de un plan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanTask {
    pub n: u32,
    pub title: String,
    #[serde(default)]
    pub started: Option<u64>,
}

/// Una tarea hecha, o que hay que arreglar (`failed`), y los segundos que tardó, si se sabe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanDone {
    pub title: String,
    #[serde(default)]
    pub secs: Option<u64>,
    #[serde(default)]
    pub failed: bool,
}

/// Por qué está parado un plan. En JSON: `{"t":"waiting",…}`, `{"t":"note",…}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Stuck {
    /// Su agente espera algo de la persona desde `since`.
    Waiting { kind: BlockedKind, since: u64 },
    /// La tarea que corre está detenida, y por qué.
    Note { text: String },
}

/// Quien dirige varios planes (el taisho) y en qué va cada uno. Las horas van como en `PlanCard`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TaishoCard {
    /// El del mando: el mismo aunque cambie quien manda.
    pub id: String,
    pub title: String,
    pub started: u64,
    /// Cuándo tomó el mando quien manda, si lo recibió de otro.
    #[serde(default)]
    pub taken: Option<u64>,
    /// El contexto que ha usado quien manda, de 0 a 1, si se sabe.
    #[serde(default)]
    pub ctx: Option<f32>,
    /// Qué espera quien manda. Los planes que corre él mismo no lo repiten.
    #[serde(default)]
    pub stuck: Option<Stuck>,
    /// En el orden del mando.
    pub plans: Vec<TaishoPlan>,
    /// Solo mientras se ofrece el mando.
    #[serde(default)]
    pub relief: Option<Relief>,
}

/// Un plan en el tablero.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TaishoPlan {
    /// Estable mientras sea el mismo plan: el `id` de su `PlanCard`, si la tiene. Vacío en un plugin de antes.
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// Cuántas tareas están hechas.
    pub done: u32,
    /// Cuántas tiene. 0: de este plan no hay avisos.
    pub total: u32,
    /// La que corre.
    #[serde(default)]
    pub current: Option<PlanTask>,
    /// Qué le hacen a la que corre.
    #[serde(default)]
    pub stage: Option<Stage>,
    /// El nombre de la primera que falta.
    #[serde(default)]
    pub next: Option<String>,
    /// La última que terminó.
    #[serde(default)]
    pub last: Option<PlanDone>,
    /// Cuándo cambió por última vez o, si ya acabó, cuándo terminó.
    pub updated: u64,
    /// El panel de su agente: ahí va el clic.
    #[serde(default)]
    pub agent: Option<PaneRef>,
    /// Por qué está parado.
    #[serde(default)]
    pub stuck: Option<Stuck>,
    /// Los agentes que lo trabajan por dentro: los subagentes del taisho y las sesiones que lo corren.
    #[serde(default)]
    pub agents: Vec<PlanAgent>,
    /// Lo que el taisho les encarga y lo que le contestan, del más viejo al más nuevo.
    #[serde(default)]
    pub thread: Vec<ThreadMsg>,
}

/// Lo que dura sin actividad nueva un agente antes de estar quieto, en segundos. Lo cuenta la app con su reloj; uno que
/// terminó nunca está quieto.
pub const QUIETO: u64 = 300;
/// Lo más que lleva un mensaje del hilo (`ThreadMsg::text`), en bytes: lo que pasa se corta con «…».
pub const MAX_MSG: usize = 4096;

/// Qué es un agente de un plan. En JSON: `"subagent"`, `"session"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// Uno que se lanzó con la herramienta `Agent`: lo lanza el taisho o, en un plan sin mando, la sesión del plan.
    #[default]
    Subagent,
    /// Una sesión de Claude que corre el plan.
    Session,
}

/// Hacia dónde va un mensaje del hilo. En JSON: `"to_agent"`, `"from_agent"`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// Al agente: un encargo o un mensaje (`→ construye`).
    #[default]
    ToAgent,
    /// Del agente: su informe o su respuesta (`← construye`).
    FromAgent,
}

/// Un agente que trabaja un plan por dentro. Las horas van como en `PlanCard`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanAgent {
    /// El `agent_id` del subagente o la sesión.
    pub id: String,
    #[serde(default)]
    pub kind: AgentKind,
    /// Su papel: «construye», «revisa» o «sesión».
    pub role: String,
    /// La tarea del plan que trabaja, si se sabe.
    #[serde(default)]
    pub task: Option<u32>,
    /// Lo que hace ahora, en una línea: «corre cargo test --workspace», «terminó: aprobado».
    #[serde(default)]
    pub doing: String,
    /// Lo que dice si queda quieto con una herramienta abierta: «espera cargo test».
    #[serde(default)]
    pub stalled: String,
    pub started: u64,
    /// Su última actividad.
    pub last: u64,
    /// Cuándo terminó.
    #[serde(default)]
    pub finished: Option<u64>,
    /// Los tokens que lleva, si se saben.
    #[serde(default)]
    pub tokens: Option<u64>,
    /// Solo las sesiones: su panel, a donde va el clic.
    #[serde(default)]
    pub pane: Option<PaneRef>,
    /// Los subagentes: su encargo, hasta 1 KB.
    #[serde(default)]
    pub brief: String,
    /// Su informe, hasta 1 KB.
    #[serde(default)]
    pub report: String,
}

/// Un mensaje del hilo de un plan.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ThreadMsg {
    /// Estable: `"<sesión>:<n>"`.
    pub id: String,
    /// Cuándo, como las horas de `PlanCard`.
    pub at: u64,
    #[serde(default)]
    pub way: Way,
    /// El papel del agente al que va o del que viene.
    pub who: String,
    /// Hasta `MAX_MSG` bytes.
    pub text: String,
}

/// Qué le hacen a la tarea que corre de un plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Building,
    Reviewing,
    Fixing,
}

/// El mando, ofrecido. Que lo tome un agente nuevo siempre se puede, y no viene en la lista.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Relief {
    /// Los agentes abiertos que lo pueden tomar, en el orden en que se ofrecen.
    pub choices: Vec<Choice>,
    /// El nombre del elegido mientras no toma el mando; vacío, un agente nuevo.
    #[serde(default)]
    pub chosen: Option<String>,
}

/// Un agente que puede tomar el mando.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    /// Su sesión.
    pub id: String,
    pub name: String,
    /// El contexto que le queda, de 0 a 1.
    pub free: f32,
    /// Si trabaja, espera algo o dirige otra cosa.
    #[serde(default)]
    pub busy: bool,
}

/// Dónde va una sección en el panel del proyecto. En JSON: `"middle"`, `"bottom"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// Tras Worktrees.
    Middle,
    /// Tras las de en medio, antes de la Mesa.
    Bottom,
}

/// El renglón de una sección en el resumen del proyecto: un texto y su nota a la derecha.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub text: String,
    pub note: String,
    pub tone: Tone,
}

/// Dónde va una capa.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Footer,
    Pane(PaneRef),
    Center,
}

/// Un color de la app, por lo que dice. Uno que no se conoce se lee como `Ink`: la línea no se pierde.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    /// Lo secundario.
    Dim,
    /// El acento: lo que corre ahora.
    Accent,
    /// Lo que falló.
    Rust,
    /// Lo que espera o pide atención.
    Amber,
    /// Lo que salió bien.
    Green,
    /// El texto. Va al final porque `serde(other)` solo se puede poner en la última variante.
    #[serde(other)]
    Ink,
}

/// Un campo del pie. `ratio` va de 0 a 1. Los que tienen valor por omisión se pueden omitir: un plugin de antes se lee
/// igual.
///
/// `keep` dice cuánto se queda un campo cuando falta lugar: se va antes el menor. Sin él, 0: el primero en irse. La
/// carpeta, que es de la app, cuenta como 5. `tip` es lo que se ve al pasar el puntero; vacío, nada.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Field {
    Meter {
        label: String,
        ratio: f32,
        text: String,
        /// Si lleva su barrita entre la etiqueta y el texto. Sin él, sí.
        #[serde(default = "si")]
        bar: bool,
        #[serde(default)]
        tip: String,
        #[serde(default)]
        keep: u8,
    },
    Text {
        text: String,
        tone: Tone,
        /// En una pastilla, como el modelo de un agente.
        #[serde(default)]
        pill: bool,
        /// El ícono de antes del texto: el nombre de uno de los que trae la app.
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        keep: u8,
    },
    Ring {
        ratio: f32,
        before: String,
        after: String,
        #[serde(default)]
        tip: String,
        #[serde(default)]
        keep: u8,
    },
    /// Un botón: su clic llega como `Clicked { layer: "footer", button }`.
    Event {
        state: Option<RunState>,
        text: String,
        time: String,
        button: ButtonId,
        /// El agente del que habla: `"claude"`, `"codex"`. Vacío si no es de un agente.
        #[serde(default)]
        agent: String,
        /// Cuándo empezó (la época, UTC, en segundos). Con él, la app dice «2 min» con su propio reloj, sin que el
        /// plugin reenvíe el pie cada minuto.
        #[serde(default)]
        since: Option<u64>,
        /// Qué espera en `Blocked`: solo un permiso lleva fondo.
        #[serde(default)]
        kind: BlockedKind,
    },
}

/// El valor por omisión de `Field::Meter::bar`.
fn si() -> bool {
    true
}

/// Lo que abre una pieza del pie de un plugin, encima de ella. `campos` son índices en los `fields` de su último
/// `Status` para el mismo panel; los que no existen se ignoran.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vistazo {
    pub id: String,
    #[serde(default)]
    pub campos: Vec<u8>,
    pub rotulo: String,
    pub titulo: String,
    #[serde(default)]
    pub sub: String,
    #[serde(default)]
    pub medidor: Option<f32>,
    #[serde(default)]
    pub cifras: Vec<Cifra>,
    #[serde(default)]
    pub renglones: Vec<Renglon>,
    #[serde(default)]
    pub pista: String,
    /// La app pone debajo el plan o el tablero de la pestaña (el de ctx).
    #[serde(default)]
    pub avance: bool,
}

/// Una cifra de un vistazo: su nombre y su valor, como «libre · 106 k».
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cifra {
    pub nombre: String,
    pub valor: String,
}

/// Un renglón de un vistazo, con lo que va a su derecha. Con `button`, tocarlo manda
/// `ToPlugin::Clicked { layer: "vistazo", button }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Renglon {
    pub texto: String,
    #[serde(default)]
    pub der: String,
    #[serde(default)]
    pub button: Option<ButtonId>,
}

/// Una capa descrita. Las listas vacías se pueden omitir.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub label: String,
    pub title: String,
    #[serde(default)]
    pub ticks: Vec<Tick>,
    #[serde(default)]
    pub chips: Vec<Chip>,
    #[serde(default)]
    pub rows: Vec<Row>,
    pub max_h: f32,
    /// La capa partida: con ella, la app la dibuja y deja de lado `ticks`, `chips`, `rows` y `card`. En una caja:
    /// inline haría de cada `FromPlugin` un mensaje de cientos de bytes.
    #[serde(default)]
    pub split: Option<Box<Split>>,
    /// La ficha del agente, a la izquierda de la capa. Una hoja sin ella (la de un plugin de antes) se lee con `None`.
    /// En una caja: así no agranda cada `FromPlugin`.
    #[serde(default)]
    pub card: Option<Box<Card>>,
    /// El registro: con él la app dibuja la hoja alta, con totales y gráficas arriba, y `rows` se desplaza debajo con su
    /// primera fila (`Row::Cells`) fija. En una caja, como `card`.
    #[serde(default)]
    pub ledger: Option<Box<Ledger>>,
}

/// Una capa partida: el encabezado del proyecto con sus pestañas, la lista a la izquierda y el detalle a la derecha.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Split {
    /// El kanji del encabezado.
    pub face: Option<char>,
    pub owner: String,
    pub name: String,
    pub conn: Conn,
    pub tabs: Vec<Tab>,
    pub list: Half,
    pub detail: Half,
    pub art: Art,
}

/// El punto y la frase de cuándo se leyó lo que se ve, como «en vivo · hace 4 s».
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Conn {
    pub text: String,
    pub tone: Tone,
    pub hollow: bool,
    /// La época (UTC, en segundos) de la última lectura. Con ella, la app agrega «· hace N s» con su propio reloj, sin
    /// que el plugin reenvíe la capa cada segundo.
    #[serde(default)]
    pub since: Option<u64>,
}

/// Una pestaña del encabezado, con su número.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    pub id: String,
    pub icon: String,
    pub text: String,
    pub count: u32,
    pub active: bool,
    pub button: ButtonId,
}

/// Una mitad de la capa partida. La lista usa `filters` e `items`; el detalle, `top`, `blocks`, `foot` y `buttons`.
/// `blocks` se desplaza si no cabe y `foot` se queda fijo sobre los botones. Las listas vacías se pueden omitir.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Half {
    pub state: Load,
    #[serde(default)]
    pub filters: Vec<Chip>,
    #[serde(default)]
    pub items: Vec<Item>,
    pub top: Option<Top>,
    #[serde(default)]
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub foot: Vec<Block>,
    #[serde(default)]
    pub buttons: Vec<Button>,
}

/// Si una mitad ya tiene qué mostrar. Con `Loading` la app dibuja el esqueleto; con `Failed`, el error y su botón
/// «Reintentar». En JSON: `"ready"`, `"loading"`, `{"failed":{"retry":"<botón>"}}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Load {
    Ready,
    Loading,
    Failed { retry: ButtonId },
}

/// Un renglón de la lista. `badge` es la marca de la derecha, con su tono.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub number: String,
    pub title: String,
    pub meta: String,
    pub badge: Option<(String, Tone)>,
    pub selected: bool,
    pub button: ButtonId,
}

/// El encabezado del detalle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Top {
    pub meta: Vec<String>,
    pub chips: Vec<String>,
    pub number: String,
    pub title: String,
}

/// Un bloque del detalle.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Block {
    Section {
        title: String,
    },
    /// Texto a los dos lados; `mono` lo pone en la letra de la terminal.
    Row {
        left: String,
        right: String,
        tone: Tone,
        mono: bool,
    },
    /// Un párrafo.
    Say {
        text: String,
    },
    /// Una etiqueta y su valor.
    Data {
        label: String,
        value: String,
    },
    /// Markdown, a todo lo ancho. `repo` (`"dueño/nombre"`) dice de qué repositorio de GitHub es un `#123`; sin él, o
    /// si no tiene esa forma, se queda como texto.
    Md {
        text: String,
        #[serde(default)]
        repo: Option<String>,
    },
}

/// Un botón del detalle o de un dossier. `off` dice por qué está apagado; `menu`, si lo trae, se abre con su clic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Button {
    pub text: String,
    pub icon: String,
    pub button: ButtonId,
    pub primary: bool,
    pub off: Option<String>,
    #[serde(default)]
    pub menu: Vec<MenuItem>,
}

/// Una opción del menú de un botón. `checked` la marca (o deja el lugar sin marca con `Some(false)`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MenuItem {
    pub text: String,
    pub button: ButtonId,
    pub checked: Option<bool>,
    pub danger: bool,
}

/// El arte del fondo de la capa partida. `image` es el nombre de un grabado de la app (`"crisipo"`, `"casco"`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Art {
    pub kanji: Option<char>,
    pub ring: bool,
    pub image: Option<String>,
}

/// Lo que muestra una sección de ajustes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dossier {
    pub label: String,
    pub status: String,
    pub sub: String,
    pub live: Option<(String, Tone)>,
    /// `(etiqueta, valor grande, nota)`.
    pub data: Vec<(String, String, String)>,
    pub buttons: Vec<Button>,
    /// `(etiqueta, valor)`. Uno con el valor vacío es un título.
    pub rows: Vec<(String, String)>,
    /// La fracción que queda, de 0 a 1.
    pub wave: Option<f32>,
    pub barcode: Option<String>,
    pub pulse: Option<String>,
    /// El nombre de un grabado de la app, como en `Art`.
    pub image: Option<String>,
    /// El `pulse` es una línea plana: no late.
    #[serde(default)]
    pub still: bool,
    /// Las líneas de una caja de código, entre los botones y los renglones. La que empieza con `"- "` va tachada y sin
    /// ese principio.
    #[serde(default)]
    pub code: Vec<(String, Tone)>,
    /// La nota a la derecha de los botones; si no cabe, va abajo. Es de una línea: lo que pasa de unas 53 letras se
    /// corta.
    #[serde(default)]
    pub hint: String,
    /// `(lugar del renglón en rows, nota, tono)`: la nota va debajo del renglón y el tono tiñe también su valor. Vacía,
    /// solo lo tiñe. Hay una por renglón, de una línea que se corta como `hint`.
    #[serde(default)]
    pub notes: Vec<(usize, String, Tone)>,
    /// Las cifras de `data` van lado a lado, sin sus líneas al grabado.
    #[serde(default)]
    pub abreast: bool,
}

/// La ficha del agente (boceto `.agente`): dice en grande lo que el pie dice en chico. Cada campo se puede omitir y va
/// vacío (Ruling R15): una ficha incompleta no tira la capa entera.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    /// El kanji del rótulo, que también va grande y tenue al fondo.
    pub kanji: Option<char>,
    /// El rótulo: «言 · Agente».
    pub label: String,
    /// El agente, en grande: «claude».
    pub title: String,
    /// Su proyecto y su modelo: «notas · Opus 5.5».
    pub sub: String,
    /// El dato grande: lo que lleva el turno.
    pub big: Option<Big>,
    /// El nombre de la sección de `rows`: «Contexto».
    pub section: String,
    /// Cada renglón: su nombre, su valor y el tono del valor.
    pub rows: Vec<(String, String, Tone)>,
    /// La hora del primer paso que se ve: el extremo izquierdo de la línea de tiempo.
    pub since: String,
    /// El nombre de un grabado de la app, en minúsculas (`"estoico"`). Uno que no existe no dibuja nada.
    pub art: Option<String>,
}

/// El dato grande de la ficha: «Trabajando», «2 min» y «5 pasos · desde las 17:50». Como la ficha, cada campo se puede
/// omitir.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Big {
    pub label: String,
    pub value: String,
    pub note: String,
}

/// El registro del consumo (boceto «Registro»): totales, columnas por día, proyectos y lados sobre la tabla. Como la
/// ficha, cada campo se puede omitir y va vacío: un registro incompleto no tira la capa.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ledger {
    /// Va antes de `Sheet.label` en la cabeza: «費».
    pub kanji: Option<char>,
    /// El atajo: «⌘⇧U».
    pub hint: String,
    /// «15 nov – 14 dic».
    pub dates: String,
    /// El primero va grande; la app dibuja hasta 4.
    pub totals: Vec<Total>,
    /// «日 · Por día».
    pub axis: String,
    /// «prom. $8.22 al día».
    pub average: String,
    pub columns: Vec<Column>,
    /// «陣 · Por proyecto».
    pub projects_label: String,
    /// Hasta 4, con botón.
    pub projects: Vec<Share>,
    /// Los proyectos que no caben en `projects`, juntos.
    pub rest: Option<Rest>,
    /// «側 · Por lado».
    pub sides_label: String,
    /// La app los dibuja solo si son 2 o más: con uno, la barra no dice nada.
    pub sides: Vec<Share>,
    /// «録 · Sesiones».
    pub rows_label: String,
    /// El proyecto elegido, por su lugar en `projects`.
    pub selected: Option<usize>,
    /// Un grabado de la app, en minúsculas: «taisho». Uno que no existe no dibuja nada.
    pub art: Option<String>,
    /// Cómo va cada columna de la tabla (`rows`), en orden; las que no diga, `Text`.
    pub table: Vec<Fit>,
}

/// Cómo va una columna de la tabla del registro.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Toma el ancho que sobra, y se corta con «…» si no cabe: el título. Si son varias, solo la primera.
    Wide,
    /// Una cifra: a lo que mida, a la derecha.
    Number,
    /// A lo que mida, a la izquierda. Va al final porque `serde(other)` solo se puede poner en la última variante.
    #[default]
    #[serde(other)]
    Text,
}

/// Un total de arriba: «Mes», «$246.70», «+21 %» y «vs. mes previo».
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Total {
    pub label: String,
    pub value: String,
    pub change: String,
    pub note: String,
}

/// Una columna de «Por día» (o por hora, en Hoy).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Column {
    /// Bajo el eje; vacío, nada.
    pub label: String,
    /// Al pasar: «jue 3 dic».
    pub when: String,
    /// Al pasar: «$19.80» o «sin uso».
    pub value: String,
    /// De 0 a 1, contra la más alta: el plugin ya hizo la cuenta.
    pub height: f32,
    /// Fracciones de la columna, una por proyecto de `projects` y al final el resto.
    pub parts: Vec<f32>,
    /// Solo el pico: «pico · jue 3 dic · $19.80».
    pub mark: String,
    /// Aún no llega: una raya de 1 px, sin valor.
    pub future: bool,
}

/// Una parte de una barra contada: un proyecto o un lado, con su dinero y su porcentaje.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Share {
    pub name: String,
    pub value: String,
    pub pct: String,
    /// De 0 a 1: lo que le toca de la barra.
    pub ratio: f32,
    pub button: Option<ButtonId>,
}

/// Lo que no cabe en `projects`: «+2 más», «notas, cartas», su dinero y su porcentaje.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rest {
    pub text: String,
    pub names: String,
    pub value: String,
    pub pct: String,
}

/// Una marca de la línea de tiempo del encabezado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tick {
    pub width: f32,
    pub tone: Tone,
    pub hollow: bool,
    pub button: Option<ButtonId>,
}

/// Un filtro del encabezado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chip {
    pub text: String,
    pub pressed: bool,
    pub button: ButtonId,
}

/// Un renglón de una capa.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Row {
    Turn {
        who: String,
        text: String,
        meta: String,
    },
    Step {
        mark: String,
        tone: Tone,
        what: String,
        file: Option<(String, ButtonId)>,
        note: String,
        when: String,
        button: Option<ButtonId>,
        marked: bool,
    },
    /// Un permiso: «Sí · Siempre · No». `detail` es lo que se aprueba, un renglón por línea: va en la misma fila, entre
    /// la pregunta y los botones, y los botones solo responden si la fila se ve entera y ninguna línea se cortó. Con
    /// `done`, ya se contestó y no lleva botones.
    Ask {
        text: String,
        buttons: Vec<(String, ButtonId)>,
        done: Option<String>,
        #[serde(default)]
        detail: Vec<String>,
    },
    /// Cada línea con su marca: `'+'`, `'-'` o `' '`.
    Diff {
        lines: Vec<(char, String)>,
    },
    /// Una fila de tabla. En el panel del proyecto, si una sección empieza con una, esa es su encabezado y va en lugar
    /// del título.
    Cells {
        cells: Vec<(String, Tone)>,
    },
    Note {
        text: String,
        tone: Tone,
    },
    /// Un número con su etiqueta. Con `button`, el renglón del panel del proyecto responde al clic: le llega al plugin
    /// como `clicked` con `layer` igual al id de la sección (R-39).
    Metric {
        value: String,
        label: String,
        tone: Tone,
        #[serde(default)]
        button: Option<ButtonId>,
    },
    /// Un renglón con su ícono (el nombre de uno de los que trae la app), su texto y, a la derecha, su nota. `tone` es
    /// el de la nota: el texto va siempre en tinta. Con `button`, el renglón entero responde al clic, como un `Metric`.
    Item {
        icon: String,
        text: String,
        note: String,
        tone: Tone,
        #[serde(default)]
        button: Option<ButtonId>,
    },
}

/// Una línea que no se pudo leer.
#[derive(Debug, PartialEq)]
pub enum Bad {
    TooLong,
    Json(String),
}

/// El mensaje como una sola línea JSON terminada en `'\n'`.
///
/// # Panics
///
/// Si `T` no se puede escribir como JSON. No pasa con los mensajes de este crate.
pub fn encode<T: Serialize>(msg: &T) -> String {
    // serde_json escapa los saltos de línea dentro de los textos: el único '\n' crudo es el del final.
    let mut line =
        serde_json::to_string(msg).expect("un mensaje del protocolo siempre se escribe como JSON");
    line.push('\n');
    line
}

/// Lee una línea, con o sin su `"\n"` o `"\r\n"`.
pub fn decode<T: DeserializeOwned>(line: &str) -> Result<T, Bad> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.len() > MAX_LINE {
        return Err(Bad::TooLong);
    }
    serde_json::from_str(line).map_err(|e| Bad::Json(e.to_string()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const DOCS: &str = include_str!("../../../docs/plugins.md");

    fn pane() -> PaneRef {
        "4127-3".into()
    }

    /// Un ejemplo de cada variante. El `match` sin comodín obliga a agregar aquí la variante nueva.
    fn to_plugin() -> Vec<ToPlugin> {
        let all = vec![
            ToPlugin::Hello {
                version: VERSION,
                state_dir: "/Users/ana/.local/state/tsuba".into(),
                lang: "en".into(),
            },
            ToPlugin::PaneOpened {
                pane: pane(),
                cwd: Some("/Users/ana/Sites/tsuba".into()),
            },
            ToPlugin::PaneClosed { pane: pane() },
            ToPlugin::Cwd {
                pane: pane(),
                cwd: "/Users/ana/Sites/tsuba/docs".into(),
            },
            ToPlugin::Foreground {
                pane: pane(),
                program: Some("claude".into()),
            },
            ToPlugin::Focus { pane: pane() },
            ToPlugin::ProgramStatus {
                pane: pane(),
                id: "s1".into(),
                app: "claude-code".into(),
                state: RunState::Blocked,
                kind: BlockedKind::Permission,
                progress: Some(40),
                title: "Bash".into(),
                message: "cargo test".into(),
            },
            ToPlugin::ProgramStatusClear {
                pane: pane(),
                id: "s1".into(),
            },
            ToPlugin::Notify {
                pane: pane(),
                title: "Claude Code".into(),
                body: "Listo".into(),
            },
            ToPlugin::CommandEnd {
                pane: pane(),
                exit: Some(2),
            },
            ToPlugin::Shortcut {
                name: "agent-panel".into(),
            },
            ToPlugin::Clicked {
                layer: "footer".into(),
                button: "ev-1".into(),
            },
            ToPlugin::LayerClosed {
                layer: "agente".into(),
            },
            ToPlugin::ProjectOpened {
                root: "/Users/ana/Sites/tsuba".into(),
                dirs: vec![
                    "/Users/ana/Sites/tsuba".into(),
                    "/Users/ana/Sites/tsuba-panel".into(),
                ],
                pinned: true,
            },
            ToPlugin::SettingsOpened {
                id: "github".into(),
            },
            ToPlugin::Typed {
                layer: "github".into(),
                field: "token".into(),
                text: "ghp_ejemplo".into(),
            },
            ToPlugin::Vistazo {
                pane: pane(),
                id: "ctx".into(),
                dirs: vec!["/Users/ana/Sites/kiosko-api".into()],
            },
            ToPlugin::Bye,
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|m| match m {
                ToPlugin::Hello { .. } => 0,
                ToPlugin::PaneOpened { .. } => 1,
                ToPlugin::PaneClosed { .. } => 2,
                ToPlugin::Cwd { .. } => 3,
                ToPlugin::Foreground { .. } => 4,
                ToPlugin::Focus { .. } => 5,
                ToPlugin::ProgramStatus { .. } => 6,
                ToPlugin::ProgramStatusClear { .. } => 7,
                ToPlugin::Notify { .. } => 8,
                ToPlugin::CommandEnd { .. } => 9,
                ToPlugin::Shortcut { .. } => 10,
                ToPlugin::Clicked { .. } => 11,
                ToPlugin::LayerClosed { .. } => 12,
                ToPlugin::Bye => 13,
                ToPlugin::ProjectOpened { .. } => 14,
                ToPlugin::SettingsOpened { .. } => 15,
                ToPlugin::Typed { .. } => 16,
                ToPlugin::Vistazo { .. } => 17,
            })
            .collect();
        assert_eq!(seen, (0..18).collect(), "falta un ejemplo de ToPlugin");
        all
    }

    fn fields() -> Vec<Field> {
        let all = vec![
            Field::Meter {
                label: "5 h".into(),
                ratio: 0.55,
                text: "55 %".into(),
                bar: false,
                tip: "se reinicia a las 18:40".into(),
                keep: 3,
            },
            Field::Text {
                text: "CI pasa".into(),
                tone: Tone::Green,
                pill: true,
                icon: Some("check-circle".into()),
                keep: 4,
            },
            Field::Ring {
                ratio: 0.3,
                before: "7 d".into(),
                after: "30 %".into(),
                tip: "se reinicia el lunes".into(),
                keep: 2,
            },
            Field::Event {
                state: Some(RunState::Blocked),
                text: "Pide permiso".into(),
                time: "14:02".into(),
                button: "ev-1".into(),
                agent: "claude".into(),
                since: Some(1_765_450_800),
                kind: BlockedKind::Permission,
            },
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|f| match f {
                Field::Meter { .. } => 0,
                Field::Text { .. } => 1,
                Field::Ring { .. } => 2,
                Field::Event { .. } => 3,
            })
            .collect();
        assert_eq!(seen, (0..4).collect(), "falta un ejemplo de Field");
        all
    }

    fn rows() -> Vec<Row> {
        let all = vec![
            Row::Turn {
                who: "TÚ".into(),
                text: "corre las pruebas".into(),
                meta: "14:01".into(),
            },
            Row::Step {
                mark: "✓".into(),
                tone: Tone::Green,
                what: "Editó".into(),
                file: Some(("src/lib.rs".into(), "f-1".into())),
                note: "+12 −3".into(),
                when: "14:01".into(),
                button: Some("p-1".into()),
                marked: true,
            },
            Row::Ask {
                text: "¿Correr cargo test?".into(),
                buttons: vec![
                    ("Sí".into(), "si".into()),
                    ("Siempre".into(), "siempre".into()),
                    ("No".into(), "no".into()),
                ],
                done: None,
                detail: vec!["cargo test".into()],
            },
            Row::Diff {
                lines: vec![
                    ('-', "let a = 1;".into()),
                    ('+', "let a = 2;".into()),
                    (' ', "}".into()),
                ],
            },
            Row::Cells {
                cells: vec![("Opus".into(), Tone::Ink), ("1.2 M".into(), Tone::Dim)],
            },
            Row::Note {
                text: "Sin sesiones".into(),
                tone: Tone::Dim,
            },
            Row::Metric {
                value: "12".into(),
                label: "commits".into(),
                tone: Tone::Ink,
                button: Some("github-prs".into()),
            },
            Row::Item {
                icon: "git-pull-request".into(),
                text: "#2151 El catálogo lleva las portadas".into(),
                note: "CI falla".into(),
                tone: Tone::Rust,
                button: Some("ver:ana/tsuba:f:prs:2151".into()),
            },
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|r| match r {
                Row::Turn { .. } => 0,
                Row::Step { .. } => 1,
                Row::Ask { .. } => 2,
                Row::Diff { .. } => 3,
                Row::Cells { .. } => 4,
                Row::Note { .. } => 5,
                Row::Metric { .. } => 6,
                Row::Item { .. } => 7,
            })
            .collect();
        assert_eq!(seen, (0..8).collect(), "falta un ejemplo de Row");
        all
    }

    fn blocks() -> Vec<Block> {
        let all = vec![
            Block::Section {
                title: "Revisión".into(),
            },
            Block::Row {
                left: "CI".into(),
                right: "pasa".into(),
                tone: Tone::Green,
                mono: false,
            },
            Block::Say {
                text: "Arregla el pie cuando no hay red.".into(),
            },
            Block::Data {
                label: "Rama".into(),
                value: "pie-sin-red".into(),
            },
            Block::Md {
                text: "## Qué cambia\n\n- El pie lo dice (#318).".into(),
                repo: Some("ana/tsuba".into()),
            },
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|b| match b {
                Block::Section { .. } => 0,
                Block::Row { .. } => 1,
                Block::Say { .. } => 2,
                Block::Data { .. } => 3,
                Block::Md { .. } => 4,
            })
            .collect();
        assert_eq!(seen, (0..5).collect(), "falta un ejemplo de Block");
        all
    }

    fn button(text: &str, id: &str) -> Button {
        Button {
            text: text.into(),
            icon: "check".into(),
            button: id.into(),
            primary: false,
            off: None,
            menu: Vec::new(),
        }
    }

    /// Una capa partida completa: dos pestañas, la lista pidiendo y el detalle con los cinco `Block`, también al pie.
    fn split() -> Split {
        Split {
            face: Some('柱'),
            owner: "ana".into(),
            name: "tsuba".into(),
            conn: Conn {
                text: "en vivo".into(),
                tone: Tone::Green,
                hollow: false,
                since: Some(1_765_450_800),
            },
            tabs: vec![
                Tab {
                    id: "prs".into(),
                    icon: "git-pull-request".into(),
                    text: "PR".into(),
                    count: 3,
                    active: true,
                    button: "tab:prs".into(),
                },
                Tab {
                    id: "issues".into(),
                    icon: "record".into(),
                    text: "Issues".into(),
                    count: 12,
                    active: false,
                    button: "tab:issues".into(),
                },
            ],
            list: Half {
                state: Load::Loading,
                filters: vec![Chip {
                    text: "Esperan tu revisión".into(),
                    pressed: true,
                    button: "f:revision".into(),
                }],
                items: vec![Item {
                    number: "#321".into(),
                    title: "El pie sin red".into(),
                    meta: "ana · hace 2 h".into(),
                    badge: Some(("CI pasa".into(), Tone::Green)),
                    selected: true,
                    button: "pr:321".into(),
                }],
                top: None,
                blocks: Vec::new(),
                foot: Vec::new(),
                buttons: Vec::new(),
            },
            detail: Half {
                state: Load::Failed {
                    retry: "retry".into(),
                },
                filters: Vec::new(),
                items: Vec::new(),
                top: Some(Top {
                    meta: vec!["ana".into(), "hace 2 h".into()],
                    chips: vec!["bug".into()],
                    number: "#321".into(),
                    title: "El pie sin red".into(),
                }),
                blocks: blocks(),
                foot: blocks(),
                buttons: vec![
                    button("Aprobar", "approve"),
                    Button {
                        icon: "git-merge".into(),
                        primary: true,
                        off: Some("La CI no pasó".into()),
                        menu: vec![MenuItem {
                            text: "Squash".into(),
                            button: "merge:squash".into(),
                            checked: Some(true),
                            danger: false,
                        }],
                        ..button("Fusionar", "merge")
                    },
                ],
            },
            art: Art {
                kanji: Some('柱'),
                ring: true,
                image: Some("crisipo".into()),
            },
        }
    }

    fn dossier() -> Dossier {
        Dossier {
            label: "GITHUB".into(),
            status: "Vinculado".into(),
            sub: "como ana".into(),
            live: Some(("en vivo".into(), Tone::Green)),
            data: vec![("Límite".into(), "4 812".into(), "de 5 000".into())],
            buttons: vec![Button {
                icon: "sign-out".into(),
                ..button("Desvincular", "unlink")
            }],
            rows: vec![("Permisos".into(), "repo read:org".into())],
            wave: Some(0.4),
            barcode: Some("ABCD-1234".into()),
            pulse: Some("hace 4 s".into()),
            image: Some("casco".into()),
            ..Dossier::default()
        }
    }

    fn from_plugin() -> Vec<FromPlugin> {
        let sheet = Sheet {
            label: "AGENTE".into(),
            title: "tsuba · claude".into(),
            ticks: vec![Tick {
                width: 12.0,
                tone: Tone::Rust,
                hollow: false,
                button: Some("p-1".into()),
            }],
            chips: vec![Chip {
                text: "Todo".into(),
                pressed: true,
                button: "c-todo".into(),
            }],
            rows: rows(),
            max_h: 390.0,
            split: None,
            card: None,
            ledger: None,
        };
        let all = vec![
            FromPlugin::Hello {
                version: VERSION,
                name: "agentes".into(),
                shortcuts: vec!["agent-panel".into(), "usage".into()],
            },
            FromPlugin::Badge {
                pane: pane(),
                state: Some(RunState::Working),
            },
            FromPlugin::Status {
                pane: pane(),
                fields: fields(),
            },
            FromPlugin::Layer {
                id: "agente".into(),
                anchor: Anchor::Footer,
                sheet: sheet.clone(),
            },
            FromPlugin::Layer {
                id: "otra".into(),
                anchor: Anchor::Pane(pane()),
                sheet,
            },
            FromPlugin::CloseLayer {
                id: "agente".into(),
            },
            FromPlugin::Preview {
                path: "/Users/ana/Sites/tsuba/src/lib.rs".into(),
                line: Some(12),
            },
            FromPlugin::OpenUrl {
                url: "https://docs.anthropic.com".into(),
            },
            FromPlugin::OpenTab {
                cwd: Some("/Users/ana/Sites/tsuba".into()),
                text: Some("cargo test".into()),
            },
            FromPlugin::Log {
                text: "leí 3 sesiones".into(),
            },
            FromPlugin::ProjectSection {
                root: "/Users/ana/Sites/tsuba".into(),
                id: "hoy".into(),
                slot: Slot::Bottom,
                title: "Uso".into(),
                summary: Some(Summary {
                    text: "3 sesiones hoy".into(),
                    note: "12 commits".into(),
                    tone: Tone::Green,
                }),
                rows: rows(),
                action: Some(("Ver todos".into(), "ver:todos".into())),
            },
            FromPlugin::Relaunch {
                pane: pane(),
                command: Some("claude --resume s-1".into()),
            },
            FromPlugin::Layer {
                id: "github".into(),
                anchor: Anchor::Center,
                sheet: Sheet {
                    label: "GITHUB".into(),
                    title: "ana/tsuba".into(),
                    max_h: 560.0,
                    split: Some(Box::new(split())),
                    ..Sheet::default()
                },
            },
            FromPlugin::Copy {
                text: "WDJB-MJHT".into(),
            },
            FromPlugin::SettingsSection {
                id: "github".into(),
                ghost: "GITHUB".into(),
                kanji: '柱',
                title: "GitHub".into(),
                dossier: Box::new(dossier()),
            },
            FromPlugin::WorktreeBadges {
                root: "/Users/ana/Sites/tsuba".into(),
                badges: vec![(
                    "/Users/ana/Sites/tsuba-panel".into(),
                    "PR #321 · CI pasa".into(),
                    Tone::Green,
                )],
            },
            FromPlugin::PlanCard {
                pane: pane(),
                card: Some(Box::new(plan())),
            },
            FromPlugin::TaishoCard {
                pane: pane(),
                card: Some(Box::new(taisho())),
            },
            FromPlugin::Avisos { avisos: avisos() },
            FromPlugin::Vistazos {
                pane: pane(),
                vistazos: vec![vistazo()],
            },
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|m| match m {
                FromPlugin::Hello { .. } => 0,
                FromPlugin::Badge { .. } => 1,
                FromPlugin::Status { .. } => 2,
                FromPlugin::Layer { .. } => 3,
                FromPlugin::CloseLayer { .. } => 4,
                FromPlugin::Preview { .. } => 5,
                FromPlugin::OpenUrl { .. } => 6,
                FromPlugin::OpenTab { .. } => 7,
                FromPlugin::Log { .. } => 8,
                FromPlugin::ProjectSection { .. } => 9,
                FromPlugin::Relaunch { .. } => 10,
                FromPlugin::Copy { .. } => 11,
                FromPlugin::SettingsSection { .. } => 12,
                FromPlugin::WorktreeBadges { .. } => 13,
                FromPlugin::PlanCard { .. } => 14,
                FromPlugin::TaishoCard { .. } => 15,
                FromPlugin::Avisos { .. } => 16,
                FromPlugin::Vistazos { .. } => 17,
            })
            .collect();
        assert_eq!(seen, (0..18).collect(), "falta un ejemplo de FromPlugin");
        all
    }

    /// Un vistazo con todo: el del contexto, con su medidor, sus cifras, un renglón con botón y otro sin él.
    fn vistazo() -> Vistazo {
        Vistazo {
            id: "ctx".into(),
            campos: vec![0],
            rotulo: "Contexto".into(),
            titulo: "47 % usado".into(),
            sub: "kiosko-api · claude".into(),
            medidor: Some(0.47),
            cifras: vec![Cifra {
                nombre: "libre".into(),
                valor: "106 k".into(),
            }],
            renglones: vec![
                Renglon {
                    texto: "Abrir el panel del agente".into(),
                    der: "⌘J".into(),
                    button: Some("agent-panel".into()),
                },
                Renglon {
                    texto: "estudio-ana".into(),
                    der: String::new(),
                    button: None,
                },
            ],
            pista: "Una sesión de Claude Code en la terminal.".into(),
            avance: true,
        }
    }

    /// Un aviso de cada clase: el permiso con su detalle y sus botones, la pregunta que se suelta y el que terminó.
    fn avisos() -> Vec<Aviso> {
        let all = vec![
            Aviso {
                id: "4127-3:permiso:1797001380".into(),
                pane: pane(),
                clase: Clase::Permiso,
                titulo: "Editar un archivo".into(),
                detalle: vec!["src/lib.rs".into()],
                cambio: Some((14, 3)),
                nota: None,
                agente: "claude".into(),
                desde: 1_797_001_380,
                botones: vec![
                    BotonAviso {
                        texto: "Sí".into(),
                        id: "aviso:si".into(),
                        aprueba: true,
                        relleno: true,
                    },
                    BotonAviso {
                        texto: "No".into(),
                        id: "aviso:no".into(),
                        aprueba: false,
                        relleno: false,
                    },
                ],
                soltar: Some("aviso:ir".into()),
                vence: Some("aviso:vence".into()),
            },
            Aviso {
                id: "4127-5:pregunta:1797001400".into(),
                pane: "4127-5".into(),
                clase: Clase::Pregunta,
                titulo: "¿Qué base de datos usa el kiosko?".into(),
                detalle: Vec::new(),
                cambio: None,
                nota: None,
                agente: "codex".into(),
                desde: 1_797_001_400,
                botones: vec![BotonAviso {
                    texto: "SQLite".into(),
                    id: "aviso:sqlite".into(),
                    aprueba: false,
                    relleno: true,
                }],
                soltar: Some("aviso:ir-5".into()),
                vence: Some("aviso:ir-5".into()),
            },
            Aviso {
                id: "4127-7:termino:1797001500".into(),
                pane: "4127-7".into(),
                clase: Clase::Termino,
                titulo: "Terminó".into(),
                detalle: Vec::new(),
                cambio: None,
                nota: Some("Las pruebas pasan.".into()),
                agente: "claude".into(),
                desde: 1_797_001_500,
                botones: Vec::new(),
                soltar: None,
                vence: None,
            },
        ];
        let seen: BTreeSet<usize> = all
            .iter()
            .map(|a| match a.clase {
                Clase::Permiso => 0,
                Clase::Pregunta => 1,
                Clase::Termino => 2,
            })
            .collect();
        assert_eq!(seen, (0..3).collect(), "falta un aviso de alguna Clase");
        all
    }

    fn plan() -> PlanCard {
        PlanCard {
            id: "raccoon:2026-12-11-tsuba-7-github/GitHub, nativo".into(),
            number: Some("7".into()),
            name: "GitHub, nativo".into(),
            branch: "plan-7-github".into(),
            started: Some(1_796_994_255),
            updated: 1_797_001_200,
            total: 11,
            current: Some(PlanTask {
                n: 8,
                title: "La ventana de ajustes".into(),
                started: Some(1_797_001_200),
            }),
            finished: vec![PlanDone {
                title: "El protocolo crece".into(),
                secs: Some(624),
                failed: false,
            }],
            pending: vec![PlanTask {
                n: 9,
                title: "El cierre".into(),
                started: None,
            }],
            agent: Some(pane()),
            working: false,
            stuck: Some(Stuck::Waiting {
                kind: BlockedKind::Permission,
                since: 1_797_001_380,
            }),
            ..PlanCard::default()
        }
    }

    #[test]
    fn plan_card_round_trips() {
        let quita = FromPlugin::PlanCard {
            pane: pane(),
            card: None,
        };
        assert_eq!(decode::<FromPlugin>(&encode(&quita)), Ok(quita));
        let mut con_nota = plan();
        con_nota.stuck = Some(Stuck::Note {
            text: "¿quitar el marcador?".into(),
        });
        let m = FromPlugin::PlanCard {
            pane: pane(),
            card: Some(Box::new(con_nota)),
        };
        assert_eq!(decode::<FromPlugin>(&encode(&m)), Ok(m));
        // Lo que no se sabe se puede omitir.
        let corta = r#"{"t":"plan_card","pane":"4127-3","card":{"id":"x","name":"Uno","branch":"","updated":1,"total":2}}"#;
        let Ok(FromPlugin::PlanCard {
            card: Some(card), ..
        }) = decode(corta)
        else {
            panic!("no se lee");
        };
        assert_eq!(
            (card.current, card.stuck, card.working),
            (None, None, false)
        );
        assert!(card.pending.is_empty());
    }

    fn taisho() -> TaishoCard {
        TaishoCard {
            id: "2026-12-12-kiosko".into(),
            title: "Kiosko, la caja".into(),
            started: 1_797_100_000,
            taken: Some(1_797_110_000),
            ctx: Some(0.82),
            stuck: Some(Stuck::Waiting {
                kind: BlockedKind::Permission,
                since: 1_797_112_200,
            }),
            plans: vec![TaishoPlan {
                name: "Corte de caja".into(),
                done: 3,
                total: 8,
                current: Some(PlanTask {
                    n: 4,
                    title: "Contar el efectivo".into(),
                    started: Some(1_797_111_000),
                }),
                stage: Some(Stage::Building),
                next: Some("El cierre del día".into()),
                last: Some(PlanDone {
                    title: "La pantalla".into(),
                    secs: Some(624),
                    failed: false,
                }),
                updated: 1_797_112_000,
                agent: Some(pane()),
                stuck: Some(Stuck::Waiting {
                    kind: BlockedKind::Question,
                    since: 1_797_112_100,
                }),
                ..TaishoPlan::default()
            }],
            relief: Some(Relief {
                choices: vec![Choice {
                    id: "s-2".into(),
                    name: "recibos".into(),
                    free: 0.88,
                    busy: true,
                }],
                chosen: Some("recibos".into()),
            }),
        }
    }

    #[test]
    fn taisho_card_round_trips() {
        for card in [None, Some(Box::new(taisho()))] {
            let pane = pane();
            let m = FromPlugin::TaishoCard { pane, card };
            assert_eq!(decode::<FromPlugin>(&encode(&m)), Ok(m));
        }
        // Lo que no se sabe se puede omitir.
        let corta = r#"{"t":"taisho_card","pane":"4127-3","card":{"id":"x","title":"Uno","started":1,"plans":[{"name":"a","done":0,"total":0,"updated":0}],"relief":{"choices":[{"id":"s","name":"b","free":0.5}]}}}"#;
        let Ok(FromPlugin::TaishoCard {
            card: Some(card), ..
        }) = decode(corta)
        else {
            panic!("no se lee");
        };
        assert_eq!((card.taken, card.ctx, card.stuck), (None, None, None));
        let plan = &card.plans[0];
        assert_eq!(
            (&plan.current, &plan.agent, &plan.stuck),
            (&None, &None, &None)
        );
        let relief = card.relief.unwrap();
        assert_eq!((relief.choices[0].busy, relief.chosen), (false, None));
        let sin_relevo = r#"{"t":"taisho_card","pane":"4127-3","card":{"id":"x","title":"Uno","started":1,"plans":[]}}"#;
        assert!(matches!(
            decode(sin_relevo),
            Ok(FromPlugin::TaishoCard { card: Some(c), .. }) if c.relief.is_none()
        ));
    }

    /// La línea de ejemplo de `taisho_card` de antes de los agentes, sin `id`, `agents` ni `thread`.
    const OLD_TAISHO_LINE: &str = r#"{"t":"taisho_card","pane":"4127-3","card":{"id":"2026-12-12-kiosko","title":"Kiosko, la caja","started":1797100000,"taken":1797110000,"ctx":0.82,"stuck":{"t":"waiting","kind":"permission","since":1797112200},"plans":[{"name":"Corte de caja","done":3,"total":8,"current":{"n":4,"title":"Contar el efectivo","started":1797111000},"stage":"building","next":"El cierre del día","last":{"title":"La pantalla","secs":624,"failed":false},"updated":1797112000,"agent":"4127-5","stuck":{"t":"waiting","kind":"question","since":1797112100}},{"name":"2026-12-12-recibos","done":0,"total":0,"current":null,"stage":null,"next":null,"last":null,"updated":0,"agent":null,"stuck":null}],"relief":{"choices":[{"id":"00000000-0000-4000-8000-000000000002","name":"recibos","free":0.88,"busy":false}],"chosen":null}}}"#;

    #[test]
    fn a_plan_with_agents_round_trips() {
        let msg = FromPlugin::TaishoCard {
            pane: "4127-3".into(),
            card: Some(Box::new(TaishoCard {
                plans: vec![TaishoPlan {
                    id: "tsuba:2026-12-12-corte/Corte de caja".into(),
                    agents: vec![PlanAgent {
                        id: "a1".into(),
                        role: "construye".into(),
                        task: Some(7),
                        doing: "escribe src/caja/corte.rs".into(),
                        started: 10,
                        last: 20,
                        tokens: Some(150_000),
                        ..PlanAgent::default()
                    }],
                    thread: vec![ThreadMsg {
                        id: "s-1:1".into(),
                        at: 12,
                        way: Way::FromAgent,
                        who: "construye".into(),
                        text: "T7 lista".into(),
                    }],
                    ..TaishoPlan::default()
                }],
                ..TaishoCard::default()
            })),
        };
        assert_eq!(decode::<FromPlugin>(&encode(&msg)).unwrap(), msg);
        // La tarjeta de un plan lleva lo mismo.
        let card = PlanCard {
            agents: vec![PlanAgent {
                id: "s-2".into(),
                kind: AgentKind::Session,
                role: "sesión".into(),
                pane: Some("4127-5".into()),
                finished: Some(30),
                ..PlanAgent::default()
            }],
            thread: vec![ThreadMsg::default()],
            ..plan()
        };
        let msg = FromPlugin::PlanCard {
            pane: pane(),
            card: Some(Box::new(card)),
        };
        assert_eq!(decode::<FromPlugin>(&encode(&msg)).unwrap(), msg);
    }

    #[test]
    fn an_old_board_reads_without_agents() {
        // La línea de ejemplo de antes, sin `id`, `agents` ni `thread`.
        let FromPlugin::TaishoCard {
            card: Some(card), ..
        } = decode(OLD_TAISHO_LINE).unwrap()
        else {
            panic!("no se lee: {OLD_TAISHO_LINE}");
        };
        assert_eq!(card.plans.len(), 2);
        assert!(
            card.plans
                .iter()
                .all(|p| p.id.is_empty() && p.agents.is_empty() && p.thread.is_empty())
        );
        // Y una tarjeta de plan de antes, igual.
        let corta = r#"{"t":"plan_card","pane":"4127-3","card":{"id":"x","name":"Uno","branch":"","updated":1,"total":2}}"#;
        let FromPlugin::PlanCard {
            card: Some(card), ..
        } = decode(corta).unwrap()
        else {
            panic!("no se lee: {corta}");
        };
        assert!(card.agents.is_empty() && card.thread.is_empty());
    }

    #[test]
    fn an_agent_with_only_what_it_must_reads() {
        let a: PlanAgent =
            serde_json::from_str(r#"{"id":"a1","role":"revisa","started":1,"last":2}"#).unwrap();
        assert_eq!(
            (a.kind, a.doing.as_str(), a.tokens, a.finished),
            (AgentKind::Subagent, "", None, None)
        );
        let m: ThreadMsg =
            serde_json::from_str(r#"{"id":"s-1:2","at":3,"who":"revisa","text":"hola"}"#).unwrap();
        assert_eq!(m.way, Way::ToAgent);
        assert_eq!(
            serde_json::to_string(&(AgentKind::Session, Way::FromAgent)).unwrap(),
            r#"["session","from_agent"]"#
        );
    }

    #[test]
    fn the_limits_are_the_design_s() {
        assert_eq!((QUIETO, MAX_MSG), (300, 4096));
    }

    /// El valor de `"t"` del mensaje, leído de su JSON.
    fn tag<T: Serialize>(msg: &T) -> String {
        let v: serde_json::Value = serde_json::from_str(&encode(msg)).unwrap();
        v["t"].as_str().unwrap().to_string()
    }

    #[test]
    fn every_message_round_trips() {
        for m in to_plugin() {
            assert_eq!(decode::<ToPlugin>(&encode(&m)), Ok(m));
        }
        for m in from_plugin() {
            assert_eq!(decode::<FromPlugin>(&encode(&m)), Ok(m));
        }
        let anchors = [Anchor::Footer, Anchor::Pane(pane()), Anchor::Center];
        for a in anchors {
            assert_eq!(
                serde_json::from_str::<Anchor>(&serde_json::to_string(&a).unwrap()).unwrap(),
                a
            );
        }
    }

    #[test]
    fn json_names_are_snake_case() {
        assert_eq!(encode(&ToPlugin::Bye), "{\"t\":\"bye\"}\n");
        let m = FromPlugin::Badge {
            pane: "a".into(),
            state: Some(RunState::Working),
        };
        assert_eq!(
            encode(&m),
            "{\"t\":\"badge\",\"pane\":\"a\",\"state\":\"working\"}\n"
        );
        assert_eq!(
            serde_json::to_string(&BlockedKind::Permission).unwrap(),
            "\"permission\""
        );
        assert_eq!(
            serde_json::to_string(&Anchor::Pane("a".into())).unwrap(),
            "{\"pane\":\"a\"}"
        );
        assert_eq!(serde_json::to_string(&Tone::Amber).unwrap(), "\"amber\"");
        assert_eq!(serde_json::to_string(&Slot::Middle).unwrap(), "\"middle\"");
    }

    #[test]
    fn every_tone_has_its_wire_name() {
        // Uno mal escrito no da error: se lee como `Ink`.
        for (tone, name) in [
            (Tone::Ink, "ink"),
            (Tone::Dim, "dim"),
            (Tone::Accent, "accent"),
            (Tone::Rust, "rust"),
            (Tone::Amber, "amber"),
            (Tone::Green, "green"),
        ] {
            let json = format!("\"{name}\"");
            assert_eq!(serde_json::to_string(&tone).unwrap(), json);
            assert_eq!(serde_json::from_str::<Tone>(&json).unwrap(), tone);
        }
    }

    #[test]
    fn an_unknown_tone_reads_as_ink() {
        let line = concat!(
            r#"{"t":"layer","id":"a","anchor":"footer","sheet":{"label":"A","title":"b","max_h":390.0,"#,
            r#""ticks":[{"width":4.0,"tone":"violet","hollow":false,"button":null}],"#,
            r#""rows":[{"t":"note","text":"uno","tone":"violet"},"#,
            r#"{"t":"cells","cells":[["dos","violet"],["tres","green"]]}]}}"#,
        );
        assert_eq!(
            decode::<FromPlugin>(line),
            Ok(FromPlugin::Layer {
                id: "a".into(),
                anchor: Anchor::Footer,
                sheet: Sheet {
                    label: "A".into(),
                    title: "b".into(),
                    ticks: vec![Tick {
                        width: 4.0,
                        tone: Tone::Ink,
                        hollow: false,
                        button: None,
                    }],
                    rows: vec![
                        Row::Note {
                            text: "uno".into(),
                            tone: Tone::Ink,
                        },
                        Row::Cells {
                            cells: vec![("dos".into(), Tone::Ink), ("tres".into(), Tone::Green)],
                        },
                    ],
                    max_h: 390.0,
                    ..Sheet::default()
                },
            })
        );
    }

    #[test]
    fn old_fields_still_read() {
        // Un plugin de antes del plan 12 no manda los campos nuevos: los suyos se leen igual, cada uno con su valor por
        // omisión.
        let line = r#"{"t":"status","pane":"4127-3","fields":[{"t":"meter","label":"5 h","ratio":0.55,"text":"55 %"},{"t":"text","text":"Opus","tone":"dim"},{"t":"ring","ratio":0.3,"before":"contexto","after":"30 %"},{"t":"event","state":"blocked","text":"Pide permiso","time":"14:02","button":"ev-1"}]}"#;
        assert_eq!(
            decode::<FromPlugin>(line),
            Ok(FromPlugin::Status {
                pane: pane(),
                fields: vec![
                    Field::Meter {
                        label: "5 h".into(),
                        ratio: 0.55,
                        text: "55 %".into(),
                        bar: true,
                        tip: String::new(),
                        keep: 0,
                    },
                    Field::Text {
                        text: "Opus".into(),
                        tone: Tone::Dim,
                        pill: false,
                        icon: None,
                        keep: 0,
                    },
                    Field::Ring {
                        ratio: 0.3,
                        before: "contexto".into(),
                        after: "30 %".into(),
                        tip: String::new(),
                        keep: 0,
                    },
                    Field::Event {
                        state: Some(RunState::Blocked),
                        text: "Pide permiso".into(),
                        time: "14:02".into(),
                        button: "ev-1".into(),
                        agent: String::new(),
                        since: None,
                        kind: BlockedKind::None,
                    },
                ],
            })
        );
    }

    #[test]
    fn a_section_may_omit_summary_rows_and_action() {
        let line =
            r#"{"t":"project_section","root":"/r","id":"hoy","slot":"bottom","title":"Hoy"}"#;
        assert_eq!(
            decode::<FromPlugin>(line),
            Ok(FromPlugin::ProjectSection {
                root: "/r".into(),
                id: "hoy".into(),
                slot: Slot::Bottom,
                title: "Hoy".into(),
                summary: None,
                rows: Vec::new(),
                action: None,
            })
        );
    }

    #[test]
    fn a_sheet_may_omit_empty_lists() {
        let line = r#"{"t":"layer","id":"x","anchor":"center","sheet":{"label":"A","title":"B","max_h":200}}"#;
        let sheet = Sheet {
            label: "A".into(),
            title: "B".into(),
            max_h: 200.0,
            ..Sheet::default()
        };
        assert_eq!(
            decode::<FromPlugin>(line),
            Ok(FromPlugin::Layer {
                id: "x".into(),
                anchor: Anchor::Center,
                sheet
            })
        );
    }

    /// La ficha del boceto `.agente`.
    fn card() -> Card {
        Card {
            kanji: Some('言'),
            label: "言 · Agente".into(),
            title: "claude".into(),
            sub: "notas · Opus 5.5".into(),
            big: Some(Big {
                label: "Trabajando".into(),
                value: "2 min".into(),
                note: "5 pasos · desde las 17:50".into(),
            }),
            section: "Contexto".into(),
            rows: vec![
                ("usado".into(), "55 %".into(), Tone::Dim),
                ("7 días".into(), "62 % · $9.90".into(), Tone::Dim),
            ],
            since: "17:50".into(),
            art: Some("estoico".into()),
        }
    }

    #[test]
    fn card_round_trips() {
        let m = FromPlugin::Layer {
            id: "agente".into(),
            anchor: Anchor::Footer,
            sheet: Sheet {
                label: "AGENTE".into(),
                title: "tsuba · claude".into(),
                max_h: 390.0,
                card: Some(Box::new(card())),
                ..Sheet::default()
            },
        };
        assert_eq!(decode::<FromPlugin>(&encode(&m)), Ok(m));
        // Sin `big` ni grabado también.
        let bare = Card {
            kanji: None,
            big: None,
            rows: Vec::new(),
            art: None,
            ..card()
        };
        let json = serde_json::to_string(&bare).unwrap();
        assert_eq!(serde_json::from_str::<Card>(&json).unwrap(), bare);
    }

    #[test]
    fn an_incomplete_card_still_reads() {
        // Ruling R15: una ficha a la que le falta un campo no tira la capa entera; lo que falta va vacío.
        let line = r#"{"t":"layer","id":"agente","anchor":"footer","sheet":{"label":"AGENTE","title":"","max_h":390,"card":{"title":"claude","big":{"value":"2 min"}}}}"#;
        let Ok(FromPlugin::Layer { sheet, .. }) = decode::<FromPlugin>(line) else {
            panic!("no se leyó: {line}");
        };
        let card = sheet.card.expect("con ficha");
        assert_eq!(
            *card,
            Card {
                title: "claude".into(),
                big: Some(Big {
                    value: "2 min".into(),
                    ..Big::default()
                }),
                ..Card::default()
            }
        );
        assert_eq!((card.since.as_str(), card.rows.len()), ("", 0));
    }

    /// El registro del boceto «Registro»: dos proyectos, el resto y dos lados.
    fn ledger() -> Ledger {
        let share = |name: &str, value: &str, pct: &str, ratio: f32| Share {
            name: name.into(),
            value: value.into(),
            pct: pct.into(),
            ratio,
            button: Some(format!("p:{name}")),
        };
        Ledger {
            kanji: Some('費'),
            hint: "⌘⇧U".into(),
            dates: "15 nov – 14 dic".into(),
            totals: vec![Total {
                label: "Mes".into(),
                value: "$246.70".into(),
                change: "+21 %".into(),
                note: "vs. mes previo".into(),
            }],
            axis: "日 · Por día".into(),
            average: "prom. $8.22 al día".into(),
            columns: vec![
                Column {
                    label: "3".into(),
                    when: "jue 3 dic".into(),
                    value: "$19.80".into(),
                    height: 1.0,
                    parts: vec![0.6, 0.3, 0.1],
                    mark: "pico · jue 3 dic · $19.80".into(),
                    future: false,
                },
                Column {
                    when: "vie 4 dic".into(),
                    value: "sin uso".into(),
                    ..Column::default()
                },
                Column {
                    when: "sáb 5 dic".into(),
                    future: true,
                    ..Column::default()
                },
            ],
            projects_label: "陣 · Por proyecto".into(),
            projects: vec![
                share("kandy", "$120.40", "49 %", 0.49),
                share("kiosko-api", "$80.10", "32 %", 0.32),
            ],
            rest: Some(Rest {
                text: "+2 más".into(),
                names: "notas, cartas".into(),
                value: "$46.20".into(),
                pct: "19 %".into(),
            }),
            sides_label: "側 · Por lado".into(),
            sides: vec![
                Share {
                    button: None,
                    ..share("casa", "$150.00", "61 %", 0.61)
                },
                Share {
                    button: None,
                    ..share("trabajo", "$96.70", "39 %", 0.39)
                },
            ],
            rows_label: "録 · Sesiones".into(),
            selected: Some(1),
            art: Some("taisho".into()),
            table: vec![Fit::Text, Fit::Wide, Fit::Number],
        }
    }

    #[test]
    fn ledger_round_trips() {
        let m = FromPlugin::Layer {
            id: "consumo".into(),
            anchor: Anchor::Center,
            sheet: Sheet {
                label: "CONSUMO".into(),
                title: "Mes".into(),
                max_h: 560.0,
                ledger: Some(Box::new(ledger())),
                ..Sheet::default()
            },
        };
        assert_eq!(decode::<FromPlugin>(&encode(&m)), Ok(m));
    }

    #[test]
    fn an_incomplete_ledger_still_reads() {
        // Como la ficha: un registro al que le falta algo no tira la capa; lo que falta va vacío.
        let line = r#"{"t":"layer","id":"consumo","anchor":"center","sheet":{"label":"CONSUMO","title":"","max_h":560,"ledger":{"axis":"日"}}}"#;
        let Ok(FromPlugin::Layer { sheet, .. }) = decode::<FromPlugin>(line) else {
            panic!("no se leyó: {line}");
        };
        assert_eq!(
            *sheet.ledger.expect("con registro"),
            Ledger {
                axis: "日".into(),
                ..Ledger::default()
            }
        );
        // Y un total, una columna, un proyecto o el resto incompletos, también.
        let ledger: Ledger = decode(
            r#"{"totals":[{"value":"$1"}],"columns":[{"height":0.5}],"projects":[{"name":"kandy"}],"rest":{"text":"+2 más"}}"#,
        )
        .expect("se lee");
        assert_eq!(ledger.totals[0].label, "");
        assert_eq!(ledger.columns[0].parts, Vec::<f32>::new());
        assert_eq!(ledger.projects[0].button, None);
        assert_eq!(ledger.rest.expect("con resto").value, "");
        // Una columna de una clase que no se conoce va como texto.
        let ledger: Ledger = decode(r#"{"table":["wide","number","otra"]}"#).expect("se lee");
        assert_eq!(ledger.table, [Fit::Wide, Fit::Number, Fit::Text]);
    }

    #[test]
    fn an_old_sheet_still_reads() {
        // La hoja de un plugin del plan 4, sin `split` ni `card`: se lee igual, sin capa partida ni ficha.
        let line = r#"{"t":"layer","id":"agente","anchor":"footer","sheet":{"label":"AGENTE","title":"tsuba · claude","ticks":[{"width":12.0,"tone":"rust","hollow":false,"button":"p-1"}],"chips":[{"text":"Todo","pressed":true,"button":"c-todo"}],"rows":[{"t":"note","text":"Sin sesiones","tone":"dim"}],"max_h":390.0}}"#;
        let Ok(FromPlugin::Layer { sheet, .. }) = decode::<FromPlugin>(line) else {
            panic!("no se leyó: {line}");
        };
        assert_eq!((&sheet.split, &sheet.card), (&None, &None));
        assert_eq!(sheet.ledger, None);
        assert_eq!(
            (sheet.ticks.len(), sheet.chips.len(), sheet.rows.len()),
            (1, 1, 1)
        );
    }

    #[test]
    fn split_round_trips() {
        let m = FromPlugin::Layer {
            id: "github".into(),
            anchor: Anchor::Center,
            sheet: Sheet {
                label: "GITHUB".into(),
                title: "ana/tsuba".into(),
                max_h: 560.0,
                split: Some(Box::new(split())),
                ..Sheet::default()
            },
        };
        assert_eq!(decode::<FromPlugin>(&encode(&m)), Ok(m));
        for load in [
            Load::Ready,
            Load::Loading,
            Load::Failed {
                retry: "retry".into(),
            },
        ] {
            assert_eq!(
                serde_json::from_str::<Load>(&serde_json::to_string(&load).unwrap()).unwrap(),
                load
            );
        }
    }

    #[test]
    fn hello_without_lang_is_spanish() {
        let line = r#"{"t":"hello","version":1,"state_dir":"/s"}"#;
        assert_eq!(
            decode::<ToPlugin>(line),
            Ok(ToPlugin::Hello {
                version: 1,
                state_dir: "/s".into(),
                lang: "es".into(),
            })
        );
    }

    #[test]
    fn settings_section_round_trips() {
        let m = FromPlugin::SettingsSection {
            id: "github".into(),
            ghost: "GITHUB".into(),
            kanji: '柱',
            title: "GitHub".into(),
            dossier: Box::new(dossier()),
        };
        assert_eq!(decode::<FromPlugin>(&encode(&m)), Ok(m));
    }

    #[test]
    fn a_dossier_may_omit_still() {
        // El de un plugin de antes de `still` late, como siempre.
        let mut v = serde_json::to_value(dossier()).unwrap();
        v.as_object_mut().unwrap().remove("still").unwrap();
        assert_eq!(serde_json::from_value::<Dossier>(v).unwrap(), dossier());
    }

    #[test]
    fn code_round_trips() {
        let d = Dossier {
            code: vec![
                ("\"statusLine\":".into(), Tone::Ink),
                ("- \"~/bin/mi-linea\"".into(), Tone::Dim),
                ("\"tsuba-agentes linea\"".into(), Tone::Green),
            ],
            hint: "deja el settings.json como estaba".into(),
            notes: vec![(0, "Si los dos preguntan…".into(), Tone::Amber)],
            abreast: true,
            ..dossier()
        };
        let mut v = serde_json::to_value(&d).unwrap();
        assert_eq!(serde_json::from_value::<Dossier>(v.clone()).unwrap(), d);
        // El de un plugin de antes de estos campos se lee igual, sin ellos.
        for campo in ["code", "hint", "notes", "abreast"] {
            v.as_object_mut().unwrap().remove(campo).unwrap();
        }
        assert_eq!(serde_json::from_value::<Dossier>(v).unwrap(), dossier());
    }

    #[test]
    fn an_ask_may_omit_its_detail() {
        // Un plugin de antes de `detail` sigue entendiéndose: la versión no cambia.
        let line = r#"{"t":"ask","text":"¿Sí?","buttons":[["Sí","si"]],"done":null}"#;
        assert_eq!(
            serde_json::from_str::<Row>(line).unwrap(),
            Row::Ask {
                text: "¿Sí?".into(),
                buttons: vec![("Sí".into(), "si".into())],
                done: None,
                detail: Vec::new(),
            }
        );
    }

    #[test]
    fn a_metric_may_carry_a_button() {
        // R-39: con botón, de ida y vuelta; sin él (un plugin de antes), se sigue leyendo, sin botón.
        let con = Row::Metric {
            value: "3".into(),
            label: "PR abiertos".into(),
            tone: Tone::Ink,
            button: Some("github-prs".into()),
        };
        let line = serde_json::to_string(&con).unwrap();
        assert!(line.contains(r#""button":"github-prs""#), "{line}");
        assert_eq!(serde_json::from_str::<Row>(&line).unwrap(), con);
        let vieja = r#"{"t":"metric","value":"12","label":"commits","tone":"ink"}"#;
        assert_eq!(
            serde_json::from_str::<Row>(vieja).unwrap(),
            Row::Metric {
                value: "12".into(),
                label: "commits".into(),
                tone: Tone::Ink,
                button: None,
            }
        );
    }

    #[test]
    fn an_item_may_omit_its_button() {
        let line =
            r##"{"t":"item","icon":"record","text":"#12 Un issue","note":"tuyo","tone":"dim"}"##;
        assert_eq!(
            serde_json::from_str::<Row>(line).unwrap(),
            Row::Item {
                icon: "record".into(),
                text: "#12 Un issue".into(),
                note: "tuyo".into(),
                tone: Tone::Dim,
                button: None,
            }
        );
    }

    #[test]
    fn lines_are_one_line() {
        let m = ToPlugin::Notify {
            pane: pane(),
            title: "dos\nlíneas".into(),
            body: "y\r\notra\n".into(),
        };
        let line = encode(&m);
        assert!(line.ends_with('\n'));
        assert_eq!(line.matches('\n').count(), 1, "{line:?}");
        assert!(!line.contains('\r'));
        assert_eq!(decode::<ToPlugin>(&line), Ok(m.clone()));
        let crlf = format!("{}\r\n", line.trim_end());
        assert_eq!(decode::<ToPlugin>(&crlf), Ok(m.clone()));
        assert_eq!(decode::<ToPlugin>(line.trim_end()), Ok(m));
    }

    #[test]
    fn too_long_and_broken_lines_are_refused() {
        let long = "x".repeat(MAX_LINE + 1);
        assert_eq!(decode::<ToPlugin>(&long), Err(Bad::TooLong));
        // Justo en el tope no es demasiado larga: solo es JSON roto.
        assert!(matches!(decode::<ToPlugin>(&long[1..]), Err(Bad::Json(_))));
        assert!(matches!(decode::<ToPlugin>("{"), Err(Bad::Json(_))));
        assert!(matches!(
            decode::<ToPlugin>(r#"{"t":"nuevo"}"#),
            Err(Bad::Json(_))
        ));
        // Dos mensajes en una línea no son un mensaje.
        assert!(matches!(
            decode::<ToPlugin>("{\"t\":\"bye\"}{\"t\":\"bye\"}"),
            Err(Bad::Json(_))
        ));
    }

    #[test]
    fn project_opened_without_pinned_reads() {
        let line = r#"{"t":"project_opened","root":"/r","dirs":["/r"]}"#;
        assert_eq!(
            decode::<ToPlugin>(line),
            Ok(ToPlugin::ProjectOpened {
                root: "/r".into(),
                dirs: vec!["/r".into()],
                pinned: false,
            })
        );
    }

    #[test]
    fn the_docs_show_every_message() {
        // Cada línea de ejemplo de la doc se lee como un mensaje de algún lado.
        let mut to = BTreeSet::new();
        let mut from = BTreeSet::new();
        let mut card = false;
        let mut ledger = false;
        let mut agents = false;
        let mut plan_agents = false;
        for line in DOCS.lines().filter(|l| l.starts_with("{\"t\":")) {
            match (decode::<ToPlugin>(line), decode::<FromPlugin>(line)) {
                (Ok(m), _) => _ = to.insert(tag(&m)),
                (_, Ok(m)) => {
                    card |= matches!(&m, FromPlugin::Layer { sheet, .. } if sheet.card.is_some());
                    ledger |=
                        matches!(&m, FromPlugin::Layer { sheet, .. } if sheet.ledger.is_some());
                    agents |= matches!(&m, FromPlugin::TaishoCard { card: Some(c), .. }
                        if c.plans.iter().any(|p| !p.agents.is_empty() && !p.thread.is_empty()));
                    plan_agents |= matches!(&m, FromPlugin::PlanCard { card: Some(c), .. }
                        if !c.agents.is_empty() && !c.thread.is_empty());
                    from.insert(tag(&m));
                }
                (Err(a), Err(b)) => {
                    panic!("la doc tiene un ejemplo que no se lee: {line}\n{a:?}\n{b:?}")
                }
            }
        }
        for m in to_plugin() {
            assert!(
                to.contains(&tag(&m)),
                "la doc no muestra ToPlugin {:?}",
                tag(&m)
            );
        }
        for m in from_plugin() {
            assert!(
                from.contains(&tag(&m)),
                "la doc no muestra FromPlugin {:?}",
                tag(&m)
            );
        }
        assert!(card, "la doc no muestra una capa con `card`");
        assert!(ledger, "la doc no muestra una capa con `ledger`");
        assert!(
            agents,
            "la doc no muestra un `taisho_card` con agentes e hilo"
        );
        assert!(
            plan_agents,
            "la doc no muestra un `plan_card` con agentes e hilo"
        );
        // Los campos del pie, los renglones y los bloques del detalle van dentro de `status` y `layer`.
        for t in fields()
            .iter()
            .map(tag)
            .chain(rows().iter().map(tag))
            .chain(blocks().iter().map(tag))
        {
            assert!(
                DOCS.contains(&format!("{{\"t\":\"{t}\"")),
                "la doc no muestra {t:?}"
            );
        }
    }

    #[test]
    fn an_aviso_can_omit_what_is_optional() {
        let linea = r#"{"t":"avisos","avisos":[{"id":"4127-7:termino:1797001500","pane":"4127-7","clase":"termino","titulo":"Terminó","desde":1797001500}]}"#;
        let Ok(FromPlugin::Avisos { avisos }) = decode::<FromPlugin>(linea) else {
            panic!("no se lee: {linea}");
        };
        assert_eq!(
            avisos,
            vec![Aviso {
                id: "4127-7:termino:1797001500".into(),
                pane: "4127-7".into(),
                clase: Clase::Termino,
                titulo: "Terminó".into(),
                detalle: Vec::new(),
                cambio: None,
                nota: None,
                agente: String::new(),
                desde: 1_797_001_500,
                botones: Vec::new(),
                soltar: None,
                vence: None,
            }]
        );
        // Una lista vacía es «ninguno», y los clics vuelven por la capa `avisos`.
        assert_eq!(
            encode(&FromPlugin::Avisos { avisos: Vec::new() }),
            "{\"t\":\"avisos\",\"avisos\":[]}\n"
        );
        assert_eq!(AVISOS, "avisos");
    }

    #[test]
    fn vistazos_round_trip() {
        let completo = FromPlugin::Vistazos {
            pane: pane(),
            vistazos: vec![vistazo()],
        };
        assert_eq!(decode::<FromPlugin>(&encode(&completo)), Ok(completo));
        // Lo demás se puede omitir: un vistazo solo con id, rótulo y título se lee con todo vacío.
        let linea = r#"{"t":"vistazos","pane":"4127-3","vistazos":[{"id":"modelo","rotulo":"Modelo","titulo":"Opus 5.5"}]}"#;
        assert_eq!(
            decode::<FromPlugin>(linea),
            Ok(FromPlugin::Vistazos {
                pane: pane(),
                vistazos: vec![Vistazo {
                    id: "modelo".into(),
                    campos: Vec::new(),
                    rotulo: "Modelo".into(),
                    titulo: "Opus 5.5".into(),
                    sub: String::new(),
                    medidor: None,
                    cifras: Vec::new(),
                    renglones: Vec::new(),
                    pista: String::new(),
                    avance: false,
                }],
            })
        );
        let renglon: Renglon = decode(r#"{"texto":"aquí"}"#).expect("se lee");
        assert_eq!((renglon.der.as_str(), renglon.button), ("", None));
        let abre = ToPlugin::Vistazo {
            pane: pane(),
            id: "ctx".into(),
            dirs: vec!["/Users/ana/Sites/kiosko-api".into()],
        };
        assert_eq!(decode::<ToPlugin>(&encode(&abre)), Ok(abre));
    }

    #[test]
    fn a_tab_without_text_goes_as_before() {
        // Lo mismo que mandaba un plugin de antes de `text`, y se sigue leyendo.
        let linea = "{\"t\":\"open_tab\",\"cwd\":\"/Users/ana/Sites/tsuba\"}\n";
        let sin = FromPlugin::OpenTab {
            cwd: Some("/Users/ana/Sites/tsuba".into()),
            text: None,
        };
        assert_eq!(encode(&sin), linea);
        assert_eq!(decode::<FromPlugin>(linea).unwrap(), sin);
    }

    #[test]
    fn an_older_detail_still_reads() {
        // Como lo manda un plugin de antes de `foot`, y un `md` sin `repo`.
        let linea =
            r#"{"state":"ready","top":null,"blocks":[{"t":"md","text":"hola"}],"buttons":[]}"#;
        let detalle: Half = decode(linea).expect("se lee");
        assert_eq!(detalle.foot, []);
        let md = Block::Md {
            text: "hola".into(),
            repo: None,
        };
        assert_eq!(detalle.blocks, [md]);
    }
}
