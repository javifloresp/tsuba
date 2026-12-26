//! La app: pestañas con paneles, el teclado, el ratón, el portapapeles y los avisos.
//!
//! La app no sondea. Cada panel la despierta con su `Waker`, que solo manda un `()` por el canal si no hay ya un
//! despertar en camino; `Wake` baja la bandera y recoge lo que dejaron los hilos. Lo que se le manda a cada hilo
//! (`Activate`, `Deactivate`, `Resize` y el foco) lo decide `sync` comparando lo que se ve con lo que ya se mandó.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use cosmic_text::FamilyOwned;
use iced::futures::channel::mpsc::{self, UnboundedSender};
use iced::futures::{SinkExt, Stream, StreamExt};
use iced::keyboard::key::Physical;
use iced::keyboard::{self, Modifiers};
use iced::{Point, Size, Subscription, Task, Theme, event, mouse, time, window};
use tsuba_plugin::{
    Anchor, ButtonId, FromPlugin, LayerId, PaneRef, PlanCard, Row, RunState, Sheet, Summary,
    TaishoCard, Tone,
};
use tsuba_sesion::{OtraVersion, Spawn};
use tsuba_term::{
    Cmd, CommandSpec, Event, GridSize, MouseButton, MouseInput, Pane, PaneConfig, Waker,
};

use crate::acomodo::{self, Saver};
use crate::ajustes::lados::Fila;
use crate::ajustes::{Ajustes, Carta, Secreto};
use crate::avisos::Pila;
use crate::backend::{Backend, Connected, Terminals};
use crate::bindings::{Action, Bindings, Os};
use crate::brillo::{CUADRO, Ritmo};
use crate::cajon::Cajon;
use crate::capa_partida::Partida;
use crate::caras::{Tramada, Tramador};
use crate::chrome::Chrome;
use crate::config::{self, Escritor};
use crate::dividers::snap;
use crate::entorno::Entorno;
use crate::font::{FONTS, resolve_family, ui_advance};
use crate::frame::Series;
use crate::git::{Branch, branch_of};
use crate::grabados::Grabado;
use crate::grid::PaneId;
use crate::header::Leaving;
use crate::input::{ctrl_v, por_ventana, shortcut};
use crate::lados::{self, Herramienta, Lado, LadoId, Lados};
use crate::layers::{Layer, Layers, PreviewId};
use crate::layout::{Dir, Divider, Rect, halves_fit};
use crate::look;
#[cfg(target_os = "macos")]
use crate::menu::DelMenu;
use crate::metrics::Metrics;
use crate::motion::{Marco, Slide};
use crate::nombre_y_cara::{Campo, Edicion, PestanaCara};
use crate::notice::{CONFIRM_WINDOW, Notice, PAUSA_COPIA, Pending, vista_de_copia, vista_de_quien};
use crate::palette::Palette;
use crate::panel_proyecto::PanelProyecto;
use crate::plan_vista::Vista;
use crate::plugins::{Campos, Plugins, for_plugins, pane_ref, web_url};
use crate::preview::{Previews, Shown};
use crate::prompt;
use crate::proyecto::{ProyectoId, Ubicacion};
use crate::proyectos::{Cara, Guardador, Proyectos};
use crate::salir::{AlVolver, Aviso, Vivas};
use crate::screen::Screen;
use crate::status::clock;
use crate::tab_life::Arrastre;
use crate::tabs::{Tab, Title};
use crate::tema::{Tema, opacidad_efectiva};
use crate::temas;
use crate::vistazo::{Ir, Mira};

/// Medio periodo del parpadeo del cursor.
const BLINK: Duration = Duration::from_millis(600);
/// Cuánto se ve un aviso de la configuración.
pub(crate) const CONFIG_NOTICE: Duration = Duration::from_secs(10);
/// Cada cuánto se revisa si un aviso venció, mientras haya uno.
const EXPIRE_EVERY: Duration = Duration::from_millis(250);
/// Cada cuánto se le pregunta al sistema por la carpeta y el primer plano del panel con foco, si su shell no manda
/// OSC 7.
const REFRESH_EVERY: Duration = Duration::from_secs(1);
/// Cada cuánto se pone al día el reloj del pie: la hora que se ve puede ir hasta este tanto atrasada.
const CLOCK_EVERY: Duration = Duration::from_secs(30);
/// Columnas y filas con que nace un panel si todavía no se sabe el tamaño de la ventana.
const FALLBACK_GRID: (u16, u16) = (80, 24);
/// La carpeta de estado de Tsuba, en el entorno de cada panel: `tsuba-agentes linea` y `pide` la prefieren a calcularla.
const STATE_ENV: &str = "TSUBA_STATE_DIR";

