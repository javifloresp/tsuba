//! La Mesa de cada proyecto: una foto de sus pestañas (el árbol de divisiones, y la carpeta, el programa en primer plano
//! y el comando de cada panel) que se guarda en `proyectos.json` y vuelve a abrirse con los comandos escritos y sin
//! Enter: nada se ejecuta solo.
//!
//! Se guarda sola al dejar el proyecto y al salir de la app (P2): los renglones de las pestañas que siguen abiertas se
//! ponen al día en su lugar, los de las que se cerraron se quedan y las pestañas nuevas se suman al final (Ruling R18).
//! «Guardar como está» la cambia por las pestañas de ahora, y es lo único que quita una que se cerró. Cerrar una pestaña
//! no la toca, y un proyecto sin pestañas tampoco.

use std::path::{Path, PathBuf};

use iced::Task;
use serde::{Deserialize, Serialize};

use crate::acomodo::NodoGuardado;
use crate::app::{App, Message};
use crate::comandos::{comillas, escribible};
use crate::grid::PaneId;
use crate::notice::CONFIRM_WINDOW;
use crate::proyecto::ProyectoId;
use crate::salir::es_version;
use crate::tabs::Tab;

/// Cuántas pestañas guarda una Mesa.
pub const TOPE: usize = 12;
/// Lo más largo que se escribe de una línea de comando, en caracteres.
const LARGO: usize = 1000;
/// Los programas que corren un guion: `node /usr/local/bin/npm` se escribe `npm`.
const INTERPRETES: [&str; 6] = ["node", "python", "python3", "ruby", "perl", "bun"];

/// Un panel de la Mesa.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelMesa {
    pub cwd: Option<PathBuf>,
    pub programa: Option<String>,
    pub comando: Option<String>,
}

/// Una pestaña de la Mesa: lo que decía su ficha, su nombre puesto, su rama y sus paneles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabMesa {
    pub titulo: String,
    pub name: Option<String>,
    pub rama: Option<String>,
    pub root: NodoGuardado<PanelMesa>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mesa {
    pub tabs: Vec<TabMesa>,
}

/// Una pestaña de la Mesa lista para abrirse: su lugar en la Mesa, la pestaña y la carpeta donde nace cada panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Abrible {
    pub i: usize,
    pub tab: TabMesa,
    pub cwds: Vec<PathBuf>,
}

/// Lo que se manda a revisar en un hilo: la raíz del proyecto y las pestañas de la Mesa que se abren.
pub struct Pedido {
    pub id: ProyectoId,
    pub root: PathBuf,
    pub tabs: Vec<(usize, TabMesa)>,
}

/// La Mesa de `id` como está ahora: por cada pestaña suya, en orden y hasta `TOPE`, lo que dice su ficha, su nombre, su
/// rama y su árbol con cada panel (`panel`). `None` si no tiene pestañas.
pub fn foto(app: &App, id: &ProyectoId) -> Option<Mesa> {
    let tabs: Vec<TabMesa> = de(app, id)
        .take(TOPE)
        .map(|t| tab_mesa(app, t, None))
        .collect();
    (!tabs.is_empty()).then_some(Mesa { tabs })
}

/// Las pestañas de `id`, en orden.
fn de<'a>(app: &'a App, id: &'a ProyectoId) -> impl Iterator<Item = &'a Tab> {
    app.tabs.iter().filter(move |t| &t.proyecto == id)
}

/// El renglón de `tab` como está ahora. `antes` es el renglón que tenía, si se pone al día: con el mismo número de
/// paneles, cada uno se compara con la hoja de su lugar (`panel`).
fn tab_mesa(app: &App, tab: &Tab, antes: Option<&TabMesa>) -> TabMesa {
    let arbol = NodoGuardado::from(&tab.root);
    let viejas: Vec<&PanelMesa> = antes
        .map(|t| t.root.hojas())
        .filter(|h| h.len() == arbol.hojas().len())
        .unwrap_or_default();
    let mut k = 0;
    TabMesa {
        titulo: app.label_of(tab),
        name: tab.name.clone(),
        rama: tab.rama.clone(),
        root: arbol.mapa(&mut |pane| {
            k += 1;
            panel(app, *pane, viejas.get(k - 1).copied())
        }),
    }
}

/// Un panel como está ahora: su carpeta (la de OSC 7 o, si no, la de la shell según el sistema), su programa en primer
/// plano y cómo relanzarlo. La línea de comando se le pregunta al sistema solo aquí, al tomar la foto, y solo si hay un
/// programa: en la Mac cada pregunta aparta un búfer de `KERN_ARGMAX`.
///
/// Claude sin `relanzar` conserva el `claude --resume …` de `vieja`, la hoja que tenía en su renglón (Ruling R26): al
/// volver la app `relanzar` empieza vacío, y un Claude quieto no escribe la captura que lo diría.
fn panel(app: &App, pane: PaneId, vieja: Option<&PanelMesa>) -> PanelMesa {
    let Some(slot) = app.panes.get(&pane) else {
        return PanelMesa {
            cwd: None,
            programa: None,
            comando: None,
        };
    };
    let programa = slot.pane.busy();
    let args = programa.as_ref().and_then(|_| slot.pane.command());
    let relanzar = app.relanzar.get(&pane).map(String::as_str).or_else(|| {
        vieja
            .and_then(|v| v.comando.as_deref())
            .filter(|c| c.starts_with("claude --resume "))
    });
    PanelMesa {
        cwd: app.cwd_of(pane),
        comando: comando_de(programa.as_deref(), args.as_deref(), relanzar),
        programa,
    }
}

/// Lo que se escribe para relanzar `programa`, o `None` con la shell en primer plano:
/// - Claude, con `relanzar` (`claude --resume <id>`, lo dice el plugin) o solo `claude`, aunque su programa se llame
///   como su versión; Codex, solo `codex`;
/// - los demás, sus argumentos: el de un intérprete que corre un guion de una carpeta `bin`
///   (`node /usr/local/bin/npm run dev`) se escribe como ese guion (`npm run dev`), y cada argumento va entre comillas
///   simples si trae algo fuera de `[A-Za-z0-9_./:=@%+,-]`;
/// - si eso no se puede escribir (`comandos::escribible`), pasa de `LARGO` caracteres o no hay argumentos: el nombre del
///   programa, si ese sí se puede escribir.
pub fn comando_de(
    programa: Option<&str>,
    args: Option<&[String]>,
    relanzar: Option<&str>,
) -> Option<String> {
    let programa = programa?;
    // Claude se llama `claude`, su versión a secas (el instalador nativo, como lo lee `salir::agente`) o es el
    // `claude` de `args[0]` (Ruling R32).
    let es_claude = programa == "claude"
        || es_version(programa)
        || args
            .and_then(|a| a.first())
            .and_then(|a| Path::new(a).file_name())
            .is_some_and(|n| n == "claude");
    let programa = if es_claude { "claude" } else { programa };
    let linea = match programa {
        "claude" => relanzar.map(str::to_owned),
        "codex" => None,
        _ => args.filter(|a| !a.is_empty()).map(linea_de),
    };
    linea
        .filter(|l| escribible(l) && l.chars().count() <= LARGO)
        .or_else(|| (!programa.is_empty() && escribible(programa)).then(|| programa.to_owned()))
}

