//! El idioma de la interfaz (spec principal 6.10) y «reducir movimiento» (G9).
//!
//! La interfaz sigue al sistema: español si está en español, inglés si no. Gana `LC_ALL`, luego `LC_MESSAGES`, luego
//! `LANG` y, en la Mac, `AppleLanguages`; sin ninguno, inglés. Leer `AppleLanguages` y «reducir movimiento» es correr
//! `defaults`: pasa una vez, en un hilo (`del_sistema`, `reducir_movimiento`), nunca en el de la interfaz. Mientras
//! tanto la interfaz usa lo que dicen las variables (`de_las_variables`).
//!
//! Los textos de la interfaz nueva (la capa partida, la ventana de ajustes, la barra de abajo y el panel del proyecto)
//! van en `CATALOGO`. Los kanji, las virtudes y las palabras fantasma no se traducen y no entran. Los textos de antes
//! siguen fijos: pasarlos al catálogo es otro plan.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// `(clave, español, inglés)`. `{n}` es un número, `{tema}` el nombre de un tema, `{err}` el motivo de un error,
/// `{teclas}` un atajo, `{os}` el sistema, `{q}` lo que se buscó, `{viejo}` y `{nuevo}` el nombre de un lado,
/// `{nombre}` el de un archivo y `{herramienta}` el de Claude o Codex, que pone quien lo usa.
const CATALOGO: &[(&str, &str, &str)] = &[
    // La ventana de ajustes: su título, el tooltip de la celda del riel y su acción en la paleta.
    ("ajustes", "Ajustes", "Settings"),
    // Las acciones de la paleta que agregó el plan 7.
    ("pr-del-proyecto", "PR del proyecto", "Project PRs"),
    (
        "issues-del-proyecto",
        "Issues del proyecto",
        "Project issues",
    ),
    // Los grupos y las secciones de la columna.
    ("cuentas", "Cuentas", "Accounts"),
    ("permisos", "Permisos", "Permissions"),
    ("aspecto", "Aspecto", "Appearance"),
    ("teclado", "Teclado", "Keyboard"),
    ("agentes", "Agentes", "Agents"),
    ("temas", "Temas", "Themes"),
    ("fuente", "Fuente", "Font"),
    ("atajos", "Atajos", "Shortcuts"),
    ("lados", "Lados", "Sides"),
    ("buscar-ajustes", "Buscar ajustes…", "Search settings…"),
    ("estado", "Estado", "Status"),
    ("llega-mas-adelante", "Llega más adelante", "Coming later"),
    (
        "pega-el-token",
        "Pega el token y Enter",
        "Paste the token and press Enter",
    ),
    // La sección Temas.
    (
        "cuantos-temas",
        "{n} temas + hueso de fábrica · los tuyos en ~/.config/tsuba/themes",
        "{n} themes + built-in hueso · yours in ~/.config/tsuba/themes",
    ),
    (
        "solo-hueso",
        "hueso de fábrica · ~/.config/tsuba/themes no tiene temas",
        "built-in hueso · no themes in ~/.config/tsuba/themes",
    ),
    ("oscuros", "Oscuros", "Dark"),
    ("claros", "Claros", "Light"),
    ("no-se-pudo-leer", "no se pudo leer", "couldn't be read"),
    ("opacidad", "Opacidad", "Opacity"),
    ("desenfoque", "Desenfoque", "Blur"),
    (
        "desenfoque-de-atras",
        "de lo que se ve detrás",
        "of what shows behind",
    ),
    ("por-ciento", "{n} %", "{n}%"),
    (
        "opacidad-de-la-placa",
        "de la placa · el texto no cambia",
        "of the plate · text stays solid",
    ),
    (
        "opacidad-en-claros",
        "en temas claros, mín. {n} %",
        "min. {n}% in light themes",
    ),
    (
        "un-color-ajustado",
        "1 color de este tema se acercó a la tinta para leerse",
        "1 color in this theme moved toward the ink to be readable",
    ),
    (
        "colores-ajustados",
        "{n} colores de este tema se acercaron a la tinta para leerse",
        "{n} colors in this theme moved toward the ink to be readable",
    ),
    (
        "de-la-rejilla",
        "la de la rejilla · se guarda en tsuba.toml",
        "the grid's own · saved in tsuba.toml",
    ),
    ("tamano", "Tamaño", "Size"),
    (
        "no-se-guardo",
        "no se pudo guardar en tsuba.toml · {err}",
        "couldn't save to tsuba.toml · {err}",
    ),
    // La sección Atajos: los grupos, los nombres (`bindings::tabla`) y lo demás (`ajustes/atajos.rs`).
    ("pestanas", "Pestañas", "Tabs"),
    ("paneles", "Paneles", "Panes"),
    ("proyecto", "Proyecto", "Project"),
    ("github", "GitHub", "GitHub"),
    ("app", "App", "App"),
    (
        "prefijo",
        "Prefijo {teclas}, luego",
        "Prefix {teclas}, then",
    ),
    ("nueva", "Nueva", "New"),
    ("ir-a-la", "Ir a la 1–9", "Go to 1–9"),
    ("siguiente", "Siguiente", "Next"),
    ("anterior", "Anterior", "Previous"),
    ("mover-antes", "Mover antes", "Move earlier"),
    ("mover-despues", "Mover después", "Move later"),
    ("cerrar-el-panel", "Cerrar el panel", "Close the pane"),
    (
        "dividir-a-la-derecha",
        "Dividir a la derecha",
        "Split right",
    ),
    ("dividir-abajo", "Dividir abajo", "Split down"),
    ("mover-el-foco", "Mover el foco", "Move focus"),
    (
        "limpiar-lo-que-paso",
        "Limpiar lo que pasó",
        "Clear scrollback",
    ),
    ("copiar", "Copiar", "Copy"),
    ("pegar", "Pegar", "Paste"),
    (
        "seleccionar-el-panel",
        "Seleccionar el panel",
        "Select the pane",
    ),
    // El menú de la Mac (`menu.rs`).
    ("menu-acerca", "Acerca de Tsuba", "About Tsuba"),
    ("menu-ajustes", "Ajustes…", "Settings…"),
    ("menu-servicios", "Servicios", "Services"),
    ("menu-ocultar", "Ocultar Tsuba", "Hide Tsuba"),
    ("menu-ocultar-otros", "Ocultar otros", "Hide Others"),
    ("menu-mostrar-todo", "Mostrar todo", "Show All"),
    ("menu-salir", "Salir de Tsuba", "Quit Tsuba"),
    ("menu-archivo", "Archivo", "File"),
    ("menu-pestana", "Pestaña nueva", "New Tab"),
    ("menu-carpeta", "Abrir carpeta…", "Open Folder…"),
    ("menu-pagina", "Abrir página…", "Open Page…"),
    ("menu-edicion", "Edición", "Edit"),
    ("menu-ver", "Ver", "View"),
    (
        "menu-proyectos",
        "Proyectos y worktrees",
        "Projects and Worktrees",
    ),
    ("menu-ventana", "Ventana", "Window"),
    ("menu-siguiente", "Pestaña siguiente", "Next Tab"),
    ("menu-anterior", "Pestaña anterior", "Previous Tab"),
    (
        "menu-mover-antes",
        "Mover la pestaña antes",
        "Move Tab Earlier",
    ),
    (
        "menu-mover-despues",
        "Mover la pestaña después",
        "Move Tab Later",
    ),
    ("menu-zoom", "Zoom al panel", "Zoom the Pane"),
    ("menu-ayuda", "Ayuda", "Help"),
    ("menu-atajos", "Todos los atajos", "All Shortcuts"),
    ("cajon", "Cajón", "Drawer"),
    ("panel-del-proyecto", "Panel del proyecto", "Project panel"),
    ("worktrees", "Worktrees", "Worktrees"),
    ("panel-del-agente", "Panel del agente", "Agent panel"),
    ("uso-de-los-agentes", "Uso de los agentes", "Agent usage"),
    ("plan-del-agente", "Plan del agente", "Agent plan"),
    (
        "buscar-cualquier-cosa",
        "Buscar cualquier cosa",
        "Search anything",
    ),
    ("salir", "Salir", "Quit"),
    ("zoom", "Zoom", "Zoom"),
    ("cerrar", "Cerrar", "Close"),
    ("nombrar-la-pestana", "Nombrar la pestaña", "Rename the tab"),
    // Lo que se le contesta a un agente (`pagina/agente.rs`). «pagina», «captura», «texto» y «consola» son del comando.
    (
        "agente-abierta",
        "La abrí en el explorador de tu pestaña. Revísala con «captura» antes de avisar.",
        "Opened in your tab's browser. Check it with “captura” before saying it is ready.",
    ),
    (
        "agente-sigue-cargando",
        "La abrí, pero sigue cargando. Dale un momento antes de pedir «captura».",
        "Opened, but it is still loading. Give it a moment before asking for “captura”.",
    ),
    (
        "agente-escondida",
        "La actualicé. La persona escondió el explorador y así se queda; no insistas.",
        "Updated. The person hid the browser and it stays hidden; do not insist.",
    ),
    (
        "agente-en-el-navegador",
        "La abrí en el navegador del sistema.",
        "Opened in the system browser.",
    ),
    (
        "agente-en-linux",
        "En Linux no hay explorador: «pagina» solo abre el navegador. No hay captura, texto ni consola.",
        "There is no built-in browser on Linux: “pagina” only opens the system one. No captura, texto or consola.",
    ),
    (
        "agente-sin-panel",
        "No conozco ese panel: su pestaña se cerró, o es de otra Tsuba. Corre el comando en un panel abierto.",
        "That pane is unknown: its tab was closed, or it belongs to another Tsuba. Run the command in an open pane.",
    ),
    (
        "agente-fue",
        "Tsuba está en ese panel.",
        "Tsuba is at that pane.",
    ),
    (
        "agente-ocupada",
        "La persona está usando el explorador de esta pestaña, y no se lo cambio. No insistas: dale la ruta o la dirección para que la abra con ⌘+clic.",
        "The person is using this tab's browser, so it was left alone. Do not insist: give them the path or address to open with ⌘+click.",
    ),
    (
        "agente-de-la-persona",
        "Esa página es de la persona y no la puedes ver. Para enseñar lo tuyo, vuelve a abrirlo con «pagina».",
        "That page is the person's, and you cannot see it. To show yours, open it again with “pagina”.",
    ),
    (
        "agente-nada-abierto",
        "No hay nada abierto en esta pestaña. Abre algo primero: tsuba-agentes pagina <archivo o dirección>.",
        "Nothing is open in this tab. Open something first: tsuba-agentes pagina <file or address>.",
    ),
    (
        "agente-no-cargo",
        "No cargó: {motivo}. Corrígelo y vuelve a abrirla.",
        "It did not load: {motivo}. Fix it and open it again.",
    ),
    (
        "agente-no-existe",
        "No existe ese archivo. Una ruta relativa cuenta desde donde corres el comando; una dirección va entera, con https://.",
        "That file does not exist. A relative path starts where you run the command; an address goes whole, with https://.",
    ),
    (
        "agente-carpeta",
        "Es una carpeta. Di qué archivo abrir.",
        "That is a folder. Say which file to open.",
    ),
    (
        "agente-solo-paginas",
        "Solo abro páginas, archivos .html o .htm. Lo demás que uses (CSS, imágenes, JS), ponlo en su carpeta.",
        "Only pages can be opened: .html or .htm files. Put whatever else it uses (CSS, images, JS) in its folder.",
    ),
    (
        "agente-enlace-duro",
        "Ese archivo tiene más de un nombre en el disco (un enlace duro), y no lo abro. Abre una copia.",
        "That file has more than one name on disk (a hard link), so it was not opened. Open a copy.",
    ),
    (
        "agente-esquema",
        "Solo se abren archivos y direcciones http o https. Si es un archivo, da su ruta.",
        "Only files and http or https addresses can be opened. If it is a file, give its path.",
    ),
    (
        "agente-cambio",
        "La página cambió mientras la veía. Vuelve a pedirlo.",
        "The page changed while it was being read. Ask again.",
    ),
    (
        "agente-no-se-ve",
        "La página no contestó. Espera un momento y vuelve a pedirlo; si sigue igual, revisa «consola».",
        "The page did not answer. Wait a moment and ask again; if it stays the same, check “consola”.",
    ),
    (
        "agente-no-ha-llegado",
        "La página todavía no carga. Espera un momento y vuelve a pedirlo.",
        "The page has not loaded yet. Wait a moment and ask again.",
    ),
    (
        "agente-no-se-guardo",
        "No pude guardar la captura. Revisa el espacio en disco.",
        "The capture could not be saved. Check the disk space.",
    ),
    (
        "agente-no-contesta",
        "Tsuba no contestó a tiempo. Vuelve a intentarlo.",
        "Tsuba did not answer in time. Try again.",
    ),
    (
        "agente-pedido-roto",
        "El pedido llegó incompleto o es demasiado largo. Vuelve a intentarlo con una ruta más corta.",
        "The request arrived incomplete or is too long. Try again with a shorter path.",
    ),
    (
        "agente-otra-version",
        "No entendí el pedido: el comando es de otra versión de Tsuba. Usa el de la app, «{ruta}», o quita lo de antes \
         en Ajustes → Agentes.",
        "The request was not understood: the command is from another version of Tsuba. Use the app's, “{ruta}”, or \
         remove the old setup in Settings → Agents.",
    ),
    // El explorador (`pagina.rs`).
    ("pagina", "Explorador", "Browser"),
    (
        "pagina-direccion",
        "Escribe una dirección",
        "Type an address",
    ),
    ("pagina-nada", "Nada abierto.", "Nothing open."),
    ("pagina-desde", "Desde la terminal", "From the terminal"),
    ("pagina-clic", "⌘ + clic", "⌘ + click"),
    ("pagina-una", "Una dirección", "An address"),
    ("pagina-arriba", "arriba, y Enter", "above, then Enter"),
    ("pagina-elegir", "Elegir archivo…", "Choose file…"),
    ("pagina-no-contesta", "No contesta.", "No answer."),
    ("pagina-sitio", "Sitio", "Site"),
    ("pagina-motivo", "Motivo", "Reason"),
    ("pagina-volver", "Volver", "Go back"),
    ("pagina-otro-archivo", "otro archivo", "another file"),
    (
        "pagina-fuera",
        "está fuera de su carpeta",
        "it is outside its folder",
    ),
    ("pagina-reintentar", "Reintentar", "Try again"),
    // Los motivos (`pagina::Motivo`).
    (
        "pagina-nadie-escucha",
        "nadie escucha ahí",
        "nothing is listening there",
    ),
    (
        "pagina-sin-sitio",
        "ese sitio no existe",
        "that site does not exist",
    ),
    ("pagina-sin-internet", "no hay internet", "you are offline"),
    ("pagina-tardo", "tardó demasiado", "it took too long"),
    (
        "pagina-se-corto",
        "se cortó la conexión",
        "the connection dropped",
    ),
    (
        "pagina-insegura",
        "su conexión no es segura",
        "its connection is not secure",
    ),
    (
        "pagina-sin-archivo",
        "el archivo ya no está",
        "the file is gone",
    ),
    (
        "pagina-se-cerro",
        "la página se cerró sola",
        "the page closed on its own",
    ),
    (
        "pagina-no-se-pudo",
        "no se pudo abrir",
        "it could not be opened",
    ),
    (
        "pagina-no-es",
        "eso no es una dirección ni un archivo",
        "that is not an address or a file",
    ),
    (
        "pagina-no-existe",
        "no encontré ese archivo",
        "that file was not found",
    ),
    (
        "tambien-dividen",
        "% y \" también dividen, como en tmux",
        "% and \" also split, as in tmux",
    ),
    (
        "los-de-raccoon",
        "{os} · los de Raccoon · {teclas} abre esta sección",
        "{os} · same as Raccoon · {teclas} opens this section",
    ),
    ("filtrar-atajos", "Filtrar atajos…", "Filter shortcuts…"),
    (
        "ningun-atajo",
        "Ningún atajo con «{q}»",
        "No shortcut matches “{q}”",
    ),
    // La barra de abajo (`status.rs`). `{t}` es cuánto, como «2 min».
    ("ahora", "ahora", "now"),
    ("hace", "hace {t}", "{t} ago"),
    ("listo", "Listo", "Done"),
    // La tarjeta del plan del agente.
    ("plan", "Plan", "Plan"),
    ("empezo-hace", "empezó hace {t}", "started {t} ago"),
    ("empezo-ahora", "empezó ahora", "started now"),
    ("desde-hace", "desde hace {t}", "for {t}"),
    ("desde-ahora", "desde ahora", "since now"),
    ("sin-avance", "sin avance hace {t}", "no progress for {t}"),
    ("permiso", "permiso", "permission"),
    ("respuesta", "respuesta", "answer"),
    ("sesion", "sesión", "sign-in"),
    ("faltan", "Faltan", "Left"),
    ("hechas", "Hechas", "Done"),
    ("agentes-rotulo", "Agentes", "Agents"),
    ("y-mas", "y {n} más", "and {n} more"),
    (
        "solo-la-actual",
        "Solo la tarea actual",
        "Current task only",
    ),
    ("ver-las-hechas", "Ver las {n} hechas", "Show the {n} done"),
    // El tablero del taisho (`taisho_vista.rs`). `{plan}` es el nombre de un plan, o `el-taisho`.
    ("el-taisho", "El taisho", "The taisho"),
    ("un-plan", "1 plan", "1 plan"),
    ("n-planes", "{n} planes", "{n} plans"),
    ("contexto", "contexto", "context"),
    ("queda", "queda {n} %", "{n}% left"),
    ("sin-avisos", "sin avisos", "no updates"),
    // En qué anda un plan. `{tarea}` es el nombre de una de las suyas.
    ("construye", "Construye: {tarea}", "Building: {tarea}"),
    ("en-revision", "En revisión: {tarea}", "In review: {tarea}"),
    ("corrige", "Corrige: {tarea}", "Fixing: {tarea}"),
    ("detenida", "Detenida: {tarea}", "Blocked: {tarea}"),
    ("sigue", "Sigue: {tarea}", "Next: {tarea}"),
    ("hecha", "Hecha: {tarea}", "Last done: {tarea}"),
    ("termino", "Terminó", "Finished"),
    ("pide-permiso", "Te pide un permiso", "Asks for permission"),
    ("pregunta", "Te hizo una pregunta", "Asked you a question"),
    (
        "pide-sesion",
        "Te pide iniciar sesión",
        "Asks you to sign in",
    ),
    (
        "te-espera-hace",
        "{plan} te espera hace {t}.",
        "{plan} has been waiting for {t}.",
    ),
    (
        "te-espera",
        "{plan} te espera.",
        "{plan} is waiting for you.",
    ),
    (
        "te-esperan",
        "{plan} y {n} más te esperan.",
        "{plan} and {n} more are waiting for you.",
    ),
    (
        "preparando-el-relevo",
        "Preparando el relevo.",
        "Preparing the handoff.",
    ),
    (
        "esperando-al-nuevo",
        "Esperando al agente nuevo.",
        "Waiting for the new agent.",
    ),
    (
        "esperando-a",
        "Esperando a {agente}.",
        "Waiting for {agente}.",
    ),
    // La lista del relevo. `{n}` es el contexto que tiene libre un agente.
    (
        "a-quien-el-mando",
        "¿A quién le paso el mando?",
        "Who takes command?",
    ),
    ("agente-nuevo", "Agente nuevo", "New agent"),
    ("n-libre", "{n} % libre", "{n}% free"),
    ("trabajando", "trabajando", "working"),
    ("pasar-el-mando", "Pasar el mando", "Hand over command"),
    // Los agentes de un plan y su hilo (`agentes_vista.rs`). `{t}` es cuánto, como «6 min»; `{n}`, tokens como «210 k».
    ("el-hilo", "El hilo", "The thread"),
    ("n-mensajes", "{n} mensajes", "{n} messages"),
    ("n-tok", "{n} tok", "{n} tok"),
    ("t-quieto", "{t} quieto", "{t} idle"),
    // El plan con un agente quieto, y lo que dice la última línea del tablero. `{agente}` es su papel.
    ("quieto", "quieto", "idle"),
    (
        "quieto-uno",
        "{plan}: {agente} lleva {t} quieto.",
        "{plan}: {agente} has been idle for {t}.",
    ),
    (
        "quietos",
        "{n} agentes llevan rato quietos.",
        "{n} agents have been idle for a while.",
    ),
    // La pastilla del tablero (`status.rs`): cuántos agentes trabajan y cuántos están quietos.
    ("un-agente", "1 agente", "1 agent"),
    ("n-agentes", "{n} agentes", "{n} agents"),
    ("un-quieto", "1 quieto", "1 idle"),
    ("n-quietos", "{n} quietos", "{n} idle"),
    ("encargo", "Encargo", "Brief"),
    ("informe", "Informe", "Report"),
    (
        "sin-informe",
        "Todavía no entrega su informe.",
        "No report yet.",
    ),
    (
        "tomo-el-mando-hace",
        "Tomó el mando hace {t}.",
        "Took command {t} ago.",
    ),
    (
        "tomo-el-mando-ahora",
        "Tomó el mando ahora.",
        "Took command just now.",
    ),
    (
        "nada-te-espera",
        "Nada te espera.",
        "Nothing is waiting for you.",
    ),
    // La campana del riel (`rail.rs`): cuántos avisos esperan; sin ninguno, `nada-te-espera`.
    (
        "un-aviso-espera",
        "1 aviso te espera.",
        "1 notice is waiting for you.",
    ),
    (
        "n-avisos-esperan",
        "{n} avisos te esperan.",
        "{n} notices are waiting for you.",
    ),
    (
        "mientras-no-estabas",
        "mientras no estabas",
        "while you were away",
    ),
    // El panel fijo del proyecto (`panel_vista.rs`). `{agente}` es su nombre y `{rama}`, la de su worktree.
    ("agente-en", "{agente} en {rama}", "{agente} in {rama}"),
    ("nuevo", "Nuevo", "New"),
    ("rama", "Rama", "Branch"),
    ("aqui", "aquí", "here"),
    ("leyendo", "leyendo…", "reading…"),
    ("limpio", "limpio", "clean"),
    ("un-cambio", "1 cambio", "1 change"),
    ("n-cambios", "{n} cambios", "{n} changes"),
    ("mesa", "Mesa", "Workspace"),
    ("abrir-mesa", "Abrir la mesa", "Open the desk"),
    ("guardar-mesa", "Guardar como está", "Save as is"),
    ("todo-abierto", "todo abierto", "all open"),
    ("falta-una", "falta 1", "1 missing"),
    ("faltan-n", "faltan {n}", "{n} missing"),
    (
        "sin-mesa",
        "Se guarda al dejar el proyecto.",
        "Saved when you leave the project.",
    ),
    ("comandos", "Comandos", "Commands"),
    (
        "leyendo-comandos",
        "Leyendo los comandos…",
        "Reading the commands…",
    ),
    (
        "sin-comandos",
        "Salen del README, de package.json, de composer.json o de Cargo.toml cuando existan.",
        "They come from the README, package.json, composer.json or Cargo.toml when they exist.",
    ),
    // La capa partida.
    (
        "no-contesto",
        "GitHub no contestó.",
        "GitHub didn't respond.",
    ),
    ("reintentar", "Reintentar", "Retry"),
    // Lo que falta del cuerpo de un issue o de un PR.
    ("sigue-en-github", "Sigue en GitHub.", "More on GitHub."),
    ("hace-s", "hace {n} s", "{n}s ago"),
    ("hace-min", "hace {n} min", "{n} min ago"),
    ("hace-h", "hace {n} h", "{n}h ago"),
    // La ficha de la barra de un panel cuyo lado ya no está en la lista.
    ("lado-quitado", "sin lado", "no side"),
    // El nombre del lado por omisión mientras la persona no le ponga otro.
    ("lado-omision", "Trabajo", "Work"),
    // Ajustes → Lados (`ajustes/lados.rs`): el rótulo, el subtítulo y lo que dice cada lado. La llave de API es la de
    // Codex, que no se ve mientras `lados::MOSTRAR_CODEX` sea falso.
    (
        "lados-rotulo",
        "Una cuenta por proyecto",
        "One account per project",
    ),
    (
        "lados-sub",
        "Con qué cuenta trabaja cada proyecto.",
        "Which account each project works with.",
    ),
    ("lado-por-omision", "por omisión", "default"),
    ("lado-proyectos", "Proyectos", "Projects"),
    ("sin-sesion", "sin sesión", "signed out"),
    (
        "lado-roto",
        "{nombre} dejó de compartirse",
        "{nombre} is no longer shared",
    ),
    ("llave-de-api", "llave de API", "API key"),
    // En el lado por omisión, los proyectos cuyo lado ya no está en la lista: abren en él.
    (
        "lado-huerfano",
        "1 proyecto apunta a un lado que ya no está",
        "1 project points to a side that's gone",
    ),
    (
        "lado-huerfanos",
        "{n} proyectos apuntan a un lado que ya no está",
        "{n} projects point to a side that's gone",
    ),
    // Lo que se hace en Ajustes → Lados: los botones, la pregunta de quitar un lado (`{viejo}` es el que se quita y
    // `{nuevo}` el de por omisión), el lado nuevo, el nombre de la pestaña de entrar o de cambiar de cuenta (tras el
    // kanji y el nombre del lado) y lo que se dice si no se pudo escribir.
    (
        "lado-entrar",
        "Entrar a {herramienta}",
        "Sign in to {herramienta}",
    ),
    (
        "lado-entrar-pestana",
        "entrar a {herramienta}",
        "sign in to {herramienta}",
    ),
    ("lado-cambiar-cuenta", "Cambiar cuenta", "Switch account"),
    (
        "lado-cambiar-pestana",
        "cambiar cuenta de {herramienta}",
        "switch {herramienta} account",
    ),
    ("lado-editar-md", "Editar CLAUDE.md", "Edit CLAUDE.md"),
    ("lado-quitar", "Quitar lado", "Remove side"),
    (
        "lado-quitar-pregunta",
        "¿Quitar {viejo}? {n} proyectos pasan a {nuevo}. Su carpeta se queda.",
        "Remove {viejo}? {n} projects move to {nuevo}. Its folder stays.",
    ),
    (
        "lado-quitar-pregunta-uno",
        "¿Quitar {viejo}? 1 proyecto pasa a {nuevo}. Su carpeta se queda.",
        "Remove {viejo}? 1 project moves to {nuevo}. Its folder stays.",
    ),
    ("quitar", "Quitar", "Remove"),
    ("cancelar", "Cancelar", "Cancel"),
    ("lado-nuevo", "+ Nuevo lado", "+ New side"),
    // El selector de Ajustes → Lados: en qué lado abren los proyectos que todavía no están en la lista.
    (
        "lado-nacen",
        "Los proyectos nuevos nacen en",
        "New projects start in",
    ),
    ("lado-nombre", "Nombre", "Name"),
    ("crear", "Crear", "Create"),
    ("volver-a-leer", "Volver a leer", "Read again"),
    ("lado-reenlazar", "Volver a compartir", "Share again"),
    (
        "lado-no-se-guardo",
        "no se pudo cambiar los lados: {err}",
        "couldn't change the sides: {err}",
    ),
    // El lado en la hoja «Nombre y cara»: su rótulo, lo que dice debajo (sin Codex mientras `lados::MOSTRAR_CODEX` sea
    // falso) y el aviso de las terminales que siguen en el lado de antes.
    ("lado-rotulo", "LADO", "SIDE"),
    (
        "lado-pista",
        "Claude entra con la cuenta del lado. Vale para las terminales que abras después.",
        "Claude signs in with the side's account. It applies to the terminals you open next.",
    ),
    (
        "lado-pista-codex",
        "Claude y Codex entran con la cuenta del lado. Vale para las terminales que abras después.",
        "Claude and Codex sign in with the side's account. It applies to the terminals you open next.",
    ),
    (
        "lado-sigue",
        "1 terminal sigue en {viejo}.",
        "1 terminal is still on {viejo}.",
    ),
    (
        "lado-siguen",
        "{n} terminales siguen en {viejo}.",
        "{n} terminals are still on {viejo}.",
    ),
    (
        "lado-se-queda",
        "Se queda como está hasta que la cierres; las nuevas abren en {nuevo}. La memoria y las conversaciones de \
         este proyecto están en los dos lados.",
        "It stays as it is until you close it; new ones open on {nuevo}. This project's memory and conversations \
         are on both sides.",
    ),
    (
        "lado-se-quedan",
        "Se quedan como están hasta que las cierres; las nuevas abren en {nuevo}. La memoria y las conversaciones \
         de este proyecto están en los dos lados.",
        "They stay as they are until you close them; new ones open on {nuevo}. This project's memory and \
         conversations are on both sides.",
    ),
    // El tema de `[look] theme` que no se pudo poner al arrancar (`temas::Fallo`).
    (
        "tema-sin-nombre",
        "[look] theme no es el nombre de un tema · uso hueso",
        "[look] theme is not a theme name · using hueso",
    ),
    (
        "tema-no-esta",
        "el tema «{tema}» no está · uso hueso",
        "theme “{tema}” not found · using hueso",
    ),
    (
        "tema-no-se-lee",
        "el tema «{tema}» no se pudo leer · uso hueso",
        "couldn't read theme “{tema}” · using hueso",
    ),
    // Los avisos flotantes (`avisos/vista.rs`): el rótulo de cada clase, que va tras su kanji, «Ir» (su «›» va aparte y
    // no se traduce) y «+N». Cuánto hace va con «ahora» y «hace», los de la barra de abajo.
    ("permiso-rotulo", "PERMISO", "PERMISSION"),
    ("pregunta-rotulo", "PREGUNTA", "QUESTION"),
    ("termino-rotulo", "TERMINÓ", "FINISHED"),
    ("ir", "Ir", "Go"),
    ("ir-al-panel", "Ir al panel", "Go to pane"),
    ("mas-permiso", "+{n} permiso", "+{n} permission"),
    ("mas-permisos", "+{n} permisos", "+{n} permissions"),
    ("mas-pregunta", "+{n} pregunta", "+{n} question"),
    ("mas-preguntas", "+{n} preguntas", "+{n} questions"),
    ("mas-termino", "+{n} terminó", "+{n} finished"),
    ("mas-terminos", "+{n} terminaron", "+{n} finished"),
    // La frase de un Terminó que crece sin nota (`avisos/vista.rs`), la del grabado que le tocó. Traducciones nuestras
    // de textos antiguos: estoico, Marco Aurelio (Meditaciones IV.3), Séneca (Cartas a Lucilio 1.1) y Epicteto
    // (Enquiridión 1); kabuto, Musashi (Go Rin no Sho, el Agua y la Tierra) y el Hagakure (II); hoplita, Plutarco
    // (Dichos de espartanos: Leónidas, una madre espartana y Agesilao).
    (
        "frase-estoico-1",
        "El universo es cambio; la vida, opinión.",
        "The universe is change; life is opinion.",
    ),
    (
        "frase-estoico-2",
        "Todo es ajeno; solo el tiempo es nuestro.",
        "All else is another's; only time is ours.",
    ),
    (
        "frase-estoico-3",
        "Unas cosas dependen de nosotros; otras no.",
        "Some things are up to us; others are not.",
    ),
    (
        "frase-kabuto-1",
        "Mil días de práctica forjan; diez mil pulen.",
        "A thousand days forge; ten thousand polish.",
    ),
    (
        "frase-kabuto-2",
        "No hagas nada que no sirva.",
        "Do nothing that is of no use.",
    ),
    (
        "frase-kabuto-3",
        "No hay más que el propósito de este instante.",
        "There is only the purpose of this moment.",
    ),
    ("frase-hoplita-1", "Ven y tómalas.", "Come and take them."),
    (
        "frase-hoplita-2",
        "Vuelve con el escudo, o sobre él.",
        "Come back with your shield, or on it.",
    ),
    (
        "frase-hoplita-3",
        "Estos son los muros de Esparta.",
        "These are the walls of Sparta.",
    ),
    // Los vistazos de la app (`vistazo.rs`): la carpeta, la rama, la cuenta y el avance bajo el contexto. `{nombre}` es
    // el de un proyecto y `{total}`, cuántas tareas tiene su plan.
    ("vistazo-proyecto", "Panel del proyecto", "Project panel"),
    ("vistazo-carpeta", "Carpeta", "Folder"),
    ("una-pestana", "1 pestaña", "1 tab"),
    ("n-pestanas", "{n} pestañas", "{n} tabs"),
    ("abrir-en-finder", "Abrir en Finder", "Open in Finder"),
    ("abrir-la-carpeta", "Abrir la carpeta", "Open the folder"),
    (
        "comandos-del-proyecto",
        "Comandos del proyecto",
        "Project commands",
    ),
    (
        "agentes-del-proyecto",
        "Agentes en este proyecto",
        "Agents in this project",
    ),
    (
        "vistazo-worktrees",
        "Worktrees del proyecto",
        "Project worktrees",
    ),
    ("nuevo-worktree", "+ nuevo worktree", "+ new worktree"),
    (
        "ver-en-el-cajon",
        "Ver los {n} en el cajón",
        "See all {n} in the drawer",
    ),
    (
        "vistazo-cuenta",
        "Cuenta de este proyecto",
        "This project's account",
    ),
    (
        "vive-en-este-lado",
        "{nombre} vive en este lado",
        "{nombre} lives on this side",
    ),
    ("tarea-de", "{n} de {total}", "{n} of {total}"),
    // Lo que dice un worktree en el vistazo de la rama, como el cajón (`cajon::dice_de_wt`).
    ("wt-pide-permiso", "pide permiso", "asks permission"),
    ("wt-termino", "terminó", "finished"),
    ("wt-fallo", "falló", "failed"),
    ("wt-en-espera", "en espera", "idle"),
    ("abrir-el-plan", "Abrir el plan", "Open the plan"),
    ("abrir-el-tablero", "Abrir el tablero", "Open the board"),
    ("tareas", "tareas", "tasks"),
    // Lo que copia un programa de la terminal (OSC 52, `notice::vista_de_copia`). `{texto}` es lo copiado, ya recortado;
    // `{atajo}` el que deshace o permite, y `{quien}` el panel que pide copiar.
    ("copia-lineas", "({n} líneas)", "({n} lines)"),
    // `Action::Deshacer`: no está en el buscador, pero toda acción tiene nombre (`finder::name`).
    ("deshacer-la-copia", "Deshacer la copia", "Undo the copy"),
    (
        "copia-hecha",
        "Un programa copió «{texto}» · {atajo} deshace",
        "A program copied «{texto}» · {atajo} undoes",
    ),
    (
        "copia-pide",
        "«{quien}» quiere copiar «{texto}» · {atajo} para permitir",
        "«{quien}» wants to copy «{texto}» · {atajo} to allow",
    ),
];