#[derive(Clone, Debug)]
pub enum Message {
    /// La subscription de despertares está lista: por aquí despiertan los paneles.
    WakerReady(UnboundedSender<()>),
    /// Volvió el intento de conectarse a `tsuba-sesion`, hecho fuera del hilo de la interfaz (`App::connect`).
    Connected(Connected),
    /// El vigía del primer plano (plugins.rs) vio cambiar el programa en primer plano de ese panel.
    ForegroundMoved(PaneId),
    Wake,
    Key(keyboard::Event),
    /// Un atajo que se quedó un campo de texto (`input::runtime_event`): corre como cualquier tecla, pero nunca llega
    /// al PTY.
    FieldKey(keyboard::Event),
    Window(window::Event),
    /// Un evento de la ventana `id` (`input::por_ventana`): el teclado, el ratón, sus eventos y el pedido de cerrarla. Los
    /// de la principal corren como siempre; los de la de ajustes, en `App::en_ajustes`; los de una que ya no está se
    /// descartan.
    Ventana(window::Id, Box<Message>),
    /// Se cerró la ventana `id`.
    VentanaCerrada(window::Id),
    /// Si la ventana principal se ve: en la Mac lo avisa AppKit (`input::si_se_ve`); en Linux, la respuesta de
    /// `window::is_minimized` al perder el foco.
    SeVe(bool),
    /// La ventana de la pila de avisos ya flota, con el puntero en esa pantalla; `None` si no se pudo
    /// (`avisos/ventana.rs`).
    AvisosLista(window::Id, Option<Rect>),
    /// La ventana de la pila `id` ya se puso al frente: el candado de los clics cuenta desde aquí (`avisos/ventana.rs`).
    AvisosVista(window::Id),
    /// Un botón, «Ir ›», «–», «×» o «+N» de la pila de avisos (`avisos/vista.rs`).
    EnAviso(crate::avisos::vista::Toque),
    /// Lo que pasó con los avisos en el escritorio (`avisos/escritorio.rs`).
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "solo Linux los saca al escritorio")
    )]
    Escritorio(crate::avisos::escritorio::Suceso),
    /// Un clic en la campana del riel: vuelve a mostrar los avisos que esperan (`Pila::mostrar_los_que_esperan`).
    AbrirAvisos,
    /// Lo que pide Kandy, la app de la barra de menús (`avisos/kandy.rs`).
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "en Linux no hay Kandy")
    )]
    Kandy(crate::avisos::kandy::Pide),
    /// Cmd+, o la celda de ajustes del riel: abre la ventana de ajustes o le da el foco (`ajustes.rs`).
    AbrirAjustes,
    /// Un clic en una sección de la columna de ajustes, por su lugar en `ajustes::SECCIONES`.
    AjustesElegir(usize),
    /// En Linux, lo que mide el monitor de la principal, que se preguntó antes de abrir la de ajustes: se abre con eso.
    AjustesPantalla(Option<Size>),
    /// Lo que mide el monitor de la ventana de ajustes `id`, recién abierta, en Linux (`ajustes::MARGEN_LINUX`).
    AjustesMonitor(window::Id, Option<Size>),
    /// Un clic en un botón del dossier de la sección que se ve: va a su plugin.
    AjustesClic(ButtonId),
    /// Lo escrito en el campo del token. Es un secreto: no va a ningún registro.
    AjustesToken(Secreto),
    /// Lo pegado en el campo del token: no pasa por el filtro de ⌘ (`App::typed`).
    AjustesTokenPegado(Secreto),
    /// Enter en el campo del token: va al plugin de la sección como `Typed`.
    AjustesTokenListo,
    /// Lo escrito en el filtro de los atajos (`ajustes::atajos`).
    AjustesFiltro(String),
    /// Lo pegado en ese filtro: no pasa por `App::typed`.
    AjustesFiltroPegado(String),
    /// Volvió la lista de temas, leída fuera del hilo de la interfaz (`ajustes::temas`).
    TemasLeidos(Vec<Carta>),
    /// Toca mirar si cambió el archivo del tema puesto (`ajustes::temas::REVISAR_ARCHIVO`).
    RevisarTema,
    /// La firma de ese archivo, con el nombre del tema que era el puesto al mirarlo.
    FirmaDelTema(String, crate::ajustes::temas::Firma),
    /// Un clic en un tema de la galería: se pone, va a las terminales y se guarda.
    ElegirTema(String),
    /// La raya de la opacidad se movió: la placa la sigue, y se guarda al soltarla.
    Opacidad(f32),
    /// La raya del desenfoque se movió: lo de atrás la sigue, y se guarda al soltarla.
    Desenfoque(f32),
    /// Se soltó la raya de la opacidad o la del desenfoque.
    RayaLista,
    /// Pasó `ajustes::temas::ESPERA` desde el cambio de tema con este número, con la flecha apretada.
    TemaQuieto(u64),
    /// Un clic en una familia de Ajustes → Fuente o, sin `family`, en «−» o «+»: la rejilla pasa a esa fuente y se
    /// guarda lo que se eligió.
    Fuente {
        family: Option<String>,
        size: f32,
    },
    /// Pasó `ajustes::temas::ESPERA` desde el cambio de fuente con este número.
    FuenteQuieta(u64),
    /// Volvieron los lados de Ajustes → Lados, leídos fuera del hilo de la interfaz (`ajustes::lados::leer`), con el
    /// número de su pedido: una lectura de un pedido anterior se descarta.
    LadosLeidos(u64, Vec<Fila>),
    /// «Volver a leer» de Ajustes → Lados.
    LadosReleer,
    /// Terminó lo que se escribió para Ajustes → Lados, fuera del hilo de la interfaz: el error, si hubo, y si hay que
    /// volver a leer la sección.
    LadosEscritos(Option<String>, bool),
    /// «+ Nuevo lado»: abre en la sección el campo del nombre y los kanji.
    LadoNuevo,
    /// Lo escrito en el nombre del lado nuevo.
    LadoNombre(String),
    /// Lo pegado ahí: no pasa por el filtro de ⌘ (`App::typed`).
    LadoNombrePegado(String),
    /// Un clic en uno de los kanji del lado nuevo.
    LadoKanji(char),
    /// «Crear»: el lado con este nombre y este kanji.
    LadoCrear(String, char),
    /// El lado que se creó, con su id y sus carpetas ya preparadas fuera del hilo de la interfaz, y el error si no se
    /// pudieron preparar.
    LadoCreado(Lado, Option<String>),
    /// «Cancelar»: cierra el lado nuevo o la pregunta de quitar uno.
    LadoCancelar,
    /// «Quitar lado»: pregunta en la sección.
    LadoQuitar(LadoId),
    /// «Quitar», ya preguntado: sus proyectos pasan al de por omisión y su carpeta se queda.
    LadoQuitarSi(LadoId),
    /// «Entrar a Claude» (o a Codex): una pestaña del lado con el login de la herramienta; `None`, el de por omisión.
    LadoEntrar(Option<LadoId>, Herramienta),
    /// «Cambiar cuenta» de Claude: lo mismo que entrar, con su nombre en la pestaña.
    LadoCambiar(Option<LadoId>),
    /// «Editar CLAUDE.md» del lado; `None`, el de por omisión.
    LadoEditarMd(Option<LadoId>),
    /// «Volver a compartir» lo que dejó de compartirse en la carpeta de esa herramienta del lado.
    LadoReenlazar(LadoId, Herramienta, String),
    /// Lo escrito en el nombre del lado por omisión.
    LadoOmision(String),
    /// Lo pegado ahí: no pasa por el filtro de ⌘.
    LadoOmisionPegada(String),
    /// Un clic en «Los proyectos nuevos nacen en»: ese lado; `None`, el de por omisión.
    LadoNacen(Option<LadoId>),
    /// No se pudo guardar en `tsuba.toml`: por qué.
    NoSeGuardo(String),
    Mouse {
        pane: PaneId,
        input: MouseInput,
    },
    Wheel {
        pane: PaneId,
        delta: mouse::ScrollDelta,
        cell: (u16, u16),
        px: (f32, f32),
    },
    /// El ratón en toda la ventana: para arrastrar los divisores y la ventana. Con el `Status` del evento: si un
    /// widget tomó el clic, el clic no arrastra la ventana (`input::press_zone`).
    Pointer(mouse::Event, event::Status),
    Pasted(Option<String>),
    /// Volvió lo que había en el portapapeles antes de la copia de un programa (`App::copia_de_programa`): se escribe
    /// `texto` y el aviso ofrece volver a `previo`.
    CopiaLista {
        texto: String,
        previo: Option<String>,
    },
    BlinkTick,
    RenameInput(String),
    /// Lo pegado en el campo del nombre: no pasa por el filtro de ⌘ (`App::typed`).
    RenamePaste(String),
    RenameDone,
    /// Termina el renombrado sin cambiar el nombre: lo que hace Esc mientras se renombra (`App::escape`).
    RenameCancel,
    /// Un Esc que se quedó un `text_input` (el del nombre): llega por `runtime_event` y no como `Message::Key`
    /// (`input::por_ventana`), y va a la misma decisión que el otro (`App::escape`), pero nunca al PTY.
    Escape,
    /// Cierra la capa de arriba: se va fundiéndose.
    CloseLayer,
    /// Lo escrito en el campo de la paleta: vuelve a buscar y elige el primero.
    PaletteInput(String),
    /// Lo pegado en el campo de la paleta: no pasa por el filtro de ⌘ (`App::typed`).
    PalettePaste(String),
    /// ↑ (−1) o ↓ (+1) en la paleta: elige otro renglón, dando la vuelta.
    PaletteMove(i32),
    /// Enter en la paleta: va al panel elegido o corre la acción, y la cierra.
    PaletteChoose,
    /// Tras un clic, si el `text_input` del nombre sigue con el foco.
    RenameFocus(bool),
    /// Un clic en la ficha con este lugar en la fila (`App::visibles`).
    SelectTab(usize),
    /// Doble clic en la ficha `i` de la fila: su nombre se edita ahí mismo.
    RenombrarFicha(usize),
    /// El mouse entró a una ficha (por su lugar en la fila): la ficha muestra su ×.
    HoverTab(usize),
    /// El mouse salió de una ficha. Lleva cuál: si salta de una ficha a la de su izquierda en un solo evento, la
    /// fila avisa primero la entrada a la nueva y luego la salida de la vieja, y esa salida no debe borrar la nueva.
    LeaveTab(usize),
    /// La × de una ficha: cierra todos los paneles de la pestaña que tiene este panel (el del foco al dibujarla). No
    /// lleva el índice: un despertar en el mismo lote puede cerrar otra pestaña y correr los índices.
    CloseTab(PaneId),
    /// El `+` del encabezado: lo mismo que `Action::NewTab`.
    NewTab,
    /// Quita el aviso si ya venció.
    Expire,
    /// Pregunta al sistema la carpeta y el primer plano del panel con foco: solo si su shell no manda OSC 7.
    Refresh,
    /// Pone al día la hora del pie, cada `CLOCK_EVERY`.
    Clock(SystemTime),
    /// Se dibujó un cuadro: llegan solo mientras algo del encabezado se mueve o, con `medir`, mientras se mide.
    Frame(Instant),
    /// Volvió la lectura de la rama de `dir`, hecha fuera del hilo de la interfaz (`read_branch`).
    Branch {
        dir: PathBuf,
        name: Option<String>,
    },
    /// Volvió la ubicación de una carpeta que se abre en una pestaña nueva, hecha fuera del hilo de la interfaz
    /// (`App::abrir_en`): su proyecto, su worktree y el `origin` del proyecto, y lo que hay que dejar escrito en ella.
    Ubicada {
        dir: PathBuf,
        ubicacion: Ubicacion,
        origin: Option<String>,
        texto: Option<String>,
    },
    /// La × de un proyecto del cajón, o ⌘D: la segunda vez lo quita de la lista (`App::cajon_quitar`).
    CajonQuitar(ProyectoId),
    /// La carpeta que se eligió en «+ abrir carpeta…» no está en un repositorio: su pestaña va en «Sueltas».
    CarpetaSinGit(PathBuf),
    /// Volvieron las caras tramadas de estos proyectos, hechas fuera del hilo de la interfaz (`App::pedir_caras`), con el
    /// número de su pedido.
    CarasListas(u64, Vec<(ProyectoId, Tramada)>),
    /// Volvieron las caras genéricas, tramadas al arrancar fuera del hilo de la interfaz: las que se ven mientras llega
    /// la de cada proyecto.
    GenericasListas(Vec<(char, Tramada)>),
    /// El idioma del sistema y su «reducir movimiento», leídos una vez al arrancar fuera de este hilo (`idioma.rs`).
    DelSistema {
        lang: &'static str,
        reducir: bool,
    },
    /// Un clic en la cara de un proyecto, en el riel: la fila cambia a él y, si hay un panel del proyecto fijo, el panel
    /// pasa a él (`App::elegir_proyecto`).
    ElegirProyecto(ProyectoId),
    /// Un clic en el conteo «+N» del riel: abre el cajón de proyectos (`cajon.rs`), si no está abierto.
    AbrirCajon,
    /// Lo escrito en el campo del cajón: vuelve a filtrar y elige el primer renglón.
    CajonBuscar(String),
    /// Lo pegado en el campo del cajón: no pasa por el filtro de ⌘ (`App::typed`).
    CajonBuscarPegado(String),
    /// ↑ (−1) o ↓ (+1) en el cajón: elige otro renglón, dando la vuelta.
    CajonMover(i32),
    /// `i` o `/` en el modo vista del cajón: a escribir en su buscador.
    CajonInsertar,
    /// Esc al escribir en el cajón con `[cajon] vim`: vuelve al modo vista.
    CajonVista,
    /// Enter o un clic en el renglón con este lugar en el cajón (`cajon::renglones`).
    CajonElegir(usize),
    /// Lo escrito en el campo «Rama» de «+ nuevo worktree».
    CajonRama(String),
    /// Lo pegado en el campo «Rama»: no pasa por el filtro de ⌘.
    CajonRamaPegada(String),
    /// Lo copiado, tras un ⌘V con el foco en un renglón del cajón: va al final de su campo (`App::cajon_pegado`).
    CajonPegado(Option<String>),
    /// Enter en el campo «Rama»: crea el worktree de esa rama en ese proyecto, fuera del hilo de la interfaz.
    NuevoWorktree(ProyectoId, String),
    /// Volvió lo que lee el cajón al abrirse, fuera del hilo de la interfaz (`cajon::leer`), con el número de su
    /// pedido: uno de un pedido anterior se descarta.
    WorktreesListos(u64, crate::cajon::Leidos),
    /// No se pudo crear el worktree: lo que dijo git, para el pie.
    WorktreeFallido(String),
    /// «Nombre y cara del proyecto» (el buscador, o ⌘E sobre un renglón del cajón): abre la hoja de ese proyecto
    /// (`nombre_y_cara.rs`). «Sueltas» no se edita.
    EditarProyecto(ProyectoId),
    /// Lo escrito en el campo «Nombre» de la hoja.
    EdNombre(String),
    /// El kanji del lema: el último que se escribió en su campo; `None` si se borró.
    EdKanji(Option<char>),
    /// Lo pegado en el campo del kanji del lema: el último carácter del campo, sin el filtro de ⌘.
    EdKanjiPegado(Option<char>),
    /// Lo escrito en la frase del lema.
    EdFrase(String),
    /// Un clic en una de las tres pestañas de la cara.
    EdPestana(PestanaCara),
    /// Lo escrito en el campo de la ruta de «Tu imagen».
    EdRuta(String),
    /// Lo pegado en un campo de la hoja: no pasa por el filtro de ⌘ (`App::typed`).
    EdPegado(Campo, String),
    /// Enter en el campo de la ruta: esa imagen se trama en un hilo.
    EdAbrirRuta,
    /// Un clic en una cara de la hoja: la del repo o un kanji de Bushidō.
    EdCara(Cara),
    /// Un clic en el grabado de la hoja: uno de los quince, o `None`, «Automático».
    EdGrabado(Option<Grabado>),
    /// Un clic en un lado de la hoja; `None`, el de por omisión.
    EdLado(Option<LadoId>),
    /// Volvió la imagen de «Tu imagen», tramada fuera del hilo de la interfaz (`nombre_y_cara::vista`): el número de su
    /// pedido, su ruta y su cara, o `None` si no se pudo leer. La de un pedido anterior se descarta.
    EdVista(u64, PathBuf, Option<Tramada>),
    /// Volvió la imagen del repo del proyecto de la hoja, leída fuera del hilo de la interfaz (`caras::tramar_del_repo`).
    EdDelRepo(ProyectoId, Option<(PathBuf, Tramada)>),
    /// «Guardar»: cambia la lista, vuelve a tramar la cara del riel y cierra la hoja.
    EdGuardar,
    /// Volvió la lectura de una vista previa, hecha fuera del hilo de la interfaz: el candidato que se abrió y lo que
    /// muestra. Se descarta si ya no es la de arriba.
    Preview(PreviewId, usize, Shown),
    /// El `scrollable` de la vista previa abierta se movió: hasta dónde, en px.
    PreviewScrolled(PreviewId, f32),
    /// Un clic en un enlace de un Markdown (`md.rs`): si es de la web, se abre en el navegador; si no, nada.
    Enlace(String),
    /// «Copiar» de un bloque de código: su texto va al portapapeles.
    Copiar(String),
    /// Un mensaje de un plugin, con el nombre que tiene en la lista (`plugins.rs`).
    Plugin(String, FromPlugin),
    /// Un plugin quedó apagado: su nombre y por qué, para el pie.
    PluginOff(String, String),
    /// Un clic en un botón de una capa de plugin: el plugin, el id de la capa y el del botón. Va al plugin como
    /// `ToPlugin::Clicked` (`sheet_spec`).
    PluginClick(String, LayerId, ButtonId),
    /// Abre el vistazo de esa pieza del pie; si ya estaba abierto, lo cierra; si había otro, lo cambia
    /// (`App::mirar`).
    Mirar(Mira),
    /// Un renglón con botón del vistazo de un plugin: el plugin y el botón. Va al plugin como `ToPlugin::Clicked` con
    /// `layer: "vistazo"`, y el vistazo se cierra.
    VistazoClic(String, ButtonId),
    /// Un renglón del vistazo que lleva a otro lugar de la app (`App::vistazo_ir`).
    VistazoIr(Ir),
    /// Un clic en el evento del pie: el botón que trae su campo. Va al plugin que mandó esos campos como
    /// `ToPlugin::Clicked` con `layer: "footer"` (`App::footer_click`).
    FooterClick(ButtonId),
    /// El `scrollable` de una capa de plugin abierta se movió: el plugin, la capa y hasta dónde, en px.
    SheetScrolled(String, LayerId, f32),
    /// Abre el menú de ese botón de la capa partida de ese plugin, o lo cierra con `None` (`capa_partida.rs`).
    PartidaMenu(String, LayerId, Option<ButtonId>),
    /// Pasó un segundo con una capa partida que dice «hace N s»: se vuelve a dibujar con la cuenta al día.
    Hace,
    /// Se pidió cerrar la ventana (el botón rojo de la Mac, o el gestor de ventanas en Linux): se sale sin preguntar
    /// y, con sesión, las terminales siguen corriendo (`App::quit`).
    CloseRequested,
    /// «Salir y dejarlas» de la hoja de salir: la app se va y las terminales siguen en `tsuba-sesion`.
    SalirDejando,
    /// «Cerrarlas todas» de la hoja de salir: `tsuba-sesion` las cuelga y la app sale cuando salieron (`App::close_all`).
    SalirCerrando,
    /// Pasó el plazo de «Cerrarlas todas» sin que salieran todas: se sale igual.
    SalirVence,
    /// El aviso al volver se va: un clic en él, Esc o sus `salir::AVISO_FOR`.
    AvisoVisto,
    /// «Cerrarlas y empezar» de la hoja de otra versión: `SIGTERM` a ese `tsuba-sesion` (`App::cerrar_otra`). «Abrir
    /// sin ellas» solo cierra la hoja (`CloseLayer`), como Esc.
    OtraCerrar(OtraVersion),
    /// «Quit» del menú de la app en la Mac: lo mismo que ⌘Q (`input::free_cmd_q`).
    #[cfg(target_os = "macos")]
    MenuQuit,
    /// Otro renglón del menú de la Mac (`menu.rs`).
    #[cfg(target_os = "macos")]
    Menu(DelMenu),
    /// De la página de una pestaña (`pagina.rs`).
    Pagina(crate::pagina::Aviso),
    /// El mouse entró a la cara de un proyecto en el riel: su resumen se asoma junto a ella (`panel_proyecto.rs`).
    AsomarProyecto(ProyectoId),
    /// El mouse salió de la cara o del resumen: el resumen se va si el mouse ya no está en ninguno de los dos.
    DejarDeAsomar,
    /// Un clic en la cara del proyecto activo o en el resumen, o ⌘⇧G: fija el panel del proyecto, y si no es el activo
    /// cambia antes a él.
    FijarProyecto(ProyectoId),
    /// Volvió lo que lee el panel del proyecto, hecho fuera del hilo de la interfaz (`panel_proyecto::leer`), con el
    /// número de su pedido: uno de un pedido anterior se descarta.
    PanelLeido(u64, ProyectoId, crate::panel_proyecto::Leido),
    /// Un clic en un agente del panel fijo: va a su panel de la terminal, y el del proyecto se cierra.
    IrAlPanel(PaneId),
    /// Un clic en la tarea que corre un plan, o en un plan del tablero: va al panel de su agente.
    IrAlAgente(PaneRef),
    /// Cómo se ve el plan, o el tablero, de este id, en todas sus pestañas.
    VistaDePlan(String, Vista),
    /// Un clic en «Faltan» de la tarjeta de ese plan: abre o cierra la lista.
    FaltanDePlan(String),
    /// Un clic en «Agentes» de la tarjeta de ese plan: abre o cierra sus agentes y su hilo.
    AgentesDePlan(String),
    /// Un clic en un plan del tablero que tiene agentes o hilo, con la llave del tablero (`taisho_vista::llave`) y el id
    /// del plan: abre su bloque y cierra el que estuviera abierto en ese tablero; si era ese, lo cierra.
    AbrirPlanDelTablero(String, String),
    /// Un clic en «N mensajes» del hilo de ese plan: abre o cierra los de antes (`agentes_vista.rs`).
    AbrirHilo(String),
    /// Un clic en un mensaje del hilo, por su id: lo muestra entero o lo vuelve a cerrar.
    AbrirMensaje(String),
    /// Un clic en un subagente de ese plan, por su id: abre o cierra su detalle.
    VerSubagente(String, String),
    /// Un clic en la lista del relevo: el tablero y a quién se elige, `nuevo` o una sesión (`taisho_vista.rs`).
    RelevoElegir(String, String),
    /// «Pasar el mando» de ese tablero. Va al plugin que lo mandó como `ToPlugin::Clicked` con `layer: "taisho"`.
    PasarElMando(String),
    /// Pasó `panel_proyecto::RELEER` con el panel fijo: se vuelve a leer.
    PanelReleer,
    /// Un clic en el worktree con este lugar en el panel fijo: va a su pestaña o abre una ahí, como en el cajón.
    PanelIr(ProyectoId, usize),
    /// Un clic en «Nuevo», en los worktrees del panel fijo: abre el campo «Rama».
    PanelNuevo(ProyectoId),
    /// Lo escrito en el campo «Rama» del panel fijo.
    PanelRama(String),
    /// Lo pegado en el campo «Rama» del panel fijo: no pasa por el filtro de ⌘.
    PanelRamaPegada(String),
    /// Esc con el campo «Rama» del panel fijo abierto: se cierra el campo y el panel se queda (`App::escape`).
    PanelRamaCerrar,
    /// Un clic en un comando de la sección «Comandos» del panel fijo: su línea, que se escribe, sin Enter, en una
    /// pestaña nueva del proyecto (`App::abrir_con_texto`). Lleva la línea y no su lugar: entre el dibujo y el clic la
    /// lista pudo cambiar.
    Comando(String),
    /// «Abrir la mesa» del panel fijo: abre las pestañas de la Mesa del proyecto que ya no viven (`mesa::abrir`).
    AbrirMesa(ProyectoId),
    /// Pasó `tab_life::REVISAR` con algo por escribir: se escribe lo que ya esperó a su shell
    /// (`App::escribir_pendientes`).
    PorEscribir,
    /// «Guardar como está» del panel fijo: la Mesa del proyecto pasa a ser sus pestañas de ahora
    /// (`mesa::guardar_como_esta`).
    GuardarMesa(ProyectoId),
    /// Volvió la revisión de las carpetas de la Mesa que se abre, hecha fuera del hilo de la interfaz
    /// (`mesa::comprobada`): las pestañas con la carpeta de cada panel, o la raíz del proyecto si ya no está.
    MesaComprobada(ProyectoId, Result<Vec<crate::mesa::Abrible>, PathBuf>),
}

/// Un panel visto desde la app.
pub struct Slot {
    pub pane: Backend,
    pub screen: Screen,
    pub title: Option<Title>,
    /// La carpeta que avisó la shell con OSC 7.
    pub pwd: Option<PathBuf>,
    /// La carpeta según el sistema, para la shell que no manda OSC 7: la de arranque y luego la de `process_cwd`
    /// con cada título y, mientras el panel tiene el foco en la pestaña activa, cada `REFRESH_EVERY`.
    pub proc_cwd: Option<PathBuf>,
    /// El tamaño que tiene el hilo del panel.
    size: GridSize,
    /// Si el hilo manda cuadros.
    active: bool,
    /// Px de la rueda que todavía no suman una línea.
    pub wheel: f32,
    /// El lado con cuyas cuentas abrió (`App::spawn`); `None` es el de por omisión. Puede ser uno que ya no está en la
    /// lista: el panel sigue con su carpeta. Uno que volvió con la sesión lleva el que guardó el acomodo o, sin él, el
    /// que su proyecto tiene al volver (`App::reattach`): `tsuba-sesion` no devuelve el entorno.
    pub lado: Option<LadoId>,
}

