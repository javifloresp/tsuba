//! Los atajos de la sección 6.7b del spec y el prefijo `Alt+a`.

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

use crate::input::shortcut;
use crate::layout::{Dir, Toward};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
}

/// A qué lado de la fila se mueve una pestaña.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lado {
    Antes,
    Despues,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewTab,
    GoToTab(u8),
    NextTab,
    PrevTab,
    /// La pestaña activa cambia de lugar con la de ese lado: Cmd+Shift y la flecha en la Mac, Ctrl+Shift+RePág y AvPág en
    /// Linux, donde las flechas así son de los programas.
    MoverPestana(Lado),
    Split(Dir),
    Focus(Toward),
    Zoom,
    ClearHistory,
    SelectAll,
    Copy,
    /// Deshace la última copia de un programa (OSC 52) mientras su aviso está a la vista: Cmd+Z en la Mac,
    /// Ctrl+Shift+Z en Linux. No va en la lista de atajos: solo lo ofrece el aviso.
    Deshacer,
    Paste,
    ClosePane,
    Quit,
    RenameTab,
    /// Abre el buscador: Cmd+K en la Mac, Ctrl+Shift+P en Linux.
    Find,
    /// El panel del agente: Cmd+J en la Mac, Ctrl+Shift+J en Linux. Va al plugin que lo atiende (`agent-panel`).
    AgentPanel,
    /// El consumo de los agentes: Cmd+Shift+U en la Mac, Ctrl+Shift+U en Linux. Va al plugin (`usage`).
    Usage,
    /// La tarjeta del plan del agente (`plan_vista.rs`): la esconde o la trae. Cmd+Shift+E en la Mac, Ctrl+Shift+E en
    /// Linux.
    Plan,
    /// La página de la pestaña (`pagina.rs`): la esconde o la trae. Cmd+Shift+B en la Mac; en Linux no hay.
    Pagina,
    /// El cajón de proyectos (`cajon.rs`): Cmd+P en la Mac, Ctrl+Shift+O en Linux (Ctrl+Shift+P ya es buscar), y el
    /// líder seguido de `p`.
    Cajon,
    /// El mismo cajón con el proyecto activo arriba, «Worktrees del proyecto» del spec 6.7b: Ctrl+Cmd+W en la Mac,
    /// Ctrl+Alt+W en Linux.
    Worktrees,
    /// El panel del proyecto activo, fijo (`panel_proyecto.rs`, spec 5.3): Cmd+Shift+G en la Mac, Ctrl+Shift+G en
    /// Linux.
    Proyecto,
    /// La capa de GitHub en PR: Ctrl+Cmd+P en la Mac, Ctrl+Alt+P en Linux. Va al plugin (`github-prs`).
    GithubPrs,
    /// La capa de GitHub en Issues: Ctrl+Cmd+I en la Mac, Ctrl+Alt+I en Linux. Va al plugin (`github-issues`).
    GithubIssues,
    /// La ventana de ajustes (`ajustes.rs`): Cmd+, en la Mac, Ctrl+, en Linux.
    Ajustes,
    /// La misma ventana en la sección Atajos: Cmd+/ en la Mac, Ctrl+/ en Linux.
    Atajos,
}

impl Action {
    /// Si la acción obra sobre el panel con foco: escribe en su PTY, toma su selección o lo cierra. Con la paleta arriba
    /// no corre (Ruling R6); las de pestañas, divisiones, foco y salir sí, porque no tocan el panel.
    pub fn on_pane(self) -> bool {
        match self {
            Action::ClearHistory
            | Action::SelectAll
            | Action::Copy
            | Action::Paste
            | Action::ClosePane => true,
            Action::NewTab
            | Action::GoToTab(_)
            | Action::NextTab
            | Action::PrevTab
            | Action::MoverPestana(_)
            | Action::Split(_)
            | Action::Focus(_)
            | Action::Zoom
            | Action::Deshacer
            | Action::Quit
            | Action::RenameTab
            | Action::Find
            | Action::AgentPanel
            | Action::Usage
            | Action::Plan
            | Action::Pagina
            | Action::Cajon
            | Action::Worktrees
            | Action::Proyecto
            | Action::GithubPrs
            | Action::GithubIssues
            | Action::Ajustes
            | Action::Atajos => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    Action(Action),
    Swallow,
    PassThrough,
}

/// El estado de los atajos: solo si el prefijo espera su segunda tecla.
pub struct Bindings {
    os: Os,
    prefix: bool,
}

impl Bindings {
    pub fn new(os: Os) -> Bindings {
        Bindings { os, prefix: false }
    }

    /// Deja de esperar la segunda tecla del prefijo: el Esc que lo cancelaría se lo quedó una capa o el renombrado.
    pub fn let_go(&mut self) {
        self.prefix = false;
    }

    /// Decide qué hace una pulsación (`KeyPressed`; las sueltas no pasan por aquí).
    ///
    /// - Los atajos se comparan con `key`, la tecla sin modificadores, para que Option+t en la Mac
    ///   siga siendo «t». Salvo «/», que en muchos teclados pide ⇧: ⌘/ vale también por `modified_key`.
    /// - Tras el prefijo se prueba primero `modified_key`, el carácter que produce el layout, porque
    ///   «|», «%» y «"» suelen llevar Shift; si no coincide, vale `key`.
    /// - Una repetición nunca dispara: si la combinación tiene atajo, se traga.
    /// - En la Mac, cualquier Cmd sin atajo se traga: no llega al programa.
    pub fn resolve(
        &mut self,
        key: &Key,
        modified_key: &Key,
        mods: Modifiers,
        repeat: bool,
    ) -> Resolved {
        if self.prefix {
            // El prefijo espera sin límite de tiempo. Ni una repetición ni un modificador solo
            // (el Shift de «|») lo gastan.
            if repeat || is_modifier(key) {
                return Resolved::Swallow;
            }
            self.prefix = false;
            if *key == Key::Named(Named::Escape) {
                return Resolved::Swallow;
            }
            return after_prefix(pressed(modified_key))
                .or_else(|| after_prefix(pressed(key)))
                .map_or(Resolved::Swallow, Resolved::Action);
        }
        let mods = bits(mods);
        // Con «/» en ⇧7, como en los teclados latinoamericanos, `key` trae «7».
        let bound = lookup(self.os, mods, pressed(key)).or_else(|| match pressed(modified_key) {
            slash @ Pressed::Char('/') => lookup(self.os, mods & !SHIFT, slash),
            _ => None,
        });
        match bound {
            Some(_) if repeat => Resolved::Swallow,
            Some(Bound::Prefix) => {
                self.prefix = true;
                Resolved::Swallow
            }
            Some(Bound::Action(action)) => Resolved::Action(action),
            None if self.os == Os::Mac && mods & CMD != 0 => Resolved::Swallow,
            None => Resolved::PassThrough,
        }
    }
}

enum Bound {
    Action(Action),
    Prefix,
}

/// La tecla en una forma que se puede comparar en un `match`.
#[derive(Clone, Copy)]
enum Pressed {
    Char(char),
    Named(Named),
    Other,
}

fn pressed(key: &Key) -> Pressed {
    match key {
        Key::Named(named) => Pressed::Named(*named),
        Key::Character(s) => {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => Pressed::Char(c.to_ascii_lowercase()),
                _ => Pressed::Other,
            }
        }
        Key::Unidentified => Pressed::Other,
    }
}

fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            Named::Shift
                | Named::Control
                | Named::Alt
                | Named::AltGraph
                | Named::Super
                | Named::Meta
                | Named::Hyper
        )
    )
}

