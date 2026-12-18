//! El acomodo de la ventana: las pestañas, sus divisiones, el panel con foco de cada una, sus nombres, su proyecto y el
//! lado de sus paneles, y el proyecto activo. Se guarda en `<estado>/ventana.json` y, al reconectarse con
//! `tsuba-sesion`, se rehace con los paneles que siguen vivos.
//!
//! Solo lo guarda una app con sesión (`Terminals::Remote`): con paneles locales nada sobrevive, y una segunda Tsuba que
//! recibió `Busy` no debe pisar el acomodo de la primera. Ni leer ni escribir pasan por el hilo de la interfaz: se lee
//! junto con `Session::connect` (`App::connect`) y se escribe en el hilo de `Saver`, un segundo después del cambio, o
//! ya al salir.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tsuba_sesion::PaneInfo;

use crate::app::App;
use crate::grid::PaneId;
use crate::lados::LadoId;
use crate::layout::{Dir, Node};
use crate::proyecto::{ProyectoId, Ubicacion, ubicar_con_origin};
use crate::tabs::Tab;

/// La versión del archivo. La 2 guarda el proyecto de cada pestaña y el activo; la 1 (plan 5) también se lee, y sus
/// pestañas toman el proyecto de la carpeta de su panel con foco. Otra se ignora.
pub const VERSION: u32 = 2;
/// La del plan 5, que todavía se lee.
const VERSION_1: u32 = 1;
/// El archivo, en la carpeta de estado.
pub const FILE: &str = "ventana.json";
/// La pestaña donde van los paneles vivos que el acomodo no tenía.
pub const RECUPERADAS: &str = "Recuperadas";
/// Con cuántos paneles una «Recuperadas» ya no junta más sobrantes (Ruling R28).
const RECUPERADAS_MAX: usize = 4;
/// Cuánto espera un cambio antes de escribirse: una ráfaga de cambios se escribe una vez.
const DELAY: Duration = Duration::from_secs(1);
/// Lo más que la app espera, al salir, a que se escriba el último acomodo. Corre a la par del `bye` de los plugins
/// (`plugins::BYE_WAIT`), así que salir no tarda más que antes.
pub const SAVE_WAIT: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Acomodo {
    pub version: u32,
    pub active: usize,
    pub tabs: Vec<TabGuardada>,
    /// `None` en la versión 1.
    #[serde(default)]
    pub proyecto_activo: Option<ProyectoId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabGuardada {
    pub name: Option<String>,
    pub root: NodoGuardado,
    pub focus: PaneId,
    /// `None` en la versión 1: se ubica por la carpeta de su panel con foco.
    #[serde(default)]
    pub proyecto: Option<ProyectoId>,
    #[serde(default)]
    pub rama: Option<String>,
    /// El lado con que nació cada panel que no está en el de por omisión (`Slot::lado`): `tsuba-sesion` no devuelve el
    /// entorno, y un panel sigue con las cuentas con que abrió aunque su proyecto cambie de lado. Vacío no se escribe,
    /// y un archivo de antes, sin él, se lee vacío.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lados: BTreeMap<PaneId, LadoId>,
}

/// Un árbol de divisiones guardado, con `H` en cada hoja: el id del panel en `ventana.json`; la carpeta, el programa y
/// el comando de cada panel en la Mesa (`mesa.rs`). El JSON de `ventana.json` es el mismo que antes de ser genérico.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodoGuardado<H = PaneId> {
    Leaf(H),
    Split {
        dir: Dir,
        ratio: f32,
        a: Box<NodoGuardado<H>>,
        b: Box<NodoGuardado<H>>,
    },
}

impl Acomodo {
    /// Sin pestañas: lo que se rehace cuando no hay archivo o no se entiende. Todo lo vivo va a «Recuperadas».
    pub fn vacio() -> Acomodo {
        Acomodo {
            version: VERSION,
            active: 0,
            tabs: Vec::new(),
            proyecto_activo: None,
        }
    }
}

impl<H> NodoGuardado<H> {
    /// Las hojas del árbol, de izquierda a derecha.
    pub fn hojas(&self) -> Vec<&H> {
        match self {
            NodoGuardado::Leaf(h) => vec![h],
            NodoGuardado::Split { a, b, .. } => {
                let mut hojas = a.hojas();
                hojas.extend(b.hojas());
                hojas
            }
        }
    }

    /// El mismo árbol, con `f` de cada hoja, de izquierda a derecha.
    pub fn mapa<G>(&self, f: &mut impl FnMut(&H) -> G) -> NodoGuardado<G> {
        match self {
            NodoGuardado::Leaf(h) => NodoGuardado::Leaf(f(h)),
            NodoGuardado::Split { dir, ratio, a, b } => {
                let a = Box::new(a.mapa(f));
                NodoGuardado::Split {
                    dir: *dir,
                    ratio: *ratio,
                    a,
                    b: Box::new(b.mapa(f)),
                }
            }
        }
    }
}

impl NodoGuardado {
    /// Los paneles del árbol, de izquierda a derecha.
    fn leaves(&self) -> Vec<PaneId> {
        self.hojas().into_iter().copied().collect()
    }
}

impl From<&Node> for NodoGuardado {
    fn from(node: &Node) -> NodoGuardado {
        match node {
            Node::Leaf(id) => NodoGuardado::Leaf(*id),
            Node::Split { dir, ratio, a, b } => NodoGuardado::Split {
                dir: *dir,
                ratio: *ratio,
                a: Box::new(a.as_ref().into()),
                b: Box::new(b.as_ref().into()),
            },
        }
    }
}

/// Lo que se guarda de la app: sus pestañas tal cual, con el lado de sus paneles, sin el zoom ni lo que se está
/// animando.
pub fn guardar(app: &App) -> Acomodo {
    Acomodo {
        version: VERSION,
        active: app.active,
        tabs: app
            .tabs
            .iter()
            .map(|tab| TabGuardada {
                name: tab.name.clone(),
                root: (&tab.root).into(),
                focus: tab.focus,
                proyecto: Some(tab.proyecto.clone()),
                rama: tab.rama.clone(),
                lados: tab
                    .root
                    .leaves()
                    .into_iter()
                    .filter_map(|id| Some((id, app.panes.get(&id)?.lado.clone()?)))
                    .collect(),
            })
            .collect(),
        proyecto_activo: Some(app.proyecto_activo.clone()),
    }
}