/// Los argumentos en una línea, con el intérprete quitado si corre un guion de una carpeta `bin`.
fn linea_de(args: &[String]) -> String {
    let nombre = |a: &str| {
        Path::new(a)
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
    };
    let en_bin = |a: &str| {
        let ruta = Path::new(a);
        ruta.is_absolute() && ruta.parent().and_then(Path::file_name) == Some("bin".as_ref())
    };
    let partes: Vec<String> = match args {
        [interprete, guion, resto @ ..]
            if nombre(interprete).is_some_and(|n| INTERPRETES.contains(&n.as_str()))
                && en_bin(guion) =>
        {
            nombre(guion)
                .into_iter()
                .chain(resto.iter().cloned())
                .collect()
        }
        _ => args.to_vec(),
    };
    partes
        .iter()
        .map(|a| comillas(a))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Las carpetas de los paneles de una pestaña viva, de izquierda a derecha: las que ya se saben (OSC 7 o la última que
/// dijo el sistema), sin preguntar nada. Se compara en cada cuadro.
fn carpetas(app: &App, tab: &Tab) -> Vec<Option<PathBuf>> {
    tab.root
        .leaves()
        .iter()
        .map(|pane| {
            app.panes
                .get(pane)
                .and_then(|s| s.pwd.clone().or_else(|| s.proc_cwd.clone()))
        })
        .collect()
}

/// La pestaña viva de `id` (su lugar entre las de `id`) que corresponde a cada renglón de `mesa`, una a una:
/// - el que vino de una pestaña en esta corrida (`App::mesa_de`, Ruling R18), con ella si sigue abierta; si se cerró,
///   con ninguna;
/// - el que no tiene pestaña en esta corrida (el que se leyó del disco), con la primera todavía sin pareja con la misma
///   rama y las mismas carpetas de paneles en el mismo orden.
fn parejas(mesa: &Mesa, app: &App, id: &ProyectoId) -> Vec<Option<usize>> {
    let vivas: Vec<&Tab> = de(app, id).collect();
    let series = app.mesa_de.get(id).filter(|s| s.len() == mesa.tabs.len());
    let mut libre = vec![true; vivas.len()];
    let mut pareja = vec![None; mesa.tabs.len()];
    for (i, serie) in series.into_iter().flatten().enumerate() {
        if let Some(t) = vivas
            .iter()
            .position(|t| Some(t.serie) == *serie)
            .filter(|&t| libre[t])
        {
            libre[t] = false;
            pareja[i] = Some(t);
        }
    }
    for (i, tm) in mesa.tabs.iter().enumerate() {
        if series.is_some_and(|s| s[i].is_some()) {
            continue;
        }
        let quiere: Vec<Option<PathBuf>> = tm.root.hojas().iter().map(|p| p.cwd.clone()).collect();
        if let Some(t) = (0..vivas.len())
            .find(|&t| libre[t] && vivas[t].rama == tm.rama && carpetas(app, vivas[t]) == quiere)
        {
            libre[t] = false;
            pareja[i] = Some(t);
        }
    }
    pareja
}

/// Las pestañas de `mesa` que no siguen vivas (`parejas`), por su lugar.
pub fn faltan(mesa: &Mesa, app: &App, id: &ProyectoId) -> Vec<usize> {
    parejas(mesa, app, id)
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_none())
        .map(|(i, _)| i)
        .collect()
}

/// La Mesa de `id` se guarda sola, al dejar el proyecto o al salir (P2, Ruling R18): el renglón de cada pestaña que
/// sigue abierta se pone al día en su lugar, el de una que se cerró se queda y las pestañas nuevas se suman al final.
/// Pasado el `TOPE`, se van primero las cerradas más viejas. Sin pestañas, o en «Sueltas», nada; tampoco mientras la
/// app sale y ya las guardó (Ruling R19).
pub(crate) fn guardar(app: &mut App, id: &ProyectoId) {
    if *id == ProyectoId::Sueltas || app.mesas_al_salir {
        return;
    }
    let vivas: Vec<&Tab> = de(app, id).collect();
    if vivas.is_empty() {
        return;
    }
    let vieja = app.proyectos.mesa(id).cloned().unwrap_or_default();
    let pareja = parejas(&vieja, app, id);
    let series = app
        .mesa_de
        .get(id)
        .filter(|s| s.len() == vieja.tabs.len())
        .cloned()
        .unwrap_or_else(|| vec![None; vieja.tabs.len()]);
    let mut usada = vec![false; vivas.len()];
    // Cada renglón con su pestaña de esta corrida, si tuvo, y si sigue viva.
    let mut renglones: Vec<(TabMesa, Option<u64>, bool)> = Vec::new();
    for ((tm, p), serie) in vieja.tabs.into_iter().zip(pareja).zip(series) {
        renglones.push(match p {
            Some(t) => {
                usada[t] = true;
                (
                    tab_mesa(app, vivas[t], Some(&tm)),
                    Some(vivas[t].serie),
                    true,
                )
            }
            None => (tm, serie, false),
        });
    }
    for (t, tab) in vivas.iter().enumerate() {
        if !usada[t] {
            renglones.push((tab_mesa(app, tab, None), Some(tab.serie), true));
        }
    }
    while renglones.len() > TOPE {
        match renglones.iter().position(|(_, _, viva)| !viva) {
            Some(cerrada) => _ = renglones.remove(cerrada),
            None => renglones.truncate(TOPE),
        }
    }
    poner(
        app,
        id,
        renglones
            .into_iter()
            .map(|(tm, serie, _)| (tm, serie))
            .collect(),
    );
}

/// «Guardar como está»: la Mesa de `id` pasa a ser sus pestañas de ahora (`foto`), y es lo único que quita una que se
/// cerró. Sin pestañas, o en «Sueltas», nada.
pub(crate) fn guardar_como_esta(app: &mut App, id: &ProyectoId) {
    if *id == ProyectoId::Sueltas {
        return;
    }
    let Some(mesa) = foto(app, id) else {
        return;
    };
    let series = de(app, id).take(TOPE).map(|t| Some(t.serie));
    let renglones = mesa.tabs.into_iter().zip(series).collect();
    poner(app, id, renglones);
}

fn poner(app: &mut App, id: &ProyectoId, renglones: Vec<(TabMesa, Option<u64>)>) {
    let (tabs, series): (Vec<TabMesa>, Vec<Option<u64>>) = renglones.into_iter().unzip();
    app.proyectos.poner_mesa(id, Mesa { tabs });
    app.mesa_de.insert(id.clone(), series);
    app.proyectos_changed = true;
}

/// Al salir, por cualquier camino: la Mesa de cada proyecto con pestañas se guarda (`guardar`), una sola vez (Ruling
/// R19). «Cerrarlas todas» la guarda antes de colgar las terminales; mientras se van cerrando, y en el `quit` del final,
/// ya no se vuelve a guardar.
pub(crate) fn guardar_al_salir(app: &mut App) {
    if app.mesas_al_salir {
        return;
    }
    let mut ids: Vec<ProyectoId> = Vec::new();
    for tab in &app.tabs {
        if !ids.contains(&tab.proyecto) {
            ids.push(tab.proyecto.clone());
        }
    }
    for id in &ids {
        guardar(app, id);
    }
    app.mesas_al_salir = true;
}

/// Abre las pestañas `cuales` de la Mesa de `id` (P8): en un hilo se revisa que sigan sus carpetas (`comprobada`) y
/// luego se abren (`App::mesa_comprobada`). Mientras la app se conecta, o si no hay qué abrir, nada.
pub fn abrir(app: &mut App, id: &ProyectoId, cuales: &[usize]) -> Task<Message> {
    if !app.terminals_known() {
        return Task::none();
    }
    let Some(p) = pedido(app, id, cuales) else {
        return Task::none();
    };
    let id = p.id.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || comprobada(p))
                .await
                .unwrap_or_else(|_| Message::MesaComprobada(id, Ok(Vec::new())))
        },
        |m| m,
    )
}