// Los modificadores como bits propios, para compararlos en patrones.
const SHIFT: u8 = 1;
const CTRL: u8 = 2;
const ALT: u8 = 4;
const CMD: u8 = 8;
const ALT_SHIFT: u8 = ALT | SHIFT;
const CTRL_SHIFT: u8 = CTRL | SHIFT;
const CMD_SHIFT: u8 = CMD | SHIFT;
const CTRL_ALT: u8 = CTRL | ALT;
const CTRL_CMD: u8 = CTRL | CMD;

fn bits(m: Modifiers) -> u8 {
    let mut bits = 0;
    for (on, bit) in [
        (m.shift(), SHIFT),
        (m.control(), CTRL),
        (m.alt(), ALT),
        (m.logo(), CMD),
    ] {
        if on {
            bits |= bit;
        }
    }
    bits
}

/// La tabla 6.7b. En Linux, el Cmd de la Mac pasa a Ctrl+Shift y los de Alt se quedan igual, salvo
/// buscar, que va en Ctrl+Shift+P porque Ctrl+Shift+K ya es limpiar, y el cajón de proyectos, que va en
/// Ctrl+Shift+O porque Ctrl+Shift+P ya es buscar. Los de Ctrl+Cmd van en Ctrl+Alt: los worktrees y las capas de
/// GitHub en PR y en Issues. Ajustes y Atajos van en Ctrl+, y Ctrl+/, como dice la tabla. Los renglones de planes
/// posteriores (panel flotante, Actions y releases, y líneas de estado) no están: en Linux llegan al programa.
fn lookup(os: Os, mods: u8, key: Pressed) -> Option<Bound> {
    use Os::{Linux, Mac};
    use Pressed::{Char, Named as N};
    let action = match (os, mods, key) {
        (_, ALT, Char('a')) => return Some(Bound::Prefix),
        (_, ALT, Char('t')) | (Mac, CMD, Char('t')) | (Linux, CTRL_SHIFT, Char('t')) => {
            Action::NewTab
        }
        (_, ALT, Char(d @ '1'..='9')) | (Mac, CMD, Char(d @ '1'..='9')) => {
            Action::GoToTab(d as u8 - b'0')
        }
        (_, CTRL, N(Named::Tab)) | (_, ALT, Char('n')) | (Mac, CMD_SHIFT, Char(']')) => {
            Action::NextTab
        }
        (_, CTRL_SHIFT, N(Named::Tab)) | (_, ALT, Char('p')) | (Mac, CMD_SHIFT, Char('[')) => {
            Action::PrevTab
        }
        (Mac, CMD_SHIFT, N(Named::ArrowLeft)) | (Linux, CTRL_SHIFT, N(Named::PageUp)) => {
            Action::MoverPestana(Lado::Antes)
        }
        (Mac, CMD_SHIFT, N(Named::ArrowRight)) | (Linux, CTRL_SHIFT, N(Named::PageDown)) => {
            Action::MoverPestana(Lado::Despues)
        }
        (_, ALT, N(Named::Enter)) => Action::Split(Dir::Right),
        (_, ALT_SHIFT, N(Named::Enter)) => Action::Split(Dir::Down),
        (_, ALT, Char(c @ ('h' | 'j' | 'k' | 'l'))) => Action::Focus(toward(c)),
        (Mac, CMD_SHIFT, Char('k')) | (Linux, CTRL_SHIFT, Char('k')) => Action::ClearHistory,
        (Mac, CMD, Char('a')) | (Linux, CTRL_SHIFT, Char('a')) => Action::SelectAll,
        // Ctrl+Insert y Shift+Insert también: son las que manda Omarchy con Super+C y Super+V.
        (Mac, CMD, Char('c'))
        | (Linux, CTRL_SHIFT, Char('c'))
        | (Linux, CTRL, N(Named::Insert)) => Action::Copy,
        (Mac, CMD, Char('z')) | (Linux, CTRL_SHIFT, Char('z')) => Action::Deshacer,
        (Mac, CMD, Char('v'))
        | (Linux, CTRL_SHIFT, Char('v'))
        | (Linux, SHIFT, N(Named::Insert)) => Action::Paste,
        (Mac, CMD, Char('w')) | (Linux, CTRL_SHIFT, Char('w')) => Action::ClosePane,
        (Mac, CMD, Char('q')) | (Linux, CTRL_SHIFT, Char('q')) => Action::Quit,
        (Mac, CMD, Char('k')) | (Linux, CTRL_SHIFT, Char('p')) => Action::Find,
        (Mac, CMD, Char('j')) | (Linux, CTRL_SHIFT, Char('j')) => Action::AgentPanel,
        (Mac, CMD_SHIFT, Char('u')) | (Linux, CTRL_SHIFT, Char('u')) => Action::Usage,
        (Mac, CMD_SHIFT, Char('e')) | (Linux, CTRL_SHIFT, Char('e')) => Action::Plan,
        (Mac, CMD_SHIFT, Char('b')) => Action::Pagina,
        (Mac, CMD, Char('p')) | (Linux, CTRL_SHIFT, Char('o')) => Action::Cajon,
        (Mac, CTRL_CMD, Char('w')) | (Linux, CTRL_ALT, Char('w')) => Action::Worktrees,
        (Mac, CTRL_CMD, Char('p')) | (Linux, CTRL_ALT, Char('p')) => Action::GithubPrs,
        (Mac, CTRL_CMD, Char('i')) | (Linux, CTRL_ALT, Char('i')) => Action::GithubIssues,
        (Mac, CMD_SHIFT, Char('g')) | (Linux, CTRL_SHIFT, Char('g')) => Action::Proyecto,
        (Mac, CMD, Char(',')) | (Linux, CTRL, Char(',')) => Action::Ajustes,
        (Mac, CMD, Char('/')) | (Linux, CTRL, Char('/')) => Action::Atajos,
        _ => return None,
    };
    Some(Bound::Action(action))
}

