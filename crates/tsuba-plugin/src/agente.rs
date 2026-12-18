//! Los agentes que Tsuba reconoce, y cuándo un OSC 7501 cuenta: solo si hay un agente en primer plano del panel. Así
//! la salida de otro programa al frente (un `cat`, un `ssh`, un `make`) no puede hacerse pasar por él. El límite: se
//! mira al líder del grupo en primer plano, no a quién escribe; con un agente al frente, un trabajo de fondo lanzado
//! antes o un hijo del agente que escriba en /dev/tty todavía puede ponerle el estado.

/// Un agente que Tsuba reconoce por su programa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agente {
    Claude,
    Codex,
    Antigravity,
    Gemini,
    OpenCode,
}

impl Agente {
    /// El del programa en primer plano `programa`. Claude también se llama como su versión («2.1.341»).
    pub fn de(programa: &str) -> Option<Agente> {
        match programa {
            "claude" => Some(Agente::Claude),
            "codex" => Some(Agente::Codex),
            "agy" | "antigravity" => Some(Agente::Antigravity),
            "gemini" => Some(Agente::Gemini),
            "opencode" => Some(Agente::OpenCode),
            p => es_version(p).then_some(Agente::Claude),
        }
    }

    /// El que dice ser el `app` de un OSC 7501, sin importar mayúsculas: «claude-code» o «Claude Code» son Claude.
    pub fn de_app(app: &str) -> Option<Agente> {
        let app = app.to_lowercase();
        if app.starts_with("claude") {
            Some(Agente::Claude)
        } else if app.starts_with("codex") {
            Some(Agente::Codex)
        } else if app.starts_with("agy") || app.starts_with("antigravity") {
            Some(Agente::Antigravity)
        } else if app.starts_with("gemini") {
            Some(Agente::Gemini)
        } else if app.starts_with("opencode") {
            Some(Agente::OpenCode)
        } else {
            None
        }
    }
}

/// Tres números separados por puntos, sin nada más: «2.1.341», el nombre del programa de Claude del instalador nativo.
pub fn es_version(nombre: &str) -> bool {
    nombre.split('.').count() == 3
        && nombre
            .split('.')
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Si un estado (OSC 7501) con este `app` cuenta: hay un agente en primer plano y el `app` no nombra a otro. Un `app`
/// vacío o que no es de ningún agente cuenta, porque no se ha visto qué `app` manda cada agente (Claude 2.1.352 no
/// manda ninguno): basta con que el que está al frente sea un agente.
pub fn cuenta_el_estado(app: &str, primer_plano: Option<&str>) -> bool {
    let Some(frente) = primer_plano.and_then(Agente::de) else {
        return false;
    };
    Agente::de_app(app).is_none_or(|a| a == frente)
}

/// Si un borrado (OSC 7501 `state=clear`) cuenta: hay un agente en primer plano, sea cual sea.
pub fn cuenta_el_borrado(primer_plano: Option<&str>) -> bool {
    primer_plano.and_then(Agente::de).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_counts_only_with_an_agent_in_front_that_it_does_not_contradict() {
        for (app, frente) in [
            ("claude-code", Some("claude")),
            ("claude-code", Some("2.1.352")),
            ("Claude Code", Some("claude")),
            ("codex", Some("codex")),
            // Sin `app`, o con uno que no nombra a ningún agente: cuenta el que está al frente.
            ("", Some("claude")),
            ("", Some("2.1.352")),
            ("cc", Some("claude")),
        ] {
            assert!(cuenta_el_estado(app, frente), "{app:?} {frente:?}");
        }
        for (app, frente) in [
            ("codex", Some("claude")),
            ("claude-code", Some("cat")),
            ("claude-code", Some("ssh")),
            ("claude-code", Some("zsh")),
            ("claude-code", None),
            ("", None),
            ("make", Some("make")),
        ] {
            assert!(!cuenta_el_estado(app, frente), "{app:?} {frente:?}");
        }
    }

    #[test]
    fn an_osc_app_names_its_agent_in_any_case() {
        for (app, agente) in [
            ("claude-code", Some(Agente::Claude)),
            ("Claude Code", Some(Agente::Claude)),
            ("Codex CLI", Some(Agente::Codex)),
            ("agy", Some(Agente::Antigravity)),
            ("Antigravity", Some(Agente::Antigravity)),
            ("gemini-cli", Some(Agente::Gemini)),
            ("OpenCode", Some(Agente::OpenCode)),
            ("cargo", None),
            ("", None),
        ] {
            assert_eq!(Agente::de_app(app), agente, "{app:?}");
        }
    }

    #[test]
    fn a_clear_counts_only_with_an_agent_in_front() {
        for frente in [
            "claude",
            "2.1.352",
            "codex",
            "agy",
            "antigravity",
            "gemini",
            "opencode",
        ] {
            assert!(cuenta_el_borrado(Some(frente)), "{frente:?}");
        }
        for frente in [None, Some("zsh"), Some("cat"), Some("Claude"), Some("2.1")] {
            assert!(!cuenta_el_borrado(frente), "{frente:?}");
        }
    }
}