/// Lo que `abrir` manda a revisar: la raíz de `id` y sus pestañas `cuales`. `None` en «Sueltas» o si no hay ninguna.
pub(crate) fn pedido(app: &App, id: &ProyectoId, cuales: &[usize]) -> Option<Pedido> {
    let ProyectoId::Repo(root) = id else {
        return None;
    };
    let mesa = app.proyectos.mesa(id)?;
    let tabs: Vec<(usize, TabMesa)> = cuales
        .iter()
        .filter_map(|&i| mesa.tabs.get(i).map(|t| (i, t.clone())))
        .collect();
    (!tabs.is_empty()).then(|| Pedido {
        id: id.clone(),
        root: root.clone(),
        tabs,
    })
}

/// Lo que hace el hilo de `abrir`: cada panel nace en su carpeta o, si ya no está (un worktree borrado), en la raíz. Sin
/// la raíz, no se abre nada. Lee el disco: nunca en el hilo de la interfaz.
pub(crate) fn comprobada(p: Pedido) -> Message {
    if !p.root.is_dir() {
        return Message::MesaComprobada(p.id, Err(p.root));
    }
    let abribles = p
        .tabs
        .into_iter()
        .map(|(i, tab)| {
            let cwds = tab
                .root
                .hojas()
                .iter()
                .map(|panel| match &panel.cwd {
                    Some(cwd) if cwd.is_dir() => cwd.clone(),
                    _ => p.root.clone(),
                })
                .collect();
            Abrible { i, tab, cwds }
        })
        .collect();
    Message::MesaComprobada(p.id, Ok(abribles))
}

impl App {
    /// «Abrir la mesa»: las pestañas de la Mesa de `id` que ya no viven (`faltan`).
    pub(crate) fn abrir_mesa(&mut self, id: &ProyectoId) -> Task<Message> {
        let cuales = match self.proyectos.mesa(id) {
            Some(mesa) => faltan(mesa, self, id),
            None => return Task::none(),
        };
        abrir(self, id, &cuales)
    }

    /// Volvió la revisión de `abrir`: cada pestaña se abre con sus divisiones y su `comando` escrito sin Enter, y queda
    /// anotado de qué renglón vino (R18). Solo las que todavía faltan (`faltan`) y siguen siendo el mismo renglón: otra
    /// revisión que salió antes (dos clics rápidos, o el cajón) pudo abrirlas ya. Una cuyo primer panel cayó a la raíz
    /// ya no es de su worktree: se abre sin rama. La primera que se abre queda activa y el panel del proyecto se cierra.
    /// Sin la raíz, el aviso en el pie y nada más.
    pub(crate) fn mesa_comprobada(
        &mut self,
        id: &ProyectoId,
        abribles: Result<Vec<Abrible>, PathBuf>,
    ) -> Task<Message> {
        let abribles = match abribles {
            Ok(abribles) => abribles,
            Err(root) => {
                self.inform(format!("Ya no está: {}", root.display()), CONFIRM_WINDOW);
                return Task::none();
            }
        };
        let Some(mesa) = self.proyectos.mesa(id) else {
            return Task::none();
        };
        let siguen = faltan(mesa, self, id);
        let abribles: Vec<Abrible> = abribles
            .into_iter()
            .filter(|a| siguen.contains(&a.i) && mesa.tabs.get(a.i) == Some(&a.tab))
            .collect();
        let mut primera = None;
        for a in abribles {
            let mut cwds = a.cwds.iter().cloned();
            let arbol = a.tab.root.mapa(&mut |_| cwds.next());
            let en_su_carpeta =
                a.tab.root.hojas().first().and_then(|p| p.cwd.as_ref()) == a.cwds.first();
            let rama = a.tab.rama.clone().filter(|_| en_su_carpeta);
            let t = match self.abrir_arbol(&arbol, id.clone(), rama, a.tab.name.clone(), None) {
                Ok(Some(t)) => t,
                Ok(None) => continue,
                Err(err) => return self.no_se_abrio(&err),
            };
            for (pane, panel) in self.tabs[t]
                .root
                .leaves()
                .into_iter()
                .zip(a.tab.root.hojas())
            {
                if let Some(comando) = &panel.comando {
                    self.escribir_sin_enter(pane, comando);
                }
            }
            let serie = self.tabs[t].serie;
            primera.get_or_insert(serie);
            self.anotar(id, &a, serie);
        }
        if let Some(t) = primera.and_then(|s| self.tabs.iter().position(|t| t.serie == s)) {
            self.activar(t);
            self.cerrar_panel_proyecto();
        }
        Task::none()
    }

