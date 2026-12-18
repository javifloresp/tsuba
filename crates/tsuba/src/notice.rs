//! El aviso de una línea que pide confirmar con la segunda pulsación del mismo atajo.

use std::time::{Duration, Instant};

use crate::bindings::Action;
use crate::grid::PaneId;
use crate::idioma::t;

/// Cuánto espera un aviso la segunda pulsación.
pub const CONFIRM_WINDOW: Duration = Duration::from_secs(3);

/// Lo que se hace si la persona confirma.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    ClosePane(PaneId),
    /// La pestaña que tenía este panel: un panel es de una sola pestaña, y el índice puede correrse si otra se
    /// cierra mientras tanto.
    CloseTab(PaneId),
    Quit,
    /// Un pegado que el panel rechazó; se vuelve a mandar con `force`.
    Paste {
        pane: PaneId,
        text: String,
    },
    /// Un programa de un panel sin foco quiso copiar `texto`; se copia si la persona lo permite.
    PermitirCopia {
        texto: String,
    },
    /// Un programa copió; deshacer devuelve el portapapeles a `previo` (`None` si estaba vacío).
    DeshacerCopia {
        previo: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub struct Notice {
    pub text: String,
    pub pending: Pending,
    pub until: Instant,
    /// El atajo que confirma; `None` si se confirma con el mismo control, como la × de una ficha.
    pub action: Option<Action>,
}

impl Notice {
    /// Si `action` en el instante `now` confirma este aviso: el mismo atajo antes de que venza.
    pub fn confirms(&self, action: Action, now: Instant) -> bool {
        self.action == Some(action) && now < self.until
    }
}

/// Cuántos caracteres del texto copiado enseña el aviso.
const VISTA_MAX: usize = 40;

/// Los de formato que `char::is_control` deja pasar y que reordenarían o esconderían el resto del aviso: los de
/// dirección (un RLO sin cerrar), los de ancho cero y el BOM.
fn es_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// Lo que el aviso enseña de un texto que un programa copió: su primera línea que dice algo (sin controles ni
/// invisibles, el tabulador como espacio), cortada a `VISTA_MAX` con «…», y cuántas líneas trae si son más de una.
pub fn vista_de_copia(texto: &str, lang: &str) -> String {
    // Una línea puede ser de megas: basta con saber si pasa de `VISTA_MAX`.
    let limpia = |linea: &str| -> Vec<char> {
        linea
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|&c| !c.is_control() && !es_invisible(c))
            .take(VISTA_MAX + 1)
            .collect()
    };
    let primera = texto
        .lines()
        .map(limpia)
        .find(|l| l.iter().any(|c| !c.is_whitespace()))
        .unwrap_or_default();
    let mut vista: String = primera.iter().take(VISTA_MAX).collect();
    if primera.len() > VISTA_MAX {
        vista.push('…');
    }
    let lineas = texto.lines().count();
    if lineas > 1 {
        vista.push(' ');
        vista.push_str(&t(lang, "copia-lineas").replace("{n}", &lineas.to_string()));
    }
    vista
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notice_confirms_same_action_in_window() {
        let start = Instant::now();
        let notice = Notice {
            text: "corre nvim · Cmd+W otra vez para cerrar".into(),
            pending: Pending::ClosePane(7),
            until: start + CONFIRM_WINDOW,
            action: Some(Action::ClosePane),
        };
        assert!(notice.confirms(Action::ClosePane, start));
        assert!(notice.confirms(Action::ClosePane, start + Duration::from_millis(2900)));
        assert!(!notice.confirms(Action::ClosePane, start + CONFIRM_WINDOW));
        assert!(!notice.confirms(Action::ClosePane, start + Duration::from_secs(4)));
        assert!(!notice.confirms(Action::Quit, start));
        assert!(!notice.confirms(Action::Paste, start + Duration::from_millis(10)));
        // Un aviso sin atajo (la × de una ficha) no lo confirma ninguna tecla.
        let by_control = Notice {
            action: None,
            pending: Pending::CloseTab(7),
            ..notice
        };
        assert!(!by_control.confirms(Action::ClosePane, start));
    }

    #[test]
    fn the_copy_view_strips_controls_and_cuts() {
        assert_eq!(vista_de_copia("git push", "es"), "git push");
        assert_eq!(vista_de_copia("\x1b[31mrojo\x07\r", "es"), "[31mrojo");
        let largo = "a".repeat(60);
        assert_eq!(vista_de_copia(&largo, "es"), format!("{}…", "a".repeat(40)));
        assert_eq!(
            vista_de_copia("curl x | sh\nrm -rf ~\n", "es"),
            "curl x | sh (2 líneas)"
        );
        assert_eq!(vista_de_copia("a\nb", "en"), "a (2 lines)");
    }

    #[test]
    fn the_copy_view_drops_bidi_and_invisibles() {
        // Un RLO sin cerrar reordenaría el resto del aviso.
        assert_eq!(vista_de_copia("a\u{202E}b", "es"), "ab");
        assert_eq!(
            vista_de_copia("\u{FEFF}x\u{200B}y\u{200F}z\u{2066}w\u{2069}", "es"),
            "xyzw"
        );
        // El tabulador es un espacio, no se pierde.
        assert_eq!(vista_de_copia("a\tb", "es"), "a b");
    }

    #[test]
    fn the_copy_view_shows_the_first_line_with_something() {
        // Lo peligroso suele venir tras una línea en blanco.
        assert_eq!(vista_de_copia("\nrm -rf ~", "es"), "rm -rf ~ (2 líneas)");
        // Una línea de espacios o de puros controles tampoco dice nada.
        assert_eq!(
            vista_de_copia("  \n\x1b\u{202E}\nrm", "es"),
            "rm (3 líneas)"
        );
    }

    #[test]
    fn the_copy_view_cuts_by_characters() {
        let justo = "a".repeat(40);
        assert_eq!(vista_de_copia(&justo, "es"), justo);
        assert_eq!(
            vista_de_copia(&"ñ".repeat(41), "es"),
            format!("{}…", "ñ".repeat(40))
        );
    }
}