/// El texto de `clave` en `lang` («es» o «en»; otro cuenta como inglés). Una clave que no está es un error del código,
/// pero no tumba nada: sale la clave cruda, que se ve en la interfaz (R-32).
pub fn t(lang: &str, clave: &'static str) -> &'static str {
    match CATALOGO.iter().find(|(k, _, _)| *k == clave) {
        Some((_, es, _)) if lang == "es" => es,
        Some((_, _, en)) => en,
        None => clave,
    }
}

/// El idioma de la interfaz, `"es"` o `"en"`. Gana el primero que haya de `LC_ALL`, `LC_MESSAGES` y `LANG` (uno vacío
/// es como si no estuviera, como en POSIX) y, si ninguno, el primero de `AppleLanguages` (`apple` es lo que imprime
/// `defaults read -g AppleLanguages`). Cualquier `es*` es español; lo demás, inglés.
pub fn del_entorno(
    lc_all: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
    apple: Option<&str>,
) -> &'static str {
    let elegido = [lc_all, lc_messages, lang]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|v| !v.is_empty())
        .or_else(|| apple.and_then(primero_de_apple));
    match elegido {
        Some(v) if v.starts_with("es") => "es",
        _ => "en",
    }
}

/// El primer idioma de la lista que imprime `defaults`: `(\n    "es-MX",\n    "en-MX"\n)` da `es-MX`.
fn primero_de_apple(salida: &str) -> Option<&str> {
    salida
        .split([',', '\n'])
        .map(|s| s.trim().trim_matches(['(', ')', '"']).trim())
        .find(|s| !s.is_empty())
}

