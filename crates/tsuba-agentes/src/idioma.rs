//! Los textos de los campos del pie, del uso en el panel del proyecto y de las secciones Claude, Codex y Agentes de los
//! ajustes, en español y en inglés (spec principal 6.10). El idioma llega en el `hello` de la app; los kanji y las
//! palabras fantasma («LOGOS», «SIGNUM», «LICENTIA») no se traducen y no entran aquí. También la hoja del consumo
//! (⌘⇧U), lo que hacen los agentes de un plan, lo que dice el `claude` mínimo y lo que lee Claude al empezar
//! (`inicio`). Los demás textos del plugin todavía van
//! solo en español.

/// `(clave, español, inglés)`. Lo que va entre llaves lo pone quien lo usa: `{n}` es un número; `{t}`, una antigüedad o
/// una hora; `{dir}`, una carpeta; `{f}`, un archivo; `{v}`, lo que dura una ventana; `{dia}` y `{mes}`, sus nombres;
/// `{usd}`, dinero; `{p}`, un proyecto; `{arg}`, el argumento de lo que hace un agente (un comando, un archivo);
/// `{agente}`, su nombre («Claude Code»); `{version}`, la de Tsuba.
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
    // La sección Agentes. En la caja del cambio caben 49 letras por renglón.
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
        "contesta",
        "Tsuba contesta los permisos",
        "Tsuba answers the permissions",
    ),
    (
        "se-contestan",
        "Se contestan en la terminal",
        "Answered in the terminal",
    ),
    (
        "hook-falta",
        "El hook apunta a un archivo que no está",
        "The hook points to a missing file",
    ),
    (
        "hook-falta-nota",
        "Ya no está ahí: quítalo y vuelve a instalarlo.",
        "It's gone: remove it and install it again.",
    ),
    (
        "ajeno",
        "Tsuba no puede cambiar este archivo",
        "Tsuba can't change this file",
    ),
    (
        "hook-cambio",
        "El hook ya no es el de Tsuba: no toqué nada",
        "The hook isn't Tsuba's anymore: nothing changed",
    ),
    (
        "hook-no-pude",
        "No pude cambiar el archivo: sigue igual",
        "Couldn't change the file: it's still the same",
    ),
    (
        "hooks-apagados",
        "Claude Code tiene los hooks apagados",
        "Claude Code has hooks turned off",
    ),
    (
        "queda-linea",
        "Quité el hook; la línea de estado la cambiaste tú",
        "Hook removed; you changed the status line",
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
        "siempre-vieja",
        "la copia vieja no las cuenta",
        "the older copy doesn't count them",
    ),
    (
        "siempre-titulo",
        "«Siempre» desde que abriste Tsuba",
        "“Always” since you opened Tsuba",
    ),
    ("quitar", "Quitar de Claude Code", "Remove from Claude Code"),
    (
        "quitar-nota",
        "deja el settings.json como estaba",
        "leaves settings.json as it was",
    ),
    (
        "instalar",
        "Instalar en Claude Code",
        "Install in Claude Code",
    ),
    ("instalar-nota", "«Quitar» lo deshace", "“Remove” undoes it"),
    ("copiar", "Copiar el comando", "Copy the command"),
    ("hook", "Hook", "Hook"),
    ("linea", "Línea de estado", "Status line"),
    ("linea-tsuba", "la lee Tsuba", "read by Tsuba"),
    ("linea-claude", "la de Claude Code", "Claude Code's own"),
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
    ("al-instante", "pasa al instante", "passes right through"),
    ("permisos", "Permisos", "Permissions"),
    ("en-terminal", "en la terminal", "in the terminal"),
    ("preguntas", "Preguntas", "Questions"),
    ("en-tsuba", "en Tsuba", "in Tsuba"),
    (
        "cambio-respalda",
        "// {f} · se respalda antes",
        "// {f} · backed up first",
    ),
    (
        "cambio-crea",
        "// {f} · no existe: se crea",
        "// {f} · will be created",
    ),
    (
        "cambio-resto",
        "// lo demás queda igual, byte por byte",
        "// the rest stays the same, byte for byte",
    ),
    (
        "cambio-fragil",
        "// ojo: esa ruta se puede borrar (cargo clean)",
        "// careful: that path can go away (cargo clean)",
    ),
    (
        "copia-vieja",
        "// el hook usa una copia más vieja; actualízala:",
        "// the hook runs an older copy; update it:",
    ),
    (
        "ajeno-corre",
        "// este comando dice por qué:",
        "// this command says why:",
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
pub fn t(lang: &str, clave: &'static str) -> &'static str {
    match CATALOGO.iter().find(|(k, _, _)| *k == clave) {
        Some((_, es, _)) if lang == "es" => es,
        Some((_, _, en)) => en,
        None => clave,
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
    fn a_missing_key_is_a_bug() {
        // Sin pánico: la clave cruda, en los dos idiomas.
        assert_eq!(t("es", "no-existe"), "no-existe");
        assert_eq!(t("en", "no-existe"), "no-existe");
    }
}
