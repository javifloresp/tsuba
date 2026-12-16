//! El plugin de Claude Code de Tsuba (`paneles/tsuba`): su nombre y versión, sus hooks, sus skills y sus novedades.
//! Solo lee archivos del repo; no corre nada.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;

/// `paneles/tsuba` del repo. `CARGO_MANIFEST_DIR` solo vale aquí, en pruebas: nunca en el binario.
fn plugin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../paneles/tsuba")
}

fn json(ruta: &str) -> Value {
    let ruta = plugin().join(ruta);
    let texto = fs::read_to_string(&ruta).unwrap_or_else(|e| panic!("{}: {e}", ruta.display()));
    serde_json::from_str(&texto).unwrap_or_else(|e| panic!("{}: {e}", ruta.display()))
}

/// El matcher de las preguntas, el de `instalar::QUESTIONS`.
const QUESTIONS: &str = "AskUserQuestion|ExitPlanMode";

/// El comando de cada hook: con `TSUBA_AGENTES`, el subcomando con `--plugin`; sin ella, se traga el stdin y sale.
fn command(sub: &str) -> String {
    format!(
        "if [ -n \"${{TSUBA_AGENTES-}}\" ]; then exec \"$TSUBA_AGENTES\" {sub} --plugin; else cat >/dev/null; fi"
    )
}

#[test]
fn the_plugin_is_named_tsuba_with_our_version() {
    let manifiesto = json(".claude-plugin/plugin.json");
    assert_eq!(manifiesto["name"], "tsuba", "{manifiesto}");
    assert_eq!(
        manifiesto["version"],
        env!("CARGO_PKG_VERSION"),
        "{manifiesto}"
    );
    let descripcion = manifiesto["description"].as_str().unwrap_or_default();
    assert!(
        !descripcion.is_empty() && !descripcion.contains('\n'),
        "{manifiesto}"
    );
}

#[test]
fn the_hooks_are_today_s_with_the_guard() {
    let archivo = json("hooks/hooks.json");
    let hooks = archivo["hooks"]
        .as_object()
        .unwrap_or_else(|| panic!("sin «hooks»: {archivo}"));

    // (evento, sub, matcher, timeout, async). Ninguno más: lo comprueba la cuenta del final.
    let esperados: [(&str, &str, Option<&str>, u64, bool); 8] = [
        ("PermissionRequest", "pide", None, 600, false),
        ("PreToolUse", "pregunta", Some(QUESTIONS), 600, false),
        ("PostToolUse", "contestada", Some(QUESTIONS), 600, false),
        ("PreToolUse", "dentro", None, 10, true),
        ("PostToolUse", "dentro", None, 10, true),
        ("SubagentStart", "dentro", None, 10, true),
        ("SubagentStop", "dentro", None, 10, true),
        ("SessionStart", "inicio", None, 10, false),
    ];

    let mut vistos = Vec::new();
    for (evento, entradas) in hooks {
        for entrada in entradas
            .as_array()
            .unwrap_or_else(|| panic!("{evento}: {entradas}"))
        {
            let matcher = entrada.get("matcher").and_then(Value::as_str);
            // Cada entrada, solo `{hooks}` o `{matcher, hooks}`.
            let mut claves: Vec<&str> = entrada
                .as_object()
                .unwrap_or_else(|| panic!("{evento}: {entrada}"))
                .keys()
                .map(String::as_str)
                .collect();
            claves.sort_unstable();
            assert!(
                claves == ["hooks"] || claves == ["hooks", "matcher"],
                "{evento}: claves de más en {entrada}"
            );
            for hook in entrada["hooks"]
                .as_array()
                .unwrap_or_else(|| panic!("{evento}: {entrada}"))
            {
                assert_eq!(hook["type"], "command", "{evento}: {hook}");
                let comando = hook["command"].as_str().unwrap_or_default();
                let esperado = esperados
                    .iter()
                    .find(|(e, sub, ..)| *e == evento && comando == command(sub))
                    .unwrap_or_else(|| panic!("{evento}: hook que no va: {hook}"));
                let (_, sub, quiere_matcher, timeout, asincrono) = *esperado;
                // Cada hook, solo `{type, command, timeout}`, más `async` en los de por dentro.
                let mut claves: Vec<&str> = hook
                    .as_object()
                    .unwrap_or_else(|| panic!("{evento}: {hook}"))
                    .keys()
                    .map(String::as_str)
                    .collect();
                claves.sort_unstable();
                let quiere: &[&str] = if asincrono {
                    &["async", "command", "timeout", "type"]
                } else {
                    &["command", "timeout", "type"]
                };
                assert_eq!(claves, quiere, "{evento} {sub}: claves de más en {hook}");
                assert_eq!(matcher, quiere_matcher, "{evento} {sub}: {entrada}");
                assert_eq!(hook["timeout"].as_u64(), Some(timeout), "{evento} {sub}");
                assert_eq!(
                    hook.get("async").and_then(Value::as_bool).unwrap_or(false),
                    asincrono,
                    "{evento} {sub}: {hook}"
                );
                vistos.push((evento.as_str(), sub));
            }
        }
    }
    let mut vistos_ordenados = vistos.clone();
    vistos_ordenados.sort();
    vistos_ordenados.dedup();
    assert_eq!(
        vistos.len(),
        vistos_ordenados.len(),
        "repetidos: {vistos:?}"
    );
    assert_eq!(vistos.len(), esperados.len(), "{vistos:?}");
}

