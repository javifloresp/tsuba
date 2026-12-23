//! Los textos de los campos del pie, del uso en el panel del proyecto y de las secciones Claude, Codex y Agentes de los
//! ajustes, en español y en inglés (spec principal 6.10). El idioma llega en el `hello` de la app; los kanji y las
//! palabras fantasma («LOGOS», «SIGNUM», «LICENTIA») no se traducen y no entran aquí. También la hoja del consumo
//! (⌘⇧U), lo que hacen los agentes de un plan, lo que dice el `claude` mínimo, lo que lee Claude al empezar
//! (`inicio`) y la línea de comandos (el uso, `instalar` y `desinstalar`, con lo que dicen de `settings.json`). Los
//! demás textos del plugin todavía van solo en español.

use std::fmt;
use std::io;

/// `(clave, español, inglés)`. Lo que va entre llaves lo pone quien lo usa: `{n}` es un número; `{t}`, una antigüedad o
/// una hora; `{dir}`, una carpeta; `{f}`, un archivo; `{v}`, lo que dura una ventana; `{dia}` y `{mes}`, sus nombres;
/// `{usd}`, dinero; `{p}`, un proyecto; `{arg}`, el argumento de lo que hace un agente (un comando, un archivo);
/// `{agente}`, su nombre («Claude Code»); `{version}`, la de Tsuba; `{e}`, un evento de los hooks de Claude Code;
/// `{col}`, una columna; `{s}`, un renglón de un archivo; `{k}`, una clave del JSON; `{err}`, el error del sistema.
const CATALOGO: &[(&str, &str, &str)] = &[
    // El estado del agente, en el pie.
    ("trabajando", "Trabajando", "Working"),
    ("pide-permiso", "Pide permiso", "Needs permission"),
    (
        "espera-respuesta",
        "Espera tu respuesta",
        "Waiting for your answer",
    ),
    (
        "espera-sesion",
        "Espera que inicies sesión",
        "Waiting for you to sign in",
    ),
    ("listo", "Listo", "Done"),
    ("error", "Error", "Error"),
    ("en-reposo", "En reposo", "Idle"),
    (
        "raccoon",
        "Raccoon también pregunta",
        "Raccoon is asking too",
    ),
    // Los avisos flotantes: sus botones y lo que dicen sin título. «siempre» ya es el de los ajustes, con comillas.
    ("si", "Sí", "Yes"),
    ("siempre-boton", "Siempre", "Always"),
    ("no", "No", "No"),
    ("aprobar", "Aprobar", "Approve"),
    ("seguir-planeando", "Seguir planeando", "Keep planning"),
    ("aprobar-plan", "¿Apruebas el plan?", "Approve the plan?"),
    (
        "se-detuvo-error",
        "Se detuvo con un error",
        "Stopped with an error",
    ),
    // Lo que Claude lee cuando, desde el aviso, la persona sigue planeando.
    (
        "seguir-planeando-razon",
        "La persona quiere seguir planeando.",
        "The person wants to keep planning.",
    ),
    // El uso, en el panel del proyecto.
    ("uso", "Uso", "Usage"),
    ("hoy", "Hoy", "Today"),
    ("semana-titulo", "Semana", "Week"),
    ("costo", "Costo", "Cost"),
    ("tokens", "Tokens", "Tokens"),
    (
        "tiempo-con-agentes",
        "Tiempo con agentes",
        "Time with agents",
    ),
    ("commits", "Commits", "Commits"),
    (
        "sin-agentes",
        "Ningún agente ha trabajado aquí esta semana.",
        "No agent has worked here this week.",
    ),
    // La cuenta y sus límites.
    ("cuenta-y-limites", "Cuenta y límites", "Account and limits"),
    ("leido", "leído {t}", "read {t}"),
    ("ultimo-rollout", "último rollout {t}", "last rollout {t}"),
    (
        "sub-claude",
        "Tu cuenta y tus límites, sin preguntarle a nadie.",
        "Your account and your limits, without asking anyone.",
    ),
    (
        "sub-codex",
        "Tus límites de Codex, de sus propios archivos.",
        "Your Codex limits, from its own files.",
    ),
    (
        "leyendo-locales",
        "Leyendo archivos locales",
        "Reading local files",
    ),
    ("leyendo", "Leyendo {dir}", "Reading {dir}"),
    ("sin-red", "SIN RED", "NO NETWORK"),
    // Los límites.
    ("limites", "Límites", "Limits"),
    ("sin-datos", "sin datos aún", "no data yet"),
    ("limite-de", "Límite de {v}", "{v} limit"),
    ("esta-semana", "Esta semana", "This week"),
    ("por-ciento", "{n} %", "{n}%"),
    ("se-reinicia", "se reinicia {t}", "resets {t}"),
    ("se-reinicio", "se reinició {t}", "reset {t}"),
    // Los renglones.
    ("cuenta", "Cuenta", "Account"),
    ("sin-nombre", "sin nombre", "no name"),
    (
        "sin-sesion-claude",
        "sin sesión de Claude",
        "no Claude session",
    ),
    ("llave", "llave de API", "API key"),
    ("modelo", "Modelo", "Model"),
    ("se-lee-de", "Se lee de", "Read from"),
    ("consulta", "Consulta en línea", "Online lookup"),
    ("nunca", "nunca", "never"),
    (
        "otras-cuentas",
        "Otras cuentas · lo último que se leyó",
        "Other accounts · last read",
    ),
    ("semana", "semana {n} %", "week {n}%"),
    ("y-mas", "y {n} más", "and {n} more"),
    // Los botones.
    ("abrir", "Abrir {dir}", "Open {dir}"),
    ("sin-carpeta", "No existe {dir}", "{dir} doesn't exist"),
    ("releer", "Volver a leer", "Read again"),
    // La sección Agentes. En la caja de lo de antes caben 49 letras por renglón.
    ("agentes", "Agentes", "Agents"),
    (
        "permisos-agentes",
        "Permisos de los agentes",
        "Agent permissions",
    ),
    (
        "sub-permisos",
        "Contestar sin dejar lo que estás viendo.",
        "Answer without leaving what you're looking at.",
    ),
    (
        "contesta-paneles",
        "Tsuba contesta en sus paneles",
        "Tsuba answers in its panes",
    ),
    (
        "sin-plugin",
        "No encuentro el plugin de Tsuba",
        "Tsuba's plugin isn't there",
    ),
    (
        "queda-antes",
        "Quedó lo de antes en Claude Code",
        "The old setup is still in Claude Code",
    ),
    (
        "ajeno",
        "Tsuba no puede cambiar este archivo",
        "Tsuba can't change this file",
    ),
    (
        "antes-no-pude",
        "No pude quitarlo todo: queda lo de abajo",
        "Couldn't remove it all: what's left is below",
    ),
    (
        "hooks-apagados",
        "Claude Code tiene los hooks apagados",
        "Claude Code has hooks turned off",
    ),
    (
        "queda-linea",
        "Quité lo demás; la línea de estado la cambiaste tú",
        "Removed the rest; you changed the status line",
    ),
    ("espera", "Espera", "Wait"),
    (
        "espera-nota",
        "luego pregunta en la terminal",
        "then it asks in the terminal",
    ),
    ("siempre", "«Siempre»", "“Always”"),
    (
        "siempre-una",
        "regla desde que abriste Tsuba",
        "rule since you opened Tsuba",
    ),
    (
        "siempre-nota",
        "reglas desde que abriste Tsuba",
        "rules since you opened Tsuba",
    ),
    (
        "siempre-titulo",
        "«Siempre» desde que abriste Tsuba",
        "“Always” since you opened Tsuba",
    ),
    ("quitar-antes", "Quitar lo de antes", "Remove the old setup"),
    (
        "antes-nota",
        "se respalda antes; fuera de Tsuba ya nada cambia",
        "backed up first; nothing changes outside Tsuba anymore",
    ),
    (
        "antes-nota-copia",
        "se respalda antes; la copia sigue mientras la llamen",
        "backed up first; the copy stays while it's called",
    ),
    ("linea", "Línea de estado", "Status line"),
    ("linea-tsuba", "la lee Tsuba", "read by Tsuba"),
    ("linea-claude", "la de Claude Code", "Claude Code's own"),
    (
        "sin-cargar",
        "no cargó lo de Tsuba",
        "didn't load Tsuba",
    ),
    (
        "sin-cargar-nota",
        "corre claude update, o abre el panel de nuevo",
        "run claude update, or open the pane again",
    ),
    ("raccoon-pregunta", "también pregunta", "asks too"),
    (
        "raccoon-nota",
        "Si los dos preguntan, contesta en cualquiera.",
        "If both ask, answer in either one.",
    ),
    (
        "raccoon-dos",
        "ya pregunta · serían dos",
        "already asks · there'd be two",
    ),
    ("fuera", "Fuera de Tsuba", "Outside Tsuba"),
    ("nada-de-tsuba", "nada de Tsuba", "nothing from Tsuba"),
    ("permisos", "Permisos", "Permissions"),
    ("en-terminal", "en la terminal", "in the terminal"),
    ("preguntas", "Preguntas", "Questions"),
    ("en-tsuba", "en Tsuba", "in Tsuba"),
    (
        "antes-quita",
        "// esto se quita de {f}",
        "// this goes from {f}",
    ),
    (
        "antes-skills",
        "// y esto, a los respaldos:",
        "// and these, to the backups:",
    ),
    (
        "antes-mueve",
        "// esto va a los respaldos:",
        "// these go to the backups:",
    ),
    (
        "antes-quedo",
        "// lo quité; quedó en los respaldos:",
        "// removed; it's in the backups:",
    ),
    (
        "antes-quedo-parte",
        "// lo que sí quité quedó en los respaldos:",
        "// what I did remove is in the backups:",
    ),
    (
        "antes-copia-linea",
        "// {f} se queda: la llama la línea de estado",
        "// {f} stays: the status line calls it",
    ),
    (
        "antes-copia-hook",
        "// {f} se queda: la llama un hook {e}",
        "// {f} stays: a {e} hook calls it",
    ),
    (
        "antes-copia-ilegible",
        "// {f} se queda: no sé leer settings.json",
        "// {f} stays: can't read settings.json",
    ),
    (
        "antes-a-medias",
        "// quedó a medias: {f}",
        "// partly left: {f}",
    ),
    // La antigüedad.
    ("hace-s", "hace {n} s", "{n}s ago"),
    ("hace-min", "hace {n} min", "{n} min ago"),
    ("hace-h", "hace {n} h", "{n}h ago"),
    ("hace-dia", "hace 1 día", "1 day ago"),
    ("hace-dias", "hace {n} días", "{n} days ago"),
    // Cuándo se reinicia un límite.
    ("a-las", "a las {t}", "at {t}"),
    ("el-dia", "el {dia}", "on {dia}"),
    ("el-fecha", "el {n} de {mes}", "on {mes} {n}"),
    ("el-fecha-corta", "el {n} {mes}", "on {mes} {n}"),
    ("domingo", "domingo", "Sunday"),
    ("lunes", "lunes", "Monday"),
    ("martes", "martes", "Tuesday"),
    ("miercoles", "miércoles", "Wednesday"),
    ("jueves", "jueves", "Thursday"),
    ("viernes", "viernes", "Friday"),
    ("sabado", "sábado", "Saturday"),
    ("enero", "enero", "January"),
    ("febrero", "febrero", "February"),
    ("marzo", "marzo", "March"),
    ("abril", "abril", "April"),
    ("mayo", "mayo", "May"),
    ("junio", "junio", "June"),
    ("julio", "julio", "July"),
    ("agosto", "agosto", "August"),
    ("septiembre", "septiembre", "September"),
    ("octubre", "octubre", "October"),
    ("noviembre", "noviembre", "November"),
    ("diciembre", "diciembre", "December"),
    // La hoja del consumo. Los kanji de los rótulos («日 · Por día») los pone consumo.rs.
    ("consumo-rotulo", "CONSUMO", "USAGE"),
    ("consumo-hoy", "Hoy", "Today"),
    ("consumo-semana", "Semana", "Week"),
    ("consumo-mes", "Mes", "Month"),
    ("consumo-titulo-hoy", "hoy", "today"),
    (
        "consumo-titulo-semana",
        "los últimos 7 días",
        "the last 7 days",
    ),
    (
        "consumo-titulo-mes",
        "los últimos 30 días",
        "the last 30 days",
    ),
    ("consumo-gasto", "Gasto", "Spent"),
    ("consumo-tokens", "Tokens", "Tokens"),
    ("consumo-con-agente", "Con agente", "With agent"),
    ("consumo-sesiones-rotulo", "Sesiones", "Sessions"),
    ("consumo-vs-ayer", "vs. ayer", "vs. yesterday"),
    (
        "consumo-vs-semana",
        "vs. semana previa",
        "vs. previous week",
    ),
    ("consumo-vs-mes", "vs. mes previo", "vs. previous month"),
    ("consumo-por-hora", "Por hora", "By hour"),
    ("consumo-por-dia", "Por día", "By day"),
    (
        "consumo-prom-hora",
        "prom. {usd} por hora",
        "avg. {usd} an hour",
    ),
    ("consumo-prom-dia", "prom. {usd} al día", "avg. {usd} a day"),
    ("consumo-sin-uso", "sin uso", "no use"),
    ("consumo-pico", "pico · {t} · {usd}", "peak · {t} · {usd}"),
    ("consumo-hora", "{n} h", "{n} h"),
    // Las fechas: «jue 3 dic» / «Thu Dec 3», «mar 8» / «Tue 8» y «15 nov» / «Nov 15».
    ("consumo-fecha", "{dia} {n} {mes}", "{dia} {mes} {n}"),
    ("consumo-dia-n", "{dia} {n}", "{dia} {n}"),
    ("consumo-n-mes", "{n} {mes}", "{mes} {n}"),
    ("consumo-por-proyecto", "Por proyecto", "By project"),
    ("consumo-mas", "+{n} más", "+{n} more"),
    ("consumo-por-lado", "Por lado", "By side"),
    // El lado por omisión sin nombre propio, como `lado-omision` de la app: un mismo lado no se llama distinto.
    ("consumo-lado-omision", "Trabajo", "Work"),
    // La tabla y su pie.
    ("consumo-col-proyecto", "proyecto", "project"),
    ("consumo-col-rama", "rama", "branch"),
    ("consumo-col-titulo", "título", "title"),
    ("consumo-col-modelo", "modelo", "model"),
    ("consumo-col-duracion", "duración", "duration"),
    ("consumo-col-tokens", "tokens", "tokens"),
    ("consumo-sesion", "1 sesión", "1 session"),
    ("consumo-sesiones", "{n} sesiones", "{n} sessions"),
    ("consumo-sin-costo", "{n} sin costo", "{n} unpriced"),
    ("consumo-sesion-de", "1 sesión de {p}", "1 session in {p}"),
    (
        "consumo-sesiones-de",
        "{n} sesiones de {p}",
        "{n} sessions in {p}",
    ),
    ("consumo-quitar-filtro", "quitar filtro ×", "clear filter ×"),
    (
        "consumo-no-se-muestran",
        "{n} sesiones más no se muestran; el total las cuenta.",
        "{n} more sessions aren't shown; the total counts them.",
    ),
    (
        "consumo-ninguna",
        "Ninguna sesión en este rango.",
        "No sessions in this range.",
    ),
    (
        "consumo-leyendo",
        "Leyendo las sesiones…",
        "Reading the sessions…",
    ),
    // Días y meses cortos («mar» es martes y marzo: de ahí el `d-` y el `m-`).
    ("consumo-d-dom", "dom", "Sun"),
    ("consumo-d-lun", "lun", "Mon"),
    ("consumo-d-mar", "mar", "Tue"),
    ("consumo-d-mie", "mié", "Wed"),
    ("consumo-d-jue", "jue", "Thu"),
    ("consumo-d-vie", "vie", "Fri"),
    ("consumo-d-sab", "sáb", "Sat"),
    ("consumo-m-ene", "ene", "Jan"),
    ("consumo-m-feb", "feb", "Feb"),
    ("consumo-m-mar", "mar", "Mar"),
    ("consumo-m-abr", "abr", "Apr"),
    ("consumo-m-may", "may", "May"),
    ("consumo-m-jun", "jun", "Jun"),
    ("consumo-m-jul", "jul", "Jul"),
    ("consumo-m-ago", "ago", "Aug"),
    ("consumo-m-sep", "sep", "Sep"),
    ("consumo-m-oct", "oct", "Oct"),
    ("consumo-m-nov", "nov", "Nov"),
    ("consumo-m-dic", "dic", "Dec"),
    // Los agentes de un plan, por dentro: qué hace cada uno y su papel.
    ("verbo-corre", "corre {arg}", "runs {arg}"),
    ("verbo-lee", "lee {arg}", "reads {arg}"),
    ("verbo-escribe", "escribe {arg}", "writes {arg}"),
    ("verbo-busca", "busca {arg}", "searches {arg}"),
    ("verbo-encarga", "encarga {arg}", "briefs {arg}"),
    ("verbo-manda", "le escribe a {arg}", "messages {arg}"),
    ("verbo-entrega", "entrega su informe", "hands in its report"),
    ("verbo-usa", "usa {arg}", "uses {arg}"),
    ("espera-algo", "espera {arg}", "waiting on {arg}"),
    ("termino-con", "terminó: {arg}", "done: {arg}"),
    ("termino-solo", "terminó", "done"),
    ("sesion", "sesión", "session"),
    ("agente", "agente", "agent"),
    // Los vistazos de las piezas del pie.
    (
        "vistazo-ctx-rotulo",
        "Contexto y avance",
        "Context and progress",
    ),
    ("vistazo-ctx-titulo", "Contexto", "Context"),
    ("vistazo-ctx-usado", "contexto usado", "context used"),
    ("vistazo-queda", "queda {n} %", "{n}% left"),
    ("vistazo-modelo-rotulo", "Modelo del agente", "Agent model"),
    (
        "vistazo-ventana-ctx",
        "ventana de contexto",
        "context window",
    ),
    ("vistazo-modelo", "modelo", "model"),
    ("vistazo-en-esta-sesion", "en esta sesión", "this session"),
    (
        "vistazo-pista-modelo",
        "Una sesión de {agente} en la terminal.",
        "A {agente} session in the terminal.",
    ),
    ("vistazo-limites-rotulo", "Consumo", "Usage"),
    (
        "vistazo-limites-titulo",
        "Límites de la cuenta",
        "Account limits",
    ),
    ("vistazo-ventana-de", "ventana de {v}", "{v} window"),
    ("vistazo-semana", "semana", "week"),
    ("vistazo-se-renueva", "se renueva", "renews"),
    ("vistazo-gasto-rotulo", "Gasto", "Spent"),
    (
        "vistazo-gasto-titulo",
        "{usd} en esta sesión",
        "{usd} this session",
    ),
    ("vistazo-hoy", "hoy", "today"),
    ("vistazo-esta-semana", "esta semana", "this week"),
    (
        "vistazo-proyecto-hoy",
        "este proyecto, hoy",
        "this project, today",
    ),
    ("vistazo-abrir-consumo", "Abrir el consumo", "Open usage"),
    // El `claude` mínimo de los paneles, en una línea de la terminal: `{v}` y `{min}` son versiones de Claude Code,
    // `{f}` un archivo y `{err}` el error del sistema.
    (
        "claude-viejo",
        "Tsuba: Claude Code {v} no carga el plugin de Tsuba (hace falta {min} o más); actualízalo con `claude update`.",
        "Tsuba: Claude Code {v} does not load the Tsuba plugin ({min} or later is needed); update it with `claude update`.",
    ),
    (
        "sin-claude",
        "Tsuba: no encuentro `claude` en el PATH fuera de las carpetas de Tsuba.",
        "Tsuba: there is no `claude` in the PATH outside Tsuba's folders.",
    ),
    (
        "claude-no-corre",
        "Tsuba: no pude correr {f}: {err}",
        "Tsuba: could not run {f}: {err}",
    ),
    // El panel del agente de Claude Code, cuando no se sabe dónde está su transcripción.
    (
        "sin-transcripcion",
        "Claude Code no ha dicho dónde guarda su transcripción: abre Claude Code con `claude` en un panel de Tsuba.",
        "Claude Code hasn't said where it keeps its transcript: open Claude Code with `claude` in a Tsuba pane.",
    ),
    // Lo que lee Claude al empezar cada sesión en un panel (`inicio`, el `SessionStart` del plugin): `{version}` es la
    // de Tsuba, y debajo del segundo van sus novedades.
    (
        "inicio-contexto",
        "Esta sesión corre en un panel de Tsuba, la terminal donde la persona trabaja con sus agentes. Tus permisos y \
         tus preguntas también puede contestarlos en Tsuba. Tsuba trae tres skills; ofrécelos cuando vengan al caso, \
         sin insistir: tsuba:avance, al correr un plan de varias tareas, para que la persona vea en qué va; \
         tsuba:taisho, cuando haya más de un plan que correr o te pida dirigirlos; tsuba:pagina, para enseñarle un \
         boceto, un HTML o un servidor local a un lado de su terminal.",
        "This session runs in a Tsuba pane, the terminal where the person works with their agents. They can also \
         answer your permission requests and your questions in Tsuba. Tsuba has three skills; offer them when they \
         fit, without insisting: tsuba:avance, when you run a plan with several tasks, so the person sees how it is \
         going; tsuba:taisho, when there is more than one plan to run or they ask you to lead them; tsuba:pagina, to \
         show them a sketch, an HTML file or a local server beside their terminal.",
    ),
    (
        "inicio-novedades",
        "Novedades de Tsuba {version} (no las anuncies; úsalas si vienen al caso):",
        "What's new in Tsuba {version} (do not announce it; use it if it comes up):",
    ),
    // La línea de comandos. El uso, cuando no entiende lo que se le pide.
    (
        "uso-comandos",
        "uso: tsuba-agentes [linea -- '<comando>' | claude <args…> | pide | pregunta | contestada | dentro | inicio | \
         avance --plan <id> | taisho --mando <id> | pagina <qué> | ir <panel> | desinstalar]
  sin argumentos corre como el plugin «agentes» de Tsuba (lo arranca la app)
  linea: envuelve la línea de estado de Claude Code; guarda su uso y corre el comando con el mismo stdin; sin comando,
    corre la línea que tendría Claude Code sin Tsuba (la del proyecto o la de la carpeta de Claude)
  claude: el `claude` de los paneles de Tsuba; corre el de verdad con la línea de estado de Tsuba
  pide: el hook de permisos de Claude Code; dentro de Tsuba la pregunta se contesta en el panel del agente
  pregunta: el hook de las preguntas y los planes de Claude Code; dentro de Tsuba se contestan en el aviso
  contestada: el hook que avisa que una de esas preguntas ya se contestó en la terminal
  dentro: el hook de lo que hacen los agentes por dentro; solo dentro de Tsuba
  inicio: el hook del inicio de cada sesión; le presenta Tsuba a Claude y sus novedades
  los hooks con --plugin los llama el plugin de Tsuba; si queda la instalación de antes, la dejan contestar
  avance: dice en qué va un plan; `tsuba-agentes avance` solo explica cómo
  taisho: dice quién dirige unos planes y pasa el mando; `tsuba-agentes taisho` solo explica cómo
  pagina: abre un archivo o una dirección en el explorador de tu pestaña; `tsuba-agentes pagina` solo explica cómo
  ir: trae Tsuba al frente en ese panel; es para la barra del escritorio
  desinstalar: quita lo de antes fuera de Tsuba (la línea de estado envuelta, los hooks, los skills y la copia de
    ~/.local/bin), como «Quitar lo de antes» en los ajustes; muestra lo que quita y pregunta",
        "usage: tsuba-agentes [linea -- '<command>' | claude <args…> | pide | pregunta | contestada | dentro | inicio \
         | avance --plan <id> | taisho --mando <id> | pagina <what> | ir <pane> | desinstalar]
  with no arguments it runs as Tsuba's «agentes» plugin (the app starts it)
  linea: wraps Claude Code's status line; saves its usage and runs the command with the same stdin; with no command,
    runs the line Claude Code would have without Tsuba (the project's or the one in Claude's folder)
  claude: the `claude` of Tsuba's panes; runs the real one with Tsuba's status line
  pide: Claude Code's permission hook; inside Tsuba the request is answered in the agent panel
  pregunta: the hook for Claude Code's questions and plans; inside Tsuba they're answered in the notice
  contestada: the hook that says one of those questions was already answered in the terminal
  dentro: the hook for what agents do inside; only inside Tsuba
  inicio: the hook at the start of each session; introduces Tsuba and what's new to Claude
  hooks with --plugin are called by Tsuba's plugin; while the old setup is there, they let it answer
  avance: says how a plan is going; `tsuba-agentes avance` alone explains how
  taisho: says who leads some plans and hands over command; `tsuba-agentes taisho` alone explains how
  pagina: opens a file or an address in your tab's browser; `tsuba-agentes pagina` alone explains how
  ir: brings Tsuba to the front at that pane; it is for the desktop's bar
  desinstalar: removes the old setup outside Tsuba (the wrapped status line, the hooks, the skills and the copy in
    ~/.local/bin), like “Remove the old setup” in Settings; shows what it removes and asks",
    ),
    (
        "instalar-ya-no",
        "Ya no hace falta: Tsuba se carga sola en sus paneles.",
        "No longer needed: Tsuba loads itself in its panes.",
    ),
    (
        "sin-carpeta-claude",
        "No sé dónde está la carpeta de Claude: no hay CLAUDE_CONFIG_DIR ni HOME.",
        "I don't know where Claude's folder is: there's no CLAUDE_CONFIG_DIR or HOME.",
    ),
    (
        "desinstalar-nada",
        "No quedó nada de antes: no hay nada que quitar.",
        "Nothing is left from the old setup: nothing to remove.",
    ),
    (
        "desinstalar-nada-mio",
        "No queda nada que yo pueda quitar.",
        "Nothing is left that I can remove.",
    ),
    (
        "no-cambie-settings",
        "No cambié settings.json.",
        "I didn't change settings.json.",
    ),
    (
        "desinstalar-mueve",
        "A los respaldos de Tsuba ({dir}), sin borrar nada:",
        "To Tsuba's backups ({dir}), nothing deleted:",
    ),
    ("aplicar", "¿Aplicar? [s/N]", "Apply? [y/N]"),
    ("no-cambie", "No cambié nada.", "Nothing changed."),
    (
        "desinstalar-listo",
        "Listo. Lo de antes quedó en los respaldos:",
        "Done. The old setup is in the backups:",
    ),
    (
        "desinstalar-a-medias",
        "Quedó a medias en su lugar: {f}",
        "Partly left in place: {f}",
    ),
    (
        "desinstalar-no-pude",
        "No pude quitarlo todo: {err}",
        "Couldn't remove it all: {err}",
    ),
    // El cambio en settings.json, renglón por renglón.
    (
        "cambia-esto",
        "Cambia esto; lo demás queda igual:",
        "This changes; everything else stays the same:",
    ),
    ("cambio-antes", "antes:", "before:"),
    ("cambio-despues", "después:", "after:"),
    ("se-agrega-final", "se agrega al final:", "added at the end:"),
    ("se-agrega", "se agrega:", "added:"),
    ("se-quita", "se quita:", "removed:"),
    ("nada-que-cambiar", "No hay nada que cambiar.", "Nothing to change."),
    (
        "linea-con-claves",
        "La línea de estado es la de Tsuba, pero tiene claves que Tsuba no puso: no la quito. Bórrala a mano si ya no \
         la quieres.",
        "The status line is Tsuba's, but it has keys Tsuba didn't put there: I'm leaving it. Delete it by hand if you \
         don't want it anymore.",
    ),
    (
        "linea-ajena",
        "La línea de estado no es la que dejó Tsuba (cambió después de instalar, o nunca se instaló): no la toco.",
        "The status line isn't the one Tsuba left (it changed after installing, or was never installed): I'm not \
         touching it.",
    ),
    // Lo que no deja leer o cambiar settings.json.
    (
        "enlace-roto",
        "{f} es un enlace a {dir}, que no existe: no lo toco. Crea ese archivo o corrige el enlace.",
        "{f} is a link to {dir}, which doesn't exist: I'm not touching it. Create that file or fix the link.",
    ),
    ("no-puedo-leer", "No puedo leer {f}: {err}", "Can't read {f}: {err}"),
    (
        "json-invalido",
        "el JSON no es válido en la línea {n}, columna {col} («{s}»)",
        "the JSON isn't valid at line {n}, column {col} (“{s}”)",
    ),
    ("json-no-objeto", "no es un objeto JSON", "it isn't a JSON object"),
    ("json-ilegible", "no pude leer el JSON", "couldn't read the JSON"),
    (
        "json-sin-clave",
        "no encontré `{k}` en el JSON",
        "couldn't find `{k}` in the JSON",
    ),
    (
        "json-sin-tocar",
        "no pude hacer el cambio sin tocar lo demás del archivo",
        "couldn't make the change without touching the rest of the file",
    ),
    (
        "copia-distinta",
        "la copia en los respaldos no quedó igual al original",
        "the copy in the backups didn't match the original",
    ),
    (
        "archivo-cambio",
        "el archivo cambió mientras preguntaba; corre el comando otra vez",
        "the file changed while I was asking; run the command again",
    ),
];