/// La segunda tecla del prefijo, como en tmux; la `p`, el cajón de proyectos. La `a` (ir al agente que
/// espera) es de un plan posterior: se traga como cualquier tecla desconocida.
fn after_prefix(key: Pressed) -> Option<Action> {
    match key {
        Pressed::Char('|' | '%') => Some(Action::Split(Dir::Right)),
        Pressed::Char('-' | '"') => Some(Action::Split(Dir::Down)),
        Pressed::Char(c @ ('h' | 'j' | 'k' | 'l')) => Some(Action::Focus(toward(c))),
        Pressed::Char('z') => Some(Action::Zoom),
        Pressed::Char('x') => Some(Action::ClosePane),
        Pressed::Char(',') => Some(Action::RenameTab),
        Pressed::Char('p') => Some(Action::Cajon),
        _ => None,
    }
}

/// Un renglón de Ajustes → Atajos (`ajustes/atajos.rs`).
#[derive(Debug)]
pub struct Atajo {
    /// Su grupo y su nombre, por su clave en el catálogo (`idioma.rs`).
    pub grupo: &'static str,
    pub nombre: &'static str,
    /// Como las escribe `input::shortcut`; tras el prefijo, solo la segunda. «1–9» y «h j k l» son varias.
    pub teclas: String,
    /// Lo que hace cada una.
    pub acciones: Vec<Action>,
}

/// El grupo de lo que va tras el prefijo, y el que solo sale con el plugin de GitHub.
pub const PREFIJO: &str = "prefijo";
pub const GITHUB: &str = "github";