const SKILLS: [&str; 3] = ["taisho", "avance", "pagina"];

/// El frontmatter de `skills/<nombre>/SKILL.md`, sin las rayas.
fn frontmatter(nombre: &str) -> String {
    let ruta = plugin().join("skills").join(nombre).join("SKILL.md");
    let texto = fs::read_to_string(&ruta).unwrap_or_else(|e| panic!("{}: {e}", ruta.display()));
    texto
        .strip_prefix("---\n")
        .and_then(|resto| resto.split("\n---\n").next())
        .unwrap_or_else(|| panic!("{nombre}: sin frontmatter"))
        .to_owned()
}

/// Por qué `valor` no es un escalar de YAML de una línea, o nada. Sin crate de YAML: entre comillas dobles, sin `"`
/// ni `\` sueltas; sin comillas, sin «: » ni « #» y sin empezar con un carácter que YAML lee de otra forma.
fn no_es_yaml(valor: &str) -> Option<&'static str> {
    if let Some(dentro) = valor.strip_prefix('"') {
        let Some(dentro) = dentro.strip_suffix('"') else {
            return Some("abre comillas y no las cierra");
        };
        let mut letras = dentro.chars();
        while let Some(c) = letras.next() {
            match c {
                '"' => return Some("comillas sin escapar"),
                '\\' if !matches!(letras.next(), Some('"' | '\\')) => return Some("escape raro"),
                _ => {}
            }
        }
        return None;
    }
    if valor.contains(": ") || valor.ends_with(':') {
        return Some("«: » sin comillas");
    }
    if valor.contains(" #") {
        return Some("« #» sin comillas");
    }
    if valor.starts_with([
        '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@',
        '`',
    ]) {
        return Some("empieza con un carácter especial");
    }
    None
}

#[test]
fn the_skills_frontmatter_is_valid_yaml() {
    for nombre in SKILLS {
        for linea in frontmatter(nombre).lines() {
            let (clave, valor) = linea
                .split_once(':')
                .unwrap_or_else(|| panic!("{nombre}: «{linea}» no es «clave: valor»"));
            assert!(
                !clave.is_empty() && clave.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
                "{nombre}: clave «{clave}»"
            );
            if let Some(por) = no_es_yaml(valor.trim()) {
                panic!("{nombre}: {clave}: {por}");
            }
        }
    }
}

