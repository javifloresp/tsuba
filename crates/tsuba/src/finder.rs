//! El buscador de ⌘K: lo que se puede buscar (los paneles y las acciones), cómo se encuentra (por letras en orden, la
//! idea del buscador de Raccoon) y en qué orden sale. La paleta que lo muestra es de `palette.rs`.

use std::path::Path;

use crate::app::App;
use crate::bindings::{Action, Lado, Os};
use crate::grid::PaneId;
use crate::idioma::t;
use crate::input::shortcut;
use crate::layout::{Dir, Toward};
use crate::proyecto::ProyectoId;

/// Lo que junta a las entradas, en el orden en que salen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Tabs,
    Actions,
}

/// Lo que hace elegir una entrada.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// Va a ese panel y a su pestaña.
    Pane(PaneId),
    /// Corre la acción como si se hubiera tecleado su atajo.
    Act(Action),
    /// Abre la hoja «Nombre y cara» de ese proyecto: no tiene atajo, y solo está con un repo activo.
    NombreYCara(ProyectoId),
}

/// Una entrada del buscador.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub group: Group,
    /// Como se ve, y lo primero por lo que se encuentra.
    pub title: String,
    /// Lo que se ve junto al título; también se encuentra por él.
    pub detail: String,
    /// Lo que va a la derecha: su atajo.
    pub note: String,
    pub does: Does,
}

/// Una entrada encontrada, con las letras de su título que son las pedidas (índices de `char`). Vacío si se encontró
/// por su detalle o si no se pidió nada.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub entry: Entry,
    pub marks: Vec<usize>,
}

/// Las acciones del buscador, en el orden en que salen: todas las que tienen atajo salvo buscar (la paleta ya está
/// abierta), salir e ir a una pestaña (los paneles ya están en su grupo). Dividir y mover el foco van una vez por
/// dirección (Ruling R2). Las de GitHub solo salen con GitHub (`App::con_github`), y la
/// del plan, con uno en la pestaña.
pub const ACTIONS: [Action; 25] = [
    Action::NewTab,
    Action::NextTab,
    Action::PrevTab,
    Action::MoverPestana(Lado::Antes),
    Action::MoverPestana(Lado::Despues),
    Action::RenameTab,
    Action::Split(Dir::Right),
    Action::Split(Dir::Down),
    Action::Focus(Toward::Left),
    Action::Focus(Toward::Down),
    Action::Focus(Toward::Up),
    Action::Focus(Toward::Right),
    Action::Zoom,
    Action::Copy,
    Action::Paste,
    Action::SelectAll,
    Action::ClearHistory,
    Action::ClosePane,
    Action::AgentPanel,
    Action::Usage,
    Action::Plan,
    Action::Pagina,
    Action::GithubPrs,
    Action::GithubIssues,
    Action::Ajustes,
];

/// La acción del buscador que abre la hoja «Nombre y cara» del proyecto activo (`nombre_y_cara.rs`).
pub const NOMBRE_Y_CARA: &str = "Nombre y cara del proyecto";