impl Slot {
    fn new(pane: Backend, size: GridSize, proc_cwd: Option<PathBuf>) -> Slot {
        Slot {
            pane,
            screen: Screen::default(),
            title: None,
            pwd: None,
            proc_cwd,
            size,
            active: false,
            wheel: 0.0,
            lado: None,
        }
    }

    /// Un panel que ya estaba en `tsuba-sesion`: no se sabe su tamaño, así que `sync` le manda el que se ve.
    pub(crate) fn adopted(pane: Backend, proc_cwd: Option<PathBuf>) -> Slot {
        let unknown = GridSize {
            cols: 0,
            rows: 0,
            cell_w: 0,
            cell_h: 0,
        };
        Slot::new(pane, unknown, proc_cwd)
    }

    /// Anota el último título y si cambió la carpeta (OSC 7) en un despertar. El título se guarda con si lo puso un
    /// programa: cuando la shell está en primer plano `busy` no da nada. Es una consulta al sistema por despertar
    /// con título, nunca por cuadro. Sin OSC 7, la carpeta se pregunta con cada título, que las shells mandan en
    /// cada prompt.
    ///
    /// El título de un programa se suelta cuando la shell vuelve al primer plano: con su siguiente título, o con
    /// un OSC 7 si ya nadie más corre.
    fn note(&mut self, title: Option<String>, pwd_changed: bool) {
        if let Some(text) = title {
            let by_program = self.pane.busy().is_some();
            self.title = Some(Title { text, by_program });
            if self.pwd.is_none()
                && let Some(cwd) = self.pane.process_cwd()
            {
                self.proc_cwd = Some(cwd);
            }
        } else if pwd_changed && self.title.as_ref().is_some_and(|t| t.by_program) {
            self.title = after_refresh(self.title.take(), self.pane.busy().is_none());
        }
    }

    /// La consulta de `Message::Refresh`: la carpeta, y el primer plano solo si hay un título de programa que
    /// soltar. A lo más dos preguntas al sistema.
    fn refresh(&mut self) {
        if let Some(cwd) = self.pane.process_cwd() {
            self.proc_cwd = Some(cwd);
        }
        if self.title.as_ref().is_some_and(|t| t.by_program) {
            self.title = after_refresh(self.title.take(), self.pane.busy().is_none());
        }
    }
}

/// `plantilla` con cada clave de `valores` («{texto}») en su lugar, en una sola pasada: lo que trae un valor (el texto o
/// el título que mandó un programa) no se vuelve a sustituir.
fn rellenar(plantilla: &str, valores: &[(&str, &str)]) -> String {
    let mut lleno = String::with_capacity(plantilla.len());
    let mut resto = plantilla;
    while let Some(i) = resto.find('{') {
        lleno.push_str(&resto[..i]);
        resto = &resto[i..];
        match valores.iter().find(|(clave, _)| resto.starts_with(clave)) {
            Some((clave, valor)) => {
                lleno.push_str(valor);
                resto = &resto[clave.len()..];
            }
            None => {
                lleno.push('{');
                resto = &resto[1..];
            }
        }
    }
    lleno.push_str(resto);
    lleno
}

/// Si hay que preguntarle al sistema por la carpeta de un panel: solo si su shell no avisó la suya con OSC 7.
fn needs_refresh(pwd: Option<&Path>) -> bool {
    pwd.is_none()
}

/// El título tras saber quién está en primer plano: el de un programa se suelta si ya volvió la shell.
fn after_refresh(title: Option<Title>, shell_in_foreground: bool) -> Option<Title> {
    title.filter(|t| !(t.by_program && shell_in_foreground))
}

/// Una sección del panel del proyecto, como la mandó `plugin` (`FromPlugin::ProjectSection`).
pub struct Seccion {
    pub plugin: String,
    pub id: String,
    pub slot: tsuba_plugin::Slot,
    pub title: String,
    pub summary: Option<Summary>,
    pub rows: Vec<Row>,
    /// Lo que se puede hacer con la sección entera, `(texto, botón)`.
    pub action: Option<(String, ButtonId)>,
}

/// La insignia de un worktree: su carpeta, su texto y su tono (`FromPlugin::WorktreeBadges`).
pub type Insignia = (PathBuf, String, Tone);

/// Un aviso que no espera confirmación: la configuración o una división que no cabe.
pub struct Info {
    pub text: String,
    until: Instant,
}

pub struct App {
    pub os: Os,
    pub bindings: Bindings,
    pub family: FamilyOwned,
    pub font_size: f32,
    /// La opacidad pedida para la placa (`[look] opacity`); se dibuja con `opacidad`.
    pub opacity: f32,
    /// El desenfoque de lo que se ve detrás (`[look] blur`), en la Mac.
    pub blur: f32,
    pub metrics: Metrics,
    /// El tamaño lógico de la ventana; cero hasta que se sabe.
    pub window: Size,
    /// La ventana principal, la que abre `App::new`: la de `window::drag` y `drag_resize`, y la que dice a qué ventana
    /// va cada evento (`Message::Ventana`).
    pub window_id: Option<window::Id>,
    /// Las franjas de `window`: se recalculan cuando cambia.
    pub chrome: Chrome,
    pub window_focused: bool,
    /// Si la ventana principal se ve: ni tapada del todo ni minimizada. Sin ella la tinta de las fichas no pide
    /// cuadros (`App::ritmo`). `true` al arrancar; al volver, la tinta sigue en fase porque se mueve con el reloj.
    pub(crate) se_ve: bool,
    /// La carpeta de la persona: en las pestañas se ve como «~».
    pub home: Option<PathBuf>,
    pub tabs: Vec<Tab>,
    /// La pestaña activa, en `tabs`: siempre del proyecto activo.
    pub active: usize,
    /// El proyecto cuyas pestañas muestra la fila de fichas (`App::visibles`).
    pub(crate) proyecto_activo: ProyectoId,
    /// El panel con foco de la pestaña activa de cada proyecto al dejarlo: al volver, la fila elige esa pestaña.
    pub(crate) activas: HashMap<ProyectoId, PaneId>,
    pub panes: HashMap<PaneId, Slot>,
    pub(crate) next_pane: PaneId,
    pub(crate) wake_tx: Option<UnboundedSender<()>>,
    /// Ya hay un despertar en camino: los demás `Waker` no mandan nada hasta que `Wake` la baje.
    wake_pending: Arc<AtomicBool>,
    /// El panel al que se le avisó que tiene el foco.
    pub focused: Option<PaneId>,
    pub cursor_on: bool,
    pub modifiers: Modifiers,
    /// Las teclas cuya pulsación llegó a un panel. Solo su suelta va al programa, y al mismo panel: la de una
    /// tecla que disparó un atajo o se tragó no llega (un programa en modo «report all» de kitty vería una suelta
    /// sin pulsación).
    pub pressed: HashMap<Physical, PaneId>,
    /// Dónde está el ratón, en px lógicos de la ventana.
    pub pointer: Point,
    /// La última pulsación del botón izquierdo y cuántas lleva su serie (`App::clicks`).
    pub last_click: Option<(iced::advanced::mouse::Click, u32)>,
    /// La serie de clics en Linux, para el doble clic del encabezado (`frame::Series`); en la Mac la lleva
    /// `watch_presses`.
    pub series: Series,
    /// Lo último que se dibujó del encabezado, para el monitor que arrastra la ventana en la Mac
    /// (`input::watch_presses`).
    #[cfg(target_os = "macos")]
    pub hits: Arc<std::sync::Mutex<Option<crate::input::Hits>>>,
    pub drag: Option<Divider>,
    /// La ficha que se arrastra.
    pub(crate) arrastre: Option<Arrastre>,
    /// La página de cada pestaña que tiene una.
    pub(crate) paginas: crate::pagina::Paginas,
    /// Dónde quedan las capturas que pide un agente. Las pruebas no guardan nada salvo que pongan la suya.
    pub(crate) capturas_dir: Option<PathBuf>,
    /// La pestaña que se renombra (en `tabs`) y lo escrito hasta ahora.
    pub renaming: Option<(usize, String)>,
    /// La ficha que tiene el mouse encima, por su lugar en la fila.
    pub hover: Option<usize>,
    /// El avance de Space Mono a `UI_SIZE`: cada celda de las etiquetas del marco.
    pub ui_advance: f32,
    pub notice: Option<Notice>,
    pub info: Option<Info>,
    /// La rama de git de la carpeta del panel con foco, para el pie (`track_branch`).
    pub branch: Branch,
    /// La hora del pie, «21:34».
    pub clock: String,
    /// La misma, para contar desde cuándo está el agente en su estado.
    pub hora: SystemTime,
    /// El instante del último cuadro o mensaje: en él se dibuja lo que se mueve.
    pub now: Instant,
    /// La pastilla de la ficha activa; `None` mientras no hay pestañas o la activa está oculta.
    pub slide: Option<Slide>,
    /// La pestaña activa la última vez que se acomodó la pastilla (`settle`).
    pub(crate) slid_to: usize,
    /// El marco de la ficha que tiene el mouse encima (`settle`).
    pub marco: Marco,
    /// Las fichas de las pestañas que se cerraron, mientras se encogen; en orden de `slot`.
    pub leaving: Vec<Leaving>,
    /// Las capas sobre la terminal: la abierta y las que se van.
    pub layers: Layers,
    /// La paleta de ⌘K: lo que se busca y lo que se encontró.
    pub palette: Palette,
    /// El cajón de proyectos: lo que se busca, el renglón elegido y lo que se leyó al abrirlo (`cajon.rs`).
    pub(crate) cajon: Cajon,
    /// `[cajon] vim`: el cajón abre en modo vista.
    pub(crate) cajon_vim: bool,
    /// `[cajon] pestanas`: el cajón lleva las pestañas de cada proyecto, no sus worktrees.
    pub(crate) cajon_pestanas: bool,
    /// La hoja «Nombre y cara»: lo que se edita. Se queda al cerrarla, para dibujarla mientras se funde.
    pub(crate) edicion: Option<Edicion>,
    /// Las vistas previas de ⌘+clic que se ven: la de arriba y las que se van.
    pub previews: Previews,
    /// El panel y el botón cuyo clic cerró una capa: hasta que se suelte ese botón, su arrastre y su suelta tampoco van
    /// al PTY.
    pub(crate) eaten: Option<(PaneId, MouseButton)>,
    /// Los plugins: sus procesos, sus colas y el canal por el que contestan (`plugins.rs`).
    pub plugins: Plugins,
    /// Dónde se abren los paneles nuevos: en `tsuba-sesion` o en la app (`backend.rs`).
    pub(crate) terminals: Terminals,
    /// El pid delante del id de cada panel (`pane_ref`): el de `tsuba-sesion` si los paneles viven ahí, que dura lo
    /// que la sesión, y el de la app si no. Lo fija el resultado de conectarse, antes del primer panel, y no cambia
    /// aunque la conexión se caiga: los paneles remotos que se cierran después se nombran como los conocían los
    /// plugins, y los locales nuevos siguen la cuenta de `next_pane`, así ningún id se repite.
    pub(crate) pane_owner: u32,
    /// Dónde se guarda el acomodo de la ventana (`acomodo.rs`): `<estado>/ventana.json`. Las pruebas no guardan nada
    /// salvo que pongan el suyo.
    pub(crate) layout_file: Option<PathBuf>,
    /// El hilo que guarda el acomodo: solo con sesión (`Terminals::Remote`).
    pub(crate) saver: Option<Saver>,
    /// Cambió el acomodo en este mensaje: `update` lo manda a guardar al final (`save_layout`).
    pub(crate) layout_changed: bool,
    /// Los proyectos conocidos (`proyectos.rs`). Vacía hasta que llega la que se leyó al conectarse.
    pub(crate) proyectos: Proyectos,
    /// La carpeta de estado donde va `proyectos.json`. Las pruebas no leen ni guardan nada salvo que pongan la suya.
    pub(crate) proyectos_dir: Option<PathBuf>,
    /// El hilo que guarda la lista: desde que se leyó, con sesión o sin ella.
    pub(crate) guardador: Option<Guardador>,
    /// Los lados (`lados.rs`). Solo el de por omisión hasta que llega la lista que se leyó al conectarse, junto con
    /// la de proyectos.
    pub(crate) lados: Lados,
    /// Donde viven las carpetas de los lados (`lados::base`), del entorno de la app.
    pub(crate) lados_base: PathBuf,
    /// Lo que cada panel sabe de Tsuba (`entorno.rs`): se calcula una vez al arrancar; las pruebas lo ponen a mano.
    pub(crate) entorno: Entorno,
    /// Las carpetas de Claude Code y de Codex de siempre, de donde se enlaza lo que se comparte (`lados::origenes`).
    /// Se leen una vez del entorno de la app.
    pub(crate) origenes: (PathBuf, PathBuf),
    /// Donde está el `.claude.json` del lado por omisión (`ajustes::lados::carpeta_de_cuenta`), del entorno de la app.
    pub(crate) claude_omision: Option<PathBuf>,
    /// Con qué se edita el `CLAUDE.md` de un lado (Ajustes → Lados): `$EDITOR` o, sin él, `nvim`. Se lee una vez del
    /// entorno de la app.
    pub(crate) editor: String,
    /// Cambió la lista en este mensaje: `update` la manda a guardar al final (`save_proyectos`).
    pub(crate) proyectos_changed: bool,
    /// El hilo que trama las caras del riel (`caras::Tramador`). Las pruebas no traman nada salvo que pongan el suyo.
    pub(crate) tramador: Option<Tramador>,
    /// La cara de cada proyecto que se abrió: `None` mientras se trama (`App::pedir_caras`).
    pub(crate) caras: HashMap<ProyectoId, Option<Tramada>>,
    /// El número del último pedido de caras al hilo, y el del último que pidió la de cada proyecto: una cara que vuelve
    /// de un pedido anterior al último de su proyecto se descarta (la hoja «Nombre y cara» la vuelve a pedir).
    pub(crate) caras_pedido: u64,
    pub(crate) caras_pedidas: HashMap<ProyectoId, u64>,
    /// Las caras genéricas, por su kanji: la de cada proyecto mientras llega la suya.
    pub(crate) genericas: HashMap<char, Tramada>,
    /// Lo que seguía corriendo cuando se abrió la hoja de salir (`salir.rs`).
    pub(crate) salir: Vivas,
    /// El aviso al volver, con lo que pasó mientras no había ventana (`salir::regreso`), mientras se ve o se va.
    pub(crate) aviso: Option<Aviso>,
    /// Los paneles que escribieron mientras no había ventana: su pestaña lleva «NUEVO» hasta que se ve (`App::sync`).
    pub nuevos: HashSet<PaneId>,
    /// El estado con el que volvió el agente de cada panel, hasta que avise otro o salga: no se sabe desde cuándo.
    pub(crate) al_volver: HashMap<PaneId, AlVolver>,
    /// La marca de la ficha de cada panel, con el plugin que la puso (`FromPlugin::Badge`).
    pub badges: HashMap<PaneId, (String, RunState)>,
    /// Los campos del pie de cada panel, con el plugin que mandó cada uno: a él va el clic en un `Field::Event` (Ruling
    /// R3).
    pub fields: HashMap<PaneId, Campos>,
    /// Las capas que describió cada plugin, por plugin e id: `Layer::Plugin` en la pila las nombra.
    pub sheets: HashMap<(String, LayerId), (Anchor, Sheet)>,
    /// Dónde dejó la persona el `scrollable` de cada capa de plugin que se ve, en px (`sheet_spec`).
    pub(crate) sheet_scroll: HashMap<(String, LayerId), f32>,
    /// Lo que se recuerda de cada capa partida que se ve, entre una capa y la siguiente (`capa_partida.rs`).
    pub(crate) partidas: HashMap<(String, LayerId), Partida>,
    /// Lo que se mueve del registro de cada capa que lo trae (`registro_vista::Asiento`).
    pub(crate) registros: crate::registro_vista::Registros,
    /// Lo último que se les dijo a los plugins de cada panel: su carpeta y su programa en primer plano.
    pub(crate) told: HashMap<PaneId, (Option<PathBuf>, Option<String>)>,
    /// Las secciones del panel del proyecto, por raíz y en el orden en que llegaron; `(plugin, id)` reemplaza.
    pub(crate) secciones: HashMap<PathBuf, Vec<Seccion>>,
    /// Las insignias de los worktrees del panel del proyecto, por raíz, con el plugin que las mandó
    /// (`FromPlugin::WorktreeBadges`).
    pub(crate) insignias: HashMap<PathBuf, (String, Vec<Insignia>)>,
    /// Cómo se relanza el programa de cada panel, según un plugin (`FromPlugin::Relaunch`): lo lee la Mesa.
    pub(crate) relanzar: HashMap<PaneId, String>,
    /// El plugin que mandó cada `relanzar`: se borra cuando ese plugin se apaga o se reinicia.
    pub(crate) relanzar_de: HashMap<PaneId, String>,
    /// El plan de cada panel, con el plugin que lo mandó (`FromPlugin::PlanCard`).
    pub(crate) planes: HashMap<PaneId, (String, PlanCard)>,
    /// El tablero del taisho de cada panel, con el plugin que lo mandó (`FromPlugin::TaishoCard`).
    pub(crate) taishos: HashMap<PaneId, (String, TaishoCard)>,
    /// Los avisos flotantes de los agentes (`FromPlugin::Avisos`) y lo que Javier hizo con ellos.
    pub(crate) avisos: Pila,
    /// El plugin que mandó la lista de `avisos`: se vacía cuando ese plugin se apaga o se reinicia.
    pub(crate) avisos_de: Option<String>,
    /// Las filas de la pila de la última vuelta (`App::mover_avisos`): las que se dibujan y miden la ventana.
    pub(crate) avisos_filas: Vec<crate::avisos::Fila>,
    /// El grabado de cada aviso de `avisos_filas`.
    pub(crate) avisos_grabados: crate::avisos::vista::Turnos,
    /// La ventana de la pila, abierta (`avisos/ventana.rs`).
    pub(crate) avisos_ventana: Option<window::Id>,
    /// La pantalla donde cuelga la ventana de la pila y el alto que se le pidió; `None` mientras se prepara.
    pub(crate) avisos_lugar: Option<(Rect, f32)>,
    /// `[avisos]` de la configuración.
    pub(crate) avisos_cfg: config::AvisosConfig,
    /// La ventana de la pila no se pudo hacer flotante: los avisos quedan apagados hasta reiniciar.
    pub(crate) avisos_rota: bool,
    /// Los avisos como notificaciones del escritorio (`[avisos] escritorio`).
    pub(crate) avisos_escritorio: crate::avisos::escritorio::Escritorio,
    /// No hay quien dibuje las notificaciones: los avisos van en su ventana mientras tanto.
    pub(crate) avisos_sin_escritorio: bool,
    /// Cuándo despierta la app para soltar el primero que vence (`Pila::vence_primero`), si ya lo pidió.
    pub(crate) avisos_despierta: Option<Instant>,
    /// Lo último que se le dijo a Kandy (`avisos/kandy.rs`): sin cambios no se repite.
    pub(crate) kandy_dicho: Option<(u64, &'static str)>,
    /// Cómo se ve cada plan que se escondió, se encogió o se cerró, por su id, mientras la app siga abierta. El de un
    /// tablero empieza con `taisho:` (`taisho_vista::llave`).
    pub(crate) vistas_de_plan: HashMap<String, Vista>,
    /// Los planes con la lista de lo que falta abierta, por su id, mientras la app siga abierta.
    pub(crate) faltan_abiertas: HashSet<String>,
    /// Los planes con sus agentes abiertos en la tarjeta, por su id (`plan_vista.rs`).
    pub(crate) agentes_abiertos: HashSet<String>,
    /// El plan con sus agentes abiertos en cada tablero, por la llave del tablero (`taisho_vista::llave`): uno por
    /// tablero.
    pub(crate) plan_abierto: HashMap<String, String>,
    /// Los planes con el hilo abierto entero, por su id (`agentes_vista.rs`).
    pub(crate) hilos_abiertos: HashSet<String>,
    /// Los mensajes del hilo que se leen enteros, por su id.
    pub(crate) mensajes_abiertos: HashSet<String>,
    /// El subagente con su detalle abierto, con el id de su plan: uno a la vez.
    pub(crate) sub_abierto: Option<(String, String)>,
    /// Lo que se mueve de los agentes y de su hilo (`agentes_vista.rs`).
    pub(crate) agentes_mov: crate::agentes_vista::AgentesMov,
    /// A quién se eligió en la lista del relevo de cada tablero, por su id. Sin nadie, un agente nuevo.
    pub(crate) relevo_elegido: HashMap<String, String>,
    /// Cómo se abre una URL que pide un plugin (`plugins::system_open`); las pruebas ponen el suyo.
    pub(crate) opener: fn(&str),
    /// Cómo se abre una carpeta con el sistema (`plugins::abrir_con_el_sistema`). En las pruebas no lanza nada; la que lo
    /// mira pone el suyo.
    pub(crate) abre_carpeta: fn(OsString),
    /// El proyecto cuyo resumen se asoma junto a su cara en el riel (`panel_proyecto.rs`).
    pub(crate) asomado: Option<ProyectoId>,
    /// Lo que se leyó de cada proyecto que se asomó o se fijó, y si hay una lectura en vuelo.
    pub(crate) paneles: HashMap<ProyectoId, PanelProyecto>,
    /// El número del último pedido de lectura de un panel.
    pub(crate) paneles_pedido: u64,
    /// Lo escrito en el campo «Rama» del panel fijo, si está abierto.
    pub(crate) panel_rama: Option<String>,
    /// De qué pestaña viva (`Tab::serie`) vino cada renglón de la Mesa de cada proyecto, en su orden; `None` si no tiene
    /// pestaña en esta corrida (Ruling R18). Solo en memoria.
    pub(crate) mesa_de: HashMap<ProyectoId, Vec<Option<u64>>>,
    /// Ya se guardaron las Mesas al salir (Ruling R19): nada las vuelve a guardar mientras la app se va.
    pub(crate) mesas_al_salir: bool,
    /// Lo que espera a la shell de cada panel recién abierto para escribirse, sin Enter (`tab_life::PorEscribir`).
    pub(crate) por_escribir: HashMap<PaneId, crate::tab_life::PorEscribir>,
    /// Cuándo vence el último aviso con que cada panel pidió copiar (`copia_de_programa`); ⌘C lo borra al permitirlo.
    pub(crate) copia_pedida: HashMap<PaneId, Instant>,
    /// La ventana de ajustes y sus secciones (`ajustes.rs`).
    pub(crate) ajustes: Ajustes,
    /// El idioma de la interfaz nueva, «es» o «en» (`idioma.rs`): el de las variables al arrancar y el del sistema en
    /// cuanto llega (`Message::DelSistema`).
    pub(crate) lang: &'static str,
    /// «Reducir movimiento» (G9): las hojas solo se funden y el esqueleto no late.
    pub(crate) reducir: bool,
    /// El tema activo como lo usa iced (`Tema::para_iced`): iced lo pide tras cada mensaje, y armarlo cuesta.
    iced: Theme,
    /// La carpeta de temas de la persona (`temas::dir`). Las pruebas, sin la de quien las corre.
    pub(crate) temas_dir: PathBuf,
    /// El hilo que guarda en `tsuba.toml` lo que se elige en Ajustes. Las pruebas no guardan nada salvo que pongan el
    /// suyo.
    pub(crate) escritor: Option<Escritor>,
    /// Por qué no se puso el tema de `[look] theme`. Espera a `Message::DelSistema`, que dice en qué idioma avisarlo.
    tema_fallido: Option<temas::Fallo>,
    /// Lo que se le mandó a cada panel, para las pruebas: ahí los paneles no tienen PTY.
    #[cfg(test)]
    pub(crate) sent: std::cell::RefCell<Vec<(PaneId, Cmd)>>,
    /// Dónde están las piezas del pie que abren un vistazo, antes que las de `status::sitios`: las pruebas anclan aquí
    /// el vistazo de una pieza que el pie todavía no dibuja.
    #[cfg(test)]
    pub(crate) sitios_de_prueba: Vec<(Mira, Rect)>,
    #[cfg(feature = "medir")]
    pub(crate) bench: Option<crate::medir::Bench>,
}

impl App {
    /// Hace de cuenta que corre en `os`: lo que se ve y los atajos, juntos, para que una prueba de la Mac pase igual en
    /// Linux.
    #[cfg(test)]
    pub(crate) fn en_os(&mut self, os: Os) {
        self.os = os;
        self.bindings = Bindings::new(os);
    }