/// Dónde está cada panel vivo que el acomodo no ubica (los de una pestaña sin proyecto, de la versión 1, y los que no
/// tenía), por la carpeta que avisó o la de su shell, con el `origin` de su proyecto. Lee git: corre en el hilo de la
/// conexión (`App::connect`), nunca en el de la interfaz. Un panel sin carpeta no se ubica: va a «Sueltas».
pub fn ubicar_paneles(
    a: Option<&Acomodo>,
    vivos: &[PaneInfo],
) -> HashMap<PaneId, (Ubicacion, Option<String>)> {
    let ubicados: HashSet<PaneId> = a
        .iter()
        .flat_map(|a| &a.tabs)
        .filter(|t| t.proyecto.is_some())
        .flat_map(|t| t.root.leaves())
        .collect();
    let mut por_carpeta = HashMap::new();
    vivos
        .iter()
        .filter(|p| p.exited.is_none() && !ubicados.contains(&p.pane))
        .filter_map(|p| {
            let dir = p.pwd.as_ref().or(p.cwd.as_ref())?;
            let found = por_carpeta
                .entry(dir.clone())
                .or_insert_with(|| ubicar_con_origin(dir));
            Some((p.pane, found.clone()))
        })
        .collect()
}

/// El lado guardado de cada panel del acomodo: el de la pestaña donde está, que es donde `rehacer` lo pone (un id
/// repetido cuenta la primera vez). Están todos los paneles del acomodo: uno sin lado en su pestaña nació en el de por
/// omisión (`None`), que no se escribe; uno que no está aquí, el acomodo no lo tenía.
pub fn lados_guardados(a: &Acomodo) -> HashMap<PaneId, Option<LadoId>> {
    let mut lados = HashMap::new();
    for tab in &a.tabs {
        for id in tab.root.leaves() {
            lados
                .entry(id)
                .or_insert_with(|| tab.lados.get(&id).cloned());
        }
    }
    lados
}

/// Las pestañas del acomodo con los paneles `vivos`, la activa y los vivos que el acomodo no tenía:
/// - un panel que ya no vive se quita y su división se cierra (el hermano ocupa su lugar); una pestaña que se queda
///   sin paneles desaparece;
/// - el foco que ya no vive pasa al primer panel de su pestaña; la activa que desapareció, a la que tomó su lugar; si
///   esa es de otro proyecto que el activo guardado, a la primera de ése que siga;
/// - cada pestaña vuelve con su proyecto y su rama; una de la versión 1, que no los tiene, toma los de la carpeta de
///   su panel con foco (`ubicados`, Ruling R3);
/// - los sobrantes van, en orden de id, a pestañas «Recuperadas» de su proyecto (el de su carpeta, en `ubicados`; sin
///   ella, «Sueltas»), al final, de a lo más `RECUPERADAS_MAX` paneles cada una, repartidos parejo (`even`). Si el
///   acomodo no dejó ninguna pestaña, la primera «Recuperadas» es la activa;
/// - si el acomodo ya tiene una «Recuperadas» de ese proyecto (por su nombre; la última, si hay varias) con menos de
///   `RECUPERADAS_MAX` paneles, los primeros sobrantes del proyecto la llenan hasta ese tope en una división más, a su
///   derecha, y solo los que no caben abren otras (Ruling R28 del plan 5).
///
/// Un id repetido en el acomodo (un archivo editado a mano) cuenta la primera vez.
pub fn rehacer(
    a: &Acomodo,
    vivos: &[PaneInfo],
    ubicados: &HashMap<PaneId, (Ubicacion, Option<String>)>,
) -> (Vec<Tab>, usize, Vec<PaneId>) {
    let alive: HashSet<PaneId> = vivos.iter().map(|p| p.pane).collect();
    let ubicacion = |id: PaneId| ubicados.get(&id).map(|(u, _)| u);
    let proyecto_de =
        |id: PaneId| ubicacion(id).map_or(ProyectoId::Sueltas, |u| u.proyecto.clone());
    let mut used = HashSet::new();
    let mut tabs = Vec::new();
    let mut active = None;
    for (i, saved) in a.tabs.iter().enumerate() {
        if i == a.active {
            active = Some(tabs.len());
        }
        let Some(root) = prune(&saved.root, &alive, &mut used) else {
            continue;
        };
        let leaves = root.leaves();
        let focus = if leaves.contains(&saved.focus) {
            saved.focus
        } else {
            leaves[0]
        };
        let (proyecto, rama) = match &saved.proyecto {
            Some(proyecto) => (proyecto.clone(), saved.rama.clone()),
            None => (
                proyecto_de(focus),
                ubicacion(focus)
                    .and_then(|u| u.worktree.as_ref())
                    .map(|(_, rama)| rama.clone())
                    .filter(|r| !r.is_empty()),
            ),
        };
        let mut tab = Tab::new(focus, proyecto);
        tab.name = saved.name.clone();
        tab.root = root;
        tab.rama = rama;
        tabs.push(tab);
    }
    let mut active = match (active, tabs.len()) {
        (_, 0) => 0,
        (Some(i), n) => i.min(n - 1),
        (None, n) => n - 1,
    };
    if let Some(guardado) = &a.proyecto_activo
        && tabs.get(active).is_some_and(|t| &t.proyecto != guardado)
        && let Some(i) = tabs.iter().position(|t| &t.proyecto == guardado)
    {
        active = i;
    }
    let mut sobrantes: Vec<PaneId> = alive.difference(&used).copied().collect();
    sobrantes.sort_unstable();
    // Los sobrantes de cada proyecto, en el orden del primero de cada uno.
    let mut grupos: Vec<(ProyectoId, Vec<PaneId>)> = Vec::new();
    for &id in &sobrantes {
        let proyecto = proyecto_de(id);
        match grupos.iter_mut().find(|(p, _)| *p == proyecto) {
            Some((_, ids)) => ids.push(id),
            None => grupos.push((proyecto, vec![id])),
        }
    }
    for (proyecto, ids) in grupos {
        // Los que caben en la última «Recuperadas» de su proyecto se le suman en una división más.
        let mut rest = &ids[..];
        if let Some(tab) = tabs
            .iter_mut()
            .rev()
            .find(|t| t.name.as_deref() == Some(RECUPERADAS) && t.proyecto == proyecto)
        {
            let old = tab.root.leaves().len();
            let (join, after) = rest.split_at(RECUPERADAS_MAX.saturating_sub(old).min(rest.len()));
            if !join.is_empty() {
                let root = std::mem::replace(&mut tab.root, Node::Leaf(join[0]));
                tab.root = Node::Split {
                    dir: Dir::Right,
                    ratio: (old as f32 / (old + join.len()) as f32).clamp(0.1, 0.9),
                    a: Box::new(root),
                    b: Box::new(even(join, Dir::Down)),
                };
            }
            rest = after;
        }
        // Los demás, en pestañas «Recuperadas» nuevas de a lo más `RECUPERADAS_MAX`.
        for group in rest.chunks(RECUPERADAS_MAX) {
            let mut tab = Tab::new(group[0], proyecto.clone());
            tab.name = Some(RECUPERADAS.into());
            tab.root = even(group, Dir::Right);
            tabs.push(tab);
        }
    }
    (tabs, active, sobrantes)
}

