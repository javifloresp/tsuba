//! Lo que hacen por dentro los agentes de un plan, contado desde los hooks de Claude Code: una línea de qué hace cada
//! uno, los mensajes cortados y la etiqueta que ata a un subagente con su plan y su tarea.
//!
//! Los campos salen de lo que se vio llegar a los hooks (`claude -p` 2.1.346, la prueba de la Task 1):
//! - De `tool_input` solo se leen las claves de `Entrada`. El texto de lo que se escribe (`content`, `new_string`,
//!   `old_string`…) y la respuesta de las herramientas no se guardan: serde los salta sin copiarlos.
//! - De `SendMessage`, `to` y `message`. El `content` que agrega el `PreToolUse` viene recortado y no se usa. `to` es
//!   `"main"` (del subagente al padre), el `agentId` crudo (del padre) o, según la definición de la herramienta, un
//!   nombre con un ` [ref]` al final, que se quita.
//! - `name` en `Agent` y la herramienta `SubagentHandback` no salieron en `claude -p`: se leen si llegan, y nada
//!   depende de ellos.
//! - La etiqueta va en el prompt del `Agent` (`plan: <id> · tarea: <n>`): el `cwd` de los hooks del subagente es
//!   siempre el del padre, aunque haga `cd`, así que la carpeta no dice de qué plan es.
//!
//! Se guarda: el verbo y su argumento, de hasta `MAX_ARG` caracteres; el encargo y el informe, de hasta `MAX_DETALLE`
//! bytes; cada mensaje del hilo, de hasta `MAX_MENSAJE` bytes. Los tres topes incluyen el «…» del corte.

use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::lineas::file_name;
use crate::transcripcion::one_line;

/// Lo más que lleva un mensaje del hilo, en bytes, con el «…» del corte incluido.
pub const MAX_MENSAJE: usize = tsuba_plugin::MAX_MSG;
/// Lo más que lleva el encargo o el informe de un subagente en su detalle, en bytes.
pub const MAX_DETALLE: usize = 1024;
/// Lo más que lleva el argumento de un verbo, en caracteres.
const MAX_ARG: usize = 120;

/// Qué hace un agente, por la herramienta que corre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verbo {
    Corre,
    Lee,
    Escribe,
    Busca,
    Encarga,
    Manda,
    Entrega,
    Usa,
}

/// Lo que se lee de `tool_input`: solo estas claves. Lo demás (`content`, `new_string`…) serde lo salta sin guardarlo.
/// Una clave con otro tipo (la de una herramienta MCP puede ser cualquier cosa) queda en `None` y no tira el evento.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Entrada {
    #[serde(deserialize_with = "texto")]
    pub command: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub file_path: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub notebook_path: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub path: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub pattern: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub url: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub query: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub description: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub prompt: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub subagent_type: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub name: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub to: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub message: Option<String>,
    #[serde(deserialize_with = "texto")]
    pub skill: Option<String>,
    #[serde(deserialize_with = "si_no")]
    pub run_in_background: Option<bool>,
}

/// La cadena, si lo es; cualquier otro valor, `None`.
fn texto<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => Some(s),
        _ => None,
    })
}

/// El booleano, si lo es; cualquier otro valor, `None`.
fn si_no<'de, D: Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(Value::deserialize(d)?.as_bool())
}

/// El verbo y su argumento en una línea de hasta MAX_ARG caracteres; una ruta, relativa a `cwd` si está dentro.
pub fn resumen(tool: &str, input: &Entrada, cwd: Option<&Path>) -> (Verbo, String) {
    fn campo(c: &Option<String>) -> &str {
        c.as_deref().unwrap_or("")
    }
    let ruta = |c: &Option<String>| {
        let ruta = campo(c);
        cwd.and_then(|cwd| Path::new(ruta).strip_prefix(cwd).ok())
            .map(|dentro| dentro.to_string_lossy())
            .filter(|dentro| !dentro.is_empty())
            .map_or_else(|| ruta.to_string(), |dentro| dentro.into_owned())
    };
    let (verbo, arg) = match tool {
        "Bash" => {
            let comando = campo(&input.command);
            let renglon = comando.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            (Verbo::Corre, renglon.to_string())
        }
        "Read" => (Verbo::Lee, ruta(&input.file_path)),
        "Edit" | "MultiEdit" | "Write" => (Verbo::Escribe, ruta(&input.file_path)),
        "NotebookEdit" => (Verbo::Escribe, ruta(&input.notebook_path)),
        "Grep" | "Glob" => (Verbo::Busca, campo(&input.pattern).to_string()),
        "WebFetch" => (Verbo::Lee, host(campo(&input.url)).to_string()),
        "WebSearch" => (Verbo::Busca, campo(&input.query).to_string()),
        "Agent" => (Verbo::Encarga, campo(&input.description).to_string()),
        "SendMessage" => (Verbo::Manda, sin_ref(campo(&input.to)).to_string()),
        "SubagentHandback" => (Verbo::Entrega, String::new()),
        "Skill" => (Verbo::Usa, campo(&input.skill).to_string()),
        _ => {
            let mcp = tool.strip_prefix("mcp__").and_then(|t| t.split_once("__"));
            (Verbo::Usa, mcp.map_or(tool, |(_, t)| t).to_string())
        }
    };
    (verbo, one_line(&arg, MAX_ARG))
}