/// El nombre de una acción en el buscador. Las que se agregaron desde el plan 7 siguen `lang` (`idioma.rs`); las de
/// antes, fijas hasta que pasen al catálogo.
pub fn name(action: Action, lang: &str) -> &'static str {
    match action {
        Action::NewTab => "Pestaña nueva",
        Action::GoToTab(_) => "Ir a la pestaña",
        Action::NextTab => "Pestaña siguiente",
        Action::PrevTab => "Pestaña anterior",
        Action::MoverPestana(Lado::Antes) => t(lang, "menu-mover-antes"),
        Action::MoverPestana(Lado::Despues) => t(lang, "menu-mover-despues"),
        Action::RenameTab => "Nombrar la pestaña",
        Action::Split(Dir::Right) => "Dividir a la derecha",
        Action::Split(Dir::Down) => "Dividir abajo",
        Action::Focus(Toward::Left) => "Foco a la izquierda",
        Action::Focus(Toward::Down) => "Foco abajo",
        Action::Focus(Toward::Up) => "Foco arriba",
        Action::Focus(Toward::Right) => "Foco a la derecha",
        Action::Zoom => "Zoom al panel",
        Action::Copy => "Copiar",
        Action::Deshacer => t(lang, "deshacer-la-copia"),
        Action::Paste => "Pegar",
        Action::SelectAll => "Seleccionar el panel completo",
        Action::ClearHistory => "Limpiar lo que pasó",
        Action::ClosePane => "Cerrar el panel",
        Action::Quit => "Salir",
        Action::Find => "Buscar",
        Action::AgentPanel => "Panel del agente",
        Action::Usage => "Consumo de los agentes",
        Action::Plan => t(lang, "plan-del-agente"),
        Action::Pagina => t(lang, "pagina"),
        Action::Cajon => "Ir a proyecto o worktree",
        Action::Worktrees => "Worktrees del proyecto",
        Action::GithubPrs => t(lang, "pr-del-proyecto"),
        Action::GithubIssues => t(lang, "issues-del-proyecto"),
        Action::Proyecto => "Panel del proyecto",
        Action::Ajustes => t(lang, "ajustes"),
        Action::Atajos => t(lang, "atajos"),
    }
}

/// Dónde está cada letra de `asked` en `text`, si están todas y en su orden, sin importar lo que haya entre ellas, las
/// mayúsculas ni los acentos (`same`): «prt» está en «Porter». Los espacios de `asked` no cuentan. Si aparecen más de
/// una vez, las más juntas, y entre esas las primeras. Índices de `char`, no de byte; vacío si no se pidió nada.
pub fn letters_in_order(text: &str, asked: &str) -> Option<Vec<usize>> {
    let wanted: Vec<char> = asked.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(&first) = wanted.first() else {
        return Some(Vec::new());
    };
    let letters: Vec<char> = text.chars().collect();
    let mut best: Option<Vec<usize>> = None;
    for start in (0..letters.len()).filter(|&i| same(letters[i], first)) {
        // Desde cada lugar de la primera, las demás lo antes posible: así terminan lo antes posible. Si desde esta no
        // están todas, desde una posterior tampoco.
        let mut marks = vec![start];
        for &c in &wanted[1..] {
            let from = marks[marks.len() - 1] + 1;
            match letters[from..].iter().position(|&l| same(l, c)) {
                Some(at) => marks.push(from + at),
                None => return best,
            }
        }
        if best.as_ref().is_none_or(|b| spread(&marks) < spread(b)) {
            best = Some(marks);
        }
    }
    best
}

/// La misma letra, sin importar mayúsculas ni el acento, la diéresis o la tilde de la ñ (Ruling R8): «paso» encuentra
/// «pasó» y «pestana», «Pestaña». Se compara `char` contra `char`, así que las marcas siguen siendo índices de `char`.
fn same(a: char, b: char) -> bool {
    a == b || plain(a).eq(plain(b))
}

/// Una letra en minúsculas y sin su marca.
pub(crate) fn plain(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase().map(|l| match l {
        'á' => 'a',
        'é' => 'e',
        'í' => 'i',
        'ó' => 'o',
        'ú' | 'ü' => 'u',
        'ñ' => 'n',
        other => other,
    })
}

/// Cuánto ocupan las letras encontradas, de la primera a la última.
fn spread(marks: &[usize]) -> usize {
    match (marks.first(), marks.last()) {
        (Some(first), Some(last)) => last - first,
        _ => 0,
    }
}

/// Lo que se encuentra con `asked`, en orden:
/// 1. por grupo;
/// 2. en cada grupo, primero las que lo tienen en el título y luego las que solo en el detalle;
/// 3. entre esas, las de letras más juntas, y luego las que empiezan antes;
/// 4. al empatar, en el orden de `entries`.
///
/// Sin nada pedido, todas, en el orden de sus grupos.
pub fn find(entries: &[Entry], asked: &str) -> Vec<Found> {
    let mut found: Vec<_> = entries
        .iter()
        .filter_map(|entry| {
            let (by_detail, at) = match letters_in_order(&entry.title, asked) {
                Some(marks) => (false, marks),
                None => (true, letters_in_order(&entry.detail, asked)?),
            };
            let rank = (
                entry.group,
                by_detail,
                spread(&at),
                at.first().copied().unwrap_or(0),
            );
            let marks = if by_detail { Vec::new() } else { at };
            Some((
                rank,
                Found {
                    entry: entry.clone(),
                    marks,
                },
            ))
        })
        .collect();
    // `sort_by_key` es estable: al empatar quedan en el orden de `entries`.
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, f)| f).collect()
}

