//! `tsuba-agentes inicio`: el hook `SessionStart` del plugin `tsuba` (`paneles/tsuba/hooks/hooks.json`). Le dice a
//! Claude, en el idioma de `LANG`, qué es Tsuba, qué skills tiene y cuándo ofrecerlos, y las novedades de esta versión
//! (`paneles/tsuba/NOVEDADES.md` en español, `NEWS.md` en inglés), con la indicación de no anunciarlas. Deja una marca
//! de la sesión en la carpeta de estado del panel: así el plugin «agentes» sabe que Claude Code cargó el plugin.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use serde_json::{Value, json};

use crate::{idioma, lineas};

/// Las marcas de las sesiones que pasaron por `inicio`, en la carpeta de estado: un archivo vacío por `session_id`.
pub const INICIOS: &str = "agentes/inicios";

/// Las novedades de cada versión, las del plugin: en español y en inglés, con las mismas secciones.
const NOVEDADES: &str = include_str!("../../../paneles/tsuba/NOVEDADES.md");
const NEWS: &str = include_str!("../../../paneles/tsuba/NEWS.md");

/// Lo más que se lee del stdin: el `SessionStart` trae unos cientos de bytes.
const MAX_STDIN: u64 = 64 << 10;

/// El `additionalContext`: qué es Tsuba, sus tres skills y cuándo ofrecerlos, y las novedades de `version` (la sección
/// de NOVEDADES.md, o de NEWS.md fuera del español, incluidas con include_str!), con «no las anuncies; úsalas si vienen
/// al caso».
pub fn contexto(lang: &str, version: &str) -> String {
    armar(lang, version, if lang == "es" { NOVEDADES } else { NEWS })
}

/// `contexto` con las novedades de `archivo`, que es el del idioma `lang`. Sin la sección de `version` ahí, no hay
/// novedades: no se toman las del otro idioma.
fn armar(lang: &str, version: &str, archivo: &str) -> String {
    let mut texto = idioma::t(lang, "inicio-contexto").to_owned();
    if let Some(novedades) = novedades(archivo, version) {
        texto.push_str("\n\n");
        texto.push_str(&idioma::t(lang, "inicio-novedades").replace("{version}", version));
        texto.push('\n');
        texto.push_str(&novedades);
    }
    texto
}

/// Los renglones de la sección `## <version>` de `texto`, sin los vacíos; `None` si no está o no dice nada.
fn novedades(texto: &str, version: &str) -> Option<String> {
    let mut lineas = texto.lines();
    lineas.find(|l| l.strip_prefix("## ").is_some_and(|v| v.trim() == version))?;
    let seccion: Vec<&str> = lineas
        .take_while(|l| !l.starts_with("## "))
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect();
    (!seccion.is_empty()).then(|| seccion.join("\n"))
}

/// La salida del hook: {"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext": contexto}}.
pub fn salida(lang: &str, version: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "SessionStart",
            "additionalContext": contexto(lang, version),
        }
    })
    .to_string()
}

/// Deja `<state>/agentes/inicios/<session_id>` (0600, vacío) si el stdin trae un session_id que sirve de nombre.
/// `state` tiene que ser absoluta (si no, la marca caería en la carpeta actual). Una marca que ya está se deja como
/// está, y un enlace en su lugar no se sigue.
pub fn marcar(stdin: &[u8], state: &Path) -> io::Result<()> {
    if !state.is_absolute() {
        return Err(io::Error::other("la carpeta de estado no es absoluta"));
    }
    let input: Value = serde_json::from_slice(stdin).map_err(io::Error::other)?;
    let session = input.get("session_id").and_then(Value::as_str);
    let Some(session) = session.and_then(lineas::file_name) else {
        return Err(io::Error::other("sin un session_id que sirva de nombre"));
    };
    let dir = state.join(INICIOS);
    DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(dir.join(session))
        .map(drop)
}