/// Los días por su `tm_wday` y los meses por su `tm_mon`, como claves del catálogo.
pub const DIAS: [&str; 7] = [
    "domingo",
    "lunes",
    "martes",
    "miercoles",
    "jueves",
    "viernes",
    "sabado",
];
pub const MESES: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];

/// Los mismos, cortos: los de la hoja del consumo.
pub const DIAS_CORTOS: [&str; 7] = [
    "consumo-d-dom",
    "consumo-d-lun",
    "consumo-d-mar",
    "consumo-d-mie",
    "consumo-d-jue",
    "consumo-d-vie",
    "consumo-d-sab",
];
pub const MESES_CORTOS: [&str; 12] = [
    "consumo-m-ene",
    "consumo-m-feb",
    "consumo-m-mar",
    "consumo-m-abr",
    "consumo-m-may",
    "consumo-m-jun",
    "consumo-m-jul",
    "consumo-m-ago",
    "consumo-m-sep",
    "consumo-m-oct",
    "consumo-m-nov",
    "consumo-m-dic",
];

/// El texto de `clave` en `lang` («es» o «en»; otro cuenta como inglés). Una clave que no está es un error del código,
/// pero no tumba nada: sale la clave cruda, que se ve en la interfaz (R-32).
pub fn t<'a>(lang: &str, clave: &'a str) -> &'a str {
    match CATALOGO.iter().find(|(k, _, _)| *k == clave) {
        Some((_, es, _)) if lang == "es" => es,
        Some((_, _, en)) => en,
        None => clave,
    }
}