/// Lo que dicen las variables, sin `AppleLanguages`: no corre nada, así que sirve en el hilo de la interfaz mientras
/// llega `del_sistema`.
pub fn de_las_variables() -> &'static str {
    let var = |k| std::env::var(k).ok();
    del_entorno(
        var("LC_ALL").as_deref(),
        var("LC_MESSAGES").as_deref(),
        var("LANG").as_deref(),
        None,
    )
}

/// El idioma del sistema, con `AppleLanguages` en la Mac. Corre `defaults` (solo si las variables no deciden) la
/// primera vez y lo recuerda: lo llaman el hilo de arranque de la app y el vigía de cada plugin, y sale el mismo para
/// todos. Bloquea: nunca en el hilo de la interfaz.
pub fn del_sistema() -> &'static str {
    static IDIOMA: OnceLock<&'static str> = OnceLock::new();
    IDIOMA.get_or_init(|| {
        let var = |k| std::env::var(k).ok();
        let (lc_all, lc_messages, lang) = (var("LC_ALL"), var("LC_MESSAGES"), var("LANG"));
        let deciden = [&lc_all, &lc_messages, &lang]
            .iter()
            .any(|v| v.as_deref().is_some_and(|v| !v.trim().is_empty()));
        let apple = (cfg!(target_os = "macos") && !deciden)
            .then(|| defaults(&["read", "-g", "AppleLanguages"]))
            .flatten();
        del_entorno(
            lc_all.as_deref(),
            lc_messages.as_deref(),
            lang.as_deref(),
            apple.as_deref(),
        )
    })
}