/// Lo que hace `tsuba-agentes inicio`: lee el stdin hasta `MAX_STDIN` (y vacía lo que sobre), marca la sesión en
/// `state` y devuelve la salida. Un error al marcar se calla: Claude recibe su contexto igual.
pub fn inicio(mut stdin: impl Read, state: &Path, lang: &str) -> String {
    let mut bytes = Vec::new();
    let _ = (&mut stdin).take(MAX_STDIN).read_to_end(&mut bytes);
    let _ = io::copy(&mut stdin, &mut io::sink());
    let _ = marcar(&bytes, state);
    salida(lang, env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    const VERSION: &str = env!("CARGO_PKG_VERSION");

    const NOVEDADES_ES: &str = include_str!("../../../paneles/tsuba/NOVEDADES.md");
    const NEWS_EN: &str = include_str!("../../../paneles/tsuba/NEWS.md");

    /// El primer renglón de la sección de `VERSION` en `archivo`, sin la raya.
    fn primera(archivo: &'static str) -> &'static str {
        archivo
            .split(&format!("## {VERSION}\n"))
            .nth(1)
            .and_then(|s| s.lines().find(|l| !l.trim().is_empty()))
            .map(|l| l.trim_start_matches(['-', ' ']))
            .unwrap()
    }

    #[test]
    fn the_context_names_the_skills_and_this_version() {
        for (lang, novedades, no_las_anuncies, suya, otra) in [
            ("es", "Novedades", "no las anuncies", NOVEDADES_ES, NEWS_EN),
            ("en", "What's new", "do not announce", NEWS_EN, NOVEDADES_ES),
        ] {
            let texto = contexto(lang, VERSION);
            for quiere in [
                "Tsuba",
                "tsuba:avance",
                "tsuba:taisho",
                "tsuba:pagina",
                primera(suya),
                novedades,
                no_las_anuncies,
                VERSION,
            ] {
                assert!(texto.contains(quiere), "{lang}: sin «{quiere}»:\n{texto}");
            }
            // Las novedades van en el idioma del sistema, sin mezclar.
            assert!(!texto.contains(primera(otra)), "{lang}:\n{texto}");
        }
        assert_ne!(contexto("es", VERSION), contexto("en", VERSION));
        // Otro idioma cuenta como inglés.
        assert_eq!(contexto("fr", VERSION), contexto("en", VERSION));
    }

    #[test]
    fn a_version_without_news_says_none() {
        let texto = contexto("es", "0.0.0-nunca");
        assert!(texto.contains("tsuba:avance"), "{texto}");
        assert!(!texto.contains("Novedades"), "{texto}");
        assert!(!texto.contains(primera(NOVEDADES_ES)), "{texto}");
        // Sin la sección en su idioma, ninguna: no se toma la del otro.
        let sin = "## 0.0.1\n\n- Otra cosa.\n";
        let texto = armar("en", VERSION, sin);
        assert!(!texto.contains("What's new"), "{texto}");
        assert!(!texto.contains(primera(NOVEDADES_ES)), "{texto}");
    }

    #[test]
    fn the_output_is_the_session_start_json() {
        let json: Value = serde_json::from_str(&salida("es", VERSION)).unwrap();
        assert_eq!(json["hookSpecificOutput"]["hookEventName"], "SessionStart");
        assert_eq!(
            json["hookSpecificOutput"]["additionalContext"],
            contexto("es", VERSION)
        );
        assert_eq!(json.as_object().unwrap().len(), 1, "{json}");
        assert!(!salida("en", VERSION).contains('\n'));
    }

    #[test]
    fn marcar_leaves_an_empty_private_file() {
        let state = crate::transcripcion::tests::scratch("inicio-marca");
        marcar(
            br#"{"session_id":"s-1","hook_event_name":"SessionStart"}"#,
            &state,
        )
        .unwrap();
        let marca = state.join(INICIOS).join("s-1");
        let meta = fs::metadata(&marca).unwrap();
        assert_eq!(meta.len(), 0);
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        let carpeta = fs::metadata(state.join(INICIOS)).unwrap();
        assert_eq!(carpeta.permissions().mode() & 0o777, 0o700);
        // Otra vez: sigue ahí, vacía.
        marcar(br#"{"session_id":"s-1"}"#, &state).unwrap();
        assert_eq!(fs::metadata(&marca).unwrap().len(), 0);
        // Lo que no sirve de nombre no marca nada.
        for stdin in [
            &br#"{"session_id":"../s-2"}"#[..],
            br#"{"session_id":"a/b"}"#,
            br#"{"session_id":""}"#,
            br#"{"session_id":7}"#,
            br#"{}"#,
            b"{roto",
            b"",
        ] {
            let _ = marcar(stdin, &state);
        }
        let hay: Vec<_> = fs::read_dir(state.join(INICIOS))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(hay, ["s-1"]);
        assert!(!state.join("agentes/s-2").exists());
        let _ = fs::remove_dir_all(&state);
    }

    #[test]
    fn marcar_needs_an_absolute_state_and_no_link() {
        // Una carpeta de estado relativa (sin `HOME` ni `TSUBA_STATE_DIR`) no marca nada en la carpeta actual.
        let relativa = Path::new("tsuba-inicio-relativa-que-no-debe-existir");
        assert!(marcar(br#"{"session_id":"s-1"}"#, relativa).is_err());
        assert!(!relativa.exists());
        // Un enlace en lugar de la marca: no lo sigue, y lo de la otra punta queda igual.
        let state = crate::transcripcion::tests::scratch("inicio-enlace");
        let fuera = state.join("fuera");
        fs::write(&fuera, "de alguien").unwrap();
        fs::create_dir_all(state.join(INICIOS)).unwrap();
        std::os::unix::fs::symlink(&fuera, state.join(INICIOS).join("s-1")).unwrap();
        assert!(marcar(br#"{"session_id":"s-1"}"#, &state).is_err());
        assert_eq!(fs::read_to_string(&fuera).unwrap(), "de alguien");
        // Una marca que ya está no se trunca ni cambia.
        fs::write(state.join(INICIOS).join("s-2"), "x").unwrap();
        marcar(br#"{"session_id":"s-2"}"#, &state).unwrap();
        assert_eq!(
            fs::read_to_string(state.join(INICIOS).join("s-2")).unwrap(),
            "x"
        );
        let _ = fs::remove_dir_all(&state);
    }
}