/// El árbol guardado con solo los paneles vivos que todavía no se usaron. `None` si no queda ninguno.
pub(crate) fn prune(
    node: &NodoGuardado,
    alive: &HashSet<PaneId>,
    used: &mut HashSet<PaneId>,
) -> Option<Node> {
    match node {
        NodoGuardado::Leaf(id) => {
            (alive.contains(id) && used.insert(*id)).then_some(Node::Leaf(*id))
        }
        NodoGuardado::Split { dir, ratio, a, b } => {
            match (prune(a, alive, used), prune(b, alive, used)) {
                (Some(a), Some(b)) => Some(Node::Split {
                    dir: *dir,
                    // Como `Node::set_ratio`: un archivo editado a mano no deja un lado sin lugar.
                    ratio: if ratio.is_finite() {
                        ratio.clamp(0.1, 0.9)
                    } else {
                        0.5
                    },
                    a: Box::new(a),
                    b: Box::new(b),
                }),
                (one, None) | (None, one) => one,
            }
        }
    }
}

/// `ids` repartidos parejo: la mitad de un lado y la mitad del otro, cada mitad partida en la otra dirección. Cada
/// panel queda con la misma área. `ids` no está vacío.
fn even(ids: &[PaneId], dir: Dir) -> Node {
    if let [id] = ids {
        return Node::Leaf(*id);
    }
    let mid = ids.len() / 2;
    let other = match dir {
        Dir::Right => Dir::Down,
        Dir::Down => Dir::Right,
    };
    Node::Split {
        dir,
        ratio: mid as f32 / ids.len() as f32,
        a: Box::new(even(&ids[..mid], other)),
        b: Box::new(even(&ids[mid..], other)),
    }
}

/// El acomodo de `path`. Sin archivo, uno roto o de otra versión: `None`, y todo lo vivo irá a «Recuperadas».
pub fn leer(path: &Path) -> Option<Acomodo> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(err) => {
            eprintln!("tsuba: no se pudo leer {}: {err}", path.display());
            return None;
        }
    };
    match serde_json::from_slice::<Acomodo>(&text) {
        Ok(a) if a.version == VERSION || a.version == VERSION_1 => Some(a),
        Ok(a) => {
            eprintln!(
                "tsuba: {} es de la versión {} y no de la {VERSION}: se ignora",
                path.display(),
                a.version
            );
            None
        }
        Err(err) => {
            eprintln!(
                "tsuba: {} no se entiende ({err}): se ignora",
                path.display()
            );
            None
        }
    }
}

/// Escribe junto, lo baja al disco y luego renombra: quien lea nunca ve medio archivo, ni uno vacío tras un apagón
/// que alcanzó al renombrado y no a los datos.
fn escribir(path: &Path, a: &Acomodo) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(&serde_json::to_vec(a)?)?;
    file.sync_all()?;
    std::fs::rename(&tmp, path)
}

enum Order {
    /// El acomodo cambió: se escribe `DELAY` después del primer cambio que no se ha escrito.
    Later(Acomodo),
    /// La app sale: se escribe ya, y el hilo termina.
    Now(Acomodo),
}

/// El hilo que escribe `ventana.json`. Al soltarlo, el hilo escribe lo que tenía pendiente y termina.
pub struct Saver {
    orders: Sender<Order>,
    done: Receiver<()>,
}