/// «Reducir movimiento» de la Mac (G9): `defaults read com.apple.universalaccess reduceMotion`. Sin la llave (nunca se
/// tocó) es que no. En Linux, `false`: ahí lo dice `[look] reduce_motion`. Bloquea: nunca en el hilo de la interfaz.
pub fn reducir_movimiento() -> bool {
    cfg!(target_os = "macos")
        && reducir_de(defaults(&["read", "com.apple.universalaccess", "reduceMotion"]).as_deref())
}

/// Lo que imprime `defaults` de un booleano: `1` es que sí.
fn reducir_de(salida: Option<&str>) -> bool {
    salida.is_some_and(|s| s.trim() == "1")
}

/// Lo que imprime `defaults` con `args`, si terminó bien.
fn defaults(args: &[&str]) -> Option<String> {
    let out = Command::new("defaults")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solo `LANG`.
    fn con_lang(lang: &str) -> &'static str {
        del_entorno(None, None, Some(lang), None)
    }

    #[test]
    fn spanish_variants_are_es() {
        for v in ["es_MX.UTF-8", "es-419", "es", "es_ES@euro"] {
            assert_eq!(con_lang(v), "es", "{v}");
        }
        // Y en `AppleLanguages`, como la imprime `defaults`.
        let apple = "(\n    \"es-419\",\n    \"en-MX\"\n)\n";
        assert_eq!(del_entorno(None, None, None, Some(apple)), "es");
    }

    #[test]
    fn everything_else_is_en() {
        for v in [
            "en_US.UTF-8",
            "C",
            "POSIX",
            "fr_FR.UTF-8",
            "pt_BR",
            "C.UTF-8",
        ] {
            assert_eq!(con_lang(v), "en", "{v}");
        }
        // Sin nada, inglés; una variable vacía es como si no estuviera.
        assert_eq!(del_entorno(None, None, None, None), "en");
        assert_eq!(del_entorno(Some(""), Some(" "), Some(""), None), "en");
        // `AppleLanguages` con inglés primero, aunque traiga español después.
        let apple = "(\n    \"en-MX\",\n    \"es-MX\"\n)\n";
        assert_eq!(del_entorno(None, None, None, Some(apple)), "en");
        assert_eq!(del_entorno(None, None, None, Some("()")), "en");
    }

    #[test]
    fn lc_all_wins() {
        assert_eq!(
            del_entorno(Some("en_US.UTF-8"), Some("es_MX"), Some("es_MX"), None),
            "en"
        );
        assert_eq!(
            del_entorno(Some("es_MX.UTF-8"), Some("en_US"), Some("en_US"), None),
            "es"
        );
        // Luego `LC_MESSAGES`, luego `LANG`, luego `AppleLanguages`.
        assert_eq!(del_entorno(None, Some("es_MX"), Some("en_US"), None), "es");
        assert_eq!(
            del_entorno(Some(""), Some("en_US"), Some("es_MX"), None),
            "en"
        );
        assert_eq!(
            del_entorno(None, None, Some("en_US"), Some("(\"es-MX\")")),
            "en"
        );
        assert_eq!(del_entorno(None, None, Some(""), Some("(\"es-MX\")")), "es");
    }

    #[test]
    fn every_key_has_both_languages() {
        let mut vistas = std::collections::HashSet::new();
        for &(clave, es, en) in CATALOGO {
            assert!(vistas.insert(clave), "«{clave}» está dos veces");
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "«{clave}»");
            assert_eq!(t("es", clave), es);
            assert_eq!(t("en", clave), en);
            // Lo que no es «es» es inglés.
            assert_eq!(t("fr", clave), en);
            // Lo que se llena va en los dos o en ninguno.
            for hueco in [
                "{n}", "{t}", "{tema}", "{err}", "{agente}", "{rama}", "{teclas}", "{os}", "{q}",
                "{plan}", "{viejo}", "{nuevo}", "{nombre}", "{texto}", "{atajo}", "{quien}",
            ] {
                assert_eq!(es.contains(hueco), en.contains(hueco), "«{clave}»");
            }
        }
    }

    #[test]
    fn kanji_and_ghost_words_do_not_translate() {
        let es_kanji = |c: char| matches!(c, '\u{3000}'..='\u{9fff}' | '\u{f900}'..='\u{faff}');
        for &(clave, es, en) in CATALOGO {
            for s in [clave, es, en] {
                for palabra in ["NEXUS", "LOGOS", "CHROMA", "CLAVIS", "LIMES"] {
                    assert!(!s.contains(palabra), "{s}");
                }
                assert!(!s.chars().any(es_kanji), "{s}");
            }
        }
    }

    #[test]
    fn a_missing_key_is_a_bug() {
        // Sin pánico: la clave cruda, en los dos idiomas.
        assert_eq!(t("es", "no-existe"), "no-existe");
        assert_eq!(t("en", "no-existe"), "no-existe");
    }

    #[test]
    fn reduced_motion_is_a_one() {
        assert!(reducir_de(Some("1\n")));
        assert!(!reducir_de(Some("0\n")));
        // Sin la llave, `defaults` falla: no.
        assert!(!reducir_de(None));
    }
}
