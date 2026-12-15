//! El panel del proyecto: lo que se sabe de cada proyecto que se asoma o se fija, y cómo cambia. Lo que se dibuja (el
//! resumen que se asoma junto a la cara de un proyecto en el riel y el panel fijo, una capa `Layer::Proyecto`) está en
//! `panel_vista.rs`.
//!
//! Un clic en la cara del proyecto activo fija el panel; en la de otro proyecto, cambia a él (P1) y, si había un panel
//! fijo, el panel pasa a ese proyecto (R11). Un clic en el resumen cambia a su proyecto, si no es el activo, y fija su
//! panel. ⌘⇧G (Ctrl+Shift+G en Linux) fija el del activo. El panel fijo siempre es el del proyecto activo.
//! Solo Esc y su botón «Esc» lo cierran: las teclas van al panel con foco y los clics fuera llegan a donde caen. Con
//! el campo «Rama» abierto, Esc primero lo cierra (R12). «Sueltas» no tiene panel: su cara conserva el `tooltip`.
//!
//! Lo que dice git (los worktrees y cuántos cambios tiene cada uno) se lee en un hilo (`leer`,
//! `Message::PanelLeido`): al asomarse o al fijarlo, si no hay una lectura en vuelo de ese proyecto y la última tiene
//! más de `FRESCO`; fijo, otra vez cada `RELEER`. Con cada lectura se les dice a los plugins
//! (`ToPlugin::ProjectOpened`), que contestan con sus secciones (`App::secciones`).

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::widget::operation::{self, RelativeOffset};
use iced::{Element, Task};
use tsuba_plugin::{BlockedKind, Field, RunState, ToPlugin};

use crate::app::{App, Message};
use crate::cajon::{carpeta_de, nombre_wt, worktree_de};
use crate::comandos::{self, Comando};
use crate::frame::contains;
use crate::grid::PaneId;
use crate::header::urgent;
use crate::layers::Layer;
use crate::layout::Rect;
use crate::panel_vista::CUERPO;
use crate::proyecto::{ProyectoId, Worktree, git_en, worktrees};
use crate::rail::cara_rect;
use crate::status::{cuando, field_text};
use crate::tabs::Tab;

pub use crate::panel_vista::{arriba, panel, resumen};

/// Fijo, cada cuánto se vuelve a leer.
pub const RELEER: Duration = Duration::from_secs(30);
/// Una lectura más nueva que esto no se repite al asomarse o al fijarlo.
pub const FRESCO: Duration = Duration::from_secs(10);
/// Cuántos agentes se ven, a lo más.
const AGENTES: usize = 4;
/// El `text_input` de la rama de un worktree nuevo.
pub const RAMA: &str = "tsuba.panel.rama";

/// Lo que lee el hilo del panel: cada worktree vivo del proyecto, el checkout principal primero, con cuántos cambios
/// tiene (`None` si git falló), y los comandos que salen de los archivos de su raíz (`comandos::leer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leido {
    pub worktrees: Vec<(Worktree, Option<u32>)>,
    pub comandos: Vec<Comando>,
}

/// `git worktree list` en `root` y `git status --porcelain` en cada worktree que sigue en el disco (fuera de un repo, o
/// si git falla, sin worktrees), y los comandos de `root`. Corre procesos y lee el disco: nunca en el hilo de la
/// interfaz.
pub fn leer(root: &Path) -> Leido {
    let worktrees = worktrees(root)
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.dir.is_dir())
        .map(|w| {
            let n = cambios(&w.dir);
            (w, n)
        })
        .collect();
    Leido {
        worktrees,
        comandos: comandos::leer(root),
    }
}

/// Los archivos con cambios en `dir`, los que no sigue git incluidos.
pub(crate) fn cambios(dir: &Path) -> Option<u32> {
    let out = estado(dir).output().ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.is_empty())
            .count() as u32
    })
}

/// El `git status` de `dir`, sin candados opcionales: `git status` refresca el índice si puede, y para eso toma
/// `.git/index.lock`; con lecturas cada `RELEER`, el `git add` o `git commit` de la persona fallaría con
/// «index.lock: File exists», y el índice se reescribiría sin que ella lo pidiera.
fn estado(dir: &Path) -> std::process::Command {
    let mut git = git_en(dir);
    git.args(["--no-optional-locks", "status", "--porcelain"]);
    git
}

/// Lo que se sabe de un proyecto que se asomó o se fijó.
pub struct PanelProyecto {
    pub id: ProyectoId,
    /// `None` hasta que vuelve la primera lectura.
    pub leido: Option<Leido>,
    /// Cuándo volvió la última.
    pub leido_en: Option<Instant>,
    /// El número de la última lectura que se pidió: lo que vuelva de otra se descarta.
    pub pedido: u64,
    /// Esa lectura todavía no vuelve.
    pub en_vuelo: bool,
}

/// El estado más urgente de los agentes de las pestañas de `id` (`header::urgent`) y cuántos paneles están en él.
pub fn agentes(app: &App, id: &ProyectoId) -> Option<(RunState, usize)> {
    let estados: Vec<RunState> = app
        .tabs
        .iter()
        .filter(|t| &t.proyecto == id)
        .flat_map(|t| t.root.leaves())
        .filter_map(|pane| app.badges.get(&pane).map(|(_, s)| *s))
        .collect();
    let mas = urgent(estados.iter().copied())?;
    Some((mas, estados.iter().filter(|s| **s == mas).count()))
}

/// Un agente del proyecto que pide algo, falló o trabaja: su renglón del panel fijo.
#[derive(Clone, Debug, PartialEq)]
pub struct AgenteAqui<'a> {
    pub pane: PaneId,
    /// El de su `Field::Event`: `"claude"`, `"codex"`.
    pub agent: &'a str,
    /// La rama donde está, si se sabe.
    pub rama: Option<String>,
    pub state: RunState,
    /// Desde cuándo, en segundos desde la época; `None` si no se sabe.
    pub since: Option<u64>,
    /// Lo que dice y desde cuándo, como en la barra.
    pub dice: Cow<'a, str>,
    pub cuando: Cow<'a, str>,
    /// Pide permiso: el único que lleva fondo, como en la barra.
    pub pide: bool,
}