    pub fn new() -> (App, Task<Message>) {
        // Las pruebas no leen la configuración de quien las corre: un tema suyo les cambiaría los colores.
        let leida = if cfg!(test) {
            Ok(Default::default())
        } else {
            config::load(&config::config_path())
        };
        let (cfg, info) = match leida {
            Ok((cfg, warning)) => {
                if let Some(warning) = &warning {
                    eprintln!("tsuba: {warning}");
                }
                (cfg, warning.map(|w| one_line(&w)))
            }
            Err(err) => {
                eprintln!("tsuba: {err}");
                (config::Config::default(), Some(one_line(&err)))
            }
        };
        let temas = if cfg!(test) {
            PathBuf::new()
        } else {
            temas::dir()
        };
        App::con(&cfg, info, &temas)
    }

    /// La app con la configuración `cfg`, el aviso que dejó leerla y los temas de la carpeta `temas`.
    fn con(cfg: &config::Config, mut info: Option<String>, temas: &Path) -> (App, Task<Message>) {
        // El candado de las fuentes se suelta antes de `Metrics::new`, que lo vuelve a tomar: `Mutex` no es
        // reentrante y la app se congelaría.
        let family = {
            let fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
            resolve_family(&fonts.system, cfg.font.family.as_deref())
        };
        if family == FamilyOwned::Monospace {
            // Para lo que se dibuja fuera de la rejilla (`preview::grid_font`): aquí y no en el primer dibujo.
            crate::font::mono();
        }
        if let Some(wanted) = &cfg.font.family
            && family == FamilyOwned::Monospace
        {
            let missing = format!(
                "la fuente «{wanted}» no está (el nombre va con mayúsculas exactas) · uso la monoespaciada"
            );
            // Con el aviso de la opacidad van los dos: hay un solo renglón.
            info = Some(match info {
                Some(prev) => format!("{prev} · {missing}"),
                None => missing,
            });
        }
        let metrics = Metrics::new(&family, cfg.font.size, 1.0);
        // Con `iced::daemon` (G8) la ventana principal la abre la app: así sabe su id desde el principio.
        let (principal, abierta) = window::open(crate::window_settings());
        let os = if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        };
        let hora = SystemTime::now();
        let mut app = App {
            os,
            bindings: Bindings::new(os),
            family,
            font_size: cfg.font.size,
            opacity: cfg.look.opacity,
            blur: cfg.look.blur,
            metrics,
            window: Size::ZERO,
            window_id: Some(principal),
            chrome: Chrome::new(Size::ZERO, os),
            window_focused: true,
            se_ve: true,
            home: std::env::var_os("HOME")
                .filter(|h| !h.is_empty())
                .map(PathBuf::from),
            tabs: Vec::new(),
            active: 0,
            proyecto_activo: ProyectoId::Sueltas,
            activas: HashMap::new(),
            panes: HashMap::new(),
            next_pane: 1,
            wake_tx: None,
            wake_pending: Arc::new(AtomicBool::new(false)),
            focused: None,
            cursor_on: true,
            modifiers: Modifiers::empty(),
            pressed: HashMap::new(),
            pointer: Point::ORIGIN,
            last_click: None,
            series: Series::default(),
            #[cfg(target_os = "macos")]
            hits: Arc::default(),
            drag: None,
            arrastre: None,
            paginas: Default::default(),
            capturas_dir: (!cfg!(test)).then(App::capturas_de_fabrica),
            renaming: None,
            hover: None,
            ui_advance: ui_advance(),
            notice: None,
            info: info.map(|text| Info {
                text,
                until: Instant::now() + CONFIG_NOTICE,
            }),
            branch: Branch::default(),
            hora,
            clock: clock(hora),
            now: Instant::now(),
            slide: None,
            slid_to: 0,
            marco: Marco::new(),
            leaving: Vec::new(),
            layers: Layers::default(),
            palette: Palette::default(),
            cajon: Cajon::default(),
            cajon_vim: cfg.cajon.vim,
            cajon_pestanas: cfg.cajon.pestanas,
            edicion: None,
            previews: Previews::default(),
            eaten: None,
            plugins: crate::plugins::from_config(cfg),
            // Las pruebas nunca buscan `tsuba-sesion`: sus paneles son locales salvo que la prueba les dé una sesión
            // (Ruling R7).
            terminals: if cfg!(test) {
                Terminals::Local
            } else {
                Terminals::Unknown
            },
            pane_owner: std::process::id(),
            layout_file: (!cfg!(test)).then(|| config::state_dir().join(acomodo::FILE)),
            saver: None,
            layout_changed: false,
            proyectos: Proyectos::default(),
            proyectos_dir: (!cfg!(test)).then(config::state_dir),
            guardador: None,
            lados: Lados::default(),
            lados_base: lados::base(
                std::env::var_os("XDG_DATA_HOME").as_deref(),
                std::env::var_os("HOME").as_deref(),
                cfg!(debug_assertions),
            ),
            entorno: if cfg!(test) {
                Entorno::default()
            } else {
                Entorno::de_la_app()
            },
            origenes: lados::origenes(
                std::env::var_os("CLAUDE_CONFIG_DIR").as_deref(),
                std::env::var_os("CODEX_HOME").as_deref(),
                std::env::var_os("HOME").as_deref(),
            ),
            claude_omision: crate::ajustes::lados::carpeta_de_cuenta(
                std::env::var_os("CLAUDE_CONFIG_DIR").as_deref(),
                std::env::var_os("HOME").as_deref(),
            ),
            editor: crate::ajustes::lados::editor(std::env::var("EDITOR").ok()),
            proyectos_changed: false,
            // Como `proyectos_dir`: las pruebas no arrancan un hilo por cada app; la que lo necesita pone el suyo.
            tramador: (!cfg!(test)).then(Tramador::nuevo),
            caras: HashMap::new(),
            caras_pedido: 0,
            caras_pedidas: HashMap::new(),
            genericas: HashMap::new(),
            salir: Vivas::default(),
            aviso: None,
            nuevos: HashSet::new(),
            al_volver: HashMap::new(),
            badges: HashMap::new(),
            fields: HashMap::new(),
            sheets: HashMap::new(),
            sheet_scroll: HashMap::new(),
            partidas: HashMap::new(),
            registros: HashMap::new(),
            told: HashMap::new(),
            secciones: HashMap::new(),
            insignias: HashMap::new(),
            relanzar: HashMap::new(),
            relanzar_de: HashMap::new(),
            planes: HashMap::new(),
            taishos: HashMap::new(),
            avisos: Pila::default(),
            avisos_de: None,
            avisos_filas: Vec::new(),
            avisos_grabados: Default::default(),
            avisos_ventana: None,
            avisos_lugar: None,
            avisos_cfg: cfg.avisos.clone(),
            avisos_rota: false,
            avisos_escritorio: Default::default(),
            avisos_sin_escritorio: false,
            avisos_despierta: None,
            kandy_dicho: None,
            vistas_de_plan: HashMap::new(),
            faltan_abiertas: HashSet::new(),
            agentes_abiertos: HashSet::new(),
            plan_abierto: HashMap::new(),
            hilos_abiertos: HashSet::new(),
            mensajes_abiertos: HashSet::new(),
            sub_abierto: None,
            agentes_mov: crate::agentes_vista::AgentesMov::default(),
            relevo_elegido: HashMap::new(),
            opener: crate::plugins::system_open,
            abre_carpeta: if cfg!(test) {
                |_| {}
            } else {
                crate::plugins::abrir_con_el_sistema
            },
            asomado: None,
            paneles: HashMap::new(),
            paneles_pedido: 0,
            panel_rama: None,
            mesa_de: HashMap::new(),
            mesas_al_salir: false,
            por_escribir: HashMap::new(),
            copia_pedida: HashMap::new(),
            ajustes: Ajustes::default(),
            // Las pruebas, en español y sin mirar el sistema; la app, lo que digan las variables mientras llega el
            // del sistema.
            lang: if cfg!(test) {
                "es"
            } else {
                crate::idioma::de_las_variables()
            },
            reducir: cfg.look.reduce_motion,
            iced: look::tema().para_iced(),
            temas_dir: temas.to_owned(),
            escritor: (!cfg!(test)).then(|| Escritor::nuevo(config::config_path())),
            tema_fallido: None,
            #[cfg(test)]
            sent: Default::default(),
            #[cfg(test)]
            sitios_de_prueba: Vec::new(),
            #[cfg(feature = "medir")]
            bench: crate::medir::Bench::from_env(),
        };
        match temas::elegido(cfg.look.theme.as_deref(), temas) {
            Ok(Some(t)) => {
                app.cambiar_tema(t);
                app.ajustes.temas.elegido = cfg.look.theme.clone().unwrap_or_default();
            }
            Ok(None) => {}
            Err(fallo) => app.tema_fallido = Some(fallo),
        }
        app.vestir_prompt();
        // Lo que pide Kandy llega por el bucle del hilo principal, y `new` corre en él.
        #[cfg(all(target_os = "macos", not(test)))]
        crate::avisos::kandy::mac::escuchar(crate::avisos::kandy::BASE);
        // Las caras genéricas se traman al arrancar, fuera de este hilo: son las que se ven mientras llega la de cada
        // proyecto.
        let genericas = app.tramador.as_ref().map_or_else(Task::none, |t| {
            Task::perform(t.genericas(), |g| {
                Message::GenericasListas(g.unwrap_or_default())
            })
        });
        // El idioma y «reducir movimiento» se leen al arrancar en un hilo: en la Mac corren `defaults`. Los plugins
        // reciben el mismo idioma (`idioma::del_sistema` lo recuerda).
        let sistema = if cfg!(test) {
            Task::none()
        } else {
            Task::perform(
                async {
                    tokio::task::spawn_blocking(|| {
                        (
                            crate::idioma::del_sistema(),
                            crate::idioma::reducir_movimiento(),
                        )
                    })
                    .await
                    // Si el hilo falla, lo de las variables.
                    .unwrap_or_else(|_| (crate::idioma::de_las_variables(), false))
                },
                |(lang, reducir)| Message::DelSistema { lang, reducir },
            )
        };
        // `Opened` puede llegar antes que la subscription: ya abierta, se piden su tamaño y su escala.
        let ask = Task::batch([
            genericas,
            sistema,
            abierta.then(|id| {
                Task::batch([
                    window::scale_factor(id).map(|s| Message::Window(window::Event::Rescaled(s))),
                    window::size(id).map(|s| Message::Window(window::Event::Resized(s))),
                ])
            }),
        ]);
        (app, ask)
    }