/// Algo que se le dirá a la persona cuando se sepa en qué idioma: la clave de su texto en el catálogo y lo que va
/// entre sus llaves. Como error (`Display`) sale en inglés; quien se lo enseña a la persona usa `texto`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dicho {
    pub clave: &'static str,
    pub con: Vec<(&'static str, String)>,
}

impl Dicho {
    pub fn new(clave: &'static str) -> Dicho {
        Dicho {
            clave,
            con: Vec::new(),
        }
    }

    /// Con `valor` en lugar de `{llave}`.
    pub fn con(mut self, llave: &'static str, valor: impl Into<String>) -> Dicho {
        self.con.push((llave, valor.into()));
        self
    }

    /// El texto en `lang`, con cada `{llave}` cambiada por su valor de una sola pasada: lo que traiga un valor (un
    /// renglón del archivo con llaves) no se vuelve a cambiar.
    pub fn texto(&self, lang: &str) -> String {
        let mut resto = t(lang, self.clave);
        let mut out = String::new();
        while let Some(abre) = resto.find('{') {
            out.push_str(&resto[..abre]);
            let tras = &resto[abre + 1..];
            let valor = tras.find('}').and_then(|cierra| {
                let llave = &tras[..cierra];
                let (_, v) = self.con.iter().find(|(k, _)| *k == llave)?;
                Some((v, cierra))
            });
            match valor {
                Some((v, cierra)) => {
                    out.push_str(v);
                    resto = &tras[cierra + 1..];
                }
                None => {
                    out.push('{');
                    resto = tras;
                }
            }
        }
        out.push_str(resto);
        out
    }
}