#[test]
fn each_skill_is_named_like_its_folder() {
    let skills = plugin().join("skills");
    for nombre in SKILLS {
        let frontmatter = frontmatter(nombre);
        let name = frontmatter
            .lines()
            .find_map(|l| l.strip_prefix("name:"))
            .map(str::trim);
        assert_eq!(name, Some(nombre), "{nombre}: {frontmatter}");
    }
    let viejos: Vec<_> = fs::read_dir(&skills)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("tsuba-"))
        .collect();
    assert!(viejos.is_empty(), "{viejos:?}");
}

#[test]
fn the_news_have_this_version() {
    // En español y en inglés, con las mismas versiones: `inicio` da las del idioma del sistema.
    let mut versiones = Vec::new();
    for archivo in ["NOVEDADES.md", "NEWS.md"] {
        let ruta = plugin().join(archivo);
        let texto = fs::read_to_string(&ruta).unwrap_or_else(|e| panic!("{}: {e}", ruta.display()));
        let mut secciones: Vec<(String, usize)> = Vec::new();
        for linea in texto.lines() {
            if let Some(version) = linea.strip_prefix("## ") {
                secciones.push((version.trim().to_owned(), 0));
            } else if let Some((_, renglones)) = secciones.last_mut()
                && !linea.trim().is_empty()
            {
                *renglones += 1;
            }
        }
        assert!(
            secciones
                .iter()
                .any(|(v, n)| v == env!("CARGO_PKG_VERSION") && *n > 0),
            "{archivo}: {secciones:?}"
        );
        for (version, renglones) in &secciones {
            assert!(
                *renglones <= 5,
                "{archivo} {version}: {renglones} renglones"
            );
        }
        versiones.push(secciones.into_iter().map(|(v, _)| v).collect::<Vec<_>>());
    }
    assert_eq!(versiones[0], versiones[1]);
}

/// Un archivo del repo, por su ruta desde la raíz.
fn del_repo(ruta: &str) -> String {
    let ruta = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(ruta);
    fs::read_to_string(&ruta).unwrap_or_else(|e| panic!("{}: {e}", ruta.display()))
}

#[test]
fn the_package_carries_the_plugin_and_claude() {
    let script = del_repo("scripts/mac/empaquetar.sh");
    // Los binarios van juntos en Contents/MacOS: el `claude` mínimo busca `tsuba-agentes` en su carpeta.
    let binarios = script
        .lines()
        .find_map(|l| l.trim().strip_prefix("for b in "))
        .and_then(|l| l.strip_suffix("; do"))
        .unwrap_or_else(|| panic!("sin el bucle de los binarios:\n{script}"));
    for b in [
        "tsuba",
        "tsuba-sesion",
        "tsuba-agentes",
        "tsuba-github",
        "claude",
    ] {
        assert!(
            binarios.split_whitespace().any(|x| x == b),
            "{b}: «{binarios}»"
        );
    }
    // `paneles/` entera (con `.claude-plugin` y `.zshenv`), donde `paneles::paneles` la busca dentro de la app.
    assert!(
        script
            .lines()
            .any(|l| l.trim() == r#"cp -R paneles "$app/Contents/Resources/""#),
        "sin paneles:\n{script}"
    );
    // En su lugar: después de ver que paneles/ es la de git, y antes de firmar (la firma la sella).
    let renglon = |que: &str| {
        script
            .lines()
            .position(|l| l.trim_start().starts_with(que))
            .unwrap_or_else(|| panic!("sin «{que}»:\n{script}"))
    };
    let (revisa, copia) = (
        renglon("sucio=$(git status --porcelain --ignored -- paneles)"),
        renglon("cp -R paneles"),
    );
    assert!(revisa < copia, "paneles/ se copia antes de revisarla");
    assert!(
        copia < renglon("codesign --force"),
        "paneles/ se copia después de firmar"
    );
}

#[test]
fn no_doc_sends_you_to_install() {
    for doc in ["README.md", "README.es.md", "docs/plugins.md"] {
        let texto = del_repo(doc);
        for viejo in [
            "tsuba-agentes instalar",
            "~/.claude/skills",
            "skills/tsuba-",
        ] {
            assert!(!texto.contains(viejo), "{doc} dice «{viejo}»");
        }
    }
}