    /// Cada mensaje corre en su instante (el del cuadro, si es un `Frame`) y deja la pastilla acomodada (`settle`).
    pub fn update(&mut self, message: Message) -> Task<Message> {
        // Un `Frame` puede traer un instante anterior al de otro mensaje que llegó antes que él: el tiempo no
        // retrocede.
        self.now = match message {
            Message::Frame(at) => at.max(self.now),
            _ => Instant::now(),
        };
        // Una capa de plugin que deja de estar arriba se le avisa a su plugin, salvo que la cerró o la reemplazó él.
        let before = self.layers.top().cloned();
        // Tampoco si se apagó o se reinició (`drop_marks`): el arranque nuevo no conoce esa capa.
        let by = match &message {
            Message::Plugin(
                name,
                FromPlugin::CloseLayer { .. } | FromPlugin::Layer { .. } | FromPlugin::Hello { .. },
            )
            | Message::PluginOff(name, _) => Some(name.clone()),
            _ => None,
        };
        // Los campos de un plugin llegan antes que los vistazos que los acompañan (`vistazo_sin_lugar`).
        let campos_de = match &message {
            Message::Plugin(name, FromPlugin::Status { .. }) => Some(name.clone()),
            _ => None,
        };
        let task = self.handle(message);
        let panel = self.leer_panel_nuevo(before.as_ref());
        self.layer_left(before, by.as_deref());
        self.settle();
        self.brillos();
        self.save_layout();
        self.save_proyectos();
        self.tick_aviso();
        let scroll = self.tick_layers();
        let pagina = self.acomodar_pagina();
        // El pie pudo cambiar (campos, aviso, pastilla, rama, lado, página, ventana): un vistazo cuya pieza se fue, o que
        // ya no tiene qué mostrar, no se queda arriba sin pintarse.
        self.vistazo_sin_lugar(campos_de.as_deref());
        let read = self.track_branch();
        let caras = self.pedir_caras();
        let avisos = self.mover_avisos();
        self.anunciar_a_kandy();
        Task::batch([task, panel, scroll, read, caras, pagina, avisos])
    }