impl Saver {
    pub fn start(path: PathBuf) -> Saver {
        let (orders, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("tsuba-acomodo".into())
            .spawn(move || save_loop(&path, &rx, &done_tx));
        if let Err(err) = started {
            eprintln!("tsuba: el acomodo no se guardará: {err}");
        }
        Saver { orders, done }
    }

    pub fn save(&self, a: Acomodo) {
        let _ = self.orders.send(Order::Later(a));
    }

    /// Al salir: el último acomodo se escribe ya. No espera; lo que devuelve avisa cuando quedó escrito.
    pub fn finish(self, a: Acomodo) -> Receiver<()> {
        let _ = self.orders.send(Order::Now(a));
        self.done
    }
}

fn save_loop(path: &Path, orders: &Receiver<Order>, done: &Sender<()>) {
    let write = |a: &Acomodo| {
        if let Err(err) = escribir(path, a) {
            eprintln!("tsuba: no se pudo guardar {}: {err}", path.display());
        }
    };
    let mut pending: Option<(Acomodo, Instant)> = None;
    loop {
        let order = match &pending {
            Some((_, due)) => orders.recv_timeout(due.saturating_duration_since(Instant::now())),
            None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match order {
            Ok(Order::Later(a)) => {
                let due = pending.map_or_else(|| Instant::now() + DELAY, |(_, due)| due);
                pending = Some((a, due));
            }
            Ok(Order::Now(a)) => {
                write(&a);
                let _ = done.send(());
                return;
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some((a, _)) = pending.take() {
                    write(&a);
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                if let Some((a, _)) = pending.take() {
                    write(&a);
                }
                return;
            }
        }
    }
}

impl App {
    /// Tras cada mensaje: si cambió el acomodo, va al hilo que lo guarda. Sin sesión no hay `Saver`.
    pub(crate) fn save_layout(&mut self) {
        if std::mem::take(&mut self.layout_changed)
            && let Some(saver) = &self.saver
        {
            saver.save(guardar(self));
        }
    }

    /// Al salir: el último acomodo va al hilo, que lo escribe ya. `None` sin sesión.
    pub(crate) fn finish_saving(&mut self) -> Option<Receiver<()>> {
        let saver = self.saver.take()?;
        Some(saver.finish(guardar(self)))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use tsuba_plugin::{FromPlugin, RunState, ToPlugin};
    use tsuba_sesion::Session;
    use tsuba_term::Event;

    use super::*;
    use crate::app::Message;
    use crate::app::tests::app;
    use crate::backend::tests::{Fixture, eventually, remote, sh, shows};
    use crate::backend::{Backend, Connected, Terminals};

    pub(crate) fn vivo(pane: PaneId) -> PaneInfo {
        PaneInfo {
            pane,
            title: None,
            pwd: None,
            program: None,
            cwd: None,
            command: None,
            exited: None,
            news: false,
            status: Vec::new(),
        }
    }

    fn split(dir: Dir, ratio: f32, a: NodoGuardado, b: NodoGuardado) -> NodoGuardado {
        NodoGuardado::Split {
            dir,
            ratio,
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    use NodoGuardado::Leaf;

    /// «api» con `1 | (2 / 3)` y el foco en el 1; otra sin nombre con el 5; activa la segunda.
    fn two_tabs() -> Acomodo {
        Acomodo {
            version: VERSION,
            active: 1,
            proyecto_activo: Some(ProyectoId::Sueltas),
            tabs: vec![
                TabGuardada {
                    name: Some("api".into()),
                    root: split(
                        Dir::Right,
                        0.3,
                        Leaf(1),
                        split(Dir::Down, 0.6, Leaf(2), Leaf(3)),
                    ),
                    focus: 1,
                    proyecto: Some(ProyectoId::Sueltas),
                    rama: None,
                    lados: BTreeMap::new(),
                },
                TabGuardada {
                    name: None,
                    root: Leaf(5),
                    focus: 5,
                    proyecto: Some(ProyectoId::Sueltas),
                    rama: None,
                    lados: BTreeMap::new(),
                },
            ],
        }
    }

    /// Una carpeta temporal para el `ventana.json` de una prueba.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsuba-acomodo-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Una app de prueba que se conecta como al arrancar: el resultado llega con el despertador ya listo.
    fn connecting(layout_file: Option<PathBuf>) -> App {
        let mut app = app();
        app.layout_file = layout_file;
        app.terminals = Terminals::Connecting;
        let (tx, _rx) = iced::futures::channel::mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
        app
    }

    /// Una app de prueba conectada a la sesión, con este acomodo leído.
    fn reattached((session, welcome): (Session, tsuba_sesion::Welcome), a: Option<Acomodo>) -> App {
        let mut app = connecting(None);
        let _ = app.update(Message::Connected(Connected::new(
            Ok((session, welcome)),
            a,
        )));
        app
    }

    #[test]
    fn the_layout_round_trips() {
        // Una app con las dos pestañas, la primera con una división anidada.
        let saved = two_tabs();
        let mut first = app();
        let (tabs, active, _) = rehacer(&saved, &[1, 2, 3, 5].map(vivo), &HashMap::new());
        first.tabs = tabs;
        first.active = active;
        let a = guardar(&first);
        assert_eq!(a, saved);
        // Por el texto del archivo, y de vuelta con los mismos vivos: igual.
        let text = serde_json::to_string(&a).unwrap();
        let back: Acomodo = serde_json::from_str(&text).unwrap();
        let (tabs, active, sobrantes) = rehacer(&back, &[5, 3, 2, 1].map(vivo), &HashMap::new());
        assert!(sobrantes.is_empty());
        let mut second = app();
        second.tabs = tabs;
        second.active = active;
        assert_eq!(guardar(&second), saved);
    }

    #[test]
    fn reattach_rebuilds_the_tabs() {
        // Una app anterior dejó vivos el 2, el 3 y el 7; el acomodo tiene el 1, el 2, el 3 y el 5.
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = [
            before.spawn(sh(2, "echo dos; exec cat")),
            before.spawn(sh(3, "echo tres; exec cat")),
            before.spawn(sh(7, "echo siete; exec cat")),
        ];
        before.detach();
        drop((kept, before));
        let mut app = connecting(None);
        // Con sesión, `connected` vuelve a armar el despertar que se descartó mientras se conectaba: lo que
        // `tsuba-sesion` guardó para los paneles que vuelven no espera a su siguiente salida.
        let wake = app.connected(&Connected::new(Ok(t.next_session()), Some(two_tabs())));
        assert_eq!(wake.units(), 1);
        assert_eq!(remote(&app), vec![2, 3, 7]);
        let got: Vec<_> = app
            .tabs
            .iter()
            .map(|t| (t.name.as_deref(), t.root.clone(), t.focus))
            .collect();
        // Sin el 1, su división se cierra y la de 2 / 3 ocupa la pestaña; el foco pasa al 2. La del 5 desaparece y la
        // activa queda en «api», la que tomó su lugar. El 7 va a «Recuperadas», al final.
        let two_over_three = Node::Split {
            dir: Dir::Down,
            ratio: 0.6,
            a: Box::new(Node::Leaf(2)),
            b: Box::new(Node::Leaf(3)),
        };
        assert_eq!(
            got,
            vec![
                (Some("api"), two_over_three, 2),
                (Some(RECUPERADAS), Node::Leaf(7), 7),
            ]
        );
        assert_eq!(app.active, 0);
        assert_eq!(app.next_pane, 8);
        // Los que se ven reciben su pantalla completa; el de la pestaña de fondo, cuando se ve.
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            shows(&app.panes[&2].screen, "dos") && shows(&app.panes[&3].screen, "tres")
        }));
        assert!(!shows(&app.panes[&7].screen, "siete"));
        let _ = app.update(Message::SelectTab(1));
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            shows(&app.panes[&7].screen, "siete")
        }));
    }