    /// El renglón `a.i` de la Mesa de `id` vino de la pestaña `serie`, si sigue siendo el mismo renglón.
    fn anotar(&mut self, id: &ProyectoId, a: &Abrible, serie: u64) {
        let Some(n) = self
            .proyectos
            .mesa(id)
            .filter(|m| m.tabs.get(a.i) == Some(&a.tab))
            .map(|m| m.tabs.len())
        else {
            return;
        };
        let series = self.mesa_de.entry(id.clone()).or_default();
        if series.len() != n {
            *series = vec![None; n];
        }
        series[a.i] = Some(serie);
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use tsuba_sesion::FromSession;
    use tsuba_term::Cmd;

    use super::*;
    use crate::backend::tests::{Recorder, connected, eventually};
    use crate::bindings::Action;
    use crate::cajon::{Fila, filas, renglones};
    use crate::grid::PaneId;
    use crate::layout::Dir;
    use crate::panel_proyecto::tests::repo_id;
    use crate::proyecto::Ubicacion;
    use crate::proyecto::tests::TempDir;
    use crate::proyectos::{Guardador, Proyectos};
    use crate::tab_life::tests::{ready, with_projects};
    use crate::tab_life::{SILENCIO, SIN_SALIDA};

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|a| (*a).to_owned()).collect()
    }

    fn hoja(cwd: Option<&Path>, comando: Option<&str>) -> NodoGuardado<PanelMesa> {
        NodoGuardado::Leaf(PanelMesa {
            cwd: cwd.map(Path::to_path_buf),
            programa: comando.map(|c| c.split(' ').next().unwrap_or(c).to_owned()),
            comando: comando.map(str::to_owned),
        })
    }

    fn tab(titulo: &str, rama: Option<&str>, root: NodoGuardado<PanelMesa>) -> TabMesa {
        TabMesa {
            titulo: titulo.into(),
            name: None,
            rama: rama.map(str::to_owned),
            root,
        }
    }

    fn titulos(app: &App, id: &ProyectoId) -> Vec<String> {
        app.proyectos
            .mesa(id)
            .map(|m| m.tabs.iter().map(|t| t.titulo.clone()).collect())
            .unwrap_or_default()
    }

    /// Una pestaña de `id` en `dir`, como la abriría el cajón ya ubicada.
    fn abre_en(app: &mut App, dir: &Path, id: &ProyectoId) {
        let _ = app.update(Message::Ubicada {
            dir: dir.to_path_buf(),
            ubicacion: Ubicacion {
                proyecto: id.clone(),
                worktree: None,
            },
            origin: None,
            texto: None,
        });
    }

    /// «Abrir la mesa» de `cuales`, con la revisión del hilo hecha aquí mismo.
    fn abre_la_mesa(app: &mut App, id: &ProyectoId, cuales: &[usize]) {
        assert_eq!(
            abrir(app, id, cuales).units(),
            1,
            "la revisión va en un hilo"
        );
        let p = pedido(app, id, cuales).expect("hay qué abrir");
        let _ = app.update(comprobada(p));
    }

    /// Lo que se le escribió al panel `pane`, tras dejar pasar el tope de la espera de su shell (`SIN_SALIDA`).
    fn soltado(app: &mut App, pane: PaneId) -> Vec<Vec<u8>> {
        app.escribir_pendientes(app.now + SIN_SALIDA);
        escrito(app, pane)
    }

    /// Lo que se le escribió al panel `pane`.
    fn escrito(app: &App, pane: PaneId) -> Vec<Vec<u8>> {
        app.sent
            .borrow()
            .iter()
            .filter(|(id, _)| *id == pane)
            .filter_map(|(_, c)| match c {
                Cmd::Input(bytes) => Some(bytes.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_photo_keeps_splits_folders_and_commands() {
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let a = repo_id("r");
        abre_en(&mut app, Path::new("/r/a"), &a);
        app.split(Dir::Right);
        let leaves = app.tabs[app.active].root.leaves();
        let [izq, der] = leaves[..] else {
            panic!("{leaves:?}")
        };
        t.tell(&FromSession::Where {
            pane: izq,
            program: None,
            cwd: Some("/r/a".into()),
            command: None,
        });
        t.tell(&FromSession::Where {
            pane: der,
            program: Some("cargo".into()),
            cwd: Some("/r/b".into()),
            command: Some(s(&["cargo", "watch", "-x", "test"])),
        });
        assert!(eventually(|| {
            app.panes[&der].pane.command().is_some() && app.panes[&izq].pane.process_cwd().is_some()
        }));
        let mesa = foto(&app, &a).expect("A tiene pestañas");
        assert_eq!(mesa.tabs.len(), 1);
        let tm = &mesa.tabs[0];
        assert_eq!(tm.titulo, app.label_of(&app.tabs[app.active]));
        let NodoGuardado::Split {
            dir,
            ratio,
            a: l,
            b: r,
        } = &tm.root
        else {
            panic!("{:?}", tm.root)
        };
        assert_eq!((*dir, *ratio), (Dir::Right, 0.5));
        assert_eq!(
            **l,
            hoja(Some(Path::new("/r/a")), None),
            "la shell, sin comando"
        );
        assert_eq!(
            **r,
            NodoGuardado::Leaf(PanelMesa {
                cwd: Some("/r/b".into()),
                programa: Some("cargo".into()),
                comando: Some("cargo watch -x test".into()),
            })
        );
        // Sin pestañas, ninguna foto; «Sueltas» tampoco cuenta como A.
        assert_eq!(foto(&app, &repo_id("otro")), None);
    }

    #[test]
    fn claude_resumes_its_conversation() {
        let args = s(&["claude", "--model", "opus"]);
        assert_eq!(
            comando_de(Some("claude"), Some(&args), Some("claude --resume s-1")).as_deref(),
            Some("claude --resume s-1")
        );
        assert_eq!(
            comando_de(Some("claude"), Some(&args), None).as_deref(),
            Some("claude")
        );
        // Un relanzar que no se puede escribir (R6) cae al nombre.
        assert_eq!(
            comando_de(Some("claude"), Some(&args), Some("claude\n--resume s-1")).as_deref(),
            Some("claude")
        );
        // Codex, por la misma regla y sin relanzar.
        let codex = s(&["codex", "--full-auto"]);
        assert_eq!(
            comando_de(Some("codex"), Some(&codex), Some("codex resume x")).as_deref(),
            Some("codex")
        );
        // Con la shell en primer plano, nada, aunque quede un relanzar viejo (R9).
        assert_eq!(comando_de(None, None, Some("claude --resume s-1")), None);
        // Un relanzar es de Claude: con otro programa no cuenta.
        assert_eq!(
            comando_de(
                Some("nvim"),
                Some(&s(&["nvim", "x"])),
                Some("claude --resume s-1")
            )
            .as_deref(),
            Some("nvim x")
        );
    }

    #[test]
    fn claude_named_by_its_version_resumes_too() {
        // El instalador nativo corre `versions/2.1.345` por el enlace `claude`: el programa en primer plano se llama
        // como su versión (Ruling R32).
        let args = s(&["claude"]);
        assert_eq!(
            comando_de(Some("2.1.345"), Some(&args), Some("claude --resume s-1")).as_deref(),
            Some("claude --resume s-1")
        );
        assert_eq!(
            comando_de(Some("2.1.345"), Some(&args), None).as_deref(),
            Some("claude"),
            "sin relanzar, `claude` y nunca la versión"
        );
        // Por el nombre de `args[0]` aunque el programa se llame de otro modo.
        assert_eq!(
            comando_de(
                Some("otro"),
                Some(&s(&["/Users/x/.local/bin/claude", "--model", "opus"])),
                Some("claude --resume s-1")
            )
            .as_deref(),
            Some("claude --resume s-1")
        );
        // Un programa que no es Claude no toma el relanzar.
        assert_eq!(
            comando_de(
                Some("nvim"),
                Some(&s(&["nvim", "x"])),
                Some("claude --resume s-1")
            )
            .as_deref(),
            Some("nvim x")
        );
    }

    #[test]
    fn a_resume_by_version_survives_a_restart_without_relaunch() {
        // Ruling R26 con R32: el Claude del instalador nativo se llama «2.1.345» y su renglón conserva el `--resume`.
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let (a, b) = (repo_id("a"), repo_id("b"));
        abre_en(&mut app, Path::new("/r/a"), &a);
        let pane = app.tabs[app.active].focus;
        t.tell(&FromSession::Where {
            pane,
            program: Some("2.1.345".into()),
            cwd: Some("/r/a".into()),
            command: Some(s(&["claude"])),
        });
        assert!(eventually(|| app.panes[&pane].pane.busy().is_some()));
        app.relanzar.insert(pane, "claude --resume s-1".into());
        let comando = |app: &App| {
            app.proyectos
                .mesa(&a)
                .map(|m| m.tabs[0].root.hojas()[0].comando.clone())
        };
        abre_en(&mut app, Path::new("/r/b"), &b);
        assert_eq!(comando(&app), Some(Some("claude --resume s-1".into())));
        app.relanzar.clear();
        app.mesa_de.clear();
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        assert_eq!(comando(&app), Some(Some("claude --resume s-1".into())));
    }

    #[test]
    fn a_resume_survives_a_restart_without_relaunch() {
        // Ruling R26: tras «Salir y dejarlas» y volver, `relanzar` empieza vacío y un Claude quieto no escribe captura
        // nueva. Al dejar el proyecto, su renglón (leído del disco) no pierde el `--resume` por un `claude` a secas.
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let (a, b) = (repo_id("a"), repo_id("b"));
        abre_en(&mut app, Path::new("/r/a"), &a);
        let pane = app.tabs[app.active].focus;
        t.tell(&FromSession::Where {
            pane,
            program: Some("claude".into()),
            cwd: Some("/r/a".into()),
            command: Some(s(&["claude"])),
        });
        assert!(eventually(|| app.panes[&pane].pane.busy().is_some()));
        app.relanzar.insert(pane, "claude --resume s-1".into());
        let comando = |app: &App| {
            app.proyectos
                .mesa(&a)
                .map(|m| m.tabs[0].root.hojas()[0].comando.clone())
        };
        abre_en(&mut app, Path::new("/r/b"), &b);
        assert_eq!(comando(&app), Some(Some("claude --resume s-1".into())));
        // Como al volver: sin `relanzar` y con la Mesa como se leyó del disco, sin pestañas anotadas.
        app.relanzar.clear();
        app.mesa_de.clear();
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        assert_eq!(comando(&app), Some(Some("claude --resume s-1".into())));
        // Con otro programa en esa hoja, el renglón dice el suyo.
        t.tell(&FromSession::Where {
            pane,
            program: Some("nvim".into()),
            cwd: Some("/r/a".into()),
            command: Some(s(&["nvim", "x"])),
        });
        assert!(eventually(
            || app.panes[&pane].pane.busy().as_deref() == Some("nvim")
        ));
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        assert_eq!(comando(&app), Some(Some("nvim x".into())));
    }

    #[test]
    fn interpreters_are_unwrapped_and_args_quoted() {
        let de = |programa: &str, args: &[&str]| comando_de(Some(programa), Some(&s(args)), None);
        assert_eq!(
            de("node", &["node", "/usr/local/bin/npm", "run", "dev"]).as_deref(),
            Some("npm run dev")
        );
        assert_eq!(
            de("python3", &["/usr/bin/python3", "/opt/x/bin/http", "8000"]).as_deref(),
            Some("http 8000")
        );
        // Un guion fuera de una carpeta `bin`, o relativo, se queda como está.
        assert_eq!(
            de("node", &["node", "/home/ana/app.js", "--port", "3"]).as_deref(),
            Some("node /home/ana/app.js --port 3")
        );
        assert_eq!(
            de("node", &["node", "bin/x"]).as_deref(),
            Some("node bin/x")
        );
        assert_eq!(de("rg", &["rg", "a b"]).as_deref(), Some("rg 'a b'"));
        assert_eq!(
            de("echo", &["echo", "it's"]).as_deref(),
            Some("echo 'it'\\''s'")
        );
        assert_eq!(
            de("cargo", &["cargo", "run", "--", "a=1", "x@y:z/w.%+,-_"]).as_deref(),
            Some("cargo run -- a=1 x@y:z/w.%+,-_")
        );
        assert_eq!(
            de("git", &["git", "commit", "-m", ""]).as_deref(),
            Some("git commit -m ''")
        );
        assert_eq!(
            de("ls", &["ls", "$HOME", "*"]).as_deref(),
            Some("ls '$HOME' '*'")
        );
        // Sin argumentos, o de más de 1 000 caracteres: el nombre.
        assert_eq!(comando_de(Some("top"), None, None).as_deref(), Some("top"));
        assert_eq!(
            comando_de(Some("top"), Some(&[]), None).as_deref(),
            Some("top")
        );
        let largo = "x".repeat(1000);
        assert_eq!(de("echo", &["echo", &largo]).as_deref(), Some("echo"));
        assert_eq!(
            de("e", &["e", &"x".repeat(998)]).map(|c| c.chars().count()),
            Some(1000)
        );
    }

    #[test]
    fn a_command_with_control_chars_is_never_typed() {
        let de = |programa: &str, args: &[&str]| comando_de(Some(programa), Some(&s(args)), None);
        assert_eq!(
            de("sh", &["sh", "-c", "ls\nrm -rf x"]).as_deref(),
            Some("sh")
        );
        assert_eq!(de("vi", &["vi", "a\x1b[2Jb"]).as_deref(), Some("vi"));
        assert_eq!(de("vi", &["vi", "a\u{9b}2J"]).as_deref(), Some("vi"));
        assert_eq!(de("a\x1bb", &["a\x1bb", "x\ny"]), None);
        for programa in ["sh", "vi", "a\x1bb"] {
            for c in [de(programa, &["x", "\r"]), de(programa, &["x\x7f"])] {
                assert!(
                    c.as_deref()
                        .is_none_or(|c| !c.chars().any(char::is_control)),
                    "{c:?}"
                );
            }
        }
        // Una Mesa escrita a mano con un comando que no se puede escribir: la pestaña se abre sin escribir nada.
        let tmp = TempDir::new();
        let root = tmp.dir("repo");
        let a = ProyectoId::Repo(root.clone());
        let mut app = with_projects(&[("b1", &repo_id("b"))], 0);
        ready(&mut app);
        let mesa = Mesa {
            tabs: vec![tab("X", None, hoja(Some(&root), Some("ls\nrm -rf ~")))],
        };
        app.proyectos.poner_mesa(&a, mesa);
        let tabs = app.tabs.len();
        abre_la_mesa(&mut app, &a, &[0]);
        assert_eq!(app.tabs.len(), tabs + 1);
        let pane = app.tabs[app.active].focus;
        assert!(soltado(&mut app, pane).is_empty());
    }

    #[test]
    fn leaving_a_project_saves_its_table() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("a2", &a), ("b1", &b)], 0);
        assert_eq!(app.proyectos.mesa(&a), None);
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        assert_eq!(titulos(&app, &a), ["a1", "a2"]);
        assert!(app.proyectos.todos.iter().any(|p| p.id == a));
        // B no se dejó: sin Mesa todavía.
        assert_eq!(app.proyectos.mesa(&b), None);
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        assert_eq!(titulos(&app, &b), ["b1"]);
        // «Sueltas» nunca se guarda.
        let mut app = with_projects(&[("s", &ProyectoId::Sueltas), ("a1", &a)], 0);
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        assert!(
            app.proyectos
                .todos
                .iter()
                .all(|p| p.id != ProyectoId::Sueltas)
        );
        let _ = app.update(Message::GuardarMesa(ProyectoId::Sueltas));
        assert!(
            app.proyectos
                .todos
                .iter()
                .all(|p| p.id != ProyectoId::Sueltas)
        );
    }

    #[test]
    fn closing_a_tab_keeps_it_in_the_table() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("a2", &a), ("a3", &a), ("b1", &b)], 0);
        let _ = app.update(Message::GuardarMesa(a.clone()));
        assert_eq!(titulos(&app, &a), ["a1", "a2", "a3"]);
        app.close(101);
        // Cerrarla no toca la Mesa, y dejar el proyecto tampoco la quita.
        assert_eq!(titulos(&app, &a), ["a1", "a2", "a3"]);
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        assert_eq!(titulos(&app, &a), ["a1", "a2", "a3"]);
        let mesa = app.proyectos.mesa(&a).unwrap().clone();
        assert_eq!(faltan(&mesa, &app, &a), [1]);
        // Una pestaña nueva de A se suma al final.
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        let mut nueva = crate::tabs::Tab::new(200, a.clone());
        nueva.name = Some("a4".into());
        app.tabs.push(nueva);
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        assert_eq!(titulos(&app, &a), ["a1", "a2", "a3", "a4"]);
    }

    #[test]
    fn the_table_keeps_twelve_dropping_closed_ones_first() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let nombres: Vec<String> = (1..=13).map(|n| format!("a{n}")).collect();
        let mut tabs: Vec<(&str, &ProyectoId)> = nombres.iter().map(|n| (n.as_str(), &a)).collect();
        tabs.push(("b1", &b));
        let mut app = with_projects(&tabs, 0);
        // `foto` y «Guardar como está», hasta 12.
        assert_eq!(foto(&app, &a).map(|m| m.tabs.len()), Some(TOPE));
        let _ = app.update(Message::GuardarMesa(a.clone()));
        assert_eq!(titulos(&app, &a).len(), TOPE);
        // La segunda se cierra: al dejar A, se va ella (la cerrada más vieja) y entra la 13.
        app.close(101);
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        let quedan = titulos(&app, &a);
        assert_eq!(quedan.len(), TOPE);
        assert!(!quedan.contains(&"a2".to_owned()), "{quedan:?}");
        assert_eq!(quedan.last().map(String::as_str), Some("a13"));
    }

    #[test]
    fn keeping_it_as_it_is_drops_a_closed_tab() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("a2", &a), ("a3", &a), ("b1", &b)], 0);
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        app.close(101);
        let _ = app.update(Message::GuardarMesa(a.clone()));
        assert_eq!(titulos(&app, &a), ["a1", "a3"]);
        let mesa = app.proyectos.mesa(&a).unwrap().clone();
        assert!(faltan(&mesa, &app, &a).is_empty());
        // Sin pestañas, «Guardar como está» no la borra.
        app.close(100);
        app.close(102);
        let _ = app.update(Message::GuardarMesa(a.clone()));
        assert_eq!(titulos(&app, &a), ["a1", "a3"]);
    }

    #[test]
    fn a_tab_that_moved_is_refreshed_in_place() {
        let tmp = TempDir::new();
        let (ra, rb) = (tmp.dir("a"), tmp.dir("b"));
        let sub = tmp.dir("a/crates");
        let (a, b) = (ProyectoId::Repo(ra.clone()), ProyectoId::Repo(rb.clone()));
        let mut app = crate::app::tests::app();
        ready(&mut app);
        abre_en(&mut app, &ra, &a);
        abre_en(&mut app, &ra, &a);
        abre_en(&mut app, &rb, &b);
        let carpetas = |app: &App| {
            app.proyectos.mesa(&a).map(|m| {
                m.tabs
                    .iter()
                    .map(|t| t.root.hojas()[0].cwd.clone())
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(
            carpetas(&app),
            Some(vec![Some(ra.clone()), Some(ra.clone())])
        );
        // La primera hace `cd`: su renglón se pone al día en su lugar, sin un gemelo de la carpeta vieja.
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        let primera = app.tabs.iter().find(|t| t.proyecto == a).unwrap().focus;
        app.panes.get_mut(&primera).unwrap().pwd = Some(sub.clone());
        let _ = app.update(Message::ElegirProyecto(b.clone()));
        assert_eq!(carpetas(&app), Some(vec![Some(sub), Some(ra)]));
        let mesa = app.proyectos.mesa(&a).unwrap().clone();
        assert!(faltan(&mesa, &app, &a).is_empty());
    }

    /// Una app con una pestaña de A y una de B, que guarda su lista en `dir`.
    fn guardando(dir: &Path) -> (App, ProyectoId, ProyectoId) {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b)], 0);
        app.proyectos_dir = Some(dir.to_path_buf());
        app.proyectos_leidos(Proyectos::default());
        (app, a, b)
    }

    #[test]
    fn quitting_saves_every_open_table() {
        for (n, salir) in [
            Message::SalirDejando,
            Message::SalirCerrando,
            Message::CloseRequested,
        ]
        .into_iter()
        .enumerate()
        {
            let tmp = TempDir::new();
            let dir = tmp.dir("estado");
            let (mut app, a, b) = guardando(&dir);
            let _ = app.update(salir);
            assert_eq!(titulos(&app, &a), ["a1"], "{n}");
            assert_eq!(titulos(&app, &b), ["b1"], "{n}");
            assert!(app.mesas_al_salir);
            // Lo escribió el hilo de la lista, dentro de la espera de salir.
            assert!(
                eventually(|| {
                    let leida = crate::proyectos::leer(&dir);
                    leida.mesa(&a).is_some() && leida.mesa(&b).is_some()
                }),
                "{n}"
            );
        }
    }

    #[test]
    fn after_closing_them_all_nothing_saves_again() {
        let tmp = TempDir::new();
        let (mut app, a, _) = guardando(&tmp.dir("estado"));
        // Con sesión, «Cerrarlas todas» guarda antes de colgarlas; las que se van cerrando no la tocan, y cuando vence
        // el plazo `quit` no la vuelve a guardar.
        let t = Recorder::new();
        let mut remota = connected(Ok(t.session()));
        abre_en(&mut remota, Path::new("/r/a"), &a);
        let _ = remota.update(Message::SalirCerrando);
        let antes = titulos(&remota, &a);
        assert_eq!(antes.len(), 1);
        assert_ne!(antes, ["otra"]);
        assert!(eventually(|| t
            .got()
            .contains(&tsuba_sesion::ToSession::KillAll)));
        let primera = remota.tabs[0].focus;
        remota
            .tabs
            .iter_mut()
            .for_each(|t| t.name = Some("otra".into()));
        let _ = remota.update(Message::ElegirProyecto(ProyectoId::Sueltas));
        remota.close(primera);
        let _ = remota.update(Message::SalirVence);
        assert_eq!(titulos(&remota, &a), antes);
        // Sin sesión, igual: `close_all` sale ya, y otro `quit` no cambia nada.
        let _ = app.update(Message::SalirCerrando);
        app.tabs[0].name = Some("otra".into());
        let _ = app.update(Message::SalirVence);
        assert_eq!(titulos(&app, &a), ["a1"]);
    }

    #[test]
    fn only_what_is_gone_reopens() {
        let tmp = TempDir::new();
        let root = tmp.dir("repo");
        let sub = tmp.dir("repo/crates");
        let a = ProyectoId::Repo(root.clone());
        let mut app = with_projects(&[("a1", &a), ("a2", &a)], 0);
        ready(&mut app);
        // Dos iguales a las que viven (sin carpeta ni rama, como las de prueba) y una tercera en `v1/x`.
        let mesa = Mesa {
            tabs: vec![
                tab("A1", None, hoja(None, None)),
                tab("A2", None, hoja(None, None)),
                tab(
                    "CARGO",
                    Some("v1/x"),
                    hoja(Some(&sub), Some("cargo watch -x test")),
                ),
            ],
        };
        app.proyectos.poner_mesa(&a, mesa.clone());
        assert_eq!(faltan(&mesa, &app, &a), [2]);
        let tabs = app.tabs.len();
        let _ = app.update(Message::AbrirMesa(a.clone()));
        let cuales = faltan(&mesa, &app, &a);
        abre_la_mesa(&mut app, &a, &cuales);
        assert_eq!(app.tabs.len(), tabs + 1);
        let nueva = &app.tabs[app.active];
        assert_eq!(app.active, tabs);
        assert_eq!((&nueva.proyecto, nueva.rama.as_deref()), (&a, Some("v1/x")));
        assert_eq!(app.cwd_of(nueva.focus).as_deref(), Some(sub.as_path()));
        // El comando espera a la shell (Ruling R25): nada antes de su primera salida, ni antes de 150 ms de silencio.
        let pane = nueva.focus;
        assert!(escrito(&app, pane).is_empty());
        let sale = Instant::now();
        app.por_escribir.get_mut(&pane).unwrap().cuadro(true, sale);
        app.escribir_pendientes(sale + Duration::from_millis(100));
        assert!(escrito(&app, pane).is_empty());
        app.escribir_pendientes(sale + SILENCIO);
        let bytes = escrito(&app, pane);
        assert_eq!(bytes, [b"cargo watch -x test".to_vec()]);
        assert!(!bytes.concat().iter().any(|b| *b == b'\r' || *b == b'\n'));
        assert!(app.por_escribir.is_empty());
        // Ya abierta, nada falta y «Abrir la mesa» no abre nada.
        assert!(faltan(&mesa, &app, &a).is_empty());
        assert_eq!(app.update(Message::AbrirMesa(a.clone())).units(), 0);
        // Dos clics rápidos (o el cajón y un clic): la revisión de los dos ya salió, y la que vuelve después no la abre
        // otra vez.
        let mut app = with_projects(&[("a1", &a), ("a2", &a)], 0);
        ready(&mut app);
        app.proyectos.poner_mesa(&a, mesa.clone());
        let tabs = app.tabs.len();
        let (uno, dos) = (
            pedido(&app, &a, &[2]).unwrap(),
            pedido(&app, &a, &[2]).unwrap(),
        );
        let _ = app.update(comprobada(uno));
        let _ = app.update(comprobada(dos));
        assert_eq!(app.tabs.len(), tabs + 1);
        // Cerrado antes de que su shell muestre algo, lo que esperaba se pierde.
        let pane = app.tabs[app.active].focus;
        assert!(app.por_escribir.contains_key(&pane));
        app.close(pane);
        assert!(app.por_escribir.is_empty());
        app.escribir_pendientes(app.now + SIN_SALIDA);
        assert!(escrito(&app, pane).is_empty());
        // Dos iguales a una sola viva: se emparejan una a una.
        let dos = Mesa {
            tabs: vec![tab("A1", None, hoja(None, None)); 2],
        };
        let app = with_projects(&[("a1", &a)], 0);
        assert_eq!(faltan(&dos, &app, &a), [1]);
    }

    #[test]
    fn entering_from_the_drawer_opens_the_table() {
        let tmp = TempDir::new();
        let root = tmp.dir("repo");
        let otra = tmp.dir("repo/x");
        let a = ProyectoId::Repo(root.clone());
        let mut app = with_projects(&[("b1", &repo_id("b"))], 0);
        ready(&mut app);
        app.proyectos.tocar(&a, None, 10);
        let dividida = NodoGuardado::Split {
            dir: Dir::Down,
            ratio: 0.3,
            a: Box::new(hoja(Some(&root), None)),
            b: Box::new(hoja(Some(&otra), Some("nvim src"))),
        };
        let mut primera = tab("EDITOR", None, dividida);
        primera.name = Some("editor".into());
        let mesa = Mesa {
            tabs: vec![primera, tab("API", Some("v1/api"), hoja(Some(&root), None))],
        };
        app.proyectos.poner_mesa(&a, mesa);
        let tabs = app.tabs.len();
        let _ = app.action(Action::Cajon);
        let fs = filas(&app, "");
        let r = renglones(&fs)
            .into_iter()
            .position(|(f, _)| matches!(&fs[f], Fila::Todo { id, .. } if *id == a))
            .expect("A en «Todos»");
        assert_eq!(app.cajon_elegir(r).units(), 1, "la revisión va en un hilo");
        let _ = app.update(comprobada(pedido(&app, &a, &[0, 1]).unwrap()));
        assert_eq!(app.tabs.len(), tabs + 2);
        // La primera queda activa, con su nombre, su división y sus proporciones.
        assert_eq!(app.active, tabs);
        assert_eq!(app.proyecto_activo, a);
        let t = &app.tabs[app.active];
        assert_eq!(t.name.as_deref(), Some("editor"));
        let crate::layout::Node::Split { dir, ratio, .. } = &t.root else {
            panic!("dividida")
        };
        assert_eq!((*dir, *ratio), (Dir::Down, 0.3));
        let [arriba, abajo] = t.root.leaves()[..] else {
            panic!()
        };
        assert_eq!(app.cwd_of(arriba).as_deref(), Some(root.as_path()));
        assert_eq!(app.cwd_of(abajo).as_deref(), Some(otra.as_path()));
        assert!(
            soltado(&mut app, arriba).is_empty(),
            "la shell, sin comando"
        );
        assert_eq!(escrito(&app, abajo), [b"nvim src".to_vec()]);
        assert_eq!(app.tabs[tabs + 1].rama.as_deref(), Some("v1/api"));
        // Un proyecto de «Todos» sin Mesa se abre como antes: una pestaña en su raíz, ubicada en un hilo.
        let c = ProyectoId::Repo(tmp.dir("otro"));
        app.proyectos.tocar(&c, None, 5);
        let _ = app.action(Action::Cajon);
        let fs = filas(&app, "");
        let r = renglones(&fs)
            .into_iter()
            .position(|(f, _)| matches!(&fs[f], Fila::Todo { id, .. } if *id == c))
            .expect("C en «Todos»");
        assert_eq!(app.cajon_elegir(r).units(), 1);
        assert_eq!(app.tabs.len(), tabs + 2);
    }

    #[test]
    fn a_missing_folder_falls_back_to_the_root() {
        let tmp = TempDir::new();
        let root = tmp.dir("repo");
        let borrada = tmp.dir("repo-wt");
        std::fs::remove_dir(&borrada).unwrap();
        let a = ProyectoId::Repo(root.clone());
        let mut app = with_projects(&[("b1", &repo_id("b"))], 0);
        ready(&mut app);
        let mesa = Mesa {
            tabs: vec![tab(
                "WT",
                Some("feat"),
                hoja(Some(&borrada), Some("cargo test")),
            )],
        };
        app.proyectos.poner_mesa(&a, mesa);
        let p = pedido(&app, &a, &[0]).unwrap();
        let Message::MesaComprobada(_, Ok(abribles)) = comprobada(p) else {
            panic!("la raíz está")
        };
        assert_eq!(abribles[0].cwds, std::slice::from_ref(&root));
        let tabs = app.tabs.len();
        abre_la_mesa(&mut app, &a, &[0]);
        assert_eq!(app.tabs.len(), tabs + 1);
        let pane = app.tabs[app.active].focus;
        assert_eq!(app.cwd_of(pane).as_deref(), Some(root.as_path()));
        assert_eq!(soltado(&mut app, pane), [b"cargo test".to_vec()]);
        // En la raíz ya no es del worktree que se borró: sin su rama.
        assert_eq!(app.tabs[app.active].rama, None);
        // Sin la raíz: el aviso en el pie, y ninguna pestaña.
        std::fs::remove_dir_all(&root).unwrap();
        abre_la_mesa(&mut app, &a, &[0]);
        assert_eq!(app.tabs.len(), tabs + 1);
        assert_eq!(
            app.info.as_ref().map(|i| i.text.as_str()),
            Some(format!("Ya no está: {}", root.display()).as_str())
        );
    }

    #[test]
    fn an_old_list_has_no_table() {
        let tmp = TempDir::new();
        let dir = tmp.dir("estado");
        // Como lo escribía el plan 6a: sin «mesa».
        std::fs::write(
            dir.join(crate::proyectos::FILE),
            r#"{"version":1,"todos":[{"id":{"Repo":"/x/a"},"nombre":"A","origin":"ana/a","lema":null,"cara":null,"usado":100}]}"#,
        )
        .unwrap();
        let leida = crate::proyectos::leer(&dir);
        assert_eq!(leida.todos.len(), 1);
        assert_eq!(leida.nombre(&repo_id("a")), "A");
        assert_eq!(leida.todos[0].mesa, None);
        // Con Mesa, va y vuelve.
        let mut lista = leida.clone();
        let mesa = Mesa {
            tabs: vec![tab(
                "CARGO",
                Some("v1/x"),
                NodoGuardado::Split {
                    dir: Dir::Right,
                    ratio: 0.4,
                    a: Box::new(hoja(Some(Path::new("/x/a")), None)),
                    b: Box::new(hoja(Some(Path::new("/x/a/b")), Some("cargo watch -x test"))),
                },
            )],
        };
        lista.poner_mesa(&repo_id("a"), mesa.clone());
        let hecho = Guardador::start(&dir).terminar(lista.clone());
        hecho.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(
            crate::proyectos::leer(&dir).mesa(&repo_id("a")),
            Some(&mesa)
        );
    }
}