impl fmt::Display for Dicho {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.texto("en"))
    }
}

impl std::error::Error for Dicho {}

/// Lo que dice `err` en `lang`: su `Dicho`, si lo trae, o lo que dice el sistema.
pub fn error(lang: &str, err: &io::Error) -> String {
    match err.get_ref().and_then(|e| e.downcast_ref::<Dicho>()) {
        Some(dicho) => dicho.texto(lang),
        None => err.to_string(),
    }
}

/// El idioma del `lang` del `hello`: `"es"` para cualquier `es*`, `"en"` para lo demás.
pub fn del_hello(lang: &str) -> &'static str {
    if lang.starts_with("es") { "es" } else { "en" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_both_languages() {
        let mut vistas = std::collections::HashSet::new();
        let llaves = |s: &str| {
            let mut v: Vec<String> = s
                .split('{')
                .skip(1)
                .filter_map(|r| r.split_once('}').map(|(k, _)| k.to_owned()))
                .collect();
            v.sort();
            v
        };
        for &(clave, es, en) in CATALOGO {
            assert!(vistas.insert(clave), "«{clave}» está dos veces");
            assert!(!es.trim().is_empty() && !en.trim().is_empty(), "«{clave}»");
            assert_eq!(t("es", clave), es);
            assert_eq!(t("en", clave), en);
            // Lo que va entre llaves va en los dos.
            assert_eq!(llaves(es), llaves(en), "«{clave}»");
        }
        for clave in DIAS
            .iter()
            .chain(&MESES)
            .chain(&DIAS_CORTOS)
            .chain(&MESES_CORTOS)
        {
            assert!(vistas.contains(clave), "«{clave}» no está");
        }
    }

    #[test]
    fn kanji_and_ghost_words_do_not_translate() {
        let es_kanji = |c: char| matches!(c, '\u{3000}'..='\u{9fff}' | '\u{f900}'..='\u{faff}');
        for &(clave, es, en) in CATALOGO {
            for s in [clave, es, en] {
                assert!(
                    !["LOGOS", "SIGNUM", "LICENTIA"]
                        .iter()
                        .any(|p| s.contains(p)),
                    "{s}"
                );
                assert!(!s.chars().any(es_kanji), "{s}");
            }
        }
    }

    #[test]
    fn the_hello_decides() {
        assert_eq!(del_hello("es"), "es");
        assert_eq!(del_hello("es-MX"), "es");
        assert_eq!(del_hello("en"), "en");
        assert_eq!(del_hello("fr"), "en");
        assert_eq!(t("fr", "releer"), "Read again");
    }

    #[test]
    fn what_is_said_waits_for_the_language() {
        let roto = Dicho::new("enlace-roto")
            .con("f", "/x/settings.json")
            .con("dir", "/y/{f}");
        assert_eq!(
            roto.texto("es"),
            "/x/settings.json es un enlace a /y/{f}, que no existe: no lo toco. Crea ese archivo o corrige el enlace."
        );
        assert!(
            roto.texto("en")
                .starts_with("/x/settings.json is a link to /y/{f}, which")
        );
        // Como error, en inglés; dentro de un `io::Error`, en el idioma de quien lo lee.
        assert_eq!(roto.to_string(), roto.texto("en"));
        let err = io::Error::other(roto.clone());
        assert_eq!(error("es", &err), roto.texto("es"));
        let sistema = io::Error::from(io::ErrorKind::PermissionDenied);
        assert_eq!(error("es", &sistema), sistema.to_string());
        // Una llave sin valor se queda como está.
        assert_eq!(
            Dicho::new("no-puedo-leer").texto("en"),
            "Can't read {f}: {err}"
        );
    }

    #[test]
    fn a_missing_key_is_a_bug() {
        // Sin pánico: la clave cruda, en los dos idiomas.
        assert_eq!(t("es", "no-existe"), "no-existe");
        assert_eq!(t("en", "no-existe"), "no-existe");
    }
}