/// El `to` de `SendMessage` sin el ` [<ref>]` final con que la herramienta distingue dos agentes del mismo nombre.
pub fn sin_ref(to: &str) -> &str {
    to.strip_suffix(']')
        .and_then(|t| t.rsplit_once(" ["))
        .filter(|(_, r)| {
            !r.is_empty()
                && r.bytes()
                    .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        })
        .map_or(to, |(nombre, _)| nombre)
}

/// El host de `url`, sin usuario, contraseña ni puerto (que pueden llevar secretos o no decir nada).
fn host(url: &str) -> &str {
    let resto = url.split_once("://").map_or(url, |(_, r)| r);
    let autoridad = resto.split(['/', '?', '#']).next().unwrap_or("");
    let autoridad = autoridad.rsplit_once('@').map_or(autoridad, |(_, h)| h);
    match autoridad.find(']') {
        Some(fin) if autoridad.starts_with('[') => &autoridad[..=fin],
        _ => autoridad.split(':').next().unwrap_or(""),
    }
}

/// `texto` en hasta `max` bytes, cortado en un borde de carácter con «…» al final si sobra; sin caracteres de control
/// salvo `\n` y `\t`.
pub fn cortar(texto: &str, max: usize) -> String {
    let mut out = String::new();
    // Hasta dónde se puede quedar el texto si hay que cortar: lo que deja sitio al «…».
    let mut corte = 0;
    for c in texto
        .chars()
        .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
    {
        if out.len() + c.len_utf8() > max {
            // Con un tope menor que el «…», lo que cupo sin él.
            if max >= '…'.len_utf8() {
                out.truncate(corte);
                out.push('…');
            }
            return out;
        }
        out.push(c);
        if out.len() + '…'.len_utf8() <= max {
            corte = out.len();
        }
    }
    out
}