    /// La rama del pie sigue a la carpeta del panel con foco de la pestaña activa, la misma de su ficha: cambia con
    /// un OSC 7, con `Refresh` o al cambiar de foco o de pestaña. Lo que se compara en cada mensaje es la carpeta;
    /// git se lee solo cuando cambia o cuando ese panel avisó o se preguntó su carpeta (`Branch::reread`), nunca en
    /// cada cuadro, y nunca en este hilo: la tarea que devuelve lo lee (`read_branch`).
    fn track_branch(&mut self) -> Task<Message> {
        let dir = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.panes.get(&tab.focus))
            .and_then(|slot| slot.pwd.as_deref().or(slot.proc_cwd.as_deref()));
        self.branch.follow(dir).map_or_else(Task::none, read_branch)
    }

    pub(crate) fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WakerReady(tx) => {
                self.wake_tx = Some(tx);
                if matches!(self.terminals, Terminals::Unknown) {
                    return self.connect();
                }
                return self.first_tab();
            }
            Message::Connected(connected) => return self.connected(&connected),
            Message::Wake => return self.wake(),
            Message::Key(ev) => return self.key(&ev, false),
            Message::FieldKey(ev) => return self.key(&ev, true),
            Message::Window(window::Event::FileDropped(path)) => return self.archivo_soltado(path),
            // En Linux nadie avisa si la ventana se minimiza: al perder el foco se pregunta. Wayland no lo sabe
            // (`None`): se toma como que se ve.
            #[cfg(not(target_os = "macos"))]
            Message::Window(window::Event::Unfocused) => {
                self.window_event(window::Event::Unfocused);
                return self.window_id.map_or_else(Task::none, |id| {
                    window::is_minimized(id).map(|m| Message::SeVe(m != Some(true)))
                });
            }
            Message::Window(ev) => self.window_event(ev),
            Message::Ventana(id, m) if self.window_id == Some(id) => return self.handle(*m),
            Message::Ventana(id, m) if self.ajustes.ventana == Some(id) => {
                return self.en_ajustes(id, *m);
            }
            Message::Ventana(id, m) if self.avisos_ventana == Some(id) => {
                return self.en_avisos(*m);
            }
            // De una ventana que ya no está.
            Message::Ventana(..) => {}
            Message::VentanaCerrada(id) => {
                self.avisos_cerrada(id);
                return self.ajustes_cerrada(id);
            }
            Message::AvisosLista(id, pantalla) => return self.avisos_lista(id, pantalla),
            Message::AvisosVista(id) => self.avisos_vista(id),
            Message::EnAviso(toque) => return self.en_aviso(toque),
            Message::Escritorio(suceso) => return self.en_escritorio(suceso),
            Message::Kandy(pide) => return self.en_kandy(pide),
            Message::AbrirAvisos => self.avisos.mostrar_los_que_esperan(),
            Message::AbrirAjustes => return self.abrir_ajustes(),
            Message::AjustesElegir(i) => return self.elegir_seccion(i),
            Message::AjustesMonitor(id, monitor) => return self.ajustes_en_monitor(id, monitor),
            Message::AjustesPantalla(monitor) => return self.ajustes_en_pantalla(monitor),
            Message::AjustesClic(button) => return self.ajustes_clic(button),
            Message::AjustesToken(texto)
                if !self.typed(
                    self.ajustes.token.as_ref().map_or("", |t| t.0.as_str()),
                    &texto.0,
                ) => {}
            Message::AjustesToken(texto) | Message::AjustesTokenPegado(texto) => {
                if let Some(escrito) = &mut self.ajustes.token {
                    *escrito = texto;
                }
            }
            Message::AjustesTokenListo => self.ajustes_token_listo(),
            Message::AjustesFiltro(filtro) if !self.typed(&self.ajustes.filtro, &filtro) => {}
            Message::AjustesFiltro(filtro) | Message::AjustesFiltroPegado(filtro) => {
                return self.filtrar_atajos(filtro);
            }
            Message::TemasLeidos(cartas) => return self.temas_leidos(cartas),
            Message::RevisarTema => return self.revisar_tema(),
            Message::FirmaDelTema(nombre, f) => return self.firma_del_tema(nombre, f),
            Message::ElegirTema(nombre) => return self.elegir_tema(&nombre),
            Message::Opacidad(opacidad) => self.mover_opacidad(opacidad),
            Message::Desenfoque(blur) => self.mover_desenfoque(blur),
            Message::RayaLista => return self.asentar_placa(),
            Message::TemaQuieto(pedido) => return self.tema_quieto(pedido),
            Message::Fuente { family, size } => return self.elegir_fuente(family, size),
            Message::FuenteQuieta(pedido) => return self.fuente_quieta(pedido),
            Message::LadosLeidos(pedido, filas) => self.lados_leidos(pedido, filas),
            Message::LadosReleer => return self.leer_lados(),
            Message::LadosEscritos(err, releer) => return self.lados_escritos(err, releer),
            Message::LadoNuevo => return self.lado_nuevo(),
            Message::LadoNombre(nombre)
                if !self.typed(self.ajustes.lados.nombre_nuevo(), &nombre) => {}
            Message::LadoNombre(nombre) | Message::LadoNombrePegado(nombre) => {
                if let Some((escrito, _)) = &mut self.ajustes.lados.nuevo {
                    *escrito = nombre;
                }
            }
            Message::LadoKanji(kanji) => {
                if let Some((_, elegido)) = &mut self.ajustes.lados.nuevo {
                    *elegido = kanji;
                }
            }
            Message::LadoCrear(nombre, kanji) => return self.lado_crear(&nombre, kanji),
            Message::LadoCreado(lado, err) => return self.lado_creado(lado, err),
            Message::LadoCancelar => self.ajustes.lados.olvidar(),
            Message::LadoQuitar(id) => {
                self.ajustes.lados.nuevo = None;
                self.ajustes.lados.quitar = Some(id);
            }
            Message::LadoQuitarSi(id) => return self.lado_quitar(&id),
            Message::LadoEntrar(id, h) => return self.lado_entrar(id, h, "lado-entrar-pestana"),
            Message::LadoCambiar(id) => {
                return self.lado_entrar(id, Herramienta::Claude, "lado-cambiar-pestana");
            }
            Message::LadoEditarMd(id) => return self.lado_editar_md(id),
            Message::LadoReenlazar(id, h, nombre) => return self.lado_reenlazar(&id, h, &nombre),
            Message::LadoOmision(nombre) if !self.typed(&self.lados.omision.nombre, &nombre) => {}
            Message::LadoOmision(nombre) | Message::LadoOmisionPegada(nombre) => {
                return self.renombrar_omision(nombre);
            }
            Message::LadoNacen(id) => return self.lado_nacen(id),
            Message::NoSeGuardo(err) => self.no_se_guardo(&err),
            Message::Mouse { pane, input } => return self.mouse(pane, input),
            Message::Wheel {
                pane,
                delta,
                cell,
                px,
            } => self.wheel(pane, delta, cell, px),
            Message::Pointer(ev, status) => return self.pointer(ev, status),
            Message::CopiaLista { texto, previo } => {
                let vista = vista_de_copia(&texto, self.lang);
                self.notice = Some(Notice {
                    text: rellenar(
                        crate::idioma::t(self.lang, "copia-hecha"),
                        &[
                            ("{atajo}", shortcut(self.os, Action::Deshacer)),
                            ("{texto}", &vista),
                        ],
                    ),
                    pending: Pending::DeshacerCopia { previo },
                    until: self.now + CONFIRM_WINDOW,
                    action: Some(Action::Deshacer),
                });
                return iced::clipboard::write(texto);
            }
            // Un pegado que se pidió antes de abrir la paleta no llega con ella arriba: pegar es de las acciones que
            // espera (Ruling R6).
            Message::Pasted(_) if self.capa_con_teclas() => {}
            Message::Pasted(Some(text)) => {
                // Lo pegado con ⌘V o «Pegar» del menú, texto o las rutas de archivos copiados, va a la shell, como una
                // tecla (N1).
                self.send_to(self.focused, Cmd::Paste { text, force: false });
                return self.suelta_el_foco_de_la_capa();
            }
            // Sin texto, lo copiado puede ser una imagen, y una terminal no lleva imágenes: los agentes la leen ellos del
            // portapapeles con Ctrl+V. A los demás programas no les llega nada.
            Message::Pasted(None) => {
                if self.focused.is_some_and(|id| self.agente_en(id).is_some()) {
                    self.send_to(self.focused, Cmd::Key(ctrl_v()));
                    // Como una tecla (N1b).
                    return self.suelta_el_foco_de_la_capa();
                }
            }
            Message::BlinkTick => self.cursor_on = !self.cursor_on,
            Message::RenameInput(text)
                if !self.typed(self.renaming.as_ref().map_or("", |(_, v)| v), &text) => {}
            Message::RenameInput(text) | Message::RenamePaste(text) => {
                if let Some((_, value)) = &mut self.renaming {
                    *value = text;
                }
            }
            Message::RenameDone => {
                if let Some((i, value)) = self.renaming.take()
                    && let Some(tab) = self.tabs.get_mut(i)
                {
                    let value = value.trim();
                    tab.name = (!value.is_empty()).then(|| value.to_owned());
                    self.layout_changed = true;
                }
            }
            Message::RenameCancel | Message::RenameFocus(false) => self.renaming = None,
            Message::Escape if self.escribe_la_direccion() && self.layers.top().is_none() => {
                self.bindings.let_go();
                return self.dejar_la_direccion();
            }
            Message::Escape => {
                if let Some(next) = self.escape() {
                    self.bindings.let_go();
                    return self.handle(next);
                }
            }
            Message::CloseLayer => self.layers.close(self.now),
            Message::PaletteInput(asked) if !self.typed(&self.palette.asked, &asked) => {}
            Message::PaletteInput(asked) | Message::PalettePaste(asked) => {
                self.palette_input(asked)
            }
            Message::PaletteMove(step) => self.palette_move(step),
            Message::PaletteChoose => return self.palette_choose(),
            Message::RenameFocus(true) => {}
            Message::SelectTab(i) => self.select_tab(i),
            Message::RenombrarFicha(i) => {
                self.select_tab(i);
                self.arrastre = None;
                return self.action(Action::RenameTab);
            }
            Message::Pagina(aviso) => return self.pagina_aviso(aviso),
            #[cfg(target_os = "macos")]
            Message::Menu(de) => return self.del_menu(de),
            Message::HoverTab(i) => self.hover = Some(i),
            Message::LeaveTab(i) => {
                if self.hover == Some(i) {
                    self.hover = None;
                }
            }
            Message::CloseTab(pane) => return self.close_tab(pane),
            Message::NewTab => return self.new_tab(),
            Message::Refresh => {
                if let Some(slot) = self.refresh_target() {
                    slot.refresh();
                    // El panel con foco: su rama pudo cambiar en la misma carpeta.
                    self.branch.reread();
                    if let Some(id) = self.tabs.get(self.active).map(|t| t.focus) {
                        self.tell_where(id);
                    }
                }
            }
            Message::ForegroundMoved(id) => self.tell_where(id),
            Message::Clock(hora) => {
                self.hora = hora;
                self.clock = clock(hora);
            }
            Message::Branch { dir, name } => self.branch.landed(&dir, name),
            Message::CarpetaSinGit(dir) => {
                let aviso = format!("{} no tiene git: queda en Sueltas", dir.display());
                self.inform(aviso, CONFIRM_WINDOW);
            }
            Message::Ubicada {
                dir,
                ubicacion,
                origin,
                texto,
            } => return self.abrir_ubicada(dir, ubicacion, origin, texto),
            Message::CarasListas(pedido, caras) => self.caras_listas(pedido, caras),
            Message::GenericasListas(genericas) => self.genericas_listas(genericas),
            Message::DelSistema { lang, reducir } => {
                self.lang = lang;
                // `[look] reduce_motion` también lo prende.
                self.reducir |= reducir;
                self.avisar_tema();
            }
            Message::ElegirProyecto(id) => return self.elegir_proyecto(id),
            Message::AbrirCajon if self.layers.top() == Some(&Layer::Cajon) => {}
            Message::AbrirCajon => return self.abrir_cajon(None),
            Message::CajonBuscar(buscar) if !self.typed(&self.cajon.buscar, &buscar) => {}
            Message::CajonBuscar(buscar) | Message::CajonBuscarPegado(buscar) => {
                self.cajon_buscar(buscar)
            }
            Message::CajonMover(step) => return self.cajon_mover(step),
            Message::CajonInsertar => return self.cajon_insertar(),
            Message::CajonVista => return self.cajon_vista(),
            Message::CajonElegir(i) => return self.cajon_elegir(i),
            Message::CajonQuitar(id) => self.cajon_quitar(id),
            Message::CajonRama(rama)
                if !self.typed(self.cajon.rama.as_ref().map_or("", |(_, r)| r), &rama) => {}
            Message::CajonRama(rama) | Message::CajonRamaPegada(rama) => self.cajon_rama(rama),
            Message::CajonPegado(pegado) => return self.cajon_pegado(pegado),
            Message::NuevoWorktree(id, rama) => return self.nuevo_worktree(id, rama),
            Message::WorktreesListos(pedido, leidos) => self.worktrees_listos(pedido, leidos),
            Message::WorktreeFallido(err) => self.inform(
                format!("no se pudo crear el worktree: {err}"),
                CONFIRM_WINDOW,
            ),
            Message::EditarProyecto(id) => return self.editar_proyecto(id),
            Message::EdNombre(texto) => self.ed_texto(Campo::Nombre, texto, false),
            Message::EdFrase(texto) => self.ed_texto(Campo::Frase, texto, false),
            Message::EdRuta(texto) => self.ed_texto(Campo::Ruta, texto, false),
            Message::EdPegado(campo, texto) => self.ed_texto(campo, texto, true),
            Message::EdKanji(kanji) => self.ed_kanji(kanji, false),
            Message::EdKanjiPegado(kanji) => self.ed_kanji(kanji, true),
            Message::EdPestana(pestana) => self.ed_pestana(pestana),
            Message::EdCara(cara) => self.ed_cara(cara),
            Message::EdGrabado(grabado) => self.ed_grabado(grabado),
            Message::EdLado(lado) => self.ed_lado(lado),
            Message::EdAbrirRuta => return self.ed_abrir_ruta(),
            Message::EdVista(pedido, ruta, vista) => self.ed_vista(pedido, ruta, vista),
            Message::EdDelRepo(id, imagen) => self.ed_del_repo(&id, imagen),
            Message::EdGuardar => self.ed_guardar(),
            Message::Preview(id, chosen, shown) => return self.preview_landed(id, chosen, shown),
            Message::PreviewScrolled(id, y) => self.preview_scrolled(id, y),
            Message::Enlace(url) if web_url(&url) => (self.opener)(&url),
            Message::Enlace(_) => {}
            Message::Copiar(texto) => return iced::clipboard::write(texto),
            Message::Plugin(name, msg) => return self.on_plugin(name, msg),
            Message::PluginOff(name, text) => self.plugin_off(&name, text),
            Message::PluginClick(name, layer, button) => {
                return self.plugin_click(name, layer, button);
            }
            Message::FooterClick(button) => _ = self.footer_click(&button),
            Message::Mirar(m) => return self.mirar(m),
            Message::VistazoClic(plugin, button) => self.vistazo_clic(&plugin, button),
            Message::VistazoIr(ir) => return self.vistazo_ir(ir),
            Message::SheetScrolled(name, layer, y) => self.sheet_scrolled(name, layer, y),
            Message::PartidaMenu(name, layer, menu) => self.partida_menu(name, layer, menu),
            // El instante ya lo guardó `update`: la vista cuenta con él.
            Message::Hace => {}
            Message::CloseRequested | Message::SalirDejando | Message::SalirVence => {
                return self.quit();
            }
            Message::SalirCerrando => return self.close_all(),
            Message::AvisoVisto => self.aviso_visto(),
            Message::OtraCerrar(otra) => return self.cerrar_otra(otra),
            #[cfg(target_os = "macos")]
            Message::MenuQuit if self.ajustes.enfocada => return self.salir_desde_ajustes(),
            #[cfg(target_os = "macos")]
            Message::MenuQuit => return self.action(Action::Quit),
            Message::AsomarProyecto(id) => return self.asomar(id),
            Message::DejarDeAsomar => self.dejar_de_asomar(),
            Message::IrAlAgente(pane) => self.ir_al_agente(&pane),
            Message::VistaDePlan(id, vista) => self.ver_plan(id, vista),
            Message::FaltanDePlan(id) => self.alternar_faltan(id),
            Message::AgentesDePlan(id) => self.alternar_agentes(id),
            Message::AbrirPlanDelTablero(tablero, plan) => {
                self.abrir_plan_del_tablero(tablero, plan)
            }
            Message::AbrirHilo(plan) => self.abrir_hilo(plan),
            Message::AbrirMensaje(id) => self.abrir_mensaje(id),
            Message::VerSubagente(plan, agente) => self.ver_subagente(plan, agente),
            Message::RelevoElegir(id, opcion) => self.elegir_relevo(id, opcion),
            Message::PasarElMando(id) => self.pasar_el_mando(&id),
            Message::FijarProyecto(id) => return self.fijar_proyecto(id),
            Message::PanelLeido(pedido, id, leido) => self.panel_leido(pedido, &id, leido),
            Message::IrAlPanel(pane) => self.ir_al_panel(pane),
            Message::PanelReleer => return self.panel_releer(),
            Message::PanelIr(id, w) => return self.panel_ir(&id, w),
            Message::PanelNuevo(id) => return self.panel_nuevo(&id),
            Message::PanelRama(rama)
                if !self.typed(self.panel_rama.as_deref().unwrap_or(""), &rama) => {}
            Message::PanelRamaCerrar => self.panel_rama = None,
            Message::Comando(linea) => return self.panel_comando(linea),
            Message::AbrirMesa(id) => return self.abrir_mesa(&id),
            Message::PorEscribir => self.escribir_pendientes(Instant::now()),
            Message::GuardarMesa(id) => crate::mesa::guardar_como_esta(self, &id),
            Message::MesaComprobada(id, abribles) => return self.mesa_comprobada(&id, abribles),
            Message::PanelRama(rama) | Message::PanelRamaPegada(rama) => {
                if let Some(escrita) = &mut self.panel_rama {
                    *escrita = rama;
                }
            }
            Message::Expire => {
                let now = Instant::now();
                if self.notice.as_ref().is_some_and(|n| now >= n.until) {
                    self.notice = None;
                }
                if self.info.as_ref().is_some_and(|i| now >= i.until) {
                    self.info = None;
                }
                self.aviso_vence(now);
            }
            Message::SeVe(se_ve) => self.se_ve = se_ve,
            // El instante ya lo guardó `update`; con `medir`, el cuadro también va al banco, con su propio instante.
            #[cfg(feature = "medir")]
            Message::Frame(at) => {
                if let Some(bench) = &mut self.bench {
                    let loaded = self.tabs.get(self.active).is_some_and(|t| {
                        t.root.leaves().iter().any(|id| bench.loaded.contains(id))
                    });
                    bench.frame(at, loaded);
                }
            }
            #[cfg(not(feature = "medir"))]
            Message::Frame(_) => {}
        }
        Task::none()
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let mut subs = vec![
            Subscription::run(wakes),
            Subscription::run(crate::pagina::sucesos),
            Subscription::run(crate::pagina::pedidos),
            self.plugins.subscription(),
            // Con `exit_on_close_request: false` (main.rs), cerrar una ventana llega aquí: la principal sale por `quit` y
            // la de ajustes solo se cierra (`App::en_ajustes`).
            window::close_requests()
                .map(|id| Message::Ventana(id, Box::new(Message::CloseRequested))),
            window::close_events().map(Message::VentanaCerrada),
            // El teclado, el ratón y los eventos de cada ventana, con su id.
            event::listen_with(por_ventana),
            #[cfg(target_os = "macos")]
            Subscription::run(crate::input::menu_quits),
            #[cfg(target_os = "macos")]
            Subscription::run(crate::input::si_se_ve),
            #[cfg(target_os = "macos")]
            Subscription::run(crate::avisos::kandy::pedidos).map(Message::Kandy),
            #[cfg(target_os = "linux")]
            Subscription::run(crate::avisos::escritorio::sucesos).map(Message::Escritorio),
        ];
        if self.blinks() {
            subs.push(time::every(BLINK).map(|_| Message::BlinkTick));
        }
        // Las pestañas ocultas guardan su última etiqueta; se ponen al día al volver a la activa.
        if self.refreshes() {
            subs.push(time::every(REFRESH_EVERY).map(|_| Message::Refresh));
        }
        // Con filas en la pila, también: un Terminó se va a los 8 s.
        if self.notice.is_some()
            || self.info.is_some()
            || self.aviso_abierto()
            || !self.avisos_filas.is_empty()
        {
            subs.push(time::every(EXPIRE_EVERY).map(|_| Message::Expire));
        }
        subs.push(time::every(CLOCK_EVERY).map(|_| Message::Clock(SystemTime::now())));
        // El archivo del tema puesto, por si alguien lo reescribe (Ryoku, con cada fondo).
        if self.vigila_el_tema() {
            subs.push(
                time::every(crate::ajustes::temas::REVISAR_ARCHIVO).map(|_| Message::RevisarTema),
            );
        }
        // Lo que espera a la shell de un panel nuevo se revisa mientras haya algo.
        if !self.por_escribir.is_empty() {
            subs.push(time::every(crate::tab_life::REVISAR).map(|_| Message::PorEscribir));
        }
        // Con el panel del proyecto fijo, se vuelve a leer cada tanto.
        if matches!(self.layers.top(), Some(Layer::Proyecto(_))) {
            subs.push(time::every(crate::panel_proyecto::RELEER).map(|_| Message::PanelReleer));
        }
        if self.vigila_la_carpeta() {
            subs.push(
                time::every(crate::pagina::REVISAR)
                    .map(|_| Message::Pagina(crate::pagina::Aviso::Revisar)),
            );
        }
        // «hace N s» de una capa partida avanza con el reloj de la app.
        if self.partidas_cuentan() {
            subs.push(time::every(Duration::from_secs(1)).map(|_| Message::Hace));
        }
        // Cuadros solo mientras algo se mueve: cada `Frame` es un mensaje, y tras cada mensaje iced vuelve a pedir un
        // cuadro (iced_winit 0.14.1, lib.rs:1215-1255). Si solo se tiñe alguna ficha, a `CUADRO`: la tinta no necesita
        // uno por refresco. Mientras se mide, sin parar y solo los de la pantalla: sin esto el intervalo entre cuadros
        // no mide nada, y con los del brillo mezclados lo mediría mal.
        let ritmo = self.ritmo();
        #[cfg(feature = "medir")]
        let midiendo = self.bench.is_some();
        #[cfg(not(feature = "medir"))]
        let midiendo = false;
        if ritmo == Ritmo::Todo || midiendo {
            subs.push(window::frames().map(Message::Frame));
        } else if ritmo == Ritmo::Brillo {
            subs.push(time::every(CUADRO).map(Message::Frame));
        }
        Subscription::batch(subs)
    }

    /// Un programa del panel `id` copió `texto` (OSC 52): nunca en silencio. Desde el panel con foco, con la ventana
    /// también con foco (`con_foco`), se copia, después de leer lo que había para que el aviso pueda devolverlo
    /// (`Message::CopiaLista`); si no, el aviso pide permiso con ⌘C y, si vence, no se copia nada.
    pub(crate) fn copia_de_programa(
        &mut self,
        id: PaneId,
        texto: String,
        con_foco: bool,
        now: Instant,
    ) -> Task<Message> {
        if texto.is_empty() {
            return Task::none();
        }
        if con_foco {
            return iced::clipboard::read().map(move |previo| Message::CopiaLista {
                texto: texto.clone(),
                previo,
            });
        }
        // Un panel que ya pidió no vuelve a pedir mientras su aviso sigue (no se renueva: vence a su hora) ni
        // `PAUSA_COPIA` después, si nadie le contestó: venció o lo tapó otro. Si no, un programa que pide cada segundo,
        // o dos por turnos, dejarían el aviso arriba siempre y un ⌘C para la selección sería un «sí».
        if self
            .copia_pedida
            .get(&id)
            .is_some_and(|&vence| now < vence + PAUSA_COPIA)
        {
            return Task::none();
        }
        // El nombre que Javier le puso a su pestaña; si no, el título del panel, que lo pone el programa (OSC 0/2);
        // si no, lo que dice su ficha. Todo pasa por la misma limpieza que el texto, más corto: el aviso no se come
        // el atajo.
        let limpio = |s: &str| Some(vista_de_quien(s, self.lang)).filter(|v| !v.is_empty());
        let tab = self.tabs.iter().find(|t| t.root.leaves().contains(&id));
        let quien = tab
            .and_then(|t| t.name.as_deref())
            .and_then(limpio)
            .or_else(|| limpio(&self.panes.get(&id)?.title.as_ref()?.text))
            .or_else(|| limpio(&self.label_of(tab?)))
            .unwrap_or_else(|| "shell".into());
        let vista = vista_de_copia(&texto, self.lang);
        self.notice = Some(Notice {
            text: rellenar(
                crate::idioma::t(self.lang, "copia-pide"),
                &[
                    ("{atajo}", shortcut(self.os, Action::Copy)),
                    ("{quien}", &quien),
                    ("{texto}", &vista),
                ],
            ),
            pending: Pending::PermitirCopia { pane: id, texto },
            until: now + CONFIRM_WINDOW,
            action: Some(Action::Copy),
        });
        self.copia_pedida.insert(id, now + CONFIRM_WINDOW);
        Task::none()
    }

    // --- Despertar ---

    fn wake(&mut self) -> Task<Message> {
        // Primero se baja la bandera: un hilo que deje algo mientras se recoge vuelve a despertar.
        // Con `swap`, que hace par con el de `waker`: un `store` puede quedar después de lo que se lee abajo, y entonces
        // se pierde un despertar.
        self.wake_pending.swap(false, Ordering::AcqRel);
        let now = Instant::now();
        let paste = shortcut(self.os, Action::Paste);
        let mut tasks = Vec::new();
        let mut exited = Vec::new();
        let mut failed = None;
        // Algún panel salió porque se cayó `tsuba-sesion`: la razón llega con su salida (`Backend::lost`), así este
        // despertar nunca cierra uno sin saber por qué.
        let mut lost = false;
        // Los paneles que avisaron algo: su carpeta o su primer plano pudieron cambiar (`tell_where`).
        let mut moved = Vec::new();
        // Lo que copiaron los programas, por panel.
        let mut copias = Vec::new();
        // El panel cuyo OSC 7 vuelve a leer la rama del pie: el que tiene el foco en la pestaña activa.
        let focus = self.tabs.get(self.active).map(|t| t.focus);
        let owner = self.pane_owner;
        for (&id, slot) in &mut self.panes {
            // Antes de recoger (`Pane::exited`): un panel que salió se cierra aquí, con sus últimos avisos ya leídos.
            let salio = slot.pane.exited().is_some();
            if slot.active
                && let Some(frame) = slot.pane.try_frame()
            {
                slot.screen.apply(frame);
                if let Some(p) = self.por_escribir.get_mut(&id) {
                    p.cuadro(slot.screen.muestra_algo(), now);
                }
            }
            let (mut title, mut pwd_changed, mut told) = (None, false, false);
            for event in slot.pane.try_events() {
                match event {
                    Event::Title(text) => title = Some(text),
                    Event::Pwd(pwd) => {
                        slot.pwd = Some(pwd);
                        pwd_changed = true;
                        // Aunque la carpeta sea la misma: la rama pudo cambiar con un `git checkout`.
                        if focus == Some(id) {
                            self.branch.reread();
                        }
                    }
                    // Lo que copió la persona (la selección, «Copiar» de un bloque) va sin aviso. Tumba el de deshacer
                    // una copia: ⌘Z después devolvería lo de antes del programa y se perdería lo suyo.
                    Event::Copied(text) => {
                        if self
                            .notice
                            .as_ref()
                            .is_some_and(|n| matches!(n.pending, Pending::DeshacerCopia { .. }))
                        {
                            self.notice = None;
                        }
                        tasks.push(iced::clipboard::write(text));
                    }
                    // Lo que copió un programa (OSC 52), con aviso (`App::copia_de_programa`), cuando suelte `panes`.
                    Event::Clipboard(text) => copias.push((id, text)),
                    Event::PasteRejected(text) => {
                        self.notice = Some(Notice {
                            text: format!(
                                "El pegado trae saltos de línea · {paste} otra vez para pegar"
                            ),
                            pending: Pending::Paste { pane: id, text },
                            until: now + CONFIRM_WINDOW,
                            action: Some(Action::Paste),
                        });
                    }
                    // La campana es de un plan posterior.
                    Event::Bell => {}
                    Event::ProgramStatus { .. }
                    | Event::ProgramStatusClear { .. }
                    | Event::Notify { .. }
                    | Event::CommandEnd { .. } => {
                        if self
                            .al_volver
                            .get_mut(&id)
                            .is_some_and(|v| !v.sigue(&event))
                        {
                            self.al_volver.remove(&id);
                        }
                        // Ruling R16: el programa que avisa, o el que terminó, pudo cambiar el primer plano.
                        told |= !matches!(event, Event::ProgramStatusClear { .. });
                        if let Some(msg) = for_plugins(pane_ref(owner, id), &event) {
                            self.plugins.send(&msg);
                        }
                    }
                }
            }
            // Un panel remoto avisa así lo que en uno local nota el vigía del primer plano (`ForegroundMoved`). Se
            // pregunta siempre: la pregunta baja el aviso.
            let foreground_moved = slot.pane.foreground_moved();
            if title.is_some() || pwd_changed || told || foreground_moved {
                moved.push(id);
            }
            slot.note(title, pwd_changed);
            if salio {
                exited.push(id);
                if slot.pane.lost() {
                    lost = true;
                } else {
                    failed = failed.or(slot.pane.failure());
                }
            }
        }
        // Antes de cerrar los que salieron: el aviso lleva el título del panel. Con la ventana sin foco (Javier en otra
        // app) el aviso vencería sin verse: también el panel con foco pide permiso.
        for (id, text) in copias {
            let con_foco = focus == Some(id) && self.window_focused;
            tasks.push(self.copia_de_programa(id, text, con_foco, now));
        }
        // Los paneles nuevos ya no van a `tsuba-sesion`, y el pie lo dice.
        self.session_lost(lost);
        for id in moved {
            self.tell_where(id);
        }
        for id in exited {
            self.close(id);
        }
        if let Some(why) = failed {
            self.inform(format!("no se pudo abrir la shell: {why}"), CONFIRM_WINDOW);
        }
        // Mientras se conecta todavía no hay pestañas, y un despertar de la sesión (lo que guardó para los paneles
        // que vuelven) puede llegar antes que `Connected`: no es para salir.
        if self.tabs.is_empty() && !self.terminals_known() {
            return Task::batch(tasks);
        }
        if self.tabs.is_empty() {
            // Si se fue porque se cayó `tsuba-sesion`, la ventana no se va: sigue con una pestaña local y el aviso en el
            // pie. Vale también si la caída se notó en un despertar anterior y este cierra los últimos.
            if lost {
                tasks.push(self.new_tab());
                return Task::batch(tasks);
            }
            return self.quit();
        }
        self.sync();
        Task::batch(tasks)
    }

    /// Le manda a cada hilo lo que le falta: `Resize` y `Activate` a los que se ven (el tamaño antes, para que el
    /// cuadro completo ya lo traiga), `Deactivate` a los que no, y el foco si cambió de panel.
    pub fn sync(&mut self) {
        let known = self.window.width > 0.0 && self.window.height > 0.0;
        let visible: Vec<(PaneId, GridSize)> = self
            .visible()
            .into_iter()
            .map(|(id, r)| (id, self.grid_size(r)))
            .collect();
        for (id, slot) in &mut self.panes {
            match visible.iter().find(|(v, _)| v == id) {
                Some(&(_, size)) => {
                    if known && size != slot.size {
                        slot.size = size;
                        slot.pane.send(Cmd::Resize(size));
                    }
                    if !slot.active {
                        slot.active = true;
                        slot.pane.send(Cmd::Activate);
                    }
                }
                None if slot.active => {
                    slot.active = false;
                    slot.pane.send(Cmd::Deactivate);
                }
                None => {}
            }
        }
        let focus = self.tabs.get(self.active).map(|t| t.focus);
        if focus != self.focused {
            // Otro panel con foco u otra pestaña activa: el acomodo cambió.
            self.layout_changed = true;
            if self.window_focused {
                self.tabs_seen([self.focused, focus]);
            }
            if self.window_focused {
                self.send_to(self.focused, Cmd::Focus(false));
                self.send_to(focus, Cmd::Focus(true));
            }
            if let Some(id) = focus {
                self.focus_moved(id);
            }
            self.focused = focus;
            self.cursor_on = true;
            // Lo que muestra un vistazo es del panel con foco: con otro, ya no es suyo.
            if matches!(self.layers.top(), Some(Layer::Vistazo(_))) {
                self.layers.close(self.now);
            }
        }
    }

    // --- Paneles y pestañas ---

    /// Abre el panel `id`. Con `lado`, recibe además las variables de sus cuentas (`lados::entorno`); un lado que no
    /// está en la lista es el de por omisión, que no suma nada. No mira si la carpeta del lado existe: no se toca el
    /// disco en el hilo de la interfaz, y sin ella las herramientas igual quedan apartadas de las de siempre.
    pub(crate) fn spawn(
        &mut self,
        id: PaneId,
        size: GridSize,
        cwd: Option<PathBuf>,
        command: Option<CommandSpec>,
        lado: Option<LadoId>,
    ) -> Result<(), String> {
        let waker = self.waker().ok_or("la app todavía no puede despertar")?;
        // Sin carpeta, la shell arranca en la casa (`portable-pty`, cmdbuilder.rs:501-507).
        let proc_cwd = cwd.clone().or_else(|| self.home.clone());
        let lado = lado.and_then(|l| self.lados.buscar(&l));
        // El `[avisos] esperar` que de verdad usa la app: el hook espera eso y un poco más (permisos.rs).
        let mut env = vec![
            (
                STATE_ENV.to_owned(),
                config::state_dir().to_string_lossy().into_owned(),
            ),
            (
                tsuba_plugin::ESPERAR_ENV.to_owned(),
                self.avisos_cfg.esperar.to_string(),
            ),
        ];
        // Antes que las del lado, que no las pisan.
        env.extend(self.entorno.vars.iter().cloned());
        env.extend(lados::entorno(&self.lados_base, lado));
        let lado = lado.map(|l| l.id.clone());
        let pane = match &self.terminals {
            // Un panel remoto despierta a la app con el `Waker` de la sesión; si no se pudo abrir, lo dice en el
            // siguiente despertar (`Backend::failure`).
            Terminals::Remote(session) if !session.lost() => {
                Backend::Remote(session.spawn(Spawn {
                    pane: id,
                    size,
                    palette: look::tema().rejilla,
                    cwd,
                    program: command.map(|c| (c.program, c.args)),
                    env,
                }))
            }
            _ => {
                let config = PaneConfig {
                    size,
                    palette: look::tema().rejilla,
                    cwd,
                    command,
                    // Con un pid delante (`pane_owner`), el id no se repite entre arranques.
                    pane_id: self.pane_ref(id),
                    env,
                };
                Backend::Local(Pane::spawn(config, waker).map_err(|e| e.to_string())?)
            }
        };
        self.pane_opened(id, proc_cwd.clone());
        if let Some(fg) = pane.foreground() {
            self.plugins.watch_pane(id, fg);
        }
        let mut slot = Slot::new(pane, size, proc_cwd);
        slot.lado = lado;
        self.panes.insert(id, slot);
        Ok(())
    }

    /// El lado de las terminales de `proyecto`. Uno que no está en la lista (se quitó, o el archivo trae otra cosa) es
    /// el de por omisión: `None`.
    pub(crate) fn lado_de(&self, proyecto: &ProyectoId) -> Option<LadoId> {
        self.proyectos
            .lado(proyecto)
            .filter(|l| self.lados.buscar(l).is_some())
            .cloned()
    }

    /// El `Waker` de un panel: solo manda un `()` por el canal si no hay ya un despertar en camino. `None` hasta que
    /// la subscription de despertares esté lista.
    pub(crate) fn waker(&self) -> Option<Waker> {
        let tx = self.wake_tx.clone()?;
        let pending = self.wake_pending.clone();
        Some(Arc::new(move || {
            if !pending.swap(true, Ordering::AcqRel) {
                let _ = tx.unbounded_send(());
            }
        }))
    }

    /// Divide el panel con foco; el nuevo nace en la misma carpeta y en el lado del proyecto (`App::lado_de`), y se queda
    /// con el foco. No divide si alguna mitad quedaría de menos de una celda: varias divisiones encadenadas terminarían
    /// encimando paneles.
    pub fn split(&mut self, dir: Dir) {
        let (body, min) = (self.cuerpo(), self.min_cell());
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let focus = tab.focus;
        let rect = tab
            .root
            .rects(body, min)
            .into_iter()
            .find(|(id, _)| *id == focus);
        if !rect.is_some_and(|(_, r)| halves_fit(r, dir, min)) {
            self.inform("no cabe otra división".into(), CONFIRM_WINDOW);
            return;
        }
        let mut root = tab.root.clone();
        let id = self.take_id();
        root.split(focus, dir, id);
        let size = root
            .rects(body, min)
            .into_iter()
            .find(|(leaf, _)| *leaf == id)
            .map_or(self.grid_size(body), |(_, r)| {
                self.grid_size(snap(r, self.metrics.scale))
            });
        let cwd = self.cwd_of(focus);
        // Una terminal nueva: el lado que el proyecto tiene ahora, aunque el panel dividido abriera en otro. «Sueltas»
        // no tiene lado: la división de una pestaña suya (la de «Entrar», por ejemplo) abre en el del panel con foco.
        let lado = match &self.tabs[self.active].proyecto {
            ProyectoId::Sueltas => self.panes.get(&focus).and_then(|s| s.lado.clone()),
            proyecto => self.lado_de(proyecto),
        };
        match self.spawn(id, size, cwd, None, lado) {
            Ok(()) => {
                let tab = &mut self.tabs[self.active];
                tab.root = root;
                tab.focus = id;
                tab.zoom = false;
                self.layout_changed = true;
            }
            Err(err) => self.inform(format!("no se pudo abrir la shell: {err}"), CONFIRM_WINDOW),
        }
    }

    /// El panel con foco de la pestaña activa, si su shell no manda OSC 7.
    fn refresh_target(&mut self) -> Option<&mut Slot> {
        let focus = self.tabs.get(self.active)?.focus;
        self.panes
            .get_mut(&focus)
            .filter(|s| needs_refresh(s.pwd.as_deref()))
    }

    fn refreshes(&self) -> bool {
        self.tabs
            .get(self.active)
            .and_then(|t| self.panes.get(&t.focus))
            .is_some_and(|s| needs_refresh(s.pwd.as_deref()))
    }

    fn focused_slot(&self) -> Option<&Slot> {
        self.panes.get(&self.focused?)
    }

    pub fn send_to(&self, pane: Option<PaneId>, cmd: Cmd) {
        #[cfg(test)]
        if let Some(id) = pane {
            self.sent.borrow_mut().push((id, cmd.clone()));
        }
        if let Some(slot) = pane.and_then(|id| self.panes.get(&id)) {
            slot.pane.send(cmd);
        }
    }

    // --- El aspecto ---

    /// Pone el tema en todo: la interfaz (`recolorear`) y las terminales (`mandar_paleta`). Las dos van por separado
    /// para quien tenga que esperar entre una y otra (T14).
    pub fn cambiar_tema(&mut self, t: Tema) {
        self.recolorear(t);
        self.mandar_paleta();
    }

    /// Pone el tema solo en la interfaz. Lo ya dibujado se vuelve a dibujar solo: cada caché guarda con qué colores se
    /// dibujó. Las terminales abiertas siguen con su paleta hasta `mandar_paleta`; una nueva nace ya con la del tema.
    pub fn recolorear(&mut self, t: Tema) {
        look::poner_tema(t);
        self.iced = t.para_iced();
    }

    /// Le manda la paleta del tema activo a todas las terminales abiertas: a las locales por su hilo y a las de
    /// `tsuba-sesion` con un solo mensaje. La que ya la tiene no se vuelve a dibujar. El prompt va con ellas.
    pub fn mandar_paleta(&self) {
        self.vestir_prompt();
        let palette = look::tema().rejilla;
        for slot in self.panes.values() {
            if let Backend::Local(pane) = &slot.pane {
                pane.send(Cmd::SetPalette(palette));
            }
        }
        if let Terminals::Remote(session) = &self.terminals {
            session.set_palette(palette);
        }
    }

    /// El prompt de la shell, en los colores del tema (`prompt::escribir`). En este hilo, para que el último tema gane: son
    /// unos KB y nada más se espera al elegir uno. Las pruebas no lo escriben, como tampoco `tsuba.toml`.
    fn vestir_prompt(&self) {
        if cfg!(test) {
            return;
        }
        let destino = config::state_dir().join(prompt::ARCHIVO);
        if let Err(err) = prompt::escribir(&Self::molde_del_prompt(), &destino, &look::tema()) {
            eprintln!("tsuba: el prompt no siguió al tema: {err}");
        }
    }

    /// El molde de oh-my-posh: `~/.config/raccoon/prompt.omp.json`.
    fn molde_del_prompt() -> PathBuf {
        // Se queda en la carpeta de Raccoon hasta que el diseño «sin Raccoon» lo mueva.
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        home.join(".config/raccoon").join(prompt::ARCHIVO)
    }

    /// El tema con el que iced pinta lo que la app no pinta, en todas las ventanas.
    pub fn tema_iced(&self, _: window::Id) -> Theme {
        self.iced.clone()
    }

    /// Avisa en el pie que el tema guardado no se pudo poner. Hay un solo renglón: va junto con el aviso que haya.
    fn avisar_tema(&mut self) {
        let Some(fallo) = self.tema_fallido.take() else {
            return;
        };
        let aviso = unir(fallo.aviso(self.lang).lines());
        let text = match self.info.take() {
            Some(prev) => format!("{} · {aviso}", prev.text),
            None => aviso,
        };
        self.inform(text, CONFIG_NOTICE);
    }

    /// La opacidad con la que se dibujan la placa y los fondos de celda: `opacity`, que en un tema claro no baja de
    /// 0.94 (`tema::opacidad_efectiva`).
    pub fn opacidad(&self) -> f32 {
        opacidad_efectiva(&look::tema(), self.opacity)
    }

    // --- Geometría ---

    /// Donde van los paneles, en px lógicos de la ventana: ver `Chrome`.
    pub fn body(&self) -> Rect {
        self.chrome.body
    }

    /// Una celda en px lógicos: lo menos que mide un panel.
    pub fn min_cell(&self) -> (f32, f32) {
        let m = &self.metrics;
        (m.cell_w as f32 / m.scale, m.cell_h as f32 / m.scale)
    }

    pub(crate) fn grid_size(&self, r: Rect) -> GridSize {
        if self.window.width <= 0.0 || self.window.height <= 0.0 {
            let (cols, rows) = FALLBACK_GRID;
            return GridSize {
                cols,
                rows,
                cell_w: self.metrics.cell_w,
                cell_h: self.metrics.cell_h,
            };
        }
        self.metrics.grid_size((r.w, r.h))
    }

    /// Los paneles que se ven y su rect, ya en px físicos enteros: las hojas de la pestaña activa, o solo la que
    /// tiene zoom.
    pub fn visible(&self) -> Vec<(PaneId, Rect)> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Vec::new();
        };
        let body = self.cuerpo();
        let rects = if tab.zoom {
            vec![(tab.focus, body)]
        } else {
            tab.root.rects(body, self.min_cell())
        };
        rects
            .into_iter()
            .map(|(id, r)| (id, snap(r, self.metrics.scale)))
            .collect()
    }

    // --- Avisos y cursor ---

    pub(crate) fn inform(&mut self, text: String, for_: Duration) {
        self.info = Some(Info {
            text,
            until: Instant::now() + for_,
        });
    }

    pub fn blinks(&self) -> bool {
        self.window_focused
            && self
                .focused_slot()
                .and_then(|s| s.screen.cursor)
                .is_some_and(|c| c.blinking)
    }
}