/// Las carpetas de un proyecto en `root` que se les dicen a los plugins: la raíz primero y luego los worktrees de
/// `leido`; sin leer, solo la raíz.
pub(crate) fn carpetas(root: &Path, leido: Option<&Leido>) -> Vec<PathBuf> {
    let worktrees = leido.map_or(&[][..], |l| l.worktrees.as_slice());
    std::iter::once(root.to_path_buf())
        .chain(
            worktrees
                .iter()
                .map(|(w, _)| w.dir.clone())
                .filter(|d| d != root),
        )
        .collect()
}

/// Lo leído de `id`, si ya volvió.
pub(crate) fn leido<'a>(app: &'a App, id: &ProyectoId) -> Option<&'a Leido> {
    app.paneles.get(id)?.leido.as_ref()
}

impl App {
    /// Los agentes de `id` que piden algo, fallaron o trabajan, en ese orden; a igualdad, el que lleva más tiempo, y
    /// uno del que no se sabe desde cuándo, antes. A lo más `AGENTES`.
    pub(crate) fn agentes_de(&self, id: &ProyectoId) -> Vec<AgenteAqui<'_>> {
        let mut agentes = self.todos_los_agentes_de(id);
        agentes.truncate(AGENTES);
        agentes
    }

    /// `agentes_de`, todos: los que cuenta el vistazo de la carpeta.
    pub(crate) fn todos_los_agentes_de(&self, id: &ProyectoId) -> Vec<AgenteAqui<'_>> {
        let mut agentes: Vec<AgenteAqui<'_>> =
            self.tabs
                .iter()
                .filter(|t| &t.proyecto == id)
                .flat_map(|t| t.root.leaves().into_iter().map(move |pane| (t, pane)))
                .filter_map(|(tab, pane)| {
                    let event =
                        self.fields.get(&pane)?.juntos.iter().find(
                            |f| matches!(f, Field::Event { agent, .. } if !agent.is_empty()),
                        )?;
                    let Field::Event {
                        state: Some(state),
                        text,
                        agent,
                        since,
                        kind,
                        ..
                    } = event
                    else {
                        return None;
                    };
                    if matches!(state, RunState::Done | RunState::Idle) {
                        return None;
                    }
                    let cuando = cuando(event, self.al_volver.get(&pane), self.hora, self.lang);
                    Some(AgenteAqui {
                        pane,
                        agent,
                        rama: self.rama_de(id, tab, pane),
                        state: *state,
                        since: since.filter(|_| !cuando.is_empty()),
                        dice: field_text(text),
                        cuando,
                        pide: *state == RunState::Blocked && *kind == BlockedKind::Permission,
                    })
                })
                .collect();
        agentes.sort_by_key(|a| {
            let urgencia = match a.state {
                RunState::Blocked => 0,
                RunState::Error => 1,
                _ => 2,
            };
            (urgencia, a.since)
        });
        agentes
    }

    /// La rama donde está el panel `pane` de `tab`: la del worktree de su carpeta, o ninguna si cae fuera de los de
    /// `id`. Sin saber su carpeta, o sin haber leído los worktrees, la de su pestaña o la del checkout principal.
    fn rama_de(&self, id: &ProyectoId, tab: &Tab, pane: PaneId) -> Option<String> {
        // Un repo tiene al menos su checkout: una lista vacía es que git falló.
        let todos: Option<Vec<Worktree>> = leido(self, id)
            .filter(|l| !l.worktrees.is_empty())
            .map(|l| l.worktrees.iter().map(|(w, _)| w.clone()).collect());
        if let (Some(dir), Some(todos)) = (carpeta_de(self, pane), &todos) {
            return worktree_de(dir, todos).map(|i| nombre_wt(&todos[i]));
        }
        tab.rama.clone().or_else(|| todos?.first().map(nombre_wt))
    }

    /// Un clic en un agente del panel fijo: va a su panel de la terminal, y el del proyecto se quita de encima. Si
    /// ya se cerró, nada.
    pub(crate) fn ir_al_panel(&mut self, pane: PaneId) {
        let vive = self.tabs.iter().any(|t| t.root.leaves().contains(&pane));
        if vive && matches!(self.layers.top(), Some(Layer::Proyecto(_))) {
            self.cerrar_panel_proyecto();
            self.go_to(pane);
        }
    }

    /// Manda a leer `id` en un hilo si no hay una lectura en vuelo y la última tiene más de `FRESCO`; con `forzar`,
    /// siempre (lo que vuelva de la anterior se descarta). «Sueltas» no se lee.
    pub(crate) fn leer_proyecto(&mut self, id: &ProyectoId, forzar: bool) -> Task<Message> {
        let ProyectoId::Repo(root) = id else {
            return Task::none();
        };
        let now = self.now;
        let panel = self
            .paneles
            .entry(id.clone())
            .or_insert_with(|| PanelProyecto {
                id: id.clone(),
                leido: None,
                leido_en: None,
                pedido: 0,
                en_vuelo: false,
            });
        let fresco = panel
            .leido_en
            .is_some_and(|t| now.saturating_duration_since(t) < FRESCO);
        if !forzar && (panel.en_vuelo || fresco) {
            return Task::none();
        }
        self.paneles_pedido += 1;
        let pedido = self.paneles_pedido;
        panel.pedido = pedido;
        panel.en_vuelo = true;
        let (root, id) = (root.clone(), id.clone());
        // Si el hilo se cae, vuelve vacío: sin worktrees.
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || leer(&root))
                    .await
                    .unwrap_or_default()
            },
            move |leido| Message::PanelLeido(pedido, id.clone(), leido),
        )
    }

    /// El mouse entró a la cara de `id`: su resumen se asoma y se lee lo que haga falta.
    pub(crate) fn asomar(&mut self, id: ProyectoId) -> Task<Message> {
        if id == ProyectoId::Sueltas {
            return Task::none();
        }
        self.asomado = Some(id.clone());
        self.leer_proyecto(&id, false)
    }

    /// El resumen se va si el mouse ya no está en la cara, en el resumen ni en el paso entre los dos. Corre con cada
    /// movimiento del mouse (`App::pointer`) y cuando la cara o el resumen avisan que salió.
    pub(crate) fn dejar_de_asomar(&mut self) {
        if let Some(id) = &self.asomado
            && !self.sobre_el_resumen(id)
        {
            self.asomado = None;
        }
    }

    /// Si el mouse está en la cara de `id`, en su resumen o en el paso entre los dos, a la altura de la cara.
    fn sobre_el_resumen(&self, id: &ProyectoId) -> bool {
        let Some(cara) = cara_rect(self, id) else {
            return false;
        };
        let peek = self.resumen_rect(id);
        let puente = Rect {
            x: cara.x,
            y: cara.y,
            w: peek.x - cara.x,
            h: cara.h,
        };
        [cara, peek, puente]
            .iter()
            .any(|r| contains(r, self.pointer))
    }

    /// Fija el panel de `id` (si no está ya arriba) y lee lo que haga falta. El resumen se va. Si `id` no es el activo,
    /// primero cambia a él: lo que se abre desde el panel (la capa de GitHub) es del repo con foco. Uno sin pestañas no
    /// se puede elegir, y «Sueltas» no tiene panel: nada.
    pub(crate) fn fijar_proyecto(&mut self, id: ProyectoId) -> Task<Message> {
        if id == ProyectoId::Sueltas {
            return Task::none();
        }
        self.asomado = None;
        if id != self.proyecto_activo {
            let cambio = self.cambiar_proyecto(id.clone());
            if id != self.proyecto_activo {
                return cambio;
            }
        }
        let layer = Layer::Proyecto(id.clone());
        if self.layers.top() != Some(&layer) {
            self.panel_rama = None;
            self.layers.open(layer, self.now);
        }
        self.leer_proyecto(&id, false)
    }

    /// Un clic en la cara de un proyecto en el riel: cambia a él y, si había otro panel fijo, el panel pasa a `id` y se
    /// lee como al fijarlo (R11); en «Sueltas», que no tiene panel, se cierra.
    pub(crate) fn elegir_proyecto(&mut self, id: ProyectoId) -> Task<Message> {
        let cambio = self.cambiar_proyecto(id.clone());
        let fijo = matches!(self.layers.top(), Some(Layer::Proyecto(de)) if *de != id);
        if !fijo {
            return cambio;
        }
        if id == ProyectoId::Sueltas {
            self.layers.close(self.now);
            return cambio;
        }
        Task::batch([cambio, self.fijar_proyecto(id)])
    }

    /// Tras cada mensaje: si el panel fijo pasó a otro proyecto (lo fijó un clic o lo movió `mudar`), se lee como al
    /// fijarlo. Lo que ya se leyó en ese mensaje no se repite: la lectura sigue en vuelo. Si el de otro proyecto se está
    /// yendo, lo que se desplaza vuelve al inicio: cuando termine de irse, este toma su lugar y, con él, lo corrido.
    pub(crate) fn leer_panel_nuevo(&mut self, antes: Option<&Layer>) -> Task<Message> {
        match self.layers.top() {
            Some(Layer::Proyecto(id)) if antes != self.layers.top() => {
                let id = id.clone();
                let visibles = self.layers.visible(self.now);
                let otro = |l: &Layer| matches!(l, Layer::Proyecto(de) if *de != id);
                let al_inicio = if visibles.iter().any(otro) {
                    operation::snap_to(CUERPO, RelativeOffset::START)
                } else {
                    Task::none()
                };
                Task::batch([al_inicio, self.leer_proyecto(&id, false)])
            }
            _ => Task::none(),
        }
    }

    /// Volvió la lectura `pedido` de `id`: si es la última, se guarda y se les dice a los plugins, con la raíz y los
    /// worktrees leídos, para que manden sus secciones.
    pub(crate) fn panel_leido(&mut self, pedido: u64, id: &ProyectoId, leido: Leido) {
        let Some(panel) = self.paneles.get_mut(id).filter(|p| p.pedido == pedido) else {
            return;
        };
        let ProyectoId::Repo(root) = &panel.id else {
            return;
        };
        let root = root.clone();
        let dirs = carpetas(&root, Some(&leido));
        panel.leido = Some(leido);
        panel.leido_en = Some(self.now);
        panel.en_vuelo = false;
        // Fijo, `RELEER` lo vuelve a leer y a decir: los plugins saben que alguien lo mira.
        let pinned = self.layers.top() == Some(&Layer::Proyecto(id.clone()));
        self.plugins
            .send(&ToPlugin::ProjectOpened { root, dirs, pinned });
    }

    /// Pasó `RELEER`: con el panel fijo, se vuelve a leer.
    pub(crate) fn panel_releer(&mut self) -> Task<Message> {
        match self.layers.top() {
            Some(Layer::Proyecto(id)) => {
                let id = id.clone();
                self.leer_proyecto(&id, false)
            }
            _ => Task::none(),
        }
    }

    /// Un clic en el worktree `w` del panel fijo de `id`: lo mismo que en el cajón. El panel se queda.
    pub(crate) fn panel_ir(&mut self, id: &ProyectoId, w: usize) -> Task<Message> {
        if self.layers.top() != Some(&Layer::Proyecto(id.clone())) {
            return Task::none();
        }
        let Some(lista) = leido(self, id)
            .map(|l| {
                l.worktrees
                    .iter()
                    .map(|(w, _)| w.clone())
                    .collect::<Vec<_>>()
            })
            .filter(|l| w < l.len())
        else {
            return Task::none();
        };
        self.ir_al_worktree(id, &lista, w)
    }

    /// Un clic en «Nuevo» de los worktrees del panel fijo: abre el campo «Rama», con el foco.
    pub(crate) fn panel_nuevo(&mut self, id: &ProyectoId) -> Task<Message> {
        if self.layers.top() != Some(&Layer::Proyecto(id.clone())) {
            return Task::none();
        }
        if self.panel_rama.is_none() {
            self.panel_rama = Some(String::new());
        }
        operation::focus(RAMA)
    }

    /// Un clic en el comando `linea` de la sección «Comandos» del panel fijo: se escribe, sin Enter, en una pestaña
    /// nueva del proyecto en su raíz (P8). Solo si sigue entre los comandos leídos del proyecto; si no, nada.
    pub(crate) fn panel_comando(&mut self, linea: String) -> Task<Message> {
        let Some(Layer::Proyecto(id)) = self.layers.top() else {
            return Task::none();
        };
        let ProyectoId::Repo(root) = id else {
            return Task::none();
        };
        if !leido(self, id).is_some_and(|l| l.comandos.iter().any(|c| c.linea == linea)) {
            return Task::none();
        }
        let (root, id) = (root.clone(), id.clone());
        self.abrir_con_texto(root, id, linea)
    }

    /// El resumen que se asoma, si hay uno y no está fijo el panel de algún proyecto.
    pub(crate) fn resumen_view(&self) -> Option<Element<'_, Message>> {
        let id = self.asomado.as_ref()?;
        if matches!(self.layers.top(), Some(Layer::Proyecto(_))) {
            return None;
        }
        Some(resumen(self, id, arriba(self, id)))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::path::PathBuf;

    use iced::advanced::Layout;
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::{Id, Operation, Tree};
    use iced::keyboard::key::{Code, Named, Physical};
    use iced::keyboard::{self, Key, Location, Modifiers};
    use iced::{Point, Rectangle, Size, event, mouse};
    use tsuba_plugin::{Row, Slot, Summary, ToPlugin, Tone};
    use tsuba_term::{Cmd, Mods, MouseAction, MouseButton, MouseInput};

    use super::*;
    use crate::app::Seccion;
    use crate::bindings::{Bindings, Os};
    use crate::header::tests::{headless, px};
    use crate::layers::Layer;
    use crate::look::LENTO;
    use crate::panel_vista::esc_rect;
    use crate::proyecto::tests::{TempDir, git, repo};
    use crate::rail::cara_rect;
    use crate::sheet_spec::tests::click;
    use crate::tab_life::tests::with_projects;

    pub(crate) fn repo_id(name: &str) -> ProyectoId {
        ProyectoId::Repo(PathBuf::from(format!("/x/{name}")))
    }

    pub(crate) fn wt(dir: &str, rama: &str, principal: bool) -> Worktree {
        Worktree {
            dir: PathBuf::from(dir),
            rama: Some(rama.to_owned()),
            principal,
        }
    }

    /// Lo que habría leído el hilo de `/x/<name>`: su checkout principal en `main`, limpio, y un worktree con tres
    /// cambios.
    pub(crate) fn leido_de(name: &str) -> Leido {
        Leido {
            worktrees: vec![
                (wt(&format!("/x/{name}"), "main", true), Some(0)),
                (wt(&format!("/x/{name}-plan"), "v1/plan", false), Some(3)),
            ],
            comandos: Vec::new(),
        }
    }

    /// Llega la lectura del pedido en vuelo de `id`.
    pub(crate) fn llega(app: &mut App, id: &ProyectoId, leido: Leido) {
        let pedido = app.paneles[id].pedido;
        let _ = app.update(Message::PanelLeido(pedido, id.clone(), leido));
    }

    /// Una fila de la tabla de «Uso»: su etiqueta, lo de hoy y lo de la semana.
    pub(crate) fn fila_de_uso(etiqueta: &str, hoy: &str, semana: &str) -> Row {
        Row::Cells {
            cells: vec![
                (etiqueta.into(), Tone::Dim),
                (hoy.into(), Tone::Ink),
                (semana.into(), Tone::Dim),
            ],
        }
    }

    /// El encabezado de esa tabla.
    pub(crate) fn titulos_de_uso() -> Row {
        let cells = ["Uso", "Hoy", "Semana"].map(|t| (t.to_owned(), Tone::Dim));
        Row::Cells {
            cells: cells.to_vec(),
        }
    }

    /// La sección «Uso» de `tsuba-agentes`, con su tabla, y su renglón del resumen.
    pub(crate) fn hoy() -> Seccion {
        Seccion {
            plugin: "agentes".into(),
            id: "hoy".into(),
            slot: Slot::Bottom,
            title: "Uso".into(),
            summary: Some(Summary {
                text: "Hoy".into(),
                note: "$4.10 · 0.6 M tokens".into(),
                tone: Tone::Dim,
            }),
            rows: vec![
                titulos_de_uso(),
                fila_de_uso("Costo", "$118.40", "$1,204.85"),
                fila_de_uso("Tokens", "39.4 M", "78.5 M"),
                fila_de_uso("Tiempo con agentes", "20 h 56", "42 h 23"),
                fila_de_uso("Commits", "131", "321"),
            ],
            action: None,
        }
    }

    /// Los textos de la vista de verdad, con dónde quedó cada uno en la ventana.
    struct Textos(Vec<(String, Rectangle)>);

    impl Operation for Textos {
        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }

        fn text(&mut self, _: Option<&Id>, bounds: Rectangle, text: &str) {
            self.0.push((text.to_owned(), bounds));
        }
    }

    pub(crate) fn textos(app: &App) -> Vec<(String, Rectangle)> {
        textos_de(app.view(), app.window)
    }

    /// Los textos de la vista de `app` bajo el encabezado: sin los de las fichas, que también llevan su «×».
    pub(crate) fn textos_bajo_el_encabezado(app: &App) -> Vec<(String, Rectangle)> {
        let abajo = app.chrome.header.y + app.chrome.header.h;
        textos(app)
            .into_iter()
            .filter(|(_, r)| r.y >= abajo)
            .collect()
    }

    /// Los textos de `element` en una ventana de `size`.
    pub(crate) fn textos_de(
        mut element: Element<'_, Message>,
        size: Size,
    ) -> Vec<(String, Rectangle)> {
        let renderer = headless();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let mut found = Textos(Vec::new());
        element
            .as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut found);
        found.0
    }

    /// Dónde está el texto `t` en la vista; falla si no está.
    pub(crate) fn donde(textos: &[(String, Rectangle)], t: &str) -> Rectangle {
        textos
            .iter()
            .find(|(s, _)| s == t)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| {
                panic!(
                    "no está «{t}»: {:?}",
                    textos.iter().map(|(s, _)| s).collect::<Vec<_>>()
                )
            })
    }

    pub(crate) fn hay(textos: &[(String, Rectangle)], t: &str) -> bool {
        textos.iter().any(|(s, _)| s == t)
    }

    /// Si algún px de `r` tiene un canal de más de 60: tinta, no la hoja.
    pub(crate) fn entintado(pixels: &[u8], width: f32, r: Rectangle) -> bool {
        (r.y as usize..(r.y + r.height).ceil() as usize).any(|y| {
            (r.x as usize..(r.x + r.width).ceil() as usize).any(|x| {
                px(pixels, width, x as f32, y as f32)
                    .iter()
                    .any(|&c| c > 60)
            })
        })
    }

    pub(crate) fn size(app: &App) -> Size {
        Size::new(app.window.width, app.window.height)
    }

    pub(crate) fn centro(r: Rect) -> Point {
        Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    pub(crate) fn mover(app: &mut App, p: Point) {
        let _ = app.update(Message::Pointer(
            mouse::Event::CursorMoved { position: p },
            event::Status::Ignored,
        ));
    }

    pub(crate) fn tecla(key: Key, code: Code, modifiers: Modifiers, text: Option<&str>) -> Message {
        Message::Key(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        })
    }

    pub(crate) fn esc() -> Message {
        tecla(
            Key::Named(Named::Escape),
            Code::Escape,
            Modifiers::empty(),
            None,
        )
    }

    /// El panel de `id` fijo, ya leído y entrado, en español.
    pub(crate) fn fijo(app: &mut App, id: &ProyectoId, leido: Leido) {
        app.lang = "es";
        let _ = app.update(Message::FijarProyecto(id.clone()));
        llega(app, id, leido);
        let _ = app.update(Message::Frame(app.now + LENTO));
    }

    #[test]
    fn worktrees_are_read_with_their_changes() {
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        let dir = tmp.dir("repo-feat");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                dir.to_str().unwrap(),
            ],
        );
        fs::write(dir.join("nuevo"), "1\n").unwrap();
        fs::write(dir.join("LEEME"), "otro\n").unwrap();
        let leido = leer(&root);
        let vistos: Vec<(PathBuf, Option<String>, Option<u32>)> = leido
            .worktrees
            .into_iter()
            .map(|(w, n)| (w.dir, w.rama, n))
            .collect();
        assert_eq!(
            vistos,
            [
                (root, Some("main".to_owned()), Some(0)),
                (dir, Some("feat/x".to_owned()), Some(2)),
            ]
        );
        // Fuera de un repo, nada: sin worktrees.
        assert!(leer(&tmp.dir("suelta")).worktrees.is_empty());
    }

    #[test]
    fn the_status_takes_no_locks() {
        // `git status` refresca el índice si puede, y para eso toma `.git/index.lock`: el `git add` o `git commit` de
        // la persona en la terminal de al lado fallaría con «index.lock: File exists». Con `--no-optional-locks`, no.
        let git = estado(Path::new("/"));
        let args: Vec<&std::ffi::OsStr> = git.get_args().collect();
        let sin = args.iter().position(|a| *a == "--no-optional-locks");
        let status = args.iter().position(|a| *a == "status");
        assert!(
            sin.is_some_and(|i| status.is_some_and(|s| i < s)),
            "{args:?}"
        );
    }

    #[test]
    fn field_shortcuts_never_reach_the_pane() {
        let a = repo_id("a");
        for (os, mods) in [
            (Os::Mac, Modifiers::LOGO),
            (Os::Linux, Modifiers::CTRL | Modifiers::SHIFT),
        ] {
            let mut app = with_projects(&[("a1", &a), ("a2", &a)], 0);
            app.os = os;
            app.bindings = Bindings::new(os);
            let pane = app.focused.expect("panel con foco");
            fijo(&mut app, &a, leido_de("a"));
            let _ = app.update(Message::PanelNuevo(a.clone()));
            let antes = app.sent.borrow().len();
            let tabs = app.tabs.len();
            // ⌘V, ⌘C, ⌘A y ⌘W que se quedó el campo «Rama» (Ctrl+Shift en Linux): son del campo, no del panel.
            for (c, code) in [
                ("v", Code::KeyV),
                ("c", Code::KeyC),
                ("a", Code::KeyA),
                ("w", Code::KeyW),
            ] {
                let ev = keyboard::Event::KeyPressed {
                    key: Key::Character(c.into()),
                    modified_key: Key::Character(c.into()),
                    physical_key: Physical::Code(code),
                    location: Location::Standard,
                    modifiers: mods,
                    text: None,
                    repeat: false,
                };
                let task = app.handle(Message::FieldKey(ev));
                assert_eq!(task.units(), 0, "{os:?} {c}: sin leer el portapapeles");
            }
            let llegaron: Vec<_> = app.sent.borrow()[antes..]
                .iter()
                .filter(|(id, _)| *id == pane)
                .map(|(_, cmd)| cmd.clone())
                .collect();
            assert!(llegaron.is_empty(), "{os:?}: {llegaron:?}");
            assert_eq!(app.tabs.len(), tabs, "{os:?}: ⌘W no cierra el panel");
            assert!(app.notice.is_none(), "{os:?}");
            assert_eq!(app.layers.top(), Some(&Layer::Proyecto(a.clone())));
            assert_eq!(app.panel_rama.as_deref(), Some(""));
        }
    }

    #[test]
    fn hovering_twice_reads_once() {
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        let primera = app.update(Message::AsomarProyecto(a.clone()));
        assert_eq!(app.asomado, Some(a.clone()));
        let pedido = app.paneles[&a].pedido;
        assert!(app.paneles[&a].en_vuelo);
        let segunda = app.update(Message::AsomarProyecto(a.clone()));
        assert_eq!(app.paneles[&a].pedido, pedido, "una sola lectura en vuelo");
        assert!(primera.units() > segunda.units());
        // Ya leído, y hasta `FRESCO`, tampoco se relee.
        llega(&mut app, &a, leido_de("a"));
        assert!(!app.paneles[&a].en_vuelo);
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        assert_eq!(app.paneles[&a].pedido, pedido);
        // Pasado `FRESCO`, sí.
        let antes = app.now - FRESCO - Duration::from_secs(1);
        app.paneles.get_mut(&a).unwrap().leido_en = Some(antes);
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        assert!(app.paneles[&a].pedido > pedido);
        // «Sueltas» no tiene panel.
        let _ = app.update(Message::AsomarProyecto(ProyectoId::Sueltas));
        assert!(!app.paneles.contains_key(&ProyectoId::Sueltas));
        assert_eq!(app.asomado, Some(a));
    }

    #[test]
    fn the_reading_tells_the_plugins() {
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        let abiertos = |app: &App| {
            app.plugins
                .sent
                .borrow()
                .iter()
                .filter(|(_, m)| matches!(m, ToPlugin::ProjectOpened { .. }))
                .cloned()
                .collect::<Vec<_>>()
        };
        let _ = app.update(Message::FijarProyecto(a.clone()));
        let viejo = app.paneles[&a].pedido;
        // Una lectura de otro pedido se descarta y no se cuenta.
        let _ = app.update(Message::PanelLeido(viejo + 7, a.clone(), leido_de("a")));
        assert!(app.paneles[&a].leido.is_none());
        assert!(abiertos(&app).is_empty());
        llega(&mut app, &a, leido_de("a"));
        let opened = ToPlugin::ProjectOpened {
            root: PathBuf::from("/x/a"),
            dirs: vec![PathBuf::from("/x/a"), PathBuf::from("/x/a-plan")],
            pinned: true,
        };
        assert_eq!(abiertos(&app), [(None, opened.clone())]);
        // Fijo, se relee cada `RELEER`, y se vuelve a contar.
        let antes = app.now - RELEER;
        app.paneles.get_mut(&a).unwrap().leido_en = Some(antes);
        let _ = app.update(Message::PanelReleer);
        assert!(app.paneles[&a].en_vuelo);
        llega(&mut app, &a, leido_de("a"));
        assert_eq!(abiertos(&app), [(None, opened.clone()), (None, opened)]);
        // Sin el panel fijo, no.
        let _ = app.update(esc());
        app.paneles.get_mut(&a).unwrap().leido_en = Some(antes);
        let _ = app.update(Message::PanelReleer);
        assert!(!app.paneles[&a].en_vuelo);
        // Asomado, sin fijar, va con `pinned` en falso.
        let _ = app.update(Message::Frame(app.now + LENTO));
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        llega(&mut app, &a, leido_de("a"));
        assert_eq!(
            abiertos(&app).last(),
            Some(&(
                None,
                ToPlugin::ProjectOpened {
                    root: PathBuf::from("/x/a"),
                    dirs: vec![PathBuf::from("/x/a"), PathBuf::from("/x/a-plan")],
                    pinned: false,
                }
            ))
        );
    }

    #[test]
    fn clicking_the_active_face_pins_and_another_switches() {
        crate::palette::tests::space_mono();
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b)], 0);
        app.proyectos.tocar(&a, None, 20);
        app.proyectos.tocar(&b, None, 10);
        // Un clic de verdad en la cara de A, la activa: lo fija.
        let en_a = centro(cara_rect(&app, &a).unwrap());
        click(&mut app, en_a);
        assert_eq!(app.layers.top(), Some(&Layer::Proyecto(a.clone())));
        assert_eq!(app.proyecto_activo, a);
        let _ = app.update(esc());
        assert_eq!(app.layers.top(), None);
        // Un clic en el resumen, también.
        let _ = app.update(Message::AsomarProyecto(a.clone()));
        let peek = app.resumen_rect(&a);
        click(&mut app, Point::new(peek.x + 40.0, peek.y + peek.h - 10.0));
        assert_eq!(app.layers.top(), Some(&Layer::Proyecto(a.clone())));
        let _ = app.update(esc());
        // En la de B: cambia a B, sin capa.
        let en_b = centro(cara_rect(&app, &b).unwrap());
        click(&mut app, en_b);
        assert_eq!(app.proyecto_activo, b);
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn clicking_another_peek_switches_and_pins() {
        crate::palette::tests::space_mono();
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("a2", &a), ("b1", &b)], 0);
        // Con A activo, un clic de verdad en el resumen de B: cambia a B y fija su panel.
        let _ = app.update(Message::AsomarProyecto(b.clone()));
        let peek = app.resumen_rect(&b);
        click(&mut app, Point::new(peek.x + 40.0, peek.y + peek.h - 10.0));
        assert_eq!(
            (&app.proyecto_activo, app.layers.top()),
            (&b, Some(&Layer::Proyecto(b.clone())))
        );
        assert_eq!(app.asomado, None);
        // Los plugins saben que el foco está en B antes de que se les pidan sus secciones: la capa de GitHub es del
        // repo con foco.
        llega(&mut app, &b, leido_de("b"));
        let en_b = app.pane_ref(102);
        let de_b: Vec<bool> = app
            .plugins
            .sent
            .borrow()
            .iter()
            .filter_map(|(_, m)| match m {
                ToPlugin::Focus { pane } => Some(*pane == en_b),
                ToPlugin::ProjectOpened { root, .. } => Some(root == Path::new("/x/b")),
                _ => None,
            })
            .collect();
        assert!(de_b.ends_with(&[true, true]), "{de_b:?}");
        // Fijar el del activo no cambia de pestaña, aunque la última vez se saliera de él en otra.
        let _ = app.update(Message::ElegirProyecto(a.clone()));
        let _ = app.update(Message::SelectTab(1));
        let _ = app.update(esc());
        let _ = app.update(Message::FijarProyecto(a.clone()));
        assert_eq!(
            (app.active, app.layers.top()),
            (1, Some(&Layer::Proyecto(a.clone())))
        );
        // Uno sin pestañas no se puede activar, y su panel no se fija.
        let _ = app.update(Message::FijarProyecto(repo_id("c")));
        assert_eq!(
            (&app.proyecto_activo, app.layers.top()),
            (&a, Some(&Layer::Proyecto(a.clone())))
        );
    }

    #[test]
    fn a_click_on_another_face_moves_the_pinned_panel() {
        crate::palette::tests::space_mono();
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("s", &ProyectoId::Sueltas)], 0);
        app.proyectos.tocar(&a, None, 20);
        app.proyectos.tocar(&b, None, 10);
        fijo(&mut app, &a, leido_de("a"));
        // Con el de A fijo, un clic en la cara de B cambia a B y el panel pasa a B, leyéndolo como al fijarlo (R11).
        let en_b = centro(cara_rect(&app, &b).unwrap());
        click(&mut app, en_b);
        assert_eq!(app.proyecto_activo, b);
        assert_eq!(app.layers.top(), Some(&Layer::Proyecto(b.clone())));
        assert!(app.paneles[&b].en_vuelo);
        // En la de «Sueltas», que no tiene panel, se cierra.
        let en_s = centro(cara_rect(&app, &ProyectoId::Sueltas).unwrap());
        click(&mut app, en_s);
        assert_eq!(app.proyecto_activo, ProyectoId::Sueltas);
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn the_pinned_panel_follows_any_project_change() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("s", &ProyectoId::Sueltas)], 0);
        app.proyectos.tocar(&a, None, 20);
        app.proyectos.tocar(&b, None, 10);
        fijo(&mut app, &a, leido_de("a"));
        // ⌘W en la última pestaña de A: la fila pasa a B, y el panel con ella, leyéndolo como al fijarlo (M9, R11).
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(app.proyecto_activo, b);
        assert_eq!(app.layers.top(), Some(&Layer::Proyecto(b.clone())));
        assert!(app.paneles[&b].en_vuelo);
        // Y si la que queda es de «Sueltas», que no tiene panel, se cierra.
        let _ = app.update(Message::CloseTab(101));
        assert_eq!(app.proyecto_activo, ProyectoId::Sueltas);
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn esc_closes_the_branch_field_first() {
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        let open = Some(Layer::Proyecto(a.clone()));
        // El Esc que nadie capturó y el que se quedó el campo (`Message::Escape`): los dos, igual (R12).
        for primero in [esc(), Message::Escape] {
            fijo(&mut app, &a, leido_de("a"));
            let _ = app.update(Message::PanelNuevo(a.clone()));
            assert_eq!(app.panel_rama.as_deref(), Some(""));
            let _ = app.update(primero);
            assert_eq!(app.panel_rama, None, "Esc cierra el campo «Rama»");
            assert_eq!(app.layers.top(), open.as_ref(), "y el panel sigue");
            let _ = app.update(esc());
            assert_eq!(app.layers.top(), None, "otro Esc cierra el panel");
        }
    }

    #[test]
    fn the_pin_key_pins_the_active_project() {
        let a = repo_id("a");
        for (os, mods) in [
            (Os::Mac, Modifiers::LOGO | Modifiers::SHIFT),
            (Os::Linux, Modifiers::CTRL | Modifiers::SHIFT),
        ] {
            let mut app = with_projects(&[("a1", &a), ("s", &ProyectoId::Sueltas)], 0);
            app.os = os;
            app.bindings = Bindings::new(os);
            let pane = app.focused.expect("panel con foco");
            let g = || tecla(Key::Character("g".into()), Code::KeyG, mods, None);
            let _ = app.update(g());
            assert_eq!(
                app.layers.top(),
                Some(&Layer::Proyecto(a.clone())),
                "{os:?}"
            );
            assert!(
                !app.sent
                    .borrow()
                    .iter()
                    .any(|(id, c)| *id == pane && matches!(c, Cmd::Key(_))),
                "{os:?}: el atajo no llega al PTY"
            );
            let _ = app.update(esc());
            // En «Sueltas» no hace nada.
            let _ = app.update(Message::ElegirProyecto(ProyectoId::Sueltas));
            assert_eq!(app.proyecto_activo, ProyectoId::Sueltas);
            let _ = app.update(g());
            assert_eq!(app.layers.top(), None, "{os:?}");
        }
    }

    #[test]
    fn only_esc_and_its_button_close_it() {
        crate::palette::tests::space_mono();
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        let pane = app.focused.expect("panel con foco");
        fijo(&mut app, &a, leido_de("a"));
        let open = Some(Layer::Proyecto(a.clone()));
        // Un clic en el panel de la terminal: le llega, y el panel del proyecto sigue.
        let press = MouseInput {
            action: MouseAction::Press,
            button: Some(MouseButton::Left),
            cell: (3, 2),
            px: (30.0, 40.0),
            mods: Mods::default(),
            clicks: 1,
        };
        let _ = app.update(Message::Mouse { pane, input: press });
        assert_eq!(app.layers.top(), open.as_ref());
        let clicks = |app: &App| {
            app.sent
                .borrow()
                .iter()
                .filter(|(id, c)| *id == pane && matches!(c, Cmd::Mouse(_)))
                .count()
        };
        assert_eq!(clicks(&app), 1);
        // En el encabezado, tampoco lo cierra.
        mover(&mut app, Point::new(900.0, 30.0));
        let _ = app.update(Message::Pointer(
            mouse::Event::ButtonPressed(mouse::Button::Left),
            event::Status::Ignored,
        ));
        assert_eq!(app.layers.top(), open.as_ref());
        // Una letra llega al panel con foco.
        let _ = app.update(tecla(
            Key::Character("a".into()),
            Code::KeyA,
            Modifiers::empty(),
            Some("a"),
        ));
        assert!(
            app.sent
                .borrow()
                .iter()
                .any(|(id, c)| *id == pane && matches!(c, Cmd::Key(_)))
        );
        assert_eq!(app.layers.top(), open.as_ref());
        // Esc lo cierra.
        let _ = app.update(esc());
        assert_eq!(app.layers.top(), None);
        // Y un clic de verdad en su botón «Esc».
        fijo(&mut app, &a, leido_de("a"));
        assert_eq!(app.layers.top(), open.as_ref());
        let x = centro(esc_rect(&app, app.panel_rect(&a)));
        click(&mut app, x);
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn the_name_opens_name_and_face() {
        crate::palette::tests::space_mono();
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        fijo(&mut app, &a, leido_de("a"));
        let nombre = donde(&textos(&app), "a");
        click(
            &mut app,
            Point::new(
                nombre.x + nombre.width / 2.0,
                nombre.y + nombre.height / 2.0,
            ),
        );
        assert_eq!(app.layers.top(), Some(&Layer::NombreYCara));
        assert_eq!(app.edicion.as_ref().map(|e| e.id.clone()), Some(a));
    }

    /// Lo que se le escribió al panel `pane` con `Cmd::Input`.
    fn escrito(app: &App, pane: crate::grid::PaneId) -> Vec<Vec<u8>> {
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
    fn clicking_a_command_types_it_without_enter() {
        use crate::tab_life::tests::ready;
        use crate::tab_life::ubicada;

        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        fs::write(root.join("Cargo.toml"), "[workspace]\n").unwrap();
        let wx = tmp.dir("repo-feat-x");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                wx.to_str().unwrap(),
            ],
        );
        let id = ProyectoId::Repo(root.clone());
        let mut app = crate::app::tests::app();
        ready(&mut app);
        let _ = app.update(ubicada(root.clone(), None));
        let tabs = app.tabs.len();
        // El hilo del panel lee los comandos junto con los worktrees.
        fijo(&mut app, &id, leer(&root));
        assert_eq!(
            leido(&app, &id).map(|l| l.comandos[0].clone()),
            Some(Comando {
                linea: "cargo test --workspace".into(),
                fuente: "Cargo.toml",
                nota: None,
            })
        );
        let _ = app.update(Message::Comando("cargo test --workspace".into()));
        // Una pestaña nueva del proyecto, en su raíz, con el foco.
        assert_eq!(app.tabs.len(), tabs + 1);
        let tab = &app.tabs[app.active];
        assert_eq!(app.active, tabs);
        assert_eq!(tab.proyecto, id);
        assert_eq!(tab.rama, None);
        let pane = tab.focus;
        assert_eq!(app.focused, Some(pane));
        assert_eq!(app.cwd_of(pane).as_deref(), Some(root.as_path()));
        // El comando escrito, sin Enter, cuando su shell ya mostró algo (Ruling R25; aquí, por el tope).
        assert!(escrito(&app, pane).is_empty());
        app.escribir_pendientes(app.now + crate::tab_life::SIN_SALIDA);
        let bytes = escrito(&app, pane);
        assert_eq!(bytes, [b"cargo test --workspace".to_vec()]);
        assert!(!bytes.concat().iter().any(|b| *b == b'\r' || *b == b'\n'));
        // El panel se cierra.
        assert_eq!(app.layers.top(), None);
        // Ya cerrado, otro `Comando` no abre nada.
        let _ = app.update(Message::Comando("cargo test --workspace".into()));
        assert_eq!(app.tabs.len(), tabs + 1);
        // En la carpeta de un worktree (la Mesa), la pestaña lleva su rama, como al abrirla desde el cajón.
        fijo(&mut app, &id, leer(&root));
        let _ = app.abrir_con_texto(wx.clone(), id.clone(), "cargo build".into());
        assert_eq!(app.tabs.len(), tabs + 2);
        let tab = &app.tabs[app.active];
        assert_eq!(tab.rama.as_deref(), Some("feat/x"));
        let pane = tab.focus;
        app.escribir_pendientes(app.now + crate::tab_life::SIN_SALIDA);
        assert_eq!(escrito(&app, pane), [b"cargo build".to_vec()]);
        assert_eq!(app.layers.top(), None);
        // Una línea que ya no está entre los comandos (la lista cambió entre el dibujo y el clic) no abre nada, y el
        // panel se queda.
        fijo(&mut app, &id, leer(&root));
        let _ = app.update(Message::Comando("cargo build --workspace --release".into()));
        assert_eq!(app.tabs.len(), tabs + 2);
        assert_eq!(app.layers.top(), Some(&Layer::Proyecto(id)));
    }

    #[test]
    fn control_chars_are_never_typed() {
        use crate::tab_life::tests::ready;

        assert!(!comandos::escribible("ls\n"));
        assert!(!comandos::escribible("ls\r"));
        assert!(!comandos::escribible("a\x1b[2J"));
        assert!(!comandos::escribible("a\tb"));
        assert!(!comandos::escribible("a\x7f"));
        assert!(!comandos::escribible("a\u{9b}2J"));
        assert!(comandos::escribible("cargo test --workspace"));
        assert!(comandos::escribible("echo «hola» 鍔"));
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a)], 0);
        ready(&mut app);
        fijo(&mut app, &a, leido_de("a"));
        let tabs = app.tabs.len();
        for texto in ["ls\n", "a\x1b[2J", "rm -rf ~\r"] {
            let _ = app.abrir_con_texto(PathBuf::from("/"), a.clone(), texto.into());
            assert_eq!(app.tabs.len(), tabs, "{texto:?}");
        }
        assert!(
            !app.sent
                .borrow()
                .iter()
                .any(|(_, c)| matches!(c, Cmd::Input(_)))
        );
        // Y el panel se queda.
        assert_eq!(app.layers.top(), Some(&Layer::Proyecto(a.clone())));
        // La misma app sí abre una con un texto que se puede escribir.
        let _ = app.abrir_con_texto(PathBuf::from("/"), a, "ls -la".into());
        assert_eq!(app.tabs.len(), tabs + 1);
    }

    #[test]
    fn worktrees_are_here_go_to_their_tab_and_grow() {
        use crate::tab_life::tests::ready;
        use crate::tab_life::ubicada;

        crate::palette::tests::space_mono();
        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        let wx = tmp.dir("repo-feat-x");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                wx.to_str().unwrap(),
            ],
        );
        let id = ProyectoId::Repo(root.clone());
        let mut app = crate::app::tests::app();
        ready(&mut app);
        let _ = app.update(ubicada(root.clone(), None));
        let tabs = app.tabs.len();
        fijo(&mut app, &id, leer(&root));
        let open = Some(Layer::Proyecto(id.clone()));
        // La pestaña activa está en el checkout principal: «aquí» tras su rama.
        let ts = textos(&app);
        let medio = |r: Rectangle| r.y + r.height / 2.0;
        let (aqui, main) = (donde(&ts, "aquí"), donde(&ts, "main"));
        assert!((medio(aqui) - medio(main)).abs() < 2.0, "{aqui:?} {main:?}");
        assert!(aqui.x > main.x + main.width && aqui.x < main.x + main.width + 24.0);
        // Un clic de verdad en feat/x: sin pestaña ahí, la abre (se ubica en un hilo); el panel se queda.
        let en = donde(&ts, "feat/x");
        click(&mut app, Point::new(en.x + 4.0, en.y + en.height / 2.0));
        assert_eq!(app.layers.top(), open.as_ref());
        let _ = app.update(ubicada(wx.clone(), None));
        assert_eq!(app.tabs.len(), tabs + 1);
        assert_eq!(
            app.cwd_of(app.tabs[app.active].focus).as_deref(),
            Some(wx.as_path())
        );
        // «aquí» pasó al renglón de feat/x.
        let ts = textos(&app);
        let (aqui, feat) = (donde(&ts, "aquí"), donde(&ts, "feat/x"));
        assert!((medio(aqui) - medio(feat)).abs() < 2.0, "{aqui:?} {feat:?}");
        // Otro clic en main vuelve a su pestaña, sin abrir otra.
        let en = donde(&textos(&app), "main");
        click(&mut app, Point::new(en.x + 4.0, en.y + en.height / 2.0));
        assert_eq!(app.tabs.len(), tabs + 1);
        assert_eq!(
            app.cwd_of(app.tabs[app.active].focus).as_deref(),
            Some(root.as_path())
        );
        // «Nuevo» abre el campo «Rama»; Enter lo crea en un hilo y el panel se queda, leyendo otra vez.
        let en = donde(&textos(&app), "Nuevo");
        click(&mut app, Point::new(en.x + 4.0, en.y + en.height / 2.0));
        assert_eq!(app.panel_rama.as_deref(), Some(""));
        let _ = app.update(Message::PanelRama("feat/y".into()));
        let pedido = app.paneles[&id].pedido;
        let crear = app.nuevo_worktree(id.clone(), "feat/y".into());
        // Crear y, después, volver a leer.
        assert_eq!(crear.units(), 2);
        assert_eq!(app.layers.top(), open.as_ref());
        assert_eq!(app.panel_rama, None);
        assert!(app.paneles[&id].en_vuelo && app.paneles[&id].pedido > pedido);
    }
}