/// El detalle de un panel: su carpeta, con `~` por la casa, y el programa en primer plano, si hay.
pub(crate) fn pane_detail(
    folder: Option<&Path>,
    program: Option<&str>,
    home: Option<&Path>,
) -> String {
    let folder = folder.map(|f| match home.and_then(|h| f.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => f.display().to_string(),
    });
    folder
        .into_iter()
        .chain(program.map(str::to_owned))
        .collect::<Vec<_>>()
        .join(" · ")
}

impl App {
    /// Si una acción de GitHub va a hacer algo: la app no habla con GitHub, así que lo decide con lo que ya sabe. El
    /// proyecto activo tiene `origin` en github.com (lo que leyó `ubicar_con_origin` fuera de este hilo y guarda
    /// `Proyectos`) y un plugin atiende `atajo` en su `hello`; sin él, elegirla no haría nada.
    fn con_github(&self, atajo: &str) -> bool {
        self.proyectos.en_github(&self.proyecto_activo) && self.plugins.atiende(atajo)
    }

    /// Las entradas del buscador: una por panel, pestaña tras pestaña, y luego las acciones (`ACTIONS`) y, con un repo
    /// activo, «Nombre y cara del proyecto».
    ///
    /// Un panel se ve con la etiqueta de su pestaña, su carpeta y su programa, y la tecla de su pestaña si es de las
    /// primeras nueve de la fila (las del proyecto activo). Una acción, con su nombre y su tecla.
    pub fn finder_entries(&self) -> Vec<Entry> {
        let mut entries = Vec::new();
        for (i, tab) in self.tabs.iter().enumerate() {
            let title = self.label_of(tab);
            let note = self
                .en_fila(i)
                .and_then(|r| u8::try_from(r + 1).ok())
                .filter(|n| *n <= 9)
                .map_or("", |n| shortcut(self.os, Action::GoToTab(n)));
            for id in tab.root.leaves() {
                let slot = self.panes.get(&id);
                let folder = slot.and_then(|s| s.pwd.as_deref().or(s.proc_cwd.as_deref()));
                // Una consulta al sistema por panel, solo al pedir las entradas.
                let program = slot.and_then(|s| s.pane.busy());
                entries.push(Entry {
                    group: Group::Tabs,
                    title: title.clone(),
                    detail: pane_detail(folder, program.as_deref(), self.home.as_deref()),
                    note: note.to_owned(),
                    does: Does::Pane(id),
                });
            }
        }
        let hay = |action: &Action| match action {
            Action::GithubPrs => self.con_github("github-prs"),
            Action::GithubIssues => self.con_github("github-issues"),
            Action::Plan => self.taisho_a_la_vista().is_some() || self.plan_a_la_vista().is_some(),
            // En Linux no hay página.
            Action::Pagina => self.os == Os::Mac,
            _ => true,
        };
        entries.extend(ACTIONS.into_iter().filter(hay).map(|action| Entry {
            group: Group::Actions,
            title: name(action, self.lang).to_owned(),
            detail: String::new(),
            note: shortcut(self.os, action).to_owned(),
            does: Does::Act(action),
        }));
        // «Sueltas» no se edita: con ella activa, la acción no está.
        if matches!(self.proyecto_activo, ProyectoId::Repo(_)) {
            entries.push(Entry {
                group: Group::Actions,
                title: NOMBRE_Y_CARA.to_owned(),
                detail: self.proyectos.nombre(&self.proyecto_activo),
                note: String::new(),
                does: Does::NombreYCara(self.proyecto_activo.clone()),
            });
        }
        entries
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;

    use super::*;
    use crate::bindings::{Bindings, Os, Resolved};
    use crate::tab_life::tests::{with_projects, with_tabs};

    fn entry(group: Group, title: &str, detail: &str) -> Entry {
        Entry {
            group,
            title: title.into(),
            detail: detail.into(),
            note: String::new(),
            does: Does::Act(Action::Zoom),
        }
    }

    #[test]
    fn letters_in_order_finds_scattered_letters() {
        assert_eq!(letters_in_order("Porter", "prt"), Some(vec![0, 2, 3]));
        // Fuera de orden no está; «ptr» sí, con la segunda «r».
        assert_eq!(letters_in_order("Porter", "tp"), None);
        assert_eq!(letters_in_order("Porter", "ptr"), Some(vec![0, 3, 5]));
        assert_eq!(letters_in_order("Porter", "P R"), Some(vec![0, 2]));
        assert_eq!(letters_in_order("x", ""), Some(vec![]));
        assert_eq!(letters_in_order("x", "  "), Some(vec![]));
        assert_eq!(letters_in_order("", "x"), None);
        // Si aparecen más de una vez, las más juntas: «app» al final, no la «a» del principio.
        assert_eq!(letters_in_order("a_p_p app", "app"), Some(vec![6, 7, 8]));
        // Igual de juntas: las primeras.
        assert_eq!(letters_in_order("ab ab", "ab"), Some(vec![0, 1]));
    }

    #[test]
    fn letters_ignore_case_and_count_chars() {
        // Índices de `char`: en bytes, «a» de «Ñandú» estaría en 2 y «ú» en 5.
        assert_eq!(letters_in_order("Ñandú", "anú"), Some(vec![1, 2, 4]));
        // Con la ñ como n (Ruling R8), «ñdú» encuentra la «N» de en medio, más junta que la «Ñ» del principio.
        assert_eq!(letters_in_order("ÑANDÚ", "ñdú"), Some(vec![2, 3, 4]));
        assert_eq!(letters_in_order("ñandú", "ÑA"), Some(vec![0, 1]));
        assert_eq!(letters_in_order("界 NVIM", "vm"), Some(vec![3, 5]));
    }

    #[test]
    fn letters_fold_accents_and_the_enye() {
        // Las vocales con acento o diéresis y la ñ valen sin su marca, de los dos lados (Ruling R8).
        assert_eq!(
            letters_in_order("Limpiar lo que pasó", "paso"),
            Some(vec![15, 16, 17, 18])
        );
        assert_eq!(
            letters_in_order("LÍMPIAR", "limpiar"),
            Some(vec![0, 1, 2, 3, 4, 5, 6])
        );
        assert_eq!(letters_in_order("PINGÜINO", "gui"), Some(vec![3, 4, 5]));
        assert_eq!(letters_in_order("paso", "PASÓ"), Some(vec![0, 1, 2, 3]));
        assert_eq!(
            letters_in_order("Pestaña", "pestana"),
            Some(vec![0, 1, 2, 3, 4, 5, 6])
        );
        assert_eq!(
            letters_in_order("PESTAÑA", "pestaña"),
            Some(vec![0, 1, 2, 3, 4, 5, 6])
        );
        // Quitar la marca no inventa letras: una sola ñ no son dos n.
        assert_eq!(letters_in_order("Pestaña", "pestanna"), None);
    }

    fn titles(found: &[Found]) -> Vec<&str> {
        found.iter().map(|f| f.entry.title.as_str()).collect()
    }

    #[test]
    fn find_ranks_title_before_detail_and_tight_before_loose() {
        let entries = [
            entry(Group::Tabs, "ZSH", "~/app"),
            entry(Group::Tabs, "a_p_p", ""),
            entry(Group::Tabs, "nada", "aquí"),
            entry(Group::Tabs, "APP", ""),
            // Igual de juntas que la anterior, pero más adelante en el título.
            entry(Group::Tabs, "xAPP", ""),
        ];
        let found = find(&entries, "app");
        assert_eq!(titles(&found), ["APP", "xAPP", "a_p_p", "ZSH"]);
        assert_eq!(found[0].marks, [0, 1, 2]);
        assert_eq!(found[1].marks, [1, 2, 3]);
        assert_eq!(found[2].marks, [0, 2, 4]);
        // Encontrada por su detalle: no hay letras que marcar en el título.
        assert!(found[3].marks.is_empty());
        // Al empatar, en el orden de entrada.
        let twins = [
            entry(Group::Tabs, "app uno", ""),
            entry(Group::Tabs, "app dos", ""),
        ];
        assert_eq!(titles(&find(&twins, "app")), ["app uno", "app dos"]);
        // Sin nada pedido, todas en su orden y sin marcas.
        let all = find(&entries, "");
        assert_eq!(all.len(), entries.len());
        assert!(
            all.iter()
                .zip(&entries)
                .all(|(f, e)| f.entry == *e && f.marks.is_empty())
        );
    }

    #[test]
    fn find_keeps_groups_in_order() {
        let entries = [
            entry(Group::Actions, "app", ""),
            entry(Group::Tabs, "a_x_p_y_p", ""),
            entry(Group::Actions, "pegar", ""),
            entry(Group::Tabs, "zsh", "~/app"),
        ];
        assert_eq!(titles(&find(&entries, "app")), ["a_x_p_y_p", "zsh", "app"]);
        assert_eq!(
            titles(&find(&entries, "")),
            ["a_x_p_y_p", "zsh", "app", "pegar"]
        );
    }

    #[test]
    fn the_names_of_plan_7_follow_the_language() {
        assert_eq!(name(Action::Ajustes, "es"), "Ajustes");
        assert_eq!(name(Action::Ajustes, "en"), "Settings");
        assert_eq!(name(Action::GithubPrs, "es"), "PR del proyecto");
        assert_eq!(name(Action::GithubIssues, "es"), "Issues del proyecto");
        assert_eq!(name(Action::GithubPrs, "en"), "Project PRs");
        assert_eq!(name(Action::GithubIssues, "en"), "Project issues");
        // Las de antes del plan 7 siguen fijas.
        assert_eq!(name(Action::NewTab, "en"), "Pestaña nueva");
        // Lo que lista la paleta sale en el idioma de la app, y se busca por eso.
        let mut app = with_tabs(&["a"], 0);
        let ajustes = |app: &App| {
            app.finder_entries()
                .into_iter()
                .filter(|e| e.does == Does::Act(Action::Ajustes))
                .map(|e| e.title)
                .collect::<Vec<_>>()
        };
        assert_eq!(ajustes(&app), ["Ajustes"]);
        let _ = app.update(crate::app::Message::DelSistema {
            lang: "en",
            reducir: false,
        });
        assert_eq!(ajustes(&app), ["Settings"]);
        let found = find(&app.finder_entries(), "settings");
        assert_eq!(
            found.first().map(|f| &f.entry.does),
            Some(&Does::Act(Action::Ajustes))
        );
    }

    /// Una app con una pestaña en el repo `/x/tsuba`, activo, con `origin` (o sin él) y con un plugin `github` que
    /// atiende `atajos`.
    fn con_github(origin: Option<&str>, atajos: &[&str]) -> App {
        use tsuba_plugin::{FromPlugin, VERSION};

        let repo = ProyectoId::Repo("/x/tsuba".into());
        let mut app = with_projects(&[("a", &repo)], 0);
        app.proyectos.conocer(&repo, origin.map(str::to_owned));
        if !atajos.is_empty() {
            let _ = app.update(crate::app::Message::Plugin(
                "github".into(),
                FromPlugin::Hello {
                    version: VERSION,
                    name: "github".into(),
                    shortcuts: atajos.iter().map(|a| (*a).to_owned()).collect(),
                },
            ));
        }
        app
    }

    /// Las acciones de GitHub que lista la paleta, con su nota.
    fn de_github(app: &App) -> Vec<(Action, String)> {
        app.finder_entries()
            .into_iter()
            .filter_map(|e| match e.does {
                Does::Act(a @ (Action::GithubPrs | Action::GithubIssues)) => Some((a, e.note)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_github_actions_need_github() {
        let ambos = ["github-prs", "github-issues"];
        // Con el proyecto en github.com y el plugin que las atiende, las dos, con su atajo.
        let mut app = con_github(Some("ana/tsuba"), &ambos);
        for (os, prs, issues) in [
            (Os::Mac, "Ctrl+Cmd+P", "Ctrl+Cmd+I"),
            (Os::Linux, "Ctrl+Alt+P", "Ctrl+Alt+I"),
        ] {
            app.en_os(os);
            assert_eq!(
                de_github(&app),
                [
                    (Action::GithubPrs, prs.to_owned()),
                    (Action::GithubIssues, issues.to_owned())
                ],
                "{os:?}"
            );
        }
        // Sin `origin` de github.com (otro host o ninguno), ninguna.
        assert!(de_github(&con_github(None, &ambos)).is_empty());
        // Sin el plugin, o con un plugin que solo atiende una, solo las que alguien atiende.
        assert!(de_github(&con_github(Some("ana/tsuba"), &[])).is_empty());
        let solo_prs = con_github(Some("ana/tsuba"), &["github-prs"]);
        assert_eq!(
            de_github(&solo_prs)
                .into_iter()
                .map(|(a, _)| a)
                .collect::<Vec<_>>(),
            [Action::GithubPrs]
        );
        // En «Sueltas», ninguna.
        let mut sueltas = con_github(Some("ana/tsuba"), &ambos);
        sueltas.proyecto_activo = ProyectoId::Sueltas;
        assert!(de_github(&sueltas).is_empty());
        // Ajustes sale siempre, con su atajo.
        let app = con_github(None, &[]);
        let ajustes: Vec<_> = app
            .finder_entries()
            .into_iter()
            .filter(|e| e.does == Does::Act(Action::Ajustes))
            .map(|e| e.note)
            .collect();
        assert_eq!(ajustes, [shortcut(app.os, Action::Ajustes)]);
    }

    #[test]
    fn every_action_has_a_name_and_a_key() {
        for os in [Os::Mac, Os::Linux] {
            for action in ACTIONS {
                assert!(!name(action, "es").is_empty(), "{action:?}");
                // En Linux no hay página.
                let sin_tecla = (os, action) == (Os::Linux, Action::Pagina);
                assert_eq!(
                    shortcut(os, action).is_empty(),
                    sin_tecla,
                    "{os:?} {action:?}"
                );
            }
        }
        // Buscar, salir e ir a una pestaña no están (Ruling R2).
        assert!(
            !ACTIONS
                .iter()
                .any(|a| matches!(a, Action::Find | Action::Quit | Action::GoToTab(_)))
        );
    }

    /// Lo que resuelve `Bindings` al teclear `label` como se lee: «Cmd+Shift+K», o «Alt+A Z» para el prefijo.
    pub(crate) fn type_label(os: Os, label: &str) -> Resolved {
        use iced::keyboard::key::Named;
        use iced::keyboard::{Key, Modifiers};

        let mut b = Bindings::new(os);
        let mut last = Resolved::PassThrough;
        for chord in label.split(' ') {
            let mut mods = Modifiers::empty();
            let mut key = Key::Unidentified;
            for part in chord.split('+') {
                match part {
                    "Cmd" => mods |= Modifiers::LOGO,
                    "Ctrl" => mods |= Modifiers::CTRL,
                    "Alt" => mods |= Modifiers::ALT,
                    "Shift" => mods |= Modifiers::SHIFT,
                    "Enter" => key = Key::Named(Named::Enter),
                    "Tab" => key = Key::Named(Named::Tab),
                    "←" => key = Key::Named(Named::ArrowLeft),
                    "→" => key = Key::Named(Named::ArrowRight),
                    "PgUp" => key = Key::Named(Named::PageUp),
                    "PgDn" => key = Key::Named(Named::PageDown),
                    c => key = Key::Character(c.to_lowercase().into()),
                }
            }
            last = b.resolve(&key, &key, mods, false);
        }
        last
    }

    #[test]
    fn the_plan_is_offered_only_when_there_is_one() {
        use crate::plan_vista::tests::{VENTANA, llega, mesa, plan_7};

        let mut app = mesa(1, VENTANA);
        let ofrece = |app: &App| {
            app.finder_entries()
                .iter()
                .any(|e| matches!(e.does, Does::Act(Action::Plan)))
        };
        assert!(!ofrece(&app));
        llega(&mut app, 100, Some(plan_7()));
        assert!(ofrece(&app));
        // Un tablero del taisho también, con su plan o sin él.
        use crate::taisho_vista::tests::{al_mando, llega as llega_tablero};
        llega_tablero(&mut app, 100, Some(al_mando()));
        assert!(ofrece(&app));
        llega(&mut app, 100, None);
        assert!(ofrece(&app));
        llega_tablero(&mut app, 100, None);
        assert!(!ofrece(&app));
    }

    #[test]
    fn each_note_is_the_key_that_runs_it() {
        let others = [
            Action::Find,
            Action::Quit,
            Action::Cajon,
            Action::Worktrees,
            Action::Proyecto,
            Action::Atajos,
            Action::Deshacer,
        ];
        let tabs = (1..=9).map(Action::GoToTab);
        for os in [Os::Mac, Os::Linux] {
            for action in ACTIONS.into_iter().chain(others).chain(tabs.clone()) {
                if (os, action) == (Os::Linux, Action::Pagina) {
                    continue;
                }
                let label = shortcut(os, action);
                assert_eq!(
                    type_label(os, label),
                    Resolved::Action(action),
                    "{os:?} {label}"
                );
            }
        }
    }

    #[test]
    fn a_pane_says_its_folder_and_program() {
        let home = Some(Path::new("/Users/ana"));
        let at = |p: &'static str| Some(Path::new(p));
        assert_eq!(pane_detail(at("/Users/ana"), None, home), "~");
        assert_eq!(
            pane_detail(at("/Users/ana/Sites/tsuba"), Some("nvim"), home),
            "~/Sites/tsuba · nvim"
        );
        // Otra carpeta que solo empieza igual no es la casa.
        assert_eq!(
            pane_detail(at("/Users/analuisa"), None, home),
            "/Users/analuisa"
        );
        assert_eq!(pane_detail(at("/tmp"), None, None), "/tmp");
        assert_eq!(pane_detail(None, Some("htop"), home), "htop");
        assert_eq!(pane_detail(None, None, home), "");
    }

    #[test]
    fn entries_are_the_panes_then_the_actions() {
        let names: Vec<String> = (1..=10).map(|i| format!("p{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let app = with_tabs(&names, 0);
        let entries = app.finder_entries();
        // En «Sueltas» no salen las de GitHub (`the_github_actions_need_github`), ni la del plan sin uno.
        let sin_github: Vec<Action> = ACTIONS
            .into_iter()
            .filter(|a| {
                let sin_pagina = app.os == Os::Linux && *a == Action::Pagina;
                !sin_pagina && !matches!(a, Action::GithubPrs | Action::GithubIssues | Action::Plan)
            })
            .collect();
        assert_eq!(entries.len(), 10 + sin_github.len());
        let (panes, actions) = entries.split_at(10);
        for (i, e) in panes.iter().enumerate() {
            assert_eq!(e.group, Group::Tabs);
            assert_eq!(e.title, format!("p{}", i + 1));
            assert_eq!(e.does, Does::Pane(100 + i as PaneId));
        }
        assert_eq!(panes[0].note, shortcut(app.os, Action::GoToTab(1)));
        assert_eq!(panes[8].note, shortcut(app.os, Action::GoToTab(9)));
        // La décima pestaña no tiene atajo.
        assert_eq!(panes[9].note, "");
        for (e, action) in actions.iter().zip(sin_github) {
            assert_eq!(e.group, Group::Actions);
            assert_eq!(e.title, name(action, "es"));
            assert_eq!(e.note, shortcut(app.os, action));
            assert_eq!(e.does, Does::Act(action));
        }
        assert_eq!(actions[0].title, "Pestaña nueva");
    }
}