/// Los despertares de los paneles. Crea el canal, se lo pasa a la app y luego manda un `Wake` por cada `()`.
fn wakes() -> impl Stream<Item = Message> {
    iced::stream::channel(1, async |mut out: mpsc::Sender<Message>| {
        let (tx, mut rx) = mpsc::unbounded();
        if out.send(Message::WakerReady(tx)).await.is_err() {
            return;
        }
        while rx.next().await.is_some() {
            if out.send(Message::Wake).await.is_err() {
                return;
            }
        }
    })
}

/// Lee la rama de `dir` en un hilo de tokio para lo que bloquea: un montaje lento o colgado (sshfs, SMB, NFS) no
/// congela la interfaz. Si el hilo falla, sin rama.
fn read_branch(dir: PathBuf) -> Task<Message> {
    Task::perform(
        async move {
            let at = dir.clone();
            let name = tokio::task::spawn_blocking(move || branch_of(&at))
                .await
                .ok()
                .flatten();
            (dir, name)
        },
        |(dir, name)| Message::Branch { dir, name },
    )
}

/// Un error de toml trae varias líneas con un recorte del archivo; el aviso es de una. Se quedan las que no son
/// del recorte, unidas con «·».
pub(crate) fn one_line(err: &str) -> String {
    let lineas = err.lines().map(str::trim);
    unir(lineas.filter(|l| !l.starts_with('|') && !l.contains(" | ")))
}

