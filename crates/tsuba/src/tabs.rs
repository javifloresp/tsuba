//! Las pestañas: qué paneles tiene cada una y su etiqueta. Las fichas donde se ven están en `header.rs`.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::grid::PaneId;
use crate::layout::Node;
use crate::motion::{Desvio, Grow};
use crate::proyecto::ProyectoId;

pub struct Tab {
    /// El nombre que le puso la persona; gana a todo lo demás.
    pub name: Option<String>,
    pub root: Node,
    pub focus: PaneId,
    /// Solo se ve el panel con foco, a todo lo ancho.
    pub zoom: bool,
    /// Mientras su ficha nace: cuánto se ve. La pestaña ya existe entera; solo la ficha crece.
    pub grow: Option<Grow>,
    /// Mientras su ficha va a un lugar nuevo de la fila.
    pub desvio: Option<Desvio>,
    /// El proyecto donde se abrió: no cambia aunque sus paneles hagan `cd` a otro repo.
    pub proyecto: ProyectoId,
    /// La rama, si se abrió en un worktree: sin nombre puesto, la ficha la muestra.
    pub rama: Option<String>,
    /// Quién es, mientras viva la app: no cambia aunque se dividan o se cierren sus paneles. La Mesa la usa para saber
    /// qué renglón suyo vino de esta pestaña (`App::mesa_de`).
    pub serie: u64,
    /// Mientras su agente trabaja, te espera o dio error, y mientras se apaga al dejar de hacerlo; si terminó, hasta
    /// que entras (`App::brillos`).
    pub brillo: Option<crate::brillo::Brillo>,
}

impl Tab {
    /// Una pestaña con un solo panel, `id`, en `proyecto`.
    pub fn new(id: PaneId, proyecto: ProyectoId) -> Tab {
        static SERIE: AtomicU64 = AtomicU64::new(1);
        Tab {
            name: None,
            root: Node::Leaf(id),
            focus: id,
            zoom: false,
            grow: None,
            desvio: None,
            proyecto,
            rama: None,
            serie: SERIE.fetch_add(1, Ordering::Relaxed),
            brillo: None,
        }
    }
}

/// El último título de un panel y si lo puso un programa en primer plano y no la shell.
#[derive(Clone, Debug, PartialEq)]
pub struct Title {
    pub text: String,
    pub by_program: bool,
}

/// «nvim»: tal como se escribe, sin mayúsculas (spec 6.3), lo primero que haya de:
/// - el nombre que le puso la persona, que se guarda tal cual la escribió;
/// - el título del panel con foco, solo si lo puso un programa (el de la shell, `usuario@host:…`, dice poco);
/// - su carpeta, `~` si es la casa (`home`);
/// - «shell».
///
/// No se corta aquí: la ficha corta el texto por celdas con «…» (`header::ficha_width`).
pub fn tab_label(
    name: Option<&str>,
    title: Option<&Title>,
    folder: Option<&Path>,
    home: Option<&Path>,
) -> String {
    let given = |t: &&str| !t.trim().is_empty();
    let program = title.filter(|t| t.by_program).map(|t| t.text.as_str());
    name.filter(given)
        .or(program.filter(given))
        .map(str::to_owned)
        .or_else(|| folder_name(folder?, home))
        .unwrap_or_else(|| "shell".into())
}

/// El nombre de una carpeta: `~` si es la casa (`home`). La raíz no tiene.
pub fn folder_name(folder: &Path, home: Option<&Path>) -> Option<String> {
    if home == Some(folder) {
        return Some("~".to_owned());
    }
    folder.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// El `text_input` con que se renombra una pestaña.
pub const RENAME: &str = "tsuba.rename";

#[cfg(test)]
mod tests {
    use super::*;

    fn program(text: &str) -> Title {
        Title {
            text: text.into(),
            by_program: true,
        }
    }

    fn shell(text: &str) -> Title {
        Title {
            text: text.into(),
            by_program: false,
        }
    }

    const HOME_DIR: &str = "/Users/ana";

    fn home() -> Option<&'static Path> {
        Some(Path::new(HOME_DIR))
    }

    #[test]
    fn label_has_no_number() {
        let folder = Some(Path::new("/x/tsuba"));
        assert_eq!(tab_label(None, None, folder, home()), "tsuba");
    }

    #[test]
    fn label_name_wins() {
        let folder = Some(Path::new("/x/tsuba"));
        let nvim = program("nvim");
        assert_eq!(tab_label(Some("api"), Some(&nvim), folder, home()), "api");
    }

    #[test]
    fn label_program_title_wins_over_folder() {
        let folder = Some(Path::new("/x/tsuba"));
        let nvim = program("nvim");
        assert_eq!(tab_label(None, Some(&nvim), folder, home()), "nvim");
    }

    #[test]
    fn label_ignores_shell_title() {
        let title = shell("ana@MacBook-Pro:~/x/tsuba");
        let folder = Some(Path::new("/x/tsuba"));
        assert_eq!(tab_label(None, Some(&title), folder, home()), "tsuba");
    }

    #[test]
    fn label_home_is_tilde() {
        assert_eq!(
            tab_label(None, None, Some(Path::new(HOME_DIR)), home()),
            "~"
        );
        assert_eq!(
            tab_label(None, None, Some(Path::new("/Users/ana/")), home()),
            "~",
            "con «/» al final también"
        );
        // Sin saber cuál es la casa, se ve su nombre.
        assert_eq!(
            tab_label(None, None, Some(Path::new(HOME_DIR)), None),
            "ana"
        );
    }

    #[test]
    fn label_without_anything_is_shell() {
        assert_eq!(tab_label(None, None, None, home()), "shell");
        assert_eq!(tab_label(None, Some(&shell("zsh")), None, home()), "shell");
    }

    #[test]
    fn label_keeps_the_whole_name() {
        // El corte es de la ficha, por celdas: aquí el texto llega entero.
        let long = "x".repeat(256);
        let label = tab_label(None, Some(&program(&long)), None, home());
        assert_eq!(label, "x".repeat(256));
        // Un título o un nombre vacíos no dejan la pestaña sin nombre.
        assert_eq!(
            tab_label(
                Some(" "),
                Some(&program(" ")),
                Some(Path::new("/a/b")),
                home()
            ),
            "b"
        );
    }

    #[test]
    fn label_is_as_typed() {
        // Spec 6.3: la ficha se lee tal como se escribe, sin mayúsculas, sea nombre, título o carpeta.
        let cargo = program("cargo watch");
        let label = tab_label(None, Some(&cargo), None, home());
        assert_eq!(label, "cargo watch");
        // La ficha lo mide así, y mide lo mismo que en mayúsculas: Space Mono es monoespaciada.
        let (text, width) = crate::header::ficha_width(&label, 7.0);
        assert_eq!(text, "cargo watch");
        assert_eq!(width, crate::header::ficha_width("CARGO WATCH", 7.0).1);
        assert_eq!(tab_label(Some("Mi API"), None, None, home()), "Mi API");
        assert_eq!(
            tab_label(None, None, Some(Path::new("/x/Tsuba")), home()),
            "Tsuba"
        );
    }
}