/// La línea `plan: <id> · tarea: <n>` en cualquier renglón de `prompt` (recortado), con `<id>` válido para `file_name`.
pub fn etiqueta(prompt: &str) -> Option<(String, u32)> {
    prompt.lines().find_map(|renglon| {
        let (id, n) = renglon
            .trim()
            .strip_prefix("plan: ")?
            .split_once(" · tarea: ")?;
        if !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((file_name(id)?.to_string(), n.parse().ok()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn e(v: serde_json::Value) -> Entrada {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn what_it_does_fits_in_one_line() {
        let cwd = Some(Path::new("/r/kiosko"));
        assert_eq!(
            resumen(
                "Bash",
                &e(json!({"command": "cargo test --workspace\necho fin"})),
                cwd
            ),
            (Verbo::Corre, "cargo test --workspace".into())
        );
        assert_eq!(
            resumen(
                "Read",
                &e(json!({"file_path": "/r/kiosko/src/pagos/qr.rs"})),
                cwd
            ),
            (Verbo::Lee, "src/pagos/qr.rs".into())
        );
        assert_eq!(
            resumen(
                "Edit",
                &e(json!({"file_path": "/r/kiosko/src/caja/corte.rs", "new_string": "SECRETO"})),
                cwd
            ),
            (Verbo::Escribe, "src/caja/corte.rs".into())
        );
        assert_eq!(
            resumen(
                "Write",
                &e(json!({"file_path": "/tmp/x.txt", "content": "SECRETO"})),
                cwd
            ),
            (Verbo::Escribe, "/tmp/x.txt".into())
        );
        assert_eq!(
            resumen("Grep", &e(json!({"pattern": "fn corte"})), cwd),
            (Verbo::Busca, "fn corte".into())
        );
        assert_eq!(
            resumen(
                "WebFetch",
                &e(json!({"url": "https://docs.rs/iced/latest"})),
                cwd
            ),
            (Verbo::Lee, "docs.rs".into())
        );
        assert_eq!(
            resumen(
                "Agent",
                &e(json!({"description": "revisa T3", "prompt": "SECRETO"})),
                cwd
            ),
            (Verbo::Encarga, "revisa T3".into())
        );
        assert_eq!(
            resumen(
                "SendMessage",
                &e(json!({"to": "construye", "message": "SECRETO"})),
                cwd
            ),
            (Verbo::Manda, "construye".into())
        );
        assert_eq!(
            resumen("SubagentHandback", &e(json!({"message": "SECRETO"})), cwd),
            (Verbo::Entrega, String::new())
        );
        assert_eq!(
            resumen("mcp__github__list_prs", &e(json!({})), cwd),
            (Verbo::Usa, "list_prs".into())
        );
        let (_, largo) = resumen("Bash", &e(json!({"command": "x".repeat(500)})), None);
        assert_eq!(largo.chars().count(), 120);
        assert!(largo.ends_with('…'));
    }

    #[test]
    fn every_tool_has_its_verb() {
        let cwd = Some(Path::new("/r/kiosko"));
        let casos = [
            (
                "MultiEdit",
                json!({"file_path": "/r/kiosko/a.rs"}),
                Verbo::Escribe,
                "a.rs",
            ),
            (
                "NotebookEdit",
                json!({"notebook_path": "/r/kiosko/n.ipynb"}),
                Verbo::Escribe,
                "n.ipynb",
            ),
            (
                "Glob",
                json!({"pattern": "**/*.rs", "path": "/r"}),
                Verbo::Busca,
                "**/*.rs",
            ),
            (
                "WebSearch",
                json!({"query": "iced float"}),
                Verbo::Busca,
                "iced float",
            ),
            (
                "Skill",
                json!({"skill": "tsuba-avance"}),
                Verbo::Usa,
                "tsuba-avance",
            ),
            (
                "ToolSearch",
                json!({"query": "select:SendMessage"}),
                Verbo::Usa,
                "ToolSearch",
            ),
            // Con un ` [ref]` al final, como lo documenta `SendMessage`, se queda el nombre.
            (
                "SendMessage",
                json!({"to": "worker [3fa9c1]"}),
                Verbo::Manda,
                "worker",
            ),
            // La ruta de una carpeta hermana con el mismo principio no está dentro.
            (
                "Read",
                json!({"file_path": "/r/kiosko2/x.rs"}),
                Verbo::Lee,
                "/r/kiosko2/x.rs",
            ),
            // Ni usuario ni contraseña ni puerto: solo el host.
            (
                "WebFetch",
                json!({"url": "http://ana:clave@localhost:3000/a?b=c"}),
                Verbo::Lee,
                "localhost",
            ),
            (
                "WebFetch",
                json!({"url": "http://[::1]:8080/x"}),
                Verbo::Lee,
                "[::1]",
            ),
            // Un comando que empieza con un renglón en blanco da el primero con algo.
            (
                "Bash",
                json!({"command": "\n  ls   -la\npwd"}),
                Verbo::Corre,
                "ls -la",
            ),
        ];
        for (tool, input, verbo, arg) in casos {
            assert_eq!(
                resumen(tool, &e(input), cwd),
                (verbo, arg.to_string()),
                "{tool}"
            );
        }
    }

    #[test]
    fn a_key_of_another_type_is_left_out() {
        let input = e(
            json!({"name": 1, "path": ["a"], "query": {"x": 1}, "file_path": "/r/kiosko/a",
            "run_in_background": "sí"}),
        );
        assert_eq!(
            resumen("Read", &input, Some(Path::new("/r/kiosko"))),
            (Verbo::Lee, "a".into())
        );
        assert_eq!(
            (input.name, input.path, input.query, input.run_in_background),
            (None, None, None, None)
        );
        assert_eq!(
            e(json!({"run_in_background": true, "to": null})).run_in_background,
            Some(true)
        );
    }

    #[test]
    fn what_is_not_read_is_not_kept() {
        let input = e(
            json!({"file_path": "/a", "content": "SECRETO", "new_string": "SECRETO", "old_string": "SECRETO"}),
        );
        assert!(!format!("{input:?}").contains("SECRETO"));
    }

    #[test]
    fn a_40_kb_message_is_cut_to_4_kb() {
        let c = cortar(&"ñ".repeat(20_000), MAX_MENSAJE); // 40 000 bytes
        assert!(c.len() <= 4096 && c.len() > 4000 && c.ends_with('…'));
        assert_eq!(cortar("corto\n\tok", MAX_MENSAJE), "corto\n\tok");
        assert_eq!(cortar("a\u{7}b\u{1b}c", 100), "abc");
    }

    #[test]
    fn the_cut_counts_the_ellipsis() {
        // «…» pesa 3 bytes y cabe dentro del tope: 4 093 de texto y el «…».
        let c = cortar(&"x".repeat(5_000), MAX_MENSAJE);
        assert_eq!((c.len(), c.ends_with('…')), (MAX_MENSAJE, true));
        // Justo en el tope no se corta.
        assert_eq!(
            cortar(&"x".repeat(MAX_MENSAJE), MAX_MENSAJE).len(),
            MAX_MENSAJE
        );
        // Lo que se quita no cuenta para el tope.
        assert_eq!(cortar("ab\u{7}", 2), "ab");
        assert_eq!(cortar("abc", 2), "ab");
    }

    #[test]
    fn the_label_says_plan_and_task() {
        assert_eq!(
            etiqueta("Haz esto.\nplan: 2026-12-12-corte · tarea: 7\nmás"),
            Some(("2026-12-12-corte".into(), 7))
        );
        assert_eq!(
            etiqueta("  plan: x_1 · tarea: 12  "),
            Some(("x_1".into(), 12))
        );
        for mala in [
            "plan: ../fuera · tarea: 1",
            "el plan: corte, tarea 7",
            "plan: corte · tarea: siete",
            "plan: corte",
            "plan: corte · tarea: +7",
            "plan:  · tarea: 1",
            "plan: corte · tarea: ",
        ] {
            assert_eq!(etiqueta(mala), None, "{mala}");
        }
    }
}