    #[test]
    fn recovered_panes_share_one_tab_evenly() {
        // Sin acomodo, todo lo vivo va a una sola pestaña, con la misma área para cada panel.
        let (tabs, active, sobrantes) =
            rehacer(&Acomodo::vacio(), &[9, 4, 6].map(vivo), &HashMap::new());
        assert_eq!(sobrantes, vec![4, 6, 9]);
        assert_eq!(active, 0);
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].name.as_deref(), Some(RECUPERADAS));
        assert_eq!(tabs[0].focus, 4);
        assert_eq!(
            tabs[0].root,
            Node::Split {
                dir: Dir::Right,
                ratio: 1.0 / 3.0,
                a: Box::new(Node::Leaf(4)),
                b: Box::new(Node::Split {
                    dir: Dir::Down,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf(6)),
                    b: Box::new(Node::Leaf(9)),
                }),
            }
        );
        // Nada vivo: ninguna pestaña, y la app abre una nueva como siempre.
        let (tabs, active, sobrantes) = rehacer(&two_tabs(), &[], &HashMap::new());
        assert!(tabs.is_empty() && sobrantes.is_empty());
        assert_eq!(active, 0);
    }

    #[test]
    fn leftovers_join_the_recovered_tab_up_to_four() {
        // Una «Recuperadas» guardada con el 3 y la 1 con el 5: el 7 y el 9, que el acomodo no tenía, se le suman en una
        // división más, a la derecha y repartidos parejo, sin abrir otra pestaña.
        let recuperadas = |root: NodoGuardado, focus: PaneId| TabGuardada {
            name: Some(RECUPERADAS.into()),
            root,
            focus,
            proyecto: Some(ProyectoId::Sueltas),
            rama: None,
            lados: BTreeMap::new(),
        };
        let saved = Acomodo {
            version: VERSION,
            active: 0,
            proyecto_activo: Some(ProyectoId::Sueltas),
            tabs: vec![
                TabGuardada {
                    name: None,
                    root: Leaf(5),
                    focus: 5,
                    proyecto: Some(ProyectoId::Sueltas),
                    rama: None,
                    lados: BTreeMap::new(),
                },
                recuperadas(Leaf(3), 3),
            ],
        };
        let (tabs, active, sobrantes) = rehacer(&saved, &[3, 5, 7, 9].map(vivo), &HashMap::new());
        assert_eq!(sobrantes, vec![7, 9]);
        assert_eq!(active, 0);
        assert_eq!(tabs.len(), 2, "ninguna pestaña nueva");
        assert_eq!(tabs[1].name.as_deref(), Some(RECUPERADAS));
        assert_eq!(tabs[1].focus, 3);
        assert_eq!(
            tabs[1].root,
            Node::Split {
                dir: Dir::Right,
                ratio: 1.0 / 3.0,
                a: Box::new(Node::Leaf(3)),
                b: Box::new(Node::Split {
                    dir: Dir::Down,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf(7)),
                    b: Box::new(Node::Leaf(9)),
                }),
            }
        );
        // Con 3 y dos sobrantes: el 7 la llena hasta 4 y el 9 abre otra.
        let saved = Acomodo {
            version: VERSION,
            active: 0,
            proyecto_activo: Some(ProyectoId::Sueltas),
            tabs: vec![recuperadas(
                split(
                    Dir::Right,
                    0.5,
                    Leaf(1),
                    split(Dir::Down, 0.5, Leaf(2), Leaf(3)),
                ),
                1,
            )],
        };
        let (tabs, _, _) = rehacer(&saved, &[1, 2, 3, 7, 9].map(vivo), &HashMap::new());
        let leaves: Vec<_> = tabs.iter().map(|t| t.root.leaves()).collect();
        assert_eq!(leaves, vec![vec![1, 2, 3, 7], vec![9]]);
        assert!(tabs.iter().all(|t| t.name.as_deref() == Some(RECUPERADAS)));
        assert_eq!(tabs[1].focus, 9);
        // Con 4 paneles ya no cabe ninguno: el 9 abre otra «Recuperadas», al final.
        let four = split(
            Dir::Right,
            0.5,
            split(Dir::Down, 0.5, Leaf(1), Leaf(2)),
            split(Dir::Down, 0.5, Leaf(3), Leaf(4)),
        );
        let saved = Acomodo {
            version: VERSION,
            active: 0,
            proyecto_activo: Some(ProyectoId::Sueltas),
            tabs: vec![recuperadas(four, 1)],
        };
        let (tabs, _, sobrantes) = rehacer(&saved, &[1, 2, 3, 4, 9].map(vivo), &HashMap::new());
        assert_eq!(sobrantes, vec![9]);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].root.leaves(), vec![1, 2, 3, 4]);
        assert_eq!(tabs[1].name.as_deref(), Some(RECUPERADAS));
        assert_eq!(tabs[1].root, Node::Leaf(9));
        // Sin «Recuperadas» en el acomodo, nueve sobrantes van de cuatro en cuatro; la primera es la activa.
        let (tabs, active, _) = rehacer(
            &Acomodo::vacio(),
            &[1, 2, 3, 4, 5, 6, 7, 8, 9].map(vivo),
            &HashMap::new(),
        );
        let leaves: Vec<_> = tabs.iter().map(|t| t.root.leaves()).collect();
        assert_eq!(leaves, vec![vec![1, 2, 3, 4], vec![5, 6, 7, 8], vec![9]]);
        assert_eq!(active, 0);
    }

    #[test]
    fn status_is_replayed() {
        // Un agente avisó que trabaja y la app se fue.
        let t = Fixture::new();
        let (before, _) = t.session();
        // Un `claude` de verdad, que sigue en primer plano (`cat` sin `exec`) cuando el panel pregunta quién avisó.
        let agent = before.spawn(sh(
            4,
            &tsuba_term::pruebas::como_agente(
                "claude",
                r"printf '\033]7501;state=working:app=claude-code\007'; cat",
            ),
        ));
        assert!(eventually(|| agent
            .try_events()
            .iter()
            .any(|e| matches!(e, Event::ProgramStatus { .. }))));
        before.detach();
        drop((agent, before));
        let (session, welcome) = t.next_session();
        assert_eq!(welcome.panes[0].status.len(), 1, "{:?}", welcome.panes);
        let saved = Acomodo {
            version: VERSION,
            active: 0,
            proyecto_activo: Some(ProyectoId::Sueltas),
            tabs: vec![TabGuardada {
                name: Some("agente".into()),
                root: Leaf(4),
                focus: 4,
                proyecto: Some(ProyectoId::Sueltas),
                rama: None,
                lados: BTreeMap::new(),
            }],
        };
        let mut app = reattached((session, welcome), Some(saved));
        // El plugin oye que el panel existe y luego su estado, como si acabara de llegar.
        let pane = app.pane_ref(4);
        let sent: Vec<ToPlugin> = app
            .plugins
            .sent
            .borrow()
            .iter()
            .map(|(_, m)| m.clone())
            .collect();
        let opened = sent
            .iter()
            .position(|m| matches!(m, ToPlugin::PaneOpened { pane: p, .. } if *p == pane));
        let status = sent.iter().position(|m| {
            matches!(m, ToPlugin::ProgramStatus { pane: p, state: RunState::Working, app: program, .. }
                if *p == pane && program == "claude-code")
        });
        assert!(opened.is_some() && opened < status, "{sent:?}");
        // Lo que contesta el plugin de agentes marca la ficha de la pestaña rehecha: en óxido (`header::state_dot`).
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Badge {
                pane,
                state: Some(RunState::Working),
            },
        ));
        assert_eq!(app.tab_badge(&app.tabs[0]), Some(RunState::Working));
        assert!(matches!(app.panes[&4].pane, Backend::Remote(_)));
    }

    #[test]
    fn a_broken_layout_is_ignored() {
        let dir = scratch("roto");
        let file = dir.join(FILE);
        for garbage in [
            &b"\x00\xffno es json"[..],
            &br#"{"version":1,"active":0,"tabs":[{"name":null,"root":{"Leaf":"x"},"focus":1}]}"#[..],
            &br#"{"version":3,"active":0,"tabs":[]}"#[..],
            &[b'['; 100_000][..],
        ] {
            std::fs::write(&file, garbage).unwrap();
            assert_eq!(leer(&file), None);
        }
        assert_eq!(leer(&dir.join("no-hay.json")), None);
        // Con el acomodo ignorado, todo lo vivo va a «Recuperadas».
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = [
            before.spawn(sh(3, "exec cat")),
            before.spawn(sh(8, "exec cat")),
        ];
        before.detach();
        drop((kept, before));
        let app = reattached(t.next_session(), leer(&file));
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].name.as_deref(), Some(RECUPERADAS));
        assert_eq!(app.tabs[0].root.leaves(), vec![3, 8]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_layout_is_saved_only_with_a_session() {
        let dir = scratch("guarda");
        let file = dir.join(FILE);
        // Con sesión: un cambio se escribe en su hilo, un segundo después.
        let t = Fixture::new();
        let mut kept = connecting(Some(file.clone()));
        let _ = kept.update(Message::Connected(Connected::new(Ok(t.session()), None)));
        let _ = kept.update(Message::NewTab);
        assert_eq!(kept.tabs.len(), 2);
        assert!(eventually(
            || leer(&file).is_some_and(|a| a == guardar(&kept))
        ));
        // Al salir, lo último se escribe sin esperar el segundo: este nombre no avisó ningún cambio, así que solo lo
        // escribe la salida.
        kept.tabs[0].name = Some("api".into());
        let _ = kept.quit();
        assert!(eventually(
            || leer(&file).is_some_and(|a| a.tabs[0].name.as_deref() == Some("api"))
        ));
        drop(kept);
        // Sin sesión (otra Tsuba ya la tiene) nunca se escribe.
        std::fs::remove_file(&file).unwrap();
        let mut second = connecting(Some(file.clone()));
        let busy = Err(tsuba_sesion::ConnectError::Busy(
            "Tsuba ya está abierta".into(),
        ));
        let _ = second.update(Message::Connected(Connected::new(busy, None)));
        let _ = second.update(Message::NewTab);
        let _ = second.quit();
        assert!(second.saver.is_none());
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_1_layout_still_opens() {
        use crate::proyecto::tests::{TempDir, repo};

        let tmp = TempDir::new();
        let (a, b) = (repo(&tmp, "a"), repo(&tmp, "b"));
        let suelta = tmp.dir("suelta");
        // Lo que escribió el plan 5: sin proyecto en las pestañas ni proyecto activo.
        let dir = scratch("v1");
        let file = dir.join(FILE);
        let v1 = r#"{"version":1,"active":1,"tabs":[
            {"name":"api","root":{"Split":{"dir":"Right","ratio":0.5,"a":{"Leaf":1},"b":{"Leaf":2}}},"focus":1},
            {"name":null,"root":{"Leaf":5},"focus":5}]}"#;
        std::fs::write(&file, v1).unwrap();
        let leido = leer(&file).expect("la versión 1 se lee");
        assert_eq!(leido.version, 1);
        assert!(leido.tabs.iter().all(|t| t.proyecto.is_none()));
        // Los paneles siguen vivos en la sesión, cada uno en su carpeta; el 7, el 8 y el 9 el acomodo no los tenía.
        std::fs::create_dir_all(a.join("src")).unwrap();
        let t = Fixture::new();
        let (before, _) = t.session();
        // Cada uno avisa su carpeta con OSC 7, como una shell.
        let en = |pane: PaneId, cwd: &Path| {
            let script = format!(r"printf '\033]7;file://{}\007'; exec cat", cwd.display());
            let mut spawn = sh(pane, &script);
            spawn.cwd = Some(cwd.to_path_buf());
            before.spawn(spawn)
        };
        let kept = [
            en(1, &a.join("src")),
            en(2, &b),
            en(5, &b),
            en(7, &a),
            en(8, &suelta),
            en(9, &a),
        ];
        // `tsuba-sesion` anota la carpeta antes de pasar el aviso.
        let mut avisaron = [false; 6];
        assert!(eventually(|| {
            for (p, avisó) in kept.iter().zip(&mut avisaron) {
                *avisó |= p.try_events().iter().any(|e| matches!(e, Event::Pwd(_)));
            }
            avisaron.iter().all(|a| *a)
        }));
        before.detach();
        drop((kept, before));
        let app = reattached(t.next_session(), Some(leido));
        // Cada pestaña toma el proyecto de su panel con foco: «api» el de A aunque su 2 esté en B. Los sobrantes van a
        // una «Recuperadas» de su proyecto.
        let (en_a, en_b) = (ProyectoId::Repo(a), ProyectoId::Repo(b));
        let got: Vec<_> = app
            .tabs
            .iter()
            .map(|t| (t.name.as_deref(), t.root.leaves(), t.proyecto.clone()))
            .collect();
        assert_eq!(
            got,
            vec![
                (Some("api"), vec![1, 2], en_a.clone()),
                (None, vec![5], en_b.clone()),
                (Some(RECUPERADAS), vec![7, 9], en_a.clone()),
                (Some(RECUPERADAS), vec![8], ProyectoId::Sueltas),
            ]
        );
        // La activa sigue siendo la segunda, y la fila es la de su proyecto.
        assert_eq!(app.active, 1);
        assert_eq!(app.proyecto_activo, en_b);
        assert_eq!(app.visibles(), vec![1]);
        // Los proyectos ubicados entraron a la lista; desde ahora se guarda la versión 2.
        for id in [&en_a, &en_b] {
            assert!(app.proyectos.todos.iter().any(|p| &p.id == id), "{id:?}");
        }
        let a2 = guardar(&app);
        assert_eq!(a2.version, VERSION);
        assert_eq!(a2.proyecto_activo, Some(en_b));
        assert_eq!(a2.tabs[0].proyecto, Some(en_a));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconnecting_keeps_the_recency() {
        use crate::proyecto::Ubicacion;
        use crate::proyectos::Proyectos;
        use crate::rail::caras_del_riel;

        let (a, b, c) = (
            ProyectoId::Repo("/x/a".into()),
            ProyectoId::Repo("/x/b".into()),
            ProyectoId::Repo("/x/c".into()),
        );
        // La lista guardada: B se usó después que A; C no está.
        let mut lista = Proyectos::default();
        lista.tocar(&a, None, 10);
        lista.tocar(&b, Some("ana/b".into()), 20);
        // Vuelven tres paneles sin acomodo (todos a sus «Recuperadas»), ubicados en A, B y C, en ese orden.
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = [1, 2, 3].map(|p| before.spawn(sh(p, "exec cat")));
        before.detach();
        drop((kept, before));
        let en = |proyecto: &ProyectoId, origin: Option<&str>| {
            let ubicacion = Ubicacion {
                proyecto: proyecto.clone(),
                worktree: None,
            };
            (ubicacion, origin.map(str::to_owned))
        };
        let ubicados = HashMap::from([
            (1, en(&a, Some("ana/a"))),
            (2, en(&b, None)),
            (3, en(&c, Some("ana/c"))),
        ]);
        let mut app = connecting(None);
        let _ = app.update(Message::Connected(Connected::found(
            Ok(t.next_session()),
            None,
            ubicados,
            Vec::new(),
            Some(lista),
            None,
        )));
        let primeras: Vec<&ProyectoId> = app.tabs.iter().map(|t| &t.proyecto).collect();
        assert_eq!(primeras, [&a, &b, &c]);
        // Rehacer la sesión no es usar los proyectos (Ruling R18): nadie se toca, y el riel sigue el orden guardado.
        let guardado = |id: &ProyectoId| {
            let p = app.proyectos.todos.iter().find(|p| &p.id == id).unwrap();
            (p.usado, p.origin.clone())
        };
        assert_eq!(guardado(&a), (10, Some("ana/a".into())));
        assert_eq!(guardado(&b), (20, Some("ana/b".into())));
        // C entra a la lista con su `origin`, sin uso.
        assert_eq!(guardado(&c), (0, Some("ana/c".into())));
        let riel: Vec<ProyectoId> = caras_del_riel(&app).into_iter().map(|c| c.id).collect();
        assert_eq!(riel, [b, a, c]);
    }

    #[test]
    fn reattached_panes_take_their_projects_side() {
        use crate::lados::{Lado, LadoId, Lados};
        use crate::proyecto::Ubicacion;
        use crate::proyectos::Proyectos;

        // Sin acomodo, los dos son sobrantes: el acomodo no dice con qué lado nacieron, y el que vale es el que su
        // proyecto tiene ahora.
        let (a, b) = (
            ProyectoId::Repo("/x/a".into()),
            ProyectoId::Repo("/x/b".into()),
        );
        let personal = LadoId("personal".into());
        let mut lados = Lados::default();
        lados.otros.push(Lado {
            id: personal.clone(),
            nombre: "Personal".into(),
            kanji: '私',
        });
        let mut lista = Proyectos::default();
        lista.cambiar(&a, None, None, None, None, Some(personal.clone()));
        lista.tocar(&b, None, 10);
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = [1, 2].map(|p| before.spawn(sh(p, "exec cat")));
        before.detach();
        drop((kept, before));
        let en = |proyecto: &ProyectoId| {
            let ubicacion = Ubicacion {
                proyecto: proyecto.clone(),
                worktree: None,
            };
            (ubicacion, None)
        };
        let ubicados = HashMap::from([(1, en(&a)), (2, en(&b))]);
        let mut app = connecting(None);
        let _ = app.update(Message::Connected(Connected::found(
            Ok(t.next_session()),
            None,
            ubicados,
            Vec::new(),
            Some(lista),
            Some(lados),
        )));
        assert_eq!(app.panes[&1].lado, Some(personal));
        assert_eq!(app.panes[&2].lado, None);
    }

    /// El proyecto «a», en el lado `en` de la lista; «personal» y «estudio» son los lados que la app conoce.
    fn con_el_lado(
        en: Option<&str>,
    ) -> (ProyectoId, crate::proyectos::Proyectos, crate::lados::Lados) {
        use crate::lados::{Lado, LadoId, Lados};

        let a = ProyectoId::Repo("/x/a".into());
        let mut lados = Lados::default();
        lados.otros.push(Lado {
            id: LadoId("personal".into()),
            nombre: "Personal".into(),
            kanji: '私',
        });
        lados.otros.push(Lado {
            id: LadoId("estudio".into()),
            nombre: "Estudio".into(),
            kanji: '学',
        });
        let mut lista = crate::proyectos::Proyectos::default();
        lista.cambiar(&a, None, None, None, None, en.map(|l| LadoId(l.into())));
        (a, lista, lados)
    }

    /// La app tras un reinicio: vuelven el 1 y el 2, en una pestaña de `proyecto` con `lados` guardados y el foco en
    /// el 1, con la lista y los lados de `con_el_lado`.
    fn reinicia(
        con: (ProyectoId, crate::proyectos::Proyectos, crate::lados::Lados),
        guardados: &[(PaneId, &str)],
    ) -> App {
        use crate::lados::LadoId;

        let (proyecto, lista, lados) = con;
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = [1, 2].map(|p| before.spawn(sh(p, "exec cat")));
        before.detach();
        drop((kept, before));
        let acomodo = Acomodo {
            version: VERSION,
            active: 0,
            proyecto_activo: Some(proyecto.clone()),
            tabs: vec![TabGuardada {
                name: None,
                root: split(Dir::Right, 0.5, Leaf(1), Leaf(2)),
                focus: 1,
                proyecto: Some(proyecto),
                rama: None,
                lados: guardados
                    .iter()
                    .map(|(p, l)| (*p, LadoId((*l).into())))
                    .collect(),
            }],
        };
        let mut app = connecting(None);
        let _ = app.update(Message::Connected(Connected::found(
            Ok(t.next_session()),
            Some(acomodo),
            HashMap::new(),
            Vec::new(),
            Some(lista),
            Some(lados),
        )));
        app
    }

    #[test]
    fn a_saved_file_without_sides_reads() {
        // Un `ventana.json` de antes de los lados.
        let dir = scratch("sin-lados");
        let path = dir.join(FILE);
        std::fs::write(&path, VENTANA_6A).unwrap();
        let a = leer(&path).expect("se lee");
        assert!(a.tabs.iter().all(|t| t.lados.is_empty()), "{a:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sides_round_trip_in_the_layout() {
        use crate::lados::LadoId;

        let mut saved = two_tabs();
        saved.tabs[1].root = Leaf(901);
        saved.tabs[1].focus = 901;
        saved.tabs[1].lados = BTreeMap::from([(901, LadoId("personal".into()))]);
        let dir = scratch("lados");
        let path = dir.join(FILE);
        escribir(&path, &saved).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(r#""lados":{"901":"personal"}"#), "{text}");
        assert_eq!(leer(&path), Some(saved));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_reattached_pane_keeps_the_side_it_was_born_in() {
        use crate::lados::LadoId;

        // El 1 nació en «personal»; luego el proyecto pasó al de por omisión, con la terminal abierta, y la app se
        // reinició. Esa terminal sigue con las cuentas de «personal».
        let app = reinicia(con_el_lado(None), &[(1, "personal")]);
        let personal = LadoId("personal".into());
        assert_eq!(app.panes[&1].lado, Some(personal.clone()));
        // El 2 no trae lado guardado: el de su proyecto.
        assert_eq!(app.panes[&2].lado, None);
        assert_eq!(app.focused, Some(1));
        assert_eq!(app.pie().lado, Some((Some('私'), "Personal")));
        // Y se vuelve a guardar, para el siguiente reinicio.
        let otra_vez = guardar(&app);
        assert_eq!(otra_vez.tabs[0].lados, BTreeMap::from([(1, personal)]));
    }

    #[test]
    fn a_reattached_pane_of_a_removed_side_says_so() {
        use crate::lados::LadoId;

        // «borrado» ya no está en `lados.json`, pero la terminal sigue corriendo con su carpeta.
        let app = reinicia(con_el_lado(None), &[(1, "borrado")]);
        assert_eq!(app.panes[&1].lado, Some(LadoId("borrado".into())));
        assert_eq!(app.focused, Some(1));
        assert_eq!(app.pie().lado, Some((None, "sin lado")));
    }

    #[test]
    fn a_pane_without_saved_side_stays_in_the_default() {
        use crate::lados::LadoId;

        // El 1 nació en «personal», con el proyecto ahí; el 2, antes, en el de por omisión. El acomodo los tiene a los
        // dos: el 2 no toma el lado que su proyecto tiene ahora.
        let app = reinicia(con_el_lado(Some("personal")), &[(1, "personal")]);
        assert_eq!(app.panes[&1].lado, Some(LadoId("personal".into())));
        assert_eq!(app.panes[&2].lado, None);
    }

    #[test]
    fn default_side_panes_stay_there_when_the_project_moved_before_a_restart() {
        // El proyecto estaba en el de por omisión con dos terminales; pasó a «personal» y la app se reinició. Las dos
        // siguen corriendo con la cuenta del trabajo, y la barra no dice «私 Personal».
        let mut app = reinicia(con_el_lado(Some("personal")), &[]);
        assert_eq!(app.panes[&1].lado, None);
        assert_eq!(app.panes[&2].lado, None);
        assert_eq!(app.focused, Some(1));
        assert_eq!(app.pie().lado, None);
        // Al volverlo al de por omisión, las dos ya están ahí: ninguna sigue en otro.
        let a = ProyectoId::Repo("/x/a".into());
        let _ = app.update(Message::EditarProyecto(a));
        let _ = app.update(Message::EdLado(None));
        assert_eq!(app.edicion.as_ref().map(|e| e.siguen), Some(0));
        // Elegir «estudio», en cambio, cuenta las dos.
        let _ = app.update(Message::EdLado(Some(crate::lados::LadoId(
            "estudio".into(),
        ))));
        assert_eq!(app.edicion.as_ref().map(|e| e.siguen), Some(2));
    }

    #[test]
    fn a_saved_side_wins_over_the_projects_other_side() {
        use crate::lados::LadoId;

        // El 1 nació en «personal»; el proyecto pasó luego a «estudio», que no es el de por omisión.
        let app = reinicia(con_el_lado(Some("estudio")), &[(1, "personal")]);
        assert_eq!(app.panes[&1].lado, Some(LadoId("personal".into())));
        assert_eq!(app.pie().lado, Some((Some('私'), "Personal")));
        // El 2 nació en el de por omisión: tampoco toma «estudio».
        assert_eq!(app.panes[&2].lado, None);
    }

    #[test]
    fn the_layout_keeps_projects() {
        let (a, b) = (
            ProyectoId::Repo("/x/a".into()),
            ProyectoId::Repo("/x/b".into()),
        );
        let tab =
            |name: &str, pane: PaneId, proyecto: &ProyectoId, rama: Option<&str>| TabGuardada {
                name: Some(name.into()),
                root: Leaf(pane),
                focus: pane,
                proyecto: Some(proyecto.clone()),
                rama: rama.map(str::to_owned),
                lados: BTreeMap::new(),
            };
        // Dos de A (una de un worktree) y una de B, activa la de B.
        let saved = Acomodo {
            version: VERSION,
            active: 2,
            proyecto_activo: Some(b.clone()),
            tabs: vec![
                tab("api", 1, &a, None),
                tab("wt", 2, &a, Some("feat/x")),
                tab("web", 3, &b, None),
            ],
        };
        // Por el texto del archivo, y de vuelta: igual, sin ubicar nada.
        let text = serde_json::to_string(&saved).unwrap();
        let back: Acomodo = serde_json::from_str(&text).unwrap();
        let vivos = [1, 2, 3].map(vivo);
        assert!(ubicar_paneles(Some(&back), &vivos).is_empty());
        let (tabs, active, _) = rehacer(&back, &vivos, &HashMap::new());
        let mut app = app();
        app.tabs = tabs;
        app.proyecto_activo = app.tabs[active].proyecto.clone();
        app.activar(active);
        assert_eq!(app.proyecto_activo, b);
        assert_eq!(app.tabs[1].rama.as_deref(), Some("feat/x"));
        assert_eq!(guardar(&app), saved);
        // Si la activa ya no vive, la fila sigue en el proyecto activo guardado: la otra de B, no la de A que tomó su
        // lugar.
        let mut saved = saved;
        saved.tabs.push(tab("docs", 4, &b, None));
        let (tabs, active, _) = rehacer(&saved, &[1, 2, 4].map(vivo), &HashMap::new());
        assert_eq!(tabs[active].proyecto, b);
        assert_eq!(tabs[active].focus, 4);
        // Al reconectarse con la sesión, igual: la fila es la de B.
        let t = Fixture::new();
        let (before, _) = t.session();
        let kept = [1, 2, 3, 4].map(|p| before.spawn(sh(p, "exec cat")));
        before.detach();
        drop((kept, before));
        let app = reattached(t.next_session(), Some(saved));
        assert_eq!(app.proyecto_activo, b);
        assert_eq!(app.visibles(), vec![2, 3]);
        assert_eq!(app.active, 2);
    }

    /// Un `ventana.json` v2 tal como lo escribía el plan 6a, antes de que `NodoGuardado` fuera genérico (Ruling R1).
    const VENTANA_6A: &str = r#"{"version":2,"active":1,"tabs":[{"name":"api","root":{"Split":{"dir":"Right","ratio":0.4,"a":{"Leaf":3},"b":{"Split":{"dir":"Down","ratio":0.5,"a":{"Leaf":4},"b":{"Leaf":7}}}}},"focus":4,"proyecto":{"Repo":"/x/a"},"rama":"v1/x"},{"name":null,"root":{"Leaf":9},"focus":9,"proyecto":"Sueltas","rama":null}],"proyecto_activo":{"Repo":"/x/a"}}"#;

    #[test]
    fn the_layout_json_did_not_change() {
        let dir = std::env::temp_dir().join(format!("tsuba-acomodo-{}-6a", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        std::fs::write(&path, VENTANA_6A).unwrap();
        let a = leer(&path).expect("se lee");
        assert_eq!(a.tabs[0].root.leaves(), [3, 4, 7]);
        escribir(&path, &a).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), VENTANA_6A);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