/// Los atajos de `os` para leer, en el orden en que salen: un renglón por acción en cada grupo, sin las otras teclas
/// que hacen lo mismo. Una prueba la compara con `lookup` y `after_prefix`.
pub fn tabla(os: Os) -> Vec<Atajo> {
    const HJKL: &str = "h j k l";
    let foco = [Toward::Left, Toward::Down, Toward::Up, Toward::Right].map(Action::Focus);
    let primera = |acciones: &[Action]| shortcut(os, acciones[0]);
    let varias = |grupo, nombre, teclas, acciones: &[Action]| Atajo {
        grupo,
        nombre,
        teclas,
        acciones: acciones.to_vec(),
    };
    let atajo = |grupo, nombre, accion| {
        let teclas = shortcut(os, accion).to_owned();
        varias(grupo, nombre, teclas, &[accion])
    };
    let tras_prefijo =
        |nombre, tecla: &str, accion| varias(PREFIJO, nombre, tecla.into(), &[accion]);
    let pestanas: Vec<_> = (1..=9).map(Action::GoToTab).collect();
    vec![
        atajo("pestanas", "nueva", Action::NewTab),
        varias(
            "pestanas",
            "ir-a-la",
            format!("{}–9", primera(&pestanas)),
            &pestanas,
        ),
        atajo("pestanas", "siguiente", Action::NextTab),
        atajo("pestanas", "anterior", Action::PrevTab),
        atajo("pestanas", "mover-antes", Action::MoverPestana(Lado::Antes)),
        atajo(
            "pestanas",
            "mover-despues",
            Action::MoverPestana(Lado::Despues),
        ),
        atajo("pestanas", "cerrar-el-panel", Action::ClosePane),
        atajo("paneles", "dividir-a-la-derecha", Action::Split(Dir::Right)),
        atajo("paneles", "dividir-abajo", Action::Split(Dir::Down)),
        varias(
            "paneles",
            "mover-el-foco",
            primera(&foco).replace('H', HJKL),
            &foco,
        ),
        atajo("paneles", "limpiar-lo-que-paso", Action::ClearHistory),
        atajo("paneles", "copiar", Action::Copy),
        atajo("paneles", "pegar", Action::Paste),
        atajo("paneles", "seleccionar-el-panel", Action::SelectAll),
        atajo("proyecto", "cajon", Action::Cajon),
        atajo("proyecto", "panel-del-proyecto", Action::Proyecto),
        atajo("proyecto", "worktrees", Action::Worktrees),
        atajo("agentes", "panel-del-agente", Action::AgentPanel),
        atajo("agentes", "uso-de-los-agentes", Action::Usage),
        atajo("agentes", "plan-del-agente", Action::Plan),
        atajo(GITHUB, "pr-del-proyecto", Action::GithubPrs),
        atajo(GITHUB, "issues-del-proyecto", Action::GithubIssues),
        atajo("app", "buscar-cualquier-cosa", Action::Find),
        atajo("app", "pagina", Action::Pagina),
        atajo("app", "ajustes", Action::Ajustes),
        atajo("app", "atajos", Action::Atajos),
        atajo("app", "salir", Action::Quit),
        tras_prefijo("dividir-a-la-derecha", "|", Action::Split(Dir::Right)),
        tras_prefijo("dividir-abajo", "-", Action::Split(Dir::Down)),
        tras_prefijo("zoom", "z", Action::Zoom),
        tras_prefijo("cerrar", "x", Action::ClosePane),
        tras_prefijo("nombrar-la-pestana", ",", Action::RenameTab),
        varias(PREFIJO, "mover-el-foco", HJKL.to_owned(), &foco),
        tras_prefijo("cajon", "p", Action::Cajon),
    ]
    .into_iter()
    // En Linux no hay página, y su renglón va sin tecla.
    .filter(|a| !a.teclas.is_empty())
    .collect()
}

