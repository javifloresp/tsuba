//! Los textos que el plugin manda a la app, en español y en inglés (spec principal 6.10). El idioma llega en el `hello`
//! de la app; los kanji, las virtudes y las palabras fantasma («NEXUS», 網) no se traducen y no entran aquí. Lo que
//! dice GitHub (sus mensajes de error, los títulos, las ramas) va como llega.

/// `(clave, español, inglés)`. Lo que va entre llaves lo pone quien lo usa: `{n}` es un número; `{org}`, `{base}`,
/// `{login}`, `{donde}`, `{hora}`, `{repo}` y `{t}`, lo que dicen.
const CATALOGO: &[(&str, &str, &str)] = &[
    // La sección de GitHub en los ajustes.
    ("vinculo", "Vínculo de cuenta", "Account link"),
    ("sin-vincular", "sin vincular", "not linked"),
    (
        "sub",
        "Tus PR, issues y CI, sin salir de la terminal.",
        "Your PRs, issues and CI, without leaving the terminal.",
    ),
    ("permisos", "Permisos", "Permissions"),
    ("se-guarda-en", "Se guarda en", "Stored in"),
    ("pregunta-cada", "Pregunta cada", "Checks every"),
    ("cada-s", "{n} s, con ETag", "{n} s, with ETag"),
    ("llavero-mac", "el llavero de macOS", "the macOS Keychain"),
    (
        "llavero-linux",
        "el llavero (Secret Service)",
        "the keyring (Secret Service)",
    ),
    ("pidiendo-codigo", "Pidiendo el código", "Requesting a code"),
    (
        "esperando-codigo",
        "Esperando el código",
        "Waiting for the code",
    ),
    ("codigo", "Código", "Code"),
    (
        "escribelo-en",
        "escríbelo en {donde}",
        "enter it at {donde}",
    ),
    ("vence-en", "Vence en", "Expires in"),
    ("de-t", "de {t}", "of {t}"),
    ("sondeo", "SONDEO {n} S", "POLLING {n} S"),
    (
        "copiar-y-abrir",
        "Copiar y abrir GitHub",
        "Copy and open GitHub",
    ),
    ("usar-token", "Usar un token", "Use a token"),
    (
        "usar-gh",
        "Usar la sesión de gh · @{login}",
        "Use gh's session · @{login}",
    ),
    ("desvincular", "Desvincular", "Unlink"),
    ("es-tuyo", "Es tuyo", "It's yours"),
    (
        "falta-app",
        "Falta registrar la app de Tsuba",
        "Tsuba's app isn't registered yet",
    ),
    (
        "conectado-como",
        "Conectado como @{login}",
        "Connected as @{login}",
    ),
    ("la-ve-tsuba", "la ve Tsuba", "visible to Tsuba"),
    (
        "no-aprueba",
        "todavía no aprueba la app",
        "hasn't approved the app yet",
    ),
    ("pedir-aprobacion", "Pedir aprobación", "Request approval"),
    // Lo que salió mal al vincular.
    (
        "token-rechazado",
        "GitHub no aceptó ese token",
        "GitHub didn't accept that token",
    ),
    ("no-contesto", "GitHub no contestó", "GitHub didn't respond"),
    ("vencido", "El código venció", "The code expired"),
    (
        "negado",
        "GitHub no autorizó a Tsuba",
        "GitHub didn't authorize Tsuba",
    ),
    (
        "gh-sin-token",
        "gh no dio el token de esa cuenta",
        "gh didn't give that account's token",
    ),
    (
        "sin-llavero",
        "No se pudo guardar en el llavero",
        "Couldn't save to the keychain",
    ),
    (
        "sin-secret-tool",
        "Instala secret-tool (libsecret-tools) para guardar el token",
        "Install secret-tool (libsecret-tools) to save the token",
    ),
    // Cómo está la conexión de la capa.
    ("en-vivo", "en vivo", "live"),
    (
        "sin-red-desde",
        "sin red · lo de {t}",
        "offline · as of {t}",
    ),
    (
        "limite-vuelve",
        "límite de GitHub · vuelve {hora}",
        "GitHub rate limit · back at {hora}",
    ),
    (
        "org-no-aprueba",
        "{org} todavía no aprueba la app",
        "{org} hasn't approved the app yet",
    ),
    ("pidiendo-prs", "pidiendo PR…", "fetching PRs…"),
    ("pidiendo-issues", "pidiendo issues…", "fetching issues…"),
    ("hace-s", "hace {n} s", "{n}s ago"),
    ("hace-min", "hace {n} min", "{n} min ago"),
    ("hace-h", "hace {n} h", "{n}h ago"),
    // Las pestañas y los filtros.
    ("prs", "PR", "PRs"),
    ("issues", "Issues", "Issues"),
    (
        "esperan-revision",
        "Esperan tu revisión",
        "Awaiting your review",
    ),
    ("tuyos", "Tuyos", "Yours"),
    ("todos", "Todos", "All"),
    ("asignados", "Asignados a ti", "Assigned to you"),
    ("sin-asignar", "Sin asignar", "Unassigned"),
    // La capa sin datos.
    (
        "vincular-en-ajustes",
        "Vincular en Ajustes",
        "Link it in Settings",
    ),
    (
        "org-no-aprueba-tsuba",
        "La org {org} todavía no aprueba la app de Tsuba. Pide la aprobación o usa un token en Ajustes.",
        "The {org} org hasn't approved Tsuba's app yet. Ask for approval or use a token in Settings.",
    ),
    (
        "no-esta",
        "Este proyecto no está en GitHub",
        "This project isn't on GitHub",
    ),
    // Por qué un botón está apagado.
    ("sin-red", "Sin red", "Offline"),
    ("sin-acceso", "sin acceso", "no access"),
    (
        "no-ve-repo",
        "Este token no ve {repo}",
        "This token can't see {repo}",
    ),
    ("reintentar", "Reintentar", "Retry"),
    (
        "otra-base",
        "El menú decía {base} y ahora es {otra}",
        "The menu said {base} and it's now {otra}",
    ),
    ("limite", "Límite de GitHub", "GitHub rate limit"),
    ("leyendo", "Leyendo GitHub…", "Reading GitHub…"),
    (
        "sin-guardar",
        "Hay cambios sin guardar",
        "There are unsaved changes",
    ),
    ("ci-falla-larga", "La CI falla", "CI is failing"),
    (
        "faltan-revisiones",
        "Faltan revisiones",
        "Reviews are missing",
    ),
    (
        "conflictos",
        "Tiene conflictos con {base}",
        "Has conflicts with {base}",
    ),
    (
        "atras",
        "La rama va atrás de {base}",
        "The branch is behind {base}",
    ),
    ("borrador", "Es un borrador", "It's a draft"),
    (
        "no-permite",
        "GitHub no lo permite",
        "GitHub doesn't allow it",
    ),
    // Los botones del detalle.
    (
        "revisar-worktree",
        "Revisar en worktree",
        "Review in worktree",
    ),
    ("aprobar", "Aprobar", "Approve"),
    ("fusionar", "Fusionar", "Merge"),
    ("empezar-aqui", "Empezar aquí", "Start here"),
    (
        "empezar-worktree",
        "Empezar en worktree",
        "Start in worktree",
    ),
    // Los renglones y el detalle.
    ("tu", "tú", "you"),
    ("ci-falla", "CI falla", "CI failing"),
    ("corriendo", "corriendo", "running"),
    ("aprobado", "aprobado", "approved"),
    ("ci-pasa", "CI pasa", "CI passing"),
    ("pasa", "pasa", "passing"),
    ("falla", "falla", "failing"),
    ("aprobo", "aprobó", "approved"),
    ("pidio-cambios", "pidió cambios", "requested changes"),
    ("comento", "comentó", "commented"),
    ("pendiente", "pendiente", "pending"),
    ("revisiones", "Revisiones", "Reviews"),
    ("cambios", "Cambios", "Changes"),
    ("archivo-mas", "1 archivo más", "1 more file"),
    ("archivos-mas", "{n} archivos más", "{n} more files"),
    ("descripcion", "Descripción", "Description"),
    ("sigue-en-github", "Sigue en GitHub.", "More on GitHub."),
    ("al-empezar", "Al empezar", "When you start"),
    ("rama", "Rama", "Branch"),
    ("desde", "Desde", "From"),
    ("esta-terminal", "Esta terminal", "This terminal"),
    (
        "arbol-limpio",
        "árbol limpio: se puede",
        "clean tree: ready",
    ),
    (
        "hay-cambios",
        "hay cambios sin guardar",
        "there are unsaved changes",
    ),
    // La edad de un PR o un issue.
    ("ayer", "ayer", "yesterday"),
    ("hace-dias", "hace {n} días", "{n} days ago"),
    ("hace-sem", "hace {n} sem", "{n} wk ago"),
    ("hace-mes", "hace 1 mes", "1 month ago"),
    ("hace-meses", "hace {n} meses", "{n} months ago"),
    // El menú de «Fusionar».
    (
        "squash",
        "Squash y fusionar · 1 commit en {base}",
        "Squash and merge · 1 commit into {base}",
    ),
    ("merge", "Fusionar con commit", "Create a merge commit"),
    (
        "merge-1",
        "Fusionar con commit · guarda el commit",
        "Create a merge commit · keeps the commit",
    ),
    (
        "merge-n",
        "Fusionar con commit · guarda los {n}",
        "Create a merge commit · keeps all {n}",
    ),
    ("rebase", "Rebase y fusionar", "Rebase and merge"),
    (
        "rebase-1",
        "Rebase y fusionar · 1 commit",
        "Rebase and merge · 1 commit",
    ),
    (
        "rebase-n",
        "Rebase y fusionar · {n} commits",
        "Rebase and merge · {n} commits",
    ),
    (
        "borrar-rama",
        "Borrar la rama al fusionar",
        "Delete the branch after merging",
    ),
    (
        "fusionar-ahora",
        "Fusionar ahora en {base}",
        "Merge now into {base}",
    ),
    // Lo que salió mal en una acción.
    (
        "no-fusiono",
        "GitHub no lo fusionó",
        "GitHub didn't merge it",
    ),
    (
        "sin-cabeza",
        "Sin la cabeza del PR no se fusiona",
        "Can't merge without the PR's head commit",
    ),
    (
        "no-trajo-pr",
        "No se pudo traer el PR #{n} de origin",
        "Couldn't fetch PR #{n} from origin",
    ),
    (
        "no-corrio-git",
        "No se pudo correr git: {t}",
        "Couldn't run git: {t}",
    ),
    ("git-no-pudo", "git no pudo", "git failed"),
    // El pie, la sección del panel del proyecto y las insignias de los worktrees.
    ("ci-corriendo", "CI corriendo", "CI running"),
    (
        "espera-revision",
        "PR #{n} espera tu revisión",
        "PR #{n} awaits your review",
    ),
    ("ci-falla-en", "CI falla en {t}", "CI failing on {t}"),
    ("espera-a-ti", "espera tu revisión", "awaits your review"),
    ("tuyo", "tuyo", "yours"),
    ("ver-todos", "Ver todos", "See all"),
    (
        "nada-espera",
        "Nada espera por ti",
        "Nothing is waiting for you",
    ),
    ("un-pr-abierto", "1 PR abierto", "1 open PR"),
    (
        "limite-hasta",
        "Límite de GitHub. Vuelve a las {hora}.",
        "GitHub rate limit. Back at {hora}.",
    ),
    ("sin-conexion", "No hay conexión.", "No connection."),
    (
        "sin-conexion-desde",
        "No hay conexión. Lo último es de {t}.",
        "No connection. Last updated {t}.",
    ),
    ("pr-espera", "{n} PR espera", "{n} PR waiting"),
    ("pr-esperan", "{n} PR esperan", "{n} PRs waiting"),
    ("ci-falla-en-n", "CI falla en {n}", "CI failing on {n}"),
    ("n-pr-abiertos", "{n} PR abiertos", "{n} open PRs"),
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
    }

    #[test]
    fn kanji_and_ghost_words_do_not_translate() {
        let es_kanji = |c: char| matches!(c, '\u{3000}'..='\u{9fff}' | '\u{f900}'..='\u{faff}');
        for &(clave, es, en) in CATALOGO {
            for s in [clave, es, en] {
                assert!(!s.contains("NEXUS") && !s.contains("LOGOS"), "{s}");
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
        assert_eq!(t("fr", "aprobar"), "Approve");
    }

    #[test]
    fn a_missing_key_is_a_bug() {
        // Sin pánico: la clave cruda, en los dos idiomas.
        assert_eq!(t("es", "no-existe"), "no-existe");
        assert_eq!(t("en", "no-existe"), "no-existe");
    }
}
