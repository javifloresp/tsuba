//! `tsuba-agentes inicio`: el hook `SessionStart` del plugin `tsuba` (`paneles/tsuba/hooks/hooks.json`). Le dice a
//! Claude, en el idioma de `LANG`, qué es Tsuba, qué skills tiene y cuándo ofrecerlos, y las novedades de esta versión
//! (`paneles/tsuba/NOVEDADES.md`), con la indicación de no anunciarlas. Deja una marca de la sesión en la carpeta de
//! estado del panel: así el plugin «agentes» sabe que Claude Code cargó el plugin.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use serde_json::{Value, json};

use crate::{idioma, lineas};

/// Las marcas de las sesiones que pasaron por `inicio`, en la carpeta de estado: un archivo vacío por `session_id`.
pub const INICIOS: &str = "agentes/inicios";

/// Las novedades de cada versión, las del plugin.
const NOVEDADES: &str = include_str!("../../../paneles/tsuba/NOVEDADES.md");

/// Lo más que se lee del stdin: el `SessionStart` trae unos cientos de bytes.
const MAX_STDIN: u64 = 64 << 10;

/// El `additionalContext`: qué es Tsuba, sus tres skills y cuándo ofrecerlos, y las novedades de `version` (la sección
/// de NOVEDADES.md, incluida con include_str!), con «no las anuncies; úsalas si vienen al caso».
pub fn contexto(lang: &str, version: &str) -> String {
    let mut texto = idioma::t(lang, "inicio-contexto").to_owned();
    if let Some(novedades) = novedades(NOVEDADES, version) {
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
pub fn marcar(stdin: &[u8], state: &Path) -> io::Result<()> {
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
        .truncate(true)
        .mode(0o600)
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

    /// El primer renglón de la sección de `VERSION` en NOVEDADES.md, sin la raya.
    fn primera_novedad() -> &'static str {
        include_str!("../../../paneles/tsuba/NOVEDADES.md")
            .split(&format!("## {VERSION}\n"))
            .nth(1)
            .and_then(|s| s.lines().find(|l| !l.trim().is_empty()))
            .map(|l| l.trim_start_matches(['-', ' ']))
            .unwrap()
    }

    #[test]
    fn the_context_names_the_skills_and_this_version() {
        let novedad = primera_novedad();
        for (lang, novedades, no_las_anuncies) in [
            ("es", "Novedades", "no las anuncies"),
            ("en", "What's new", "do not announce"),
        ] {
            let texto = contexto(lang, VERSION);
            for quiere in [
                "Tsuba",
                "tsuba:avance",
                "tsuba:taisho",
                "tsuba:pagina",
                novedad,
                novedades,
                no_las_anuncies,
                VERSION,
            ] {
                assert!(texto.contains(quiere), "{lang}: sin «{quiere}»:\n{texto}");
            }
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
        assert!(!texto.contains(primera_novedad()), "{texto}");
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
}