/// Las líneas que dicen algo, en un renglón, unidas con «·».
fn unir<'a>(lineas: impl Iterator<Item = &'a str>) -> String {
    let con_algo = lineas.map(str::trim).filter(|l| !l.is_empty());
    con_algo.collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tabs::tab_label;

    #[test]
    fn refresh_only_without_osc7() {
        assert!(needs_refresh(None));
        assert!(!needs_refresh(Some(Path::new("/x/tsuba"))));
    }

    #[test]
    fn label_after_refresh() {
        let home = Some(Path::new("/Users/ana"));
        let folder = Some(Path::new("/x/tsuba"));
        let nvim = || {
            Some(Title {
                text: "nvim".into(),
                by_program: true,
            })
        };
        // El programa sigue en primer plano: su título se queda.
        let kept = after_refresh(nvim(), false);
        assert_eq!(kept, nvim());
        assert_eq!(tab_label(None, kept.as_ref(), folder, home), "nvim");
        // La shell volvió al primer plano: se suelta y la pestaña vuelve a la carpeta.
        let dropped = after_refresh(nvim(), true);
        assert_eq!(dropped, None);
        assert_eq!(tab_label(None, dropped.as_ref(), folder, home), "tsuba");
        // Un título de la shell no cambia: ya no cuenta para la etiqueta.
        let shell = Some(Title {
            text: "javier@mac:~".into(),
            by_program: false,
        });
        assert_eq!(after_refresh(shell.clone(), true), shell);
        assert_eq!(after_refresh(None, true), None);
    }

    /// Una app sin pestañas en una ventana de 1200 × 800.
    pub(crate) fn app() -> App {
        let mut app = App::new().0;
        let _ = app.update(Message::Window(window::Event::Resized(Size::new(
            1200.0, 800.0,
        ))));
        app
    }

    /// Una app que arranca con `theme` en su configuración y `info` de aviso, y lo que dice el pie cuando ya se sabe
    /// que el sistema está en `lang`.
    fn arranca(theme: Option<&str>, info: Option<&str>, lang: &'static str) -> (App, String) {
        let dir = crate::temas::tests::carpeta(
            &format!("app-{theme:?}-{lang}"),
            &[
                ("aztlan.toml", crate::temas::tests::AZTLAN),
                ("roto.toml", crate::temas::tests::SIN_PRIMARY),
            ],
        );
        let mut cfg = config::Config::default();
        cfg.look.theme = theme.map(str::to_owned);
        let mut app = App::con(&cfg, info.map(str::to_owned), &dir).0;
        std::fs::remove_dir_all(&dir).unwrap();
        let _ = app.update(Message::DelSistema {
            lang,
            reducir: false,
        });
        let dice = app.info.as_ref().map(|i| i.text.clone());
        (app, dice.unwrap_or_default())
    }

    #[test]
    fn the_saved_theme_is_on_from_the_start() {
        let _hueso = look::tests::Hueso;
        let (app, dice) = arranca(Some("aztlan"), None, "es");
        let aztlan = Tema::de(&crate::tema::leer(crate::temas::tests::AZTLAN).unwrap());
        assert_eq!(look::tema(), aztlan);
        assert_eq!(app.ajustes.temas.elegido, "aztlan");
        assert_eq!(dice, "");
        assert_eq!(app.tema_iced(window::Id::unique()), aztlan.para_iced());
    }

    #[test]
    fn a_missing_theme_falls_back_to_hueso() {
        let _hueso = look::tests::Hueso;
        for (theme, lang, esperado) in [
            (None, "es", ""),
            (Some("hueso"), "es", ""),
            (Some("nada"), "es", "el tema «nada» no está · uso hueso"),
            (Some("nada"), "en", "theme “nada” not found · using hueso"),
            (
                Some("roto"),
                "es",
                "el tema «roto» no se pudo leer · uso hueso",
            ),
            (
                Some(""),
                "es",
                "[look] theme no es el nombre de un tema · uso hueso",
            ),
            // El aviso es de un renglón aunque el nombre traiga un salto de línea.
            (
                Some("na\nda"),
                "es",
                "el tema «na · da» no está · uso hueso",
            ),
            // Y entero aunque el nombre parezca el recorte de un error de toml.
            (Some("a | b"), "es", "el tema «a | b» no está · uso hueso"),
        ] {
            let (mut app, dice) = arranca(theme, None, lang);
            assert_eq!(look::tema(), Tema::hueso(), "{theme:?}");
            assert_eq!(app.ajustes.temas.elegido, "hueso", "{theme:?}");
            assert_eq!(app.tema_iced(window::Id::unique()), Theme::Dark);
            assert_eq!(dice, esperado, "{theme:?}");
            // Se avisa una vez.
            app.info = None;
            let _ = app.update(Message::DelSistema {
                lang,
                reducir: false,
            });
            assert!(app.info.is_none());
        }
        // Con otro aviso de la configuración van los dos.
        let (_, dice) = arranca(Some("nada"), Some("antes"), "es");
        assert_eq!(dice, "antes · el tema «nada» no está · uso hueso");
    }

    #[test]
    fn rename_ends_without_a_focused_input() {
        let mut app = app();
        let renaming = || Some((0, "api".to_owned()));

        app.renaming = renaming();
        let _ = app.update(Message::RenameCancel);
        assert_eq!(app.renaming, None, "Esc cancela");

        app.renaming = renaming();
        let _ = app.update(Message::RenameFocus(true));
        assert_eq!(app.renaming, renaming(), "con el foco sigue");
        let _ = app.update(Message::RenameFocus(false));
        assert_eq!(app.renaming, None, "sin el foco termina");

        // Elegir una pestaña, aunque sea la misma, también termina.
        app.renaming = renaming();
        let _ = app.update(Message::SelectTab(0));
        assert_eq!(app.renaming, None);
    }

    #[test]
    fn leaving_a_ficha_only_clears_its_own_hover() {
        let mut app = app();
        // De la ficha 2 a la 1 en un solo evento: la fila avisa la entrada a la 1 y después la salida de la 2.
        let _ = app.update(Message::HoverTab(2));
        let _ = app.update(Message::HoverTab(1));
        let _ = app.update(Message::LeaveTab(2));
        assert_eq!(app.hover, Some(1), "la salida de la 2 no borra la 1");
        // De la 1 a la 2: primero sale la 1 y luego entra la 2.
        let _ = app.update(Message::LeaveTab(1));
        assert_eq!(app.hover, None);
        let _ = app.update(Message::HoverTab(2));
        assert_eq!(app.hover, Some(2));
    }

    #[test]
    fn toml_error_fits_one_line() {
        let err = "/x/tsuba.toml: TOML parse error at line 1, column 2\n  |\n1 | [fnt]\n  |  ^^^\nunknown field `fnt`, expected `font`\n";
        assert_eq!(
            one_line(err),
            "/x/tsuba.toml: TOML parse error at line 1, column 2 · unknown field `fnt`, expected `font`"
        );
    }
}