fn toward(c: char) -> Toward {
    match c {
        'h' => Toward::Left,
        'j' => Toward::Down,
        'k' => Toward::Up,
        _ => Toward::Right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::empty();
    const SHIFT: Modifiers = Modifiers::SHIFT;
    const ALT: Modifiers = Modifiers::ALT;
    const CTRL: Modifiers = Modifiers::CTRL;
    const CMD: Modifiers = Modifiers::LOGO;
    const ALT_SHIFT: Modifiers = Modifiers::ALT.union(Modifiers::SHIFT);
    const CTRL_SHIFT: Modifiers = Modifiers::CTRL.union(Modifiers::SHIFT);
    const CMD_SHIFT: Modifiers = Modifiers::LOGO.union(Modifiers::SHIFT);

    fn ch(s: &str) -> Key {
        Key::Character(s.into())
    }

    fn named(n: Named) -> Key {
        Key::Named(n)
    }

    /// Una pulsación cuyo carácter con modificadores es el mismo que sin ellos.
    fn press(b: &mut Bindings, key: Key, mods: Modifiers) -> Resolved {
        b.resolve(&key, &key, mods, false)
    }

    fn act(a: Action) -> Resolved {
        Resolved::Action(a)
    }

    /// Los renglones que son iguales en las dos columnas: los de Alt y Ctrl+Tab.
    fn shared_rows(os: Os) {
        let mut b = Bindings::new(os);
        assert_eq!(press(&mut b, ch("t"), ALT), act(Action::NewTab), "{os:?}");
        for d in 1..=9u8 {
            assert_eq!(
                press(&mut b, ch(&d.to_string()), ALT),
                act(Action::GoToTab(d)),
                "{os:?}"
            );
        }
        assert_eq!(
            press(&mut b, named(Named::Tab), CTRL),
            act(Action::NextTab),
            "{os:?}"
        );
        assert_eq!(
            press(&mut b, named(Named::Tab), CTRL_SHIFT),
            act(Action::PrevTab),
            "{os:?}"
        );
        assert_eq!(press(&mut b, ch("n"), ALT), act(Action::NextTab), "{os:?}");
        assert_eq!(press(&mut b, ch("p"), ALT), act(Action::PrevTab), "{os:?}");
        assert_eq!(
            press(&mut b, named(Named::Enter), ALT),
            act(Action::Split(Dir::Right)),
            "{os:?}"
        );
        assert_eq!(
            press(&mut b, named(Named::Enter), ALT_SHIFT),
            act(Action::Split(Dir::Down)),
            "{os:?}"
        );
        assert_eq!(
            press(&mut b, ch("h"), ALT),
            act(Action::Focus(Toward::Left)),
            "{os:?}"
        );
        assert_eq!(
            press(&mut b, ch("j"), ALT),
            act(Action::Focus(Toward::Down)),
            "{os:?}"
        );
        assert_eq!(
            press(&mut b, ch("k"), ALT),
            act(Action::Focus(Toward::Up)),
            "{os:?}"
        );
        assert_eq!(
            press(&mut b, ch("l"), ALT),
            act(Action::Focus(Toward::Right)),
            "{os:?}"
        );
        // Alt+0 no es pestaña.
        assert_eq!(press(&mut b, ch("0"), ALT), Resolved::PassThrough, "{os:?}");
    }

    #[test]
    fn linux_table() {
        shared_rows(Os::Linux);
        let mut b = Bindings::new(Os::Linux);
        assert_eq!(press(&mut b, ch("t"), CTRL_SHIFT), act(Action::NewTab));
        assert_eq!(
            press(&mut b, ch("k"), CTRL_SHIFT),
            act(Action::ClearHistory)
        );
        assert_eq!(press(&mut b, ch("a"), CTRL_SHIFT), act(Action::SelectAll));
        assert_eq!(press(&mut b, ch("c"), CTRL_SHIFT), act(Action::Copy));
        assert_eq!(press(&mut b, ch("z"), CTRL_SHIFT), act(Action::Deshacer));
        assert_eq!(press(&mut b, ch("v"), CTRL_SHIFT), act(Action::Paste));
        // Super+C y Super+V de Omarchy llegan como Ctrl+Insert y Shift+Insert.
        assert_eq!(press(&mut b, named(Named::Insert), CTRL), act(Action::Copy));
        assert_eq!(
            press(&mut b, named(Named::Insert), SHIFT),
            act(Action::Paste)
        );
        assert_eq!(press(&mut b, ch("w"), CTRL_SHIFT), act(Action::ClosePane));
        assert_eq!(press(&mut b, ch("q"), CTRL_SHIFT), act(Action::Quit));
        // Buscar va en Ctrl+Shift+P: Ctrl+Shift+K ya es limpiar.
        assert_eq!(press(&mut b, ch("p"), CTRL_SHIFT), act(Action::Find));
        assert_eq!(press(&mut b, ch("j"), CTRL_SHIFT), act(Action::AgentPanel));
        assert_eq!(press(&mut b, ch("u"), CTRL_SHIFT), act(Action::Usage));
        // Ctrl+J sin Shift es un salto de línea para el programa, y Ctrl+U borra la línea: siguen llegando.
        assert_eq!(press(&mut b, ch("j"), CTRL), Resolved::PassThrough);
        assert_eq!(press(&mut b, ch("u"), CTRL), Resolved::PassThrough);
        // La columna de macOS no aplica en Linux: Super es del gestor de ventanas.
        assert_eq!(press(&mut b, ch("t"), CMD), Resolved::PassThrough);
        assert_eq!(press(&mut b, ch("1"), CMD), Resolved::PassThrough);
        assert_eq!(press(&mut b, ch("]"), CMD_SHIFT), Resolved::PassThrough);
    }

    #[test]
    fn mac_table() {
        shared_rows(Os::Mac);
        let mut b = Bindings::new(Os::Mac);
        assert_eq!(press(&mut b, ch("t"), CMD), act(Action::NewTab));
        for d in 1..=9u8 {
            assert_eq!(
                press(&mut b, ch(&d.to_string()), CMD),
                act(Action::GoToTab(d))
            );
        }
        // Con Shift, `key` sigue siendo el carácter sin modificadores: «]», no «}».
        assert_eq!(press(&mut b, ch("]"), CMD_SHIFT), act(Action::NextTab));
        assert_eq!(press(&mut b, ch("["), CMD_SHIFT), act(Action::PrevTab));
        assert_eq!(press(&mut b, ch("k"), CMD_SHIFT), act(Action::ClearHistory));
        assert_eq!(press(&mut b, ch("a"), CMD), act(Action::SelectAll));
        assert_eq!(press(&mut b, ch("c"), CMD), act(Action::Copy));
        // Deshacer es del aviso del portapapeles: no toca el panel.
        assert_eq!(press(&mut b, ch("z"), CMD), act(Action::Deshacer));
        assert!(!Action::Deshacer.on_pane());
        assert_eq!(press(&mut b, ch("v"), CMD), act(Action::Paste));
        assert_eq!(press(&mut b, ch("w"), CMD), act(Action::ClosePane));
        assert_eq!(press(&mut b, ch("q"), CMD), act(Action::Quit));
        assert_eq!(press(&mut b, ch("k"), CMD), act(Action::Find));
        assert_eq!(press(&mut b, ch("j"), CMD), act(Action::AgentPanel));
        // Con Shift, `key` puede llegar en mayúscula: vale igual.
        assert_eq!(press(&mut b, ch("u"), CMD_SHIFT), act(Action::Usage));
        assert_eq!(press(&mut b, ch("U"), CMD_SHIFT), act(Action::Usage));
        // ⌘U sin Shift no es el consumo.
        assert_eq!(press(&mut b, ch("u"), CMD), Resolved::Swallow);
        // Option+t escribe «†», pero el atajo se compara con la tecla sin modificadores.
        assert_eq!(
            b.resolve(&ch("t"), &ch("†"), ALT, false),
            act(Action::NewTab)
        );
        // La columna de Linux no aplica en la Mac: Ctrl+Shift+T llega al programa.
        assert_eq!(press(&mut b, ch("t"), CTRL_SHIFT), Resolved::PassThrough);
    }

    #[test]
    fn prefix_then_key() {
        for os in [Os::Linux, Os::Mac] {
            let mut b = Bindings::new(os);
            for (k, a) in [
                ("|", Action::Split(Dir::Right)),
                ("%", Action::Split(Dir::Right)),
                ("-", Action::Split(Dir::Down)),
                ("\"", Action::Split(Dir::Down)),
                ("h", Action::Focus(Toward::Left)),
                ("j", Action::Focus(Toward::Down)),
                ("k", Action::Focus(Toward::Up)),
                ("l", Action::Focus(Toward::Right)),
                ("z", Action::Zoom),
                ("x", Action::ClosePane),
                (",", Action::RenameTab),
            ] {
                assert_eq!(press(&mut b, ch("a"), ALT), Resolved::Swallow, "{os:?} {k}");
                assert_eq!(press(&mut b, ch(k), NONE), act(a), "{os:?} {k}");
            }
        }
    }

    #[test]
    fn prefix_symbols_with_shift_use_the_layout_character() {
        // En un teclado de EE. UU., «|» es Shift+\ y «%» es Shift+5: `key` trae «\» y «5», y el
        // carácter que produce el layout llega en `modified_key`.
        let mut b = Bindings::new(Os::Linux);
        for (key, modified, a) in [
            ("\\", "|", Action::Split(Dir::Right)),
            ("5", "%", Action::Split(Dir::Right)),
            ("'", "\"", Action::Split(Dir::Down)),
        ] {
            assert_eq!(press(&mut b, ch("a"), ALT), Resolved::Swallow);
            // El Shift solo no gasta el prefijo.
            assert_eq!(press(&mut b, named(Named::Shift), SHIFT), Resolved::Swallow);
            assert_eq!(
                b.resolve(&ch(key), &ch(modified), SHIFT, false),
                act(a),
                "{modified}"
            );
        }
        // Con Option sostenida en la Mac, `modified_key` es «˙»; vale la tecla sin modificadores.
        let mut b = Bindings::new(Os::Mac);
        assert_eq!(press(&mut b, ch("a"), ALT), Resolved::Swallow);
        assert_eq!(
            b.resolve(&ch("h"), &ch("˙"), ALT, false),
            act(Action::Focus(Toward::Left))
        );
    }

    #[test]
    fn prefix_unknown_key_is_swallowed() {
        let mut b = Bindings::new(Os::Linux);
        assert_eq!(press(&mut b, ch("a"), ALT), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("q"), NONE), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("q"), NONE), Resolved::PassThrough);
        // Ir al agente que espera es de un plan posterior: también se traga.
        assert_eq!(press(&mut b, ch("a"), ALT), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("a"), NONE), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("a"), NONE), Resolved::PassThrough);
    }

    #[test]
    fn prefix_escape_cancels() {
        let mut b = Bindings::new(Os::Linux);
        assert_eq!(press(&mut b, ch("a"), ALT), Resolved::Swallow);
        assert_eq!(press(&mut b, named(Named::Escape), NONE), Resolved::Swallow);
        // Ya no hay prefijo: «z» llega al programa y Esc también.
        assert_eq!(press(&mut b, ch("z"), NONE), Resolved::PassThrough);
        assert_eq!(
            press(&mut b, named(Named::Escape), NONE),
            Resolved::PassThrough
        );
    }

    #[test]
    fn repeat_never_fires_actions() {
        let mut b = Bindings::new(Os::Linux);
        let t = ch("t");
        assert_eq!(b.resolve(&t, &t, CTRL_SHIFT, true), Resolved::Swallow);
        let a = ch("a");
        assert_eq!(b.resolve(&a, &a, ALT, true), Resolved::Swallow);
        // La repetición de Alt+a no abrió el prefijo.
        assert_eq!(press(&mut b, ch("z"), NONE), Resolved::PassThrough);
        // Una tecla sin atajo sí se repite en el programa.
        assert_eq!(b.resolve(&a, &a, NONE, true), Resolved::PassThrough);
        // Con el prefijo abierto, la repetición no lo gasta.
        assert_eq!(press(&mut b, ch("a"), ALT), Resolved::Swallow);
        assert_eq!(b.resolve(&a, &a, ALT, true), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("z"), NONE), act(Action::Zoom));

        let mut b = Bindings::new(Os::Mac);
        let x = ch("x");
        assert_eq!(b.resolve(&x, &x, CMD, true), Resolved::Swallow);
    }

    #[test]
    fn plain_keys_pass_through() {
        let mut b = Bindings::new(Os::Linux);
        assert_eq!(press(&mut b, ch("a"), NONE), Resolved::PassThrough);
        assert_eq!(press(&mut b, ch("c"), CTRL), Resolved::PassThrough);
        assert_eq!(press(&mut b, ch("l"), CTRL), Resolved::PassThrough);
        assert_eq!(press(&mut b, ch("q"), CTRL), Resolved::PassThrough);
        assert_eq!(
            press(&mut b, named(Named::Enter), NONE),
            Resolved::PassThrough
        );
        assert_eq!(
            press(&mut b, named(Named::Shift), SHIFT),
            Resolved::PassThrough
        );
        // Los atajos de planes posteriores (Actions, releases) llegan al programa en Linux.
        for k in ["a", "r"] {
            assert_eq!(
                press(&mut b, ch(k), CTRL | ALT),
                Resolved::PassThrough,
                "{k}"
            );
        }
        for k in ["r", "l"] {
            assert_eq!(
                press(&mut b, ch(k), CTRL_SHIFT),
                Resolved::PassThrough,
                "{k}"
            );
        }

        let mut b = Bindings::new(Os::Mac);
        assert_eq!(press(&mut b, ch("c"), CTRL), Resolved::PassThrough);
        assert_eq!(press(&mut b, ch("l"), CTRL), Resolved::PassThrough);
    }

    #[test]
    fn the_project_panel_key() {
        let mut mac = Bindings::new(Os::Mac);
        assert_eq!(press(&mut mac, ch("g"), CMD_SHIFT), act(Action::Proyecto));
        assert_eq!(press(&mut mac, ch("g"), CMD), Resolved::Swallow);
        let mut linux = Bindings::new(Os::Linux);
        assert_eq!(
            press(&mut linux, ch("g"), CTRL_SHIFT),
            act(Action::Proyecto)
        );
        assert_eq!(press(&mut linux, ch("g"), CTRL), Resolved::PassThrough);
    }

    #[test]
    fn the_settings_key() {
        let mut mac = Bindings::new(Os::Mac);
        assert_eq!(press(&mut mac, ch(","), CMD), act(Action::Ajustes));
        let mut linux = Bindings::new(Os::Linux);
        assert_eq!(press(&mut linux, ch(","), CTRL), act(Action::Ajustes));
        assert_eq!(
            press(&mut linux, ch(","), CTRL_SHIFT),
            Resolved::PassThrough
        );
        assert!(!Action::Ajustes.on_pane());
    }

    #[test]
    fn the_shortcuts_key() {
        // Donde «/» pide ⇧, como ⇧7 en los teclados latinoamericanos, `key` trae la tecla sola y `modified_key` la «/».
        let teclas = |cmd: Modifiers| {
            [
                (ch("/"), ch("/"), cmd, true),
                (ch("7"), ch("/"), cmd | SHIFT, true),
                // En uno de EE. UU. ⇧7 es «&».
                (ch("7"), ch("&"), cmd | SHIFT, false),
                (ch("/"), ch("?"), cmd | SHIFT, false),
                (ch("7"), ch("/"), cmd | SHIFT | ALT, false),
                // Solo «/»: las demás teclas se comparan sin modificadores.
                (ch("0"), ch(","), cmd | SHIFT, false),
            ]
        };
        for (os, cmd, nada) in [
            (Os::Mac, CMD, Resolved::Swallow),
            (Os::Linux, CTRL, Resolved::PassThrough),
        ] {
            for (key, modified, mods, es) in teclas(cmd) {
                let mut b = Bindings::new(os);
                let esperado = if es { act(Action::Atajos) } else { nada };
                let dio = b.resolve(&key, &modified, mods, false);
                assert_eq!(dio, esperado, "{os:?} {key:?} {modified:?} {mods:?}");
                if es {
                    let repetida = b.resolve(&key, &modified, mods, true);
                    assert_eq!(repetida, Resolved::Swallow, "{os:?} {key:?}");
                }
            }
            // Sin ⌘, la «/» se escribe.
            let mut b = Bindings::new(os);
            let sola = b.resolve(&ch("7"), &ch("/"), SHIFT, false);
            assert_eq!(sola, Resolved::PassThrough, "{os:?}");
        }
        assert!(!Action::Atajos.on_pane());
    }

    /// Una acción nueva no compila hasta que tiene aquí su renglón, con sus valores.
    macro_rules! todas {
        ($($patron:pat => [$($accion:expr),+]),+ $(,)?) => {
            fn todas() -> Vec<Action> {
                let _ = |a: Action| match a { $($patron => ()),+ };
                vec![$($($accion),+),+]
            }
        };
    }

    todas! {
        Action::NewTab => [Action::NewTab],
        Action::GoToTab(_) => [Action::GoToTab(1), Action::GoToTab(5), Action::GoToTab(9)],
        Action::NextTab => [Action::NextTab],
        Action::PrevTab => [Action::PrevTab],
        Action::MoverPestana(Lado::Antes) => [Action::MoverPestana(Lado::Antes)],
        Action::MoverPestana(Lado::Despues) => [Action::MoverPestana(Lado::Despues)],
        Action::Split(Dir::Right) => [Action::Split(Dir::Right)],
        Action::Split(Dir::Down) => [Action::Split(Dir::Down)],
        Action::Focus(Toward::Left) => [Action::Focus(Toward::Left)],
        Action::Focus(Toward::Down) => [Action::Focus(Toward::Down)],
        Action::Focus(Toward::Up) => [Action::Focus(Toward::Up)],
        Action::Focus(Toward::Right) => [Action::Focus(Toward::Right)],
        Action::Zoom => [Action::Zoom],
        Action::ClearHistory => [Action::ClearHistory],
        Action::SelectAll => [Action::SelectAll],
        Action::Copy => [Action::Copy],
        Action::Deshacer => [Action::Deshacer],
        Action::Paste => [Action::Paste],
        Action::ClosePane => [Action::ClosePane],
        Action::Quit => [Action::Quit],
        Action::RenameTab => [Action::RenameTab],
        Action::Find => [Action::Find],
        Action::AgentPanel => [Action::AgentPanel],
        Action::Usage => [Action::Usage],
        Action::Plan => [Action::Plan],
        Action::Pagina => [Action::Pagina],
        Action::Cajon => [Action::Cajon],
        Action::Worktrees => [Action::Worktrees],
        Action::Proyecto => [Action::Proyecto],
        Action::GithubPrs => [Action::GithubPrs],
        Action::GithubIssues => [Action::GithubIssues],
        Action::Ajustes => [Action::Ajustes],
        Action::Atajos => [Action::Atajos],
    }

    /// Cada tecla de `atajo`, entera: «Cmd+1–9» son nueve, «Alt+h j k l» cuatro, y tras el prefijo se teclean las dos.
    fn una_por_una(atajo: &Atajo) -> Vec<String> {
        let (antes, ultima) = atajo.teclas.rsplit_once('+').map_or_else(
            || (String::new(), atajo.teclas.as_str()),
            |(a, u)| (format!("{a}+"), u),
        );
        let antes = if atajo.grupo == PREFIJO {
            format!("Alt+A {antes}")
        } else {
            antes
        };
        let ultimas: Vec<String> = match ultima {
            "1–9" => (1..=9).map(|n| n.to_string()).collect(),
            u => u.split(' ').map(str::to_owned).collect(),
        };
        ultimas.iter().map(|u| format!("{antes}{u}")).collect()
    }

    #[test]
    fn every_listed_shortcut_round_trips() {
        use crate::finder::tests::type_label;

        for os in [Os::Mac, Os::Linux] {
            let tabla = tabla(os);
            for atajo in &tabla {
                let dan: Vec<_> = una_por_una(atajo)
                    .iter()
                    .map(|tecla| type_label(os, tecla))
                    .collect();
                let dice: Vec<_> = atajo.acciones.iter().copied().map(act).collect();
                assert_eq!(dan, dice, "{os:?} {atajo:?}");
                // Está en el catálogo.
                for clave in [atajo.grupo, atajo.nombre] {
                    assert_ne!(crate::idioma::t("es", clave), clave, "{clave}");
                }
            }
            // Al revés: cada acción sale con la tecla de los avisos y del buscador, aunque otro grupo traiga otra.
            let listadas: Vec<String> = tabla.iter().flat_map(una_por_una).collect();
            for accion in todas() {
                let tecla = shortcut(os, accion);
                if (os, accion) == (Os::Linux, Action::Pagina) {
                    assert_eq!(tecla, "");
                    continue;
                }
                // Deshacer solo lo ofrece el aviso del portapapeles: no va en la lista.
                if accion == Action::Deshacer {
                    assert!(!listadas.iter().any(|l| l.eq_ignore_ascii_case(tecla)));
                    continue;
                }
                assert!(
                    listadas.iter().any(|l| l.eq_ignore_ascii_case(tecla)),
                    "{os:?}: falta {accion:?}, {tecla}"
                );
            }
            // Un renglón por acción en cada grupo.
            for (i, a) in tabla.iter().enumerate() {
                let otra = tabla[i + 1..]
                    .iter()
                    .find(|b| b.grupo == a.grupo && b.acciones == a.acciones);
                assert!(otra.is_none(), "{os:?}: {otra:?} está dos veces");
            }
        }
    }

    #[test]
    fn the_prefix_lists_what_exists() {
        for os in [Os::Mac, Os::Linux] {
            let listadas: Vec<String> = tabla(os)
                .into_iter()
                .filter(|a| a.grupo == PREFIJO)
                .map(|a| a.teclas)
                .collect();
            assert_eq!(listadas, ["|", "-", "z", "x", ",", "h j k l", "p"]);
            // De todo lo que se puede teclear, solo esas hacen algo, y «%» y «"», que se mencionan aparte.
            let hacen: String = (' '..='~')
                .filter(|c| !c.is_ascii_uppercase())
                .filter(|&c| {
                    let mut b = Bindings::new(os);
                    press(&mut b, ch("a"), ALT);
                    matches!(press(&mut b, ch(&c.to_string()), NONE), Resolved::Action(_))
                })
                .collect();
            assert_eq!(hacen, "\"%,-hjklpxz|");
        }
    }

    #[test]
    fn mac_cmd_never_reaches_pty() {
        let mut b = Bindings::new(Os::Mac);
        assert_eq!(press(&mut b, ch("x"), CMD), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("y"), CMD_SHIFT), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("y"), CMD), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("."), CMD), Resolved::Swallow);
        assert_eq!(press(&mut b, ch("a"), CTRL | CMD), Resolved::Swallow);
        assert_eq!(press(&mut b, named(Named::Enter), CMD), Resolved::Swallow);
    }

    #[test]
    fn github_layers_on_ctrl_cmd() {
        const CTRL_CMD: Modifiers = Modifiers::CTRL.union(Modifiers::LOGO);
        const CTRL_ALT: Modifiers = Modifiers::CTRL.union(Modifiers::ALT);
        let mut mac = Bindings::new(Os::Mac);
        assert_eq!(press(&mut mac, ch("p"), CTRL_CMD), act(Action::GithubPrs));
        assert_eq!(
            press(&mut mac, ch("i"), CTRL_CMD),
            act(Action::GithubIssues)
        );
        // ⌘P sigue siendo el cajón.
        assert_eq!(press(&mut mac, ch("p"), CMD), act(Action::Cajon));
        let mut linux = Bindings::new(Os::Linux);
        assert_eq!(press(&mut linux, ch("p"), CTRL_ALT), act(Action::GithubPrs));
        assert_eq!(
            press(&mut linux, ch("i"), CTRL_ALT),
            act(Action::GithubIssues)
        );
        assert!(!Action::GithubPrs.on_pane() && !Action::GithubIssues.on_pane());
    }
}
