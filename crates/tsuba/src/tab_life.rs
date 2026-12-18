//! El ciclo de las pestañas: abrir, elegir y cerrar, y las fichas que nacen y se van con la pastilla detrás.
//!
//! Cada pestaña es del proyecto donde se abrió (`Tab::proyecto`), y la fila de fichas muestra solo las del proyecto
//! activo (`App::visibles`). Los índices de `App::tabs` y de `App::active` son de todas las pestañas; los de la fila
//! (`Message::SelectTab`, `App::hover`, `Leaving::slot` y el `Layout` del encabezado) son de `visibles`.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::Task;
use tsuba_term::Cmd;
#[cfg(feature = "medir")]
use tsuba_term::CommandSpec;

use crate::acomodo::{NodoGuardado, prune};
use crate::agente_dibujo::Agente;
use crate::app::{App, Message};
use crate::bindings::Lado;
use crate::comandos::escribible;
use crate::dividers::snap;
use crate::grid::PaneId;
use crate::header::{Growth, Layout, Leaving, ficha_width, sobre_la_cruz};
use crate::lados::LadoId;
use crate::layers::Layer;
use crate::layout::Toward;
use crate::motion::{Desvio, Grow, Hacia, Slide};
use crate::notice::{CONFIRM_WINDOW, Notice, Pending};
use crate::panel_proyecto::leido;
use crate::proyecto::{ProyectoId, Ubicacion, ubicar_con_origin};
use crate::tabs::Tab;

/// Lo que se escribe en un panel recién abierto espera a su shell (Ruling R25): escrito antes del prompt, el kernel le
/// hace eco y luego el editor de línea de la shell lo vuelve a mostrar, y queda una línea de más. Tsuba no inyecta
/// integración de shell, así que no hay un OSC 133;A seguro: se espera la primera salida del panel y `SILENCIO` sin
/// otra, o `SIN_SALIDA` si no sale nada. Igual en paneles locales y remotos, sin tocar el protocolo de sesiones. Si el
/// panel se cierra antes, se pierde.
pub(crate) struct PorEscribir {
    pub texto: String,
    /// Cuándo se abrió el panel.
    pub desde: Instant,
    /// El último cuadro desde que el panel mostró algo; `None` mientras no sale nada.
    pub salida: Option<Instant>,
}

/// Tras la primera salida, cuánto silencio espera lo que se escribe en un panel nuevo: el prompt ya está.
pub(crate) const SILENCIO: Duration = Duration::from_millis(150);
/// Sin ninguna salida en este tiempo, se escribe igual.
pub(crate) const SIN_SALIDA: Duration = Duration::from_secs(5);
/// Cada cuánto se revisa, mientras haya algo por escribir.
pub(crate) const REVISAR: Duration = Duration::from_millis(50);

impl PorEscribir {
    /// Llegó un cuadro del panel en `now`; `se_ve` si ya se ve algo en él (`Screen::muestra_algo`). Desde la primera
    /// salida, cada cuadro vuelve a empezar el silencio.
    pub(crate) fn cuadro(&mut self, se_ve: bool, now: Instant) {
        if se_ve || self.salida.is_some() {
            self.salida = Some(now);
        }
    }

    /// Si en `now` ya toca escribirlo.
    pub(crate) fn listo(&self, now: Instant) -> bool {
        self.salida
            .is_some_and(|s| now.saturating_duration_since(s) >= SILENCIO)
            || now.saturating_duration_since(self.desde) >= SIN_SALIDA
    }
}

/// Lo que se mueve el mouse, en px, antes de que un clic en una ficha la levante.
const ARRASTRA: f32 = 4.0;
/// La parte de una vecina que la ficha levantada tiene que tapar para tomar su lugar. Es más de la mitad: así, un temblor
/// justo en la orilla no las cambia de ida y vuelta.
const TOMA: f32 = 0.6;
/// Lo que una ficha levantada se puede pasar de cada punta de la fila, en px.
const ORILLA: f32 = 6.0;

/// Una ficha que se lleva con el mouse.
#[derive(Clone, Copy, Debug)]
pub struct Arrastre {
    /// Su pestaña (`Tab::serie`).
    pub serie: u64,
    /// Dónde empezó el clic, y a cuánto de la orilla izquierda de la ficha.
    pub desde: f32,
    pub agarre: f32,
    /// Ya sigue al mouse.
    pub levantada: bool,
    /// Ya cambió de lugar.
    pub movida: bool,
}

impl App {
    /// Una pestaña nueva (⌘T), en la carpeta del panel con foco y en el proyecto activo (desde «Sueltas», en el de esa
    /// carpeta). La primera, en «Sueltas».
    pub fn new_tab(&mut self) -> Task<Message> {
        let cwd = self.focused.and_then(|id| self.cwd_of(id));
        self.new_tab_in(cwd, None)
    }

    /// Una pestaña nueva en `cwd` y en el proyecto activo; sin carpeta, en la casa. Hereda también la rama de la
    /// pestaña activa, si se abrió en un worktree (Ruling R15). Sin pestañas no hay proyecto que heredar: va a
    /// «Sueltas» (Ruling R16). «Sueltas» tampoco se hereda: con carpeta, se ubica como la del cajón (`abrir_en`) y
    /// la pestaña nace en el proyecto de esa carpeta, que sigue siendo «Sueltas» fuera de un repo (Ruling R22). Con
    /// `texto` escrito, como en `open_tab`.
    pub(crate) fn new_tab_in(
        &mut self,
        cwd: Option<PathBuf>,
        texto: Option<String>,
    ) -> Task<Message> {
        let (proyecto, rama) = match self.tabs.get(self.active) {
            Some(tab) => (self.proyecto_activo.clone(), tab.rama.clone()),
            None => (ProyectoId::Sueltas, None),
        };
        match cwd {
            Some(dir) if proyecto == ProyectoId::Sueltas && !self.tabs.is_empty() => {
                self.abrir_en(dir, texto)
            }
            cwd => self.open_tab(cwd, proyecto, rama, None, texto),
        }
    }

    /// Ubica `dir` en un hilo (su proyecto, su worktree y el `origin`, que leen git) y luego abre ahí una pestaña de
    /// ese proyecto (`Message::Ubicada`). Es lo que abre una carpeta que no viene del panel con foco (el cajón y el
    /// `open_tab` de un plugin, que puede traer un `texto`) y el ⌘T desde «Sueltas». Mientras la app se conecta, nada,
    /// como `new_tab_in`.
    pub fn abrir_en(&mut self, dir: PathBuf, texto: Option<String>) -> Task<Message> {
        if !self.terminals_known() {
            return Task::none();
        }
        Task::perform(
            async move {
                let (at, escribe) = (dir.clone(), texto.clone());
                tokio::task::spawn_blocking(move || ubicada(at, escribe))
                    .await
                    .unwrap_or_else(|_| Message::Ubicada {
                        dir,
                        ubicacion: Ubicacion {
                            proyecto: ProyectoId::Sueltas,
                            worktree: None,
                        },
                        origin: None,
                        texto,
                    })
            },
            |m| m,
        )
    }

    /// Una pestaña nueva de `proyecto` en `dir`, con `texto` escrito en su panel y sin Enter: nada se ejecuta solo (P8).
    /// Es lo que hace un comando del panel del proyecto. Como el proyecto ya se sabe, `dir` no se ubica en un hilo (como
    /// en `abrir_en`): la rama, si `dir` es un worktree, sale de lo que leyó el panel. El panel de la pestaña nace aquí
    /// mismo y el texto espera a que su shell muestre el prompt (`PorEscribir`). Cierra el panel del proyecto y deja el
    /// foco en la pestaña nueva. Un texto que no se puede escribir (`comandos::escribible`) no abre
    /// nada.
    pub fn abrir_con_texto(
        &mut self,
        dir: PathBuf,
        proyecto: ProyectoId,
        texto: String,
    ) -> Task<Message> {
        if !escribible(&texto) {
            return Task::none();
        }
        let rama = leido(self, &proyecto)
            .and_then(|l| {
                l.worktrees
                    .iter()
                    .find(|(w, _)| w.dir == dir && !w.principal)
            })
            .and_then(|(w, _)| w.rama.clone());
        match self.abrir_arbol(&NodoGuardado::Leaf(Some(dir)), proyecto, rama, None, None) {
            Ok(Some(t)) => {
                let pane = self.tabs[t].focus;
                self.escribir_sin_enter(pane, &texto);
                self.cerrar_panel_proyecto();
                Task::none()
            }
            Ok(None) => Task::none(),
            Err(err) => self.no_se_abrio(&err),
        }
    }

    /// Escribe `texto` sin Enter en `pane`, que se acaba de abrir, cuando su shell ya mostró su prompt (`PorEscribir`),
    /// si se puede escribir (`comandos::escribible`): nada se ejecuta solo.
    pub(crate) fn escribir_sin_enter(&mut self, pane: PaneId, texto: &str) {
        if escribible(texto) {
            self.por_escribir.insert(
                pane,
                PorEscribir {
                    texto: texto.to_owned(),
                    desde: self.now,
                    salida: None,
                },
            );
        }
    }

    /// Escribe, sin Enter, lo que ya esperó a su shell en `now` (`PorEscribir`).
    pub(crate) fn escribir_pendientes(&mut self, now: Instant) {
        let listos: Vec<PaneId> = self
            .por_escribir
            .iter()
            .filter(|(_, p)| p.listo(now))
            .map(|(&pane, _)| pane)
            .collect();
        for pane in listos {
            if let Some(p) = self.por_escribir.remove(&pane) {
                self.send_to(Some(pane), Cmd::Input(p.texto.into_bytes()));
            }
        }
    }

    /// Tras abrir lo que pidió el panel del proyecto (un comando, la Mesa), el panel se cierra, si es la capa de arriba.
    pub(crate) fn cerrar_panel_proyecto(&mut self) {
        if matches!(self.layers.top(), Some(Layer::Proyecto(_))) {
            self.panel_rama = None;
            self.layers.close(self.now);
        }
    }

    /// Volvió la ubicación de `abrir_en`: la pestaña nace en `dir`, del proyecto de la carpeta y, en un worktree, con su
    /// rama. Con `texto` escrito, como en `open_tab`.
    pub(crate) fn abrir_ubicada(
        &mut self,
        dir: PathBuf,
        ubicacion: Ubicacion,
        origin: Option<String>,
        texto: Option<String>,
    ) -> Task<Message> {
        let rama = ubicacion
            .worktree
            .map(|(_, rama)| rama)
            .filter(|r| !r.is_empty());
        self.open_tab(Some(dir), ubicacion.proyecto, rama, origin, texto)
    }

    /// Abre una pestaña en `cwd`, de `proyecto`, y la elige: si es de otro proyecto, la fila cambia a él. El proyecto
    /// se toca en la lista (`Proyectos::tocar`) con el `origin` que se leyó, si se leyó. Mientras la app se conecta,
    /// ninguna: la primera la abre `first_tab` al llegar el resultado. Sin pestañas tampoco se puede dividir, así que
    /// ningún panel se adelanta. Con `texto`, queda escrito en su panel, sin Enter; uno que no se puede escribir
    /// (`escribir_sin_enter`) no se escribe, y la pestaña se abre igual.
    fn open_tab(
        &mut self,
        cwd: Option<PathBuf>,
        proyecto: ProyectoId,
        rama: Option<String>,
        origin: Option<String>,
        texto: Option<String>,
    ) -> Task<Message> {
        match self.abrir_arbol(&NodoGuardado::Leaf(cwd), proyecto, rama, None, origin) {
            Ok(t) => {
                if let Some((t, texto)) = t.zip(texto) {
                    self.escribir_sin_enter(self.tabs[t].focus, &texto);
                }
                Task::none()
            }
            Err(err) => self.no_se_abrio(&err),
        }
    }

    /// Una pestaña de `proyecto` con las divisiones y proporciones de `arbol` y un panel en la carpeta de cada hoja (sin
    /// carpeta, en la casa) y en el lado del proyecto (`App::lado_de`), con foco en el primero, y la elige como
    /// `open_tab`; con `name` puesto, y el proyecto se toca en la lista con `origin`. Un proyecto que no estaba en la
    /// lista nace en el lado que eligió Ajustes → Lados (`Lados::nacen_en`) y se queda en él; eso es solo al abrir: los
    /// de las pestañas que vuelven con la sesión entran a la lista sin lado (`App::reattach`). Devuelve su lugar en
    /// `tabs`, o `None` mientras la app se conecta. Si un panel no se puede abrir, se cierran los que ya se abrieron y
    /// no queda pestaña.
    pub(crate) fn abrir_arbol(
        &mut self,
        arbol: &NodoGuardado<Option<PathBuf>>,
        proyecto: ProyectoId,
        rama: Option<String>,
        name: Option<String>,
        origin: Option<String>,
    ) -> Result<Option<usize>, String> {
        let nuevo = proyecto != ProyectoId::Sueltas
            && !self.proyectos.todos.iter().any(|p| p.id == proyecto);
        let lado = if nuevo {
            self.lados.nacen_en()
        } else {
            self.lado_de(&proyecto)
        };
        let abierta =
            self.abrir_arbol_en(arbol, proyecto.clone(), rama, name, origin, lado.clone())?;
        if nuevo && abierta.is_some() {
            // `abrir_arbol_en` ya lo puso en la lista (`tocar`), sin lado.
            if let Some(p) = self.proyectos.todos.iter_mut().find(|p| p.id == proyecto) {
                p.lado = lado;
            }
        }
        Ok(abierta)
    }

    /// `abrir_arbol` con los paneles en `lado`, sea o no el del proyecto.
    fn abrir_arbol_en(
        &mut self,
        arbol: &NodoGuardado<Option<PathBuf>>,
        proyecto: ProyectoId,
        rama: Option<String>,
        name: Option<String>,
        origin: Option<String>,
        lado: Option<LadoId>,
    ) -> Result<Option<usize>, String> {
        if !self.terminals_known() {
            return Ok(None);
        }
        let mut hojas = Vec::new();
        let ids = arbol.mapa(&mut |cwd| {
            let id = self.take_id();
            hojas.push((id, cwd.clone()));
            id
        });
        let todos: HashSet<PaneId> = hojas.iter().map(|(id, _)| *id).collect();
        let root = prune(&ids, &todos, &mut HashSet::new()).ok_or("un árbol sin paneles")?;
        let (body, scale) = (self.body(), self.metrics.scale);
        let rects = root.rects(body, self.min_cell());
        for (k, (id, cwd)) in hojas.iter().enumerate() {
            let r = rects
                .iter()
                .find(|(l, _)| l == id)
                .map_or(body, |(_, r)| *r);
            let size = self.grid_size(snap(r, scale));
            if let Err(err) = self.spawn(*id, size, cwd.clone(), None, lado.clone()) {
                for (abierto, _) in &hojas[..k] {
                    self.close(*abierto);
                }
                return Err(err);
            }
        }
        self.tocar(&proyecto, origin);
        let mut tab = Tab::new(hojas[0].0, proyecto);
        tab.root = root;
        tab.rama = rama;
        tab.name = name;
        // La primera ficha ya está ahí al abrir la ventana: es la de su proyecto, sin transición. Las demás del proyecto
        // activo crecen desde ancho cero; la de otro proyecto crece con toda su fila (`mudar`).
        if self.tabs.is_empty() {
            self.proyecto_activo = tab.proyecto.clone();
        } else if tab.proyecto == self.proyecto_activo {
            let (_, width) = ficha_width(&self.label_of(&tab), self.ui_advance);
            tab.grow = Some(Grow::birth(width, self.now));
        }
        self.tabs.push(tab);
        self.layout_changed = true;
        let t = self.tabs.len() - 1;
        self.activar(t);
        Ok(Some(t))
    }

    /// Una pestaña de «Sueltas» llamada `name`, en `cwd` (sin carpeta, en la casa) y en `lado` aunque «Sueltas» no
    /// tenga, con `texto` escrito sin Enter (P8): la que abre Ajustes → Lados para entrar a una cuenta o editar un
    /// `CLAUDE.md`. Con los ajustes al frente no se vería: la principal pasa al frente, como con la de un plugin.
    pub(crate) fn abrir_en_lado(
        &mut self,
        cwd: Option<PathBuf>,
        name: String,
        lado: Option<LadoId>,
        texto: &str,
    ) -> Task<Message> {
        let arbol = NodoGuardado::Leaf(cwd);
        match self.abrir_arbol_en(&arbol, ProyectoId::Sueltas, None, Some(name), None, lado) {
            Ok(Some(t)) => {
                self.escribir_sin_enter(self.tabs[t].focus, texto);
                match self.window_id.filter(|_| self.ajustes.enfocada) {
                    Some(principal) => iced::window::gain_focus(principal),
                    None => Task::none(),
                }
            }
            Ok(None) => Task::none(),
            Err(err) => self.no_se_abrio(&err),
        }
    }

    /// No se pudo abrir la shell de una pestaña nueva: el aviso en el pie o, si no hay ninguna pestaña, salir.
    pub(crate) fn no_se_abrio(&mut self, err: &str) -> Task<Message> {
        eprintln!("tsuba: no se pudo abrir la shell: {err}");
        if self.tabs.is_empty() {
            return self.quit();
        }
        self.inform(format!("no se pudo abrir la shell: {err}"), CONFIRM_WINDOW);
        Task::none()
    }

    /// Las pestañas de la medición: las `loaded` últimas corren `yes` y queda activa la primera, que no tiene
    /// carga. Con Cmd+Shift+[ (o Ctrl+Shift+Tab) se llega a la última, que sí.
    #[cfg(feature = "medir")]
    pub(crate) fn open_bench(&mut self, (tabs, loaded): (usize, usize)) -> Task<Message> {
        let size = self.grid_size(snap(self.body(), self.metrics.scale));
        for i in 0..tabs {
            let busy = i >= tabs - loaded;
            let command = busy.then(|| CommandSpec {
                program: "yes".into(),
                args: Vec::new(),
            });
            let id = self.take_id();
            if let Err(err) = self.spawn(id, size, None, command, None) {
                eprintln!("tsuba: la medición abrió {i} de {tabs} pestañas: {err}");
                break;
            }
            if busy && let Some(bench) = &mut self.bench {
                bench.loaded.push(id);
            }
            self.tabs.push(Tab::new(id, ProyectoId::Sueltas));
        }
        if self.tabs.is_empty() {
            return self.quit();
        }
        self.proyecto_activo = ProyectoId::Sueltas;
        self.activar(0);
        Task::none()
    }

    pub(crate) fn take_id(&mut self) -> PaneId {
        let id = self.next_pane;
        self.next_pane += 1;
        id
    }

    /// La carpeta de un panel: la que avisó con OSC 7 o, si no, la que dice el sistema.
    pub(crate) fn cwd_of(&self, id: PaneId) -> Option<PathBuf> {
        let slot = self.panes.get(&id)?;
        slot.pwd.clone().or_else(|| slot.pane.process_cwd())
    }

    /// Las pestañas del proyecto activo, las de la fila de fichas: sus índices en `tabs`, en orden.
    pub fn visibles(&self) -> Vec<usize> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.proyecto == self.proyecto_activo)
            .map(|(i, _)| i)
            .collect()
    }

    /// El lugar en la fila de la pestaña `t`; `None` si es de otro proyecto.
    pub(crate) fn en_fila(&self, t: usize) -> Option<usize> {
        self.visibles().iter().position(|&v| v == t)
    }

    /// El agente que corre en el panel `id`, por su programa en primer plano.
    pub(crate) fn agente_en(&self, id: PaneId) -> Option<Agente> {
        Agente::de(self.told.get(&id)?.1.as_deref()?)
    }

    /// El agente de la pestaña `tab`: el de su panel con foco y, si no tiene, el del primero que tenga.
    pub(crate) fn agente_de(&self, tab: &Tab) -> Option<Agente> {
        std::iter::once(tab.focus)
            .chain(tab.root.leaves())
            .find_map(|id| self.agente_en(id))
    }

    /// La ficha que queda lista para arrastrarse con este clic: la que tiene el mouse encima, que el mismo clic acaba de
    /// elegir. La × no la levanta (cierra al soltarla), y la que se renombra no se mueve.
    pub(crate) fn ficha_pulsada(&self, status: iced::event::Status) -> Option<Arrastre> {
        let r = self.hover?;
        let t = *self.visibles().get(r)?;
        let still = self.header_layout(&Growth::default());
        let x = *still.xs.get(r)?;
        let elegida = status == iced::event::Status::Captured && t == self.active;
        let en_la_cruz = sobre_la_cruz(&still, r, self.pointer, &self.chrome);
        (elegida && !en_la_cruz && self.renaming.is_none()).then(|| Arrastre {
            serie: self.tabs[t].serie,
            desde: self.pointer.x,
            agarre: self.pointer.x - x,
            levantada: false,
            movida: false,
        })
    }

    /// La ficha levantada: su lugar en la fila y el x donde se ve, bajo el mouse y sin salirse de la fila.
    pub(crate) fn levantada(&self, still: &Layout) -> Option<(usize, f32)> {
        let a = self.arrastre.filter(|a| a.levantada)?;
        let r = self
            .visibles()
            .iter()
            .position(|&t| self.tabs[t].serie == a.serie)?;
        let (first, last) = (*still.xs.first()?, still.xs.last()? + still.widths.last()?);
        let x = (self.pointer.x - a.agarre).min(last + ORILLA - still.widths.get(r)?);
        Some((r, x.max(first - ORILLA)))
    }

    /// Lleva la ficha que se arrastra con el mouse. Al tapar bastante de una vecina toma su lugar, y la vecina se aparta.
    /// Las de otros proyectos no se mueven.
    pub(crate) fn arrastrar_ficha(&mut self, x: f32) {
        let Some(a) = &mut self.arrastre else {
            return;
        };
        a.levantada |= (x - a.desde).abs() >= ARRASTRA;
        if !a.levantada {
            return;
        }
        loop {
            let still = self.header_layout(&Growth::default());
            let Some((r, x)) = self.levantada(&still) else {
                // Su pestaña se cerró.
                self.arrastre = None;
                return;
            };
            let derecha = x + still.widths[r];
            let tapa = |v: usize| Some((*still.xs.get(v)?, *still.widths.get(v)?));
            let con = if tapa(r + 1).is_some_and(|(x, w)| derecha > x + TOMA * w) {
                r + 1
            } else if r > 0 && tapa(r - 1).is_some_and(|(v, w)| x < v + (1.0 - TOMA) * w) {
                r - 1
            } else {
                return;
            };
            self.cambiar_fichas(r, con, &still);
            if let Some(a) = &mut self.arrastre {
                a.movida = true;
            }
        }
    }

    /// La pestaña activa cambia de lugar con la de ese `lado`, si hay: las dos llegan al suyo desde donde se veían.
    pub(crate) fn mover_pestana(&mut self, lado: Lado) {
        let still = self.header_layout(&Growth::default());
        let Some(r) = self.en_fila(self.active) else {
            return;
        };
        let con = match lado {
            Lado::Antes => r.checked_sub(1),
            Lado::Despues => Some(r + 1),
        };
        // Una que no cabe en la fila tampoco se cambia: no se vería a dónde fue.
        let Some(con) = con.filter(|&c| c.max(r) < still.xs.len()) else {
            return;
        };
        let hover = self.hover;
        let iba = self.tabs[self.active]
            .desvio
            .as_ref()
            .map_or(0.0, |d| d.at(self.now));
        self.cambiar_fichas(r, con, &still);
        self.hover = hover;
        self.renaming = None;
        self.layout_changed = true;
        if !self.reducir {
            let ahora = self.header_layout(&Growth::default());
            let desde = still.xs[r] + iba - ahora.xs[con];
            self.tabs[self.active].desvio = Some(Desvio::new(desde, self.now));
        }
    }

    /// Cambia de lugar las fichas `r` y `con` de la fila, que son vecinas. La de `con` llega al suyo desde donde se veía.
    fn cambiar_fichas(&mut self, r: usize, con: usize, still: &Layout) {
        let fila = self.visibles();
        let (a, b) = (fila[r], fila[con]);
        self.tabs.swap(a, b);
        if self.active == a {
            self.active = b;
        } else if self.active == b {
            self.active = a;
        }
        self.slid_to = self.active;
        // El mouse sigue sobre la misma ficha, en su lugar nuevo.
        self.hover = Some(con);
        if !self.reducir {
            let ahora = self.header_layout(&Growth::default());
            let vecina = &mut self.tabs[a];
            let iba = vecina.desvio.as_ref().map_or(0.0, |d| d.at(self.now));
            vecina.desvio = Some(Desvio::new(still.xs[con] + iba - ahora.xs[r], self.now));
        }
    }

    /// Suelta la ficha que se arrastraba: se acomoda en su lugar desde donde quedó. Dice si la fila cambió.
    pub(crate) fn soltar_ficha(&mut self) -> bool {
        let still = self.header_layout(&Growth::default());
        let levantada = self.levantada(&still);
        let movida = self.arrastre.take().is_some_and(|a| a.movida);
        if let Some((r, x)) = levantada.filter(|_| !self.reducir) {
            let t = self.visibles()[r];
            self.tabs[t].desvio = Some(Desvio::new(x - still.xs[r], self.now));
        }
        movida
    }

    /// `fila` como se ve en este instante: la ficha levantada bajo el mouse y las que van a su lugar, en camino. Da el
    /// lugar de la levantada.
    pub(crate) fn mover_fichas(&self, fila: &mut Layout) -> Option<usize> {
        let still = self.header_layout(&Growth::default());
        for (x, &t) in fila.xs.iter_mut().zip(&self.visibles()) {
            *x += self.tabs[t].desvio.as_ref().map_or(0.0, |d| d.at(self.now));
        }
        let (r, x) = self.levantada(&still)?;
        *fila.xs.get_mut(r)? = x;
        Some(r)
    }

    /// Elegir la ficha `i` de la fila (un clic, ⌘1–9), aunque sea la misma, termina el renombrado: el `text_input` ya
    /// perdió el foco.
    pub fn select_tab(&mut self, i: usize) {
        self.renaming = None;
        if let Some(&t) = self.visibles().get(i) {
            self.activar(t);
        }
    }

    /// Elige la pestaña `t` de `tabs`; si es de otro proyecto, la fila cambia a él (`mudar`). Termina el renombrado.
    pub(crate) fn activar(&mut self, t: usize) {
        self.renaming = None;
        let Some(tab) = self.tabs.get(t) else {
            return;
        };
        if tab.proyecto != self.proyecto_activo {
            let proyecto = tab.proyecto.clone();
            self.mudar(proyecto);
        }
        self.active = t;
        self.sync();
    }

    /// La fila cambia a `id`, en su pestaña de la última vez (o la primera, si esa ya se cerró), y `id` se toca en la
    /// lista: es un cambio pedido (un clic en su cara). Un proyecto sin pestañas no se elige: se abre con `abrir_en`.
    pub fn cambiar_proyecto(&mut self, id: ProyectoId) -> Task<Message> {
        if let Some(t) = self.activa_de(&id) {
            self.activar(t);
            self.tocar(&id, None);
        }
        Task::none()
    }

    /// La pestaña que se elige al volver a `id`: la que estaba activa al dejarlo, si sigue; si no, la primera.
    fn activa_de(&self, id: &ProyectoId) -> Option<usize> {
        let de = |t: &Tab| &t.proyecto == id;
        let ultima = self.activas.get(id).and_then(|pane| {
            self.tabs
                .iter()
                .position(|t| de(t) && t.root.leaves().contains(pane))
        });
        ultima.or_else(|| self.tabs.iter().position(de))
    }

    /// El proyecto activo pasa a `id`, con la transición de las fichas (spec 6.3): las de la fila que se va se encogen
    /// en su lugar, delante, y las de `id` nacen tras ellas; la pastilla se desliza a la activa (`settle`). La pestaña
    /// activa del que se va queda anotada para volver a ella, y su Mesa se guarda (`mesa::guardar`, P2).
    ///
    /// `id` no se toca en la lista: el cambio que cierra la última pestaña de un proyecto no es un uso, y si se cae la
    /// sesión se cierran todas, una por una. Lo tocan quienes cambian a pedido (`cambiar_proyecto`, la paleta) o abren
    /// una pestaña (`open_tab`).
    fn mudar(&mut self, id: ProyectoId) {
        crate::mesa::guardar(self, &self.proyecto_activo.clone());
        if let Some(tab) = self.tabs.get(self.active)
            && tab.proyecto == self.proyecto_activo
        {
            self.activas.insert(self.proyecto_activo.clone(), tab.focus);
        }
        self.renaming = None;
        self.hover = None;
        // Las que ya se iban, entre las de la fila que se va: todas quedan delante de la fila nueva, en su orden.
        let still = self.header_layout(&Growth::default());
        let fila = self.visibles();
        let mut gone = std::mem::take(&mut self.leaving).into_iter().peekable();
        let mut leaving = Vec::new();
        for (r, (text, &width)) in still.texts.into_iter().zip(&still.widths).enumerate() {
            while let Some(l) = gone.next_if(|l| l.slot <= r) {
                leaving.push(l);
            }
            let grow = match self.tabs[fila[r]].grow.take() {
                Some(birth) => birth.turn(width, self.now),
                None => Grow::death(width, self.now),
            };
            leaving.push(Leaving {
                slot: 0,
                text,
                grow,
            });
        }
        leaving.extend(gone);
        for l in &mut leaving {
            l.slot = 0;
        }
        self.leaving = leaving;
        self.proyecto_activo = id.clone();
        let still = self.header_layout(&Growth::default());
        for (&t, &width) in self.visibles().iter().zip(&still.widths) {
            self.tabs[t].grow = Some(Grow::birth(width, self.now));
        }
        // El panel fijo de otro proyecto sigue al nuevo, como con un clic en su cara (R11), aunque el cambio venga de
        // otro lado (⌘W en la última pestaña); en «Sueltas», que no tiene panel, se cierra. Lo lee `App::update`
        // (`leer_panel_nuevo`).
        if matches!(self.layers.top(), Some(Layer::Proyecto(de)) if *de != id) {
            if id == ProyectoId::Sueltas {
                self.layers.close(self.now);
            } else {
                self.panel_rama = None;
                self.layers.open(Layer::Proyecto(id), self.now);
            }
        }
    }

    /// `id` se usó ahora: se abrió una pestaña en él o se cambió a él a pedido. Con el `origin` que se leyó, si se
    /// leyó.
    pub(crate) fn tocar(&mut self, id: &ProyectoId, origin: Option<String>) {
        let ahora = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if *id != ProyectoId::Sueltas {
            self.proyectos.tocar(id, origin, ahora);
            self.proyectos_changed = true;
        }
    }

    /// El proyecto abierto más reciente: el que tiene pestañas y el `usado` más alto en la lista (Ruling R14); si
    /// empatan, el de la primera pestaña. «Sueltas», que no está en la lista, cuenta como el más viejo.
    fn mas_reciente(&self) -> Option<ProyectoId> {
        let usado = |id: &ProyectoId| {
            self.proyectos
                .todos
                .iter()
                .find(|p| &p.id == id)
                .map_or(0, |p| p.usado)
        };
        let mut best: Option<(&ProyectoId, u64)> = None;
        for tab in &self.tabs {
            let u = usado(&tab.proyecto);
            if best.is_none_or(|(_, b)| u > b) {
                best = Some((&tab.proyecto, u));
            }
        }
        best.map(|(id, _)| id.clone())
    }

    /// La × de una ficha: cierra todos los paneles de la pestaña que tiene a `pane`; si ya no está en ninguna, nada.
    /// Si alguno corre un programa, pide confirmar una sola vez por la pestaña, como `ClosePane`: la misma × otra vez
    /// antes de que venza el aviso.
    pub fn close_tab(&mut self, pane: PaneId) -> Task<Message> {
        let now = Instant::now();
        let Some(tab) = self.tabs.iter().find(|t| t.root.leaves().contains(&pane)) else {
            return Task::none();
        };
        // El panel con foco se cierra al final: la etiqueta de la ficha es la suya, y la ficha que se encoge debe decir
        // lo que se veía.
        let mut leaves = tab.root.leaves();
        leaves.sort_by_key(|&id| id == tab.focus);
        let confirmed = self.notice.as_ref().is_some_and(|n| {
            now < n.until && matches!(n.pending, Pending::CloseTab(id) if leaves.contains(&id))
        });
        let busy = leaves
            .iter()
            .find_map(|id| self.panes.get(id).and_then(|s| s.pane.busy()));
        match busy {
            Some(name) if !confirmed => {
                self.notice = Some(Notice {
                    text: format!("corre {name} · × otra vez para cerrar"),
                    pending: Pending::CloseTab(tab.focus),
                    until: now + CONFIRM_WINDOW,
                    action: None,
                });
            }
            _ => {
                if confirmed {
                    self.notice = None;
                }
                for id in leaves {
                    self.close(id);
                }
                if self.tabs.is_empty() {
                    return self.quit();
                }
                self.sync();
            }
        }
        Task::none()
    }

    /// Quita el panel: su proceso muere con él si seguía vivo, y lo que esperaba a su shell se pierde. El árbol se colapsa; sin hojas, la pestaña se
    /// cierra en este mismo mensaje y su ficha se queda solo para encogerse (`Leaving`). El foco pasa a un vecino. Si
    /// era la última pestaña del proyecto activo, la fila pasa al proyecto abierto más reciente (`mas_reciente`).
    pub fn close(&mut self, id: PaneId) {
        self.pane_closed(id);
        self.por_escribir.remove(&id);
        self.copia_pedida.remove(&id);
        self.layout_changed = true;
        if let Some(slot) = self.panes.get(&id) {
            slot.pane.close();
        }
        let Some(t) = self.tabs.iter().position(|t| t.root.leaves().contains(&id)) else {
            self.panes.remove(&id);
            return;
        };
        // Si con este panel se va la pestaña, su ficha se mide antes de quitarlo, con la etiqueta que se ve: el texto
        // y el ancho entero, que la ficha que nacía ya mostraba aunque la etiqueta cambiara mientras crecía. Una ficha
        // oculta, o de otro proyecto, no se ve irse. También cuántas se veían, para saber cuáles deja ver.
        let fila = self.en_fila(t);
        let (ficha, shown) = match fila {
            Some(r) if self.tabs[t].root.leaves() == [id] => {
                let still = self.header_layout(&Growth::default());
                let ficha = still
                    .texts
                    .get(r)
                    .cloned()
                    .zip(still.widths.get(r).copied());
                (ficha, still.xs.len())
            }
            _ => (None, 0),
        };
        self.panes.remove(&id);
        let body = self.cuerpo();
        let tab = &mut self.tabs[t];
        let next = [Toward::Left, Toward::Up, Toward::Right, Toward::Down]
            .into_iter()
            .find_map(|toward| tab.root.neighbor(body, id, toward));
        if tab.root.remove(id) {
            if tab.focus == id {
                tab.focus = next.unwrap_or_else(|| tab.root.leaves()[0]);
                tab.zoom = false;
            }
            return;
        }
        let was_active = t == self.active;
        let tab = self.tabs.remove(t);
        self.renaming = None;
        // Los índices de la derecha se corrieron: la ficha bajo el mouse ya no es la misma.
        self.hover = None;
        if t < self.active {
            self.active -= 1;
        }
        // La activa que se cerró: la de su derecha en la fila toma su lugar, o la de su izquierda si era la última.
        let quedan = self.visibles();
        if was_active && let (Some(r), Some(&last)) = (fila, quedan.last()) {
            self.active = quedan.get(r).copied().unwrap_or(last);
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        if let (Some(r), Some((text, width))) = (fila, ficha) {
            let grow = match tab.grow {
                Some(birth) => birth.turn(width, self.now),
                None => Grow::death(width, self.now),
            };
            self.leave(r, text, grow);
            // Las que estaban ocultas y ahora caben nacen mientras esta se encoge, con la misma curva: la fila no se
            // sale ni salta. Con los lugares ya corridos, las ocultas empiezan en `shown - 1`.
            let still = self.header_layout(&Growth::default());
            let from = shown.saturating_sub(1);
            for (&t, &width) in quedan.iter().zip(&still.widths).skip(from) {
                self.tabs[t].grow = Some(Grow::birth(width, self.now));
            }
        }
        // Sin pestañas en el proyecto activo, la fila pasa al más reciente de los que quedan, en su pestaña de la
        // última vez; la ficha que se encoge queda delante de las que nacen.
        if quedan.is_empty()
            && let Some(id) = self.mas_reciente()
            && let Some(t) = self.activa_de(&id)
        {
            self.activas.remove(&tab.proyecto);
            self.activar(t);
        }
    }

    /// La ficha de la pestaña `t`, que se acaba de cerrar, se queda en su lugar a encogerse. Las que ya se iban a su
    /// derecha bajan un lugar, como las pestañas.
    fn leave(&mut self, t: usize, text: String, grow: Grow) {
        let at = self
            .leaving
            .iter()
            .position(|l| l.slot > t)
            .unwrap_or(self.leaving.len());
        for l in &mut self.leaving[at..] {
            l.slot -= 1;
        }
        self.leaving.insert(
            at,
            Leaving {
                slot: t,
                text,
                grow,
            },
        );
    }

    /// Tras cada mensaje: suelta las fichas que terminaron de nacer o de irse, apunta el marco (`apuntar_el_marco`) y
    /// lleva la pastilla a la ficha activa de la fila ya quieta. La pastilla se desliza si cambió la ficha activa, si
    /// alguna ficha nace o se va, o si ya se movía (nunca salta a medio camino). Cualquier otro cambio de la fila, como
    /// una etiqueta nueva o el renombrado, mueve las fichas al instante, y la pastilla va con ellas.
    ///
    /// Una ficha oculta (`header::layout`) no tiene campo ni pastilla: si es la que se renombra, el renombrado
    /// termina; si es la activa, no hay pastilla hasta que vuelva a verse.
    pub(crate) fn settle(&mut self) {
        let now = self.now;
        for tab in &mut self.tabs {
            if tab.grow.as_ref().is_some_and(|g| g.done(now)) {
                tab.grow = None;
            }
            if tab.desvio.as_ref().is_some_and(|d| d.done(now)) {
                tab.desvio = None;
            }
        }
        self.leaving.retain(|l| !l.grow.done(now));

        let mut still = self.header_layout(&Growth::default());
        let hidden =
            |t: usize| t < self.tabs.len() && self.en_fila(t).is_none_or(|r| r >= still.xs.len());
        if self.renaming.as_ref().is_some_and(|(t, _)| hidden(*t)) {
            self.renaming = None;
            still = self.header_layout(&Growth::default());
        }
        self.apuntar_el_marco(&still);
        let shown = self
            .en_fila(self.active)
            .and_then(|r| still.xs.get(r).zip(still.widths.get(r)));
        let Some((&x, &w)) = shown else {
            self.slide = None;
            return;
        };
        // La forma va pegada a la ficha que se arrastra.
        if let Some((r, x)) = self.levantada(&still)
            && self.en_fila(self.active) == Some(r)
        {
            self.slide = Some(Slide::new(x, w));
            return;
        }
        let glides = self.active != self.slid_to || self.growing() || self.acomodando();
        self.slid_to = self.active;
        match &mut self.slide {
            Some(slide) if glides || slide.moving(now) => slide.go(x, w, now),
            _ => self.slide = Some(Slide::new(x, w)),
        }
    }

    /// El marco va a la ficha que tiene el mouse encima, en la fila quieta `still`. Sobre la activa se funde, como en el
    /// boceto (`.fichas:has(.ficha[aria-selected]:hover) .marco`), y con una ficha levantada no hay marco. Apretar una
    /// ficha la elige en ese momento (`on_press`): el marco se funde mientras llega la placa, sin presionado propio.
    fn apuntar_el_marco(&mut self, still: &Layout) {
        let apuntada = self
            .hover
            .filter(|_| self.levantada(still).is_none())
            .and_then(|r| Some((r, *still.xs.get(r)?, *still.widths.get(r)?)));
        let hacia = match apuntada {
            // Con Ajustes al frente la activa se ve como las demás, y el marco la enciende igual.
            Some((r, ..)) if !self.ajustes.enfocada && self.en_fila(self.active) == Some(r) => {
                Hacia::LaActiva
            }
            _ if self.growing() || self.acomodando() => Hacia::ConLaFila,
            _ => Hacia::Ella,
        };
        self.marco.apunta(apuntada, hacia, self.now, self.reducir);
    }

    /// Si alguna ficha va a un lugar nuevo de la fila.
    fn acomodando(&self) -> bool {
        self.tabs.iter().any(|t| t.desvio.is_some())
    }

    /// Si alguna ficha nace o se va.
    fn growing(&self) -> bool {
        !self.leaving.is_empty() || self.tabs.iter().any(|t| t.grow.is_some())
    }

    /// Si algo del encabezado se mueve o alguna capa se funde en `now`: mientras tanto se piden cuadros.
    pub(crate) fn moving(&self) -> bool {
        self.growing()
            || self.acomodando()
            || self.slide.as_ref().is_some_and(|s| s.moving(self.now))
            || self.marco.moving(self.now)
            || self.layers.moving(self.now)
            || self.aviso_moving()
            || self.partidas_moving()
            || self.registro_moving()
            || self.pagina_moviendo()
            || self.ajustes.moviendo(self.now)
            || self.agentes_moving()
    }
}

/// Lo que hace el hilo de `abrir_en`: ubica `dir` y lee el `origin` de su proyecto. `texto` pasa tal cual. Lee git:
/// nunca en el hilo de la interfaz.
pub(crate) fn ubicada(dir: PathBuf, texto: Option<String>) -> Message {
    let (ubicacion, origin) = ubicar_con_origin(&dir);
    Message::Ubicada {
        dir,
        ubicacion,
        origin,
        texto,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::layout::Dir;
    use crate::look::{LENTO, MEDIO, ease};

    /// Una app con pestañas sin paneles (sin PTY), con estos nombres y `active` activa, y el contorno ya en ella.
    pub(crate) fn with_tabs(names: &[&str], active: usize) -> App {
        let mut app = app();
        for (n, name) in names.iter().enumerate() {
            let id = 100 + n as PaneId;
            let mut tab = Tab::new(id, ProyectoId::Sueltas);
            tab.name = Some((*name).to_owned());
            app.tabs.push(tab);
        }
        let _ = app.update(Message::SelectTab(active));
        app
    }

    fn names(app: &App) -> Vec<&str> {
        app.tabs.iter().filter_map(|t| t.name.as_deref()).collect()
    }

    fn leaving(app: &App) -> Vec<(usize, &str)> {
        app.leaving
            .iter()
            .map(|l| (l.slot, l.text.as_str()))
            .collect()
    }

    /// Dónde está el contorno ahora y dónde termina, contra la ficha activa de la fila quieta.
    fn outline(app: &App) -> ((f32, f32), (f32, f32), (f32, f32)) {
        let slide = app.slide.as_ref().expect("hay contorno");
        let still = app.header_layout(&Growth::default());
        let active = (still.xs[app.active], still.widths[app.active]);
        (slide.at(app.now), slide.at(app.now + MEDIO), active)
    }

    #[test]
    fn close_tab_before_the_active_one() {
        let mut app = with_tabs(&["a", "b", "c", "d"], 2);
        app.hover = Some(3);
        let (was, _, _) = outline(&app);
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(names(&app), ["b", "c", "d"]);
        assert_eq!(app.active, 1, "sigue en «c»");
        assert_eq!(app.hover, None);
        assert_eq!(leaving(&app), [(0, "a")]);
        // El contorno sale de donde estaba y termina en «c», que se corre a la izquierda mientras «a» se encoge.
        let (now, end, active) = outline(&app);
        assert_eq!(now, was);
        assert_eq!(end, active);
        assert!(app.moving());
    }

    #[test]
    fn close_the_active_tab() {
        let mut app = with_tabs(&["a", "bbbb", "c"], 1);
        let (was, _, _) = outline(&app);
        let _ = app.update(Message::CloseTab(101));
        assert_eq!(names(&app), ["a", "c"]);
        assert_eq!(app.active, 1, "la de la derecha toma su lugar");
        assert_eq!(leaving(&app), [(1, "bbbb")]);
        // El mismo índice, pero otra ficha y otro ancho: el contorno se desliza desde «bbbb», no salta.
        let (now, end, active) = outline(&app);
        assert_eq!(now, was);
        assert_eq!(end, active);
        assert_ne!(end, was);
        assert!(app.moving());
    }

    #[test]
    fn close_the_last_tab() {
        let mut app = with_tabs(&["a", "b", "c"], 2);
        let _ = app.update(Message::CloseTab(102));
        assert_eq!(names(&app), ["a", "b"]);
        assert_eq!(app.active, 1, "pasa a la de la izquierda");
        assert_eq!(leaving(&app), [(2, "c")]);
        let (_, end, active) = outline(&app);
        assert_eq!(end, active);
    }

    #[test]
    fn close_tab_ends_the_rename() {
        let mut app = with_tabs(&["a", "b", "c"], 2);
        app.renaming = Some((2, "nuevo".to_owned()));
        app.hover = Some(1);
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(
            app.renaming, None,
            "el índice que se renombraba ya es otra pestaña"
        );
        assert_eq!(app.hover, None);
        assert_eq!(app.active, 1);
        assert_eq!(leaving(&app), [(0, "a")]);
    }

    #[test]
    fn close_tab_of_an_unknown_pane_does_nothing() {
        let mut app = with_tabs(&["a", "b"], 1);
        app.renaming = Some((1, "x".to_owned()));
        app.hover = Some(0);
        // El marco ya está entero en la ficha 0, la que tiene el mouse encima.
        let (x, w) = quieta(&app, 0);
        app.marco
            .apunta(Some((0, x, w)), Hacia::Ella, app.now, true);
        let _ = app.update(Message::CloseTab(999));
        assert_eq!(names(&app), ["a", "b"]);
        assert_eq!(app.active, 1);
        assert_eq!(app.renaming, Some((1, "x".to_owned())));
        assert_eq!(app.hover, Some(0));
        assert!(app.leaving.is_empty());
        assert!(!app.moving());
    }

    #[test]
    fn close_tab_follows_its_pane_not_its_index() {
        let mut app = with_tabs(&["a", "b", "c"], 2);
        // La × de «c» se pulsa, pero antes llega un despertar que cierra «a», cuya shell salió: los índices se
        // corren y «c» ya es la 1. La × cierra «c», no la que quedó en el índice 2 ni la que ahora es la 1 por error.
        app.close(100);
        let _ = app.update(Message::CloseTab(102));
        assert_eq!(names(&app), ["b"]);
        // El panel puede no ser el del foco: cualquier panel de la pestaña la cierra entera.
        let mut app = with_tabs(&["a", "b"], 0);
        app.tabs[1].root.split(101, Dir::Right, 200);
        app.tabs[1].focus = 200;
        let _ = app.update(Message::CloseTab(101));
        assert_eq!(names(&app), ["a"]);
    }

    #[test]
    fn leaving_fichas_keep_their_order_and_go_away() {
        let mut app = with_tabs(&["a", "b", "c", "d"], 3);
        // «b» y luego «c», que quedó en su lugar: las dos van antes de «d», «b» primero.
        let _ = app.update(Message::CloseTab(101));
        let _ = app.update(Message::CloseTab(102));
        assert_eq!(leaving(&app), [(1, "b"), (1, "c")]);
        // Ahora «a»: va antes de las dos, que bajan un lugar con las pestañas.
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(names(&app), ["d"]);
        assert_eq!(leaving(&app), [(0, "a"), (0, "b"), (0, "c")]);
        // Terminado el encogimiento, ya no quedan, nada se mueve y el contorno está en «d».
        let _ = app.update(Message::Frame(app.now + MEDIO));
        assert!(app.leaving.is_empty());
        assert!(!app.moving());
        let (now, _, active) = outline(&app);
        assert_eq!(now, active);
    }

    #[test]
    fn closing_a_newborn_shrinks_from_where_it_was() {
        let mut app = with_tabs(&["a", "b"], 1);
        let full = app.header_layout(&Growth::default()).widths[1];
        app.tabs[1].grow = Some(Grow::birth(
            full,
            Instant::now() - Duration::from_millis(60),
        ));
        let _ = app.update(Message::CloseTab(101));
        let width = app.leaving[0].grow.at(app.now);
        assert!(width > 0.0 && width < full, "{width} de {full}");

        // La etiqueta cambió mientras nacía: la fila la mostraba con su ancho de ahora, y desde ahí se encoge.
        let mut app = with_tabs(&["a", "b"], 1);
        let born = Instant::now() - Duration::from_millis(60);
        app.tabs[1].grow = Some(Grow::birth(full, born));
        app.tabs[1].name = Some("una etiqueta mucho más larga".to_owned());
        let wider = app.header_layout(&Growth::default()).widths[1];
        assert!(wider > full);
        let _ = app.update(Message::CloseTab(101));
        let seen = wider * Grow::birth(wider, born).share(app.now);
        let width = app.leaving[0].grow.at(app.now);
        assert!((width - seen).abs() < 1e-3, "{width} contra {seen}");
    }

    #[test]
    fn a_new_label_moves_the_outline_at_once() {
        let mut app = with_tabs(&["a", "b"], 1);
        // Una etiqueta más larga antes de la activa: la ficha activa se corre al instante, y el contorno con ella.
        app.tabs[0].name = Some("una etiqueta larga".to_owned());
        let _ = app.update(Message::Expire);
        let (now, _, active) = outline(&app);
        assert_eq!(now, active);
        assert!(!app.moving());
        // Cambiar de ficha sí se desliza.
        let _ = app.update(Message::SelectTab(0));
        assert!(app.moving());
        let (_, end, active) = outline(&app);
        assert_eq!(end, active);
    }

    /// Tantas pestañas que no caben ni en el mínimo.
    fn crowded() -> Vec<String> {
        (0..40).map(|i| format!("pestaña {i}")).collect()
    }

    #[test]
    fn a_hidden_active_tab_has_no_outline() {
        let names = crowded();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut app = with_tabs(&names, 0);
        let shown = app.header_layout(&Growth::default()).xs.len();
        assert!(shown < names.len(), "{shown}");
        assert!(app.slide.is_some());
        // La última está oculta: nada apunta fuera de la fila.
        let _ = app.update(Message::SelectTab(names.len() - 1));
        assert!(app.slide.is_none());
        // De vuelta a una que se ve, el contorno aparece en ella.
        let _ = app.update(Message::SelectTab(1));
        let (now, _, active) = outline(&app);
        assert_eq!(now, active);
    }

    #[test]
    fn hidden_fichas_neither_rename_nor_leave() {
        let names = crowded();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut app = with_tabs(&names, 0);
        let last = names.len() - 1;
        // El renombrado de una ficha oculta termina: no hay campo donde escribir.
        app.renaming = Some((last, "x".to_owned()));
        let _ = app.update(Message::Expire);
        assert_eq!(app.renaming, None);
        // Una oculta que se cierra no se ve irse.
        let _ = app.update(Message::CloseTab(100 + last as PaneId));
        assert_eq!(app.tabs.len(), last);
        assert!(app.leaving.is_empty());
        // Una que se ve, sí.
        let _ = app.update(Message::CloseTab(100));
        assert_eq!(leaving(&app).len(), 1);
    }

    #[test]
    fn closing_the_last_visible_ficha_reveals_the_next() {
        let names = crowded();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let shown = with_tabs(&names, 0)
            .header_layout(&Growth::default())
            .xs
            .len();
        let last = shown - 1;
        let mut app = with_tabs(&names, last);
        let right = app.chrome.header.w - crate::chrome::INSET;
        let _ = app.update(Message::CloseTab(100 + last as PaneId));
        // La activa es ahora la que estaba oculta: nace mientras la otra se encoge.
        assert_eq!(app.active, last);
        assert!(app.tabs[last].grow.is_some());
        assert_eq!(leaving(&app).len(), 1);
        // En cada cuadro la activa se dibuja, la fila no se sale y el contorno va a donde está ella en la fila quieta.
        let start = app.now;
        for k in 1..=10 {
            let _ = app.update(Message::Frame(start + MEDIO * k / 10));
            let row = app.header_layout(&app.growth());
            assert_eq!(row.xs.len(), shown, "cuadro {k}");
            assert!(row.add_x + 40.0 <= right + 1e-3, "cuadro {k}");
            let (_, end, active) = outline(&app);
            assert_eq!(end, active, "cuadro {k}");
        }
        // Y los cuadros paran.
        assert!(app.leaving.is_empty());
        assert!(!app.moving());
        let (now, _, active) = outline(&app);
        assert_eq!(now, active);
    }

    // --- Proyectos ---

    fn repo_id(name: &str) -> ProyectoId {
        ProyectoId::Repo(PathBuf::from(format!("/x/{name}")))
    }

    /// Una app con pestañas sin paneles (sin PTY) en varios proyectos: cada una con su nombre y su proyecto, en ese
    /// orden. La fila es la del proyecto de `active`, ya quieta, como si hubiera abierto ahí.
    pub(crate) fn with_projects(tabs: &[(&str, &ProyectoId)], active: usize) -> App {
        let mut app = app();
        for (n, (name, proyecto)) in tabs.iter().enumerate() {
            let mut tab = Tab::new(100 + n as PaneId, (*proyecto).clone());
            tab.name = Some((*name).to_owned());
            app.tabs.push(tab);
        }
        app.proyecto_activo = tabs[active].1.clone();
        app.activar(active);
        let _ = app.update(Message::Expire);
        app
    }

    /// La app ya puede despertar y sabe que sus paneles son locales: abre shells de verdad.
    pub(crate) fn ready(app: &mut App) {
        let (tx, _rx) = iced::futures::channel::mpsc::unbounded();
        let _ = app.update(Message::WakerReady(tx));
    }

    /// Los nombres de las fichas de la fila quieta.
    fn row(app: &App) -> Vec<String> {
        app.header_layout(&Growth::default()).texts
    }

    #[test]
    fn new_tabs_join_the_active_project() {
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a), ("s", &ProyectoId::Sueltas)], 0);
        ready(&mut app);
        // ⌘T: la pestaña nueva es de A, aunque su shell nazca en la casa, fuera de A.
        let _ = app.action(crate::bindings::Action::NewTab);
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.active, 2);
        assert_eq!(app.tabs[2].proyecto, a);
        assert_eq!(app.proyecto_activo, a);
        assert_eq!(app.visibles(), vec![0, 2]);
        // Nace en la fila, y A se tocó en la lista.
        assert!(app.tabs[2].grow.is_some());
        assert!(app.proyectos.todos.iter().any(|p| p.id == a && p.usado > 0));
    }

    #[test]
    fn a_new_tab_in_a_worktree_keeps_its_branch() {
        let a = repo_id("a");
        let mut app = with_projects(&[("a1", &a), ("s", &ProyectoId::Sueltas)], 0);
        app.tabs[0].name = None;
        app.tabs[0].rama = Some("feat/x".into());
        ready(&mut app);
        // ⌘T en la pestaña de un worktree: la nueva es del mismo proyecto y lleva su rama por nombre (Ruling R15).
        let _ = app.action(crate::bindings::Action::NewTab);
        assert_eq!(app.active, 2);
        let tab = &app.tabs[2];
        assert_eq!(tab.proyecto, a);
        assert_eq!(tab.rama.as_deref(), Some("feat/x"));
        assert_eq!(app.label_of(tab), "feat/x");
        // Una división se queda en la misma pestaña, con su rama.
        app.split(Dir::Right);
        assert_eq!(app.tabs[2].root.leaves().len(), 2);
        assert_eq!(app.label_of(&app.tabs[2]), "feat/x");
        // Desde una pestaña sin rama, la nueva tampoco lleva.
        let _ = app.update(Message::SelectTab(0));
        let _ = app.update(Message::SelectTab(1));
        let _ = app.cambiar_proyecto(ProyectoId::Sueltas);
        let _ = app.action(crate::bindings::Action::NewTab);
        assert_eq!(app.tabs.last().unwrap().rama, None);
    }

    #[test]
    fn a_tab_keeps_its_project_after_cd() {
        use crate::backend::tests::eventually;
        use crate::proyecto::tests::{TempDir, repo};

        let tmp = TempDir::new();
        let (a, b) = (repo(&tmp, "a"), repo(&tmp, "b"));
        let mut app = app();
        ready(&mut app);
        // Una pestaña abierta en A cuyo programa avisa con OSC 7 que está en B.
        let script = format!(r"printf '\033]7;file://{}\007'; exec cat", b.display());
        let id = app.take_id();
        let size = app.grid_size(app.body());
        let command = tsuba_term::CommandSpec {
            program: "sh".into(),
            args: vec!["-c".into(), script],
        };
        app.spawn(id, size, Some(a.clone()), Some(command), None)
            .unwrap();
        app.tabs.push(Tab::new(id, ProyectoId::Repo(a.clone())));
        app.activar(app.tabs.len() - 1);
        let en_a = ProyectoId::Repo(a);
        assert_eq!(app.proyecto_activo, en_a);
        let fila = app.visibles();
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            app.panes[&id].pwd.as_deref() == Some(b.as_path())
        }));
        // La pestaña sigue en A y la fila no cambia.
        assert_eq!(app.tabs[app.active].proyecto, en_a);
        assert_eq!(app.proyecto_activo, en_a);
        assert_eq!(app.visibles(), fila);
        // Dividirla hacia B tampoco: el panel nuevo nace en B, dentro de la misma pestaña de A.
        app.split(Dir::Right);
        let tab = &app.tabs[app.active];
        assert_eq!(tab.root.leaves().len(), 2);
        assert_eq!(app.cwd_of(tab.focus).as_deref(), Some(b.as_path()));
        assert_eq!(tab.proyecto, en_a);
        assert_eq!(app.visibles(), fila);
    }

    /// Una pestaña de «Sueltas», con shell de verdad, cuyo programa avisa con OSC 7 que está en `dir`; ya en `dir`.
    fn suelta_en(app: &mut App, dir: &std::path::Path) -> PaneId {
        use crate::backend::tests::eventually;

        let script = format!(r"printf '\033]7;file://{}\007'; exec cat", dir.display());
        let id = app.take_id();
        let size = app.grid_size(app.body());
        let command = tsuba_term::CommandSpec {
            program: "sh".into(),
            args: vec!["-c".into(), script],
        };
        app.spawn(id, size, None, Some(command), None).unwrap();
        app.tabs.push(Tab::new(id, ProyectoId::Sueltas));
        app.activar(app.tabs.len() - 1);
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            app.panes[&id].pwd.as_deref() == Some(dir)
        }));
        id
    }

    #[test]
    fn a_new_tab_from_sueltas_inside_a_repo_joins_that_repo() {
        use crate::proyecto::tests::{TempDir, repo};

        let tmp = TempDir::new();
        let nuevo = repo(&tmp, "nuevo");
        let mut app = app();
        ready(&mut app);
        assert_eq!(
            app.tabs[0].proyecto,
            ProyectoId::Sueltas,
            "la primera (Ruling R16)"
        );
        // Otra de «Sueltas» que ya hizo `cd` a un repo que la lista no conoce.
        suelta_en(&mut app, &nuevo);
        assert_eq!(app.proyecto_activo, ProyectoId::Sueltas);
        // ⌘T no hereda «Sueltas»: ubica la carpeta en un hilo (Ruling R22).
        let ubicar = app.action(crate::bindings::Action::NewTab);
        assert_eq!(ubicar.units(), 1);
        assert_eq!(app.tabs.len(), 2);
        // Lo que vuelve del hilo abre la pestaña en el proyecto del repo, la fila cambia a él y entra a la lista.
        let _ = app.update(ubicada(nuevo.clone(), None));
        assert_eq!(app.tabs.len(), 3);
        let proyecto = ProyectoId::Repo(nuevo.clone());
        assert_eq!(app.tabs[app.active].proyecto, proyecto);
        assert_eq!(app.cwd_of(app.tabs[app.active].focus), Some(nuevo));
        assert_eq!(app.proyecto_activo, proyecto);
        assert_eq!(app.visibles(), vec![2]);
        assert!(
            app.proyectos
                .todos
                .iter()
                .any(|p| p.id == proyecto && p.usado > 0)
        );
        let riel: Vec<ProyectoId> = crate::rail::caras_del_riel(&app)
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(riel, [proyecto, ProyectoId::Sueltas]);
    }

    #[test]
    fn a_new_tab_from_sueltas_outside_a_repo_stays_in_sueltas() {
        use crate::proyecto::tests::TempDir;

        let tmp = TempDir::new();
        let fuera = tmp.dir("fuera");
        let mut app = app();
        ready(&mut app);
        suelta_en(&mut app, &fuera);
        let ubicar = app.action(crate::bindings::Action::NewTab);
        assert_eq!(ubicar.units(), 1);
        let _ = app.update(ubicada(fuera.clone(), None));
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.tabs[app.active].proyecto, ProyectoId::Sueltas);
        assert_eq!(app.cwd_of(app.tabs[app.active].focus), Some(fuera));
        assert_eq!(app.proyecto_activo, ProyectoId::Sueltas);
        assert_eq!(app.visibles(), vec![0, 1, 2]);
    }

    #[test]
    fn the_row_shows_only_the_active_project() {
        use crate::header::tests::{px, render};
        use crate::header::{PILL_H, PILL_Y};

        crate::palette::tests::space_mono();
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(
            &[("a1", &a), ("b1", &b), ("a2", &a), ("b2", &b), ("b3", &b)],
            1,
        );
        assert_eq!(app.visibles(), vec![1, 3, 4]);
        assert_eq!(row(&app), ["b1", "b2", "b3"]);
        // ⌘2 va a la 2.ª de B, no a la 2.ª de todas.
        let _ = app.action(crate::bindings::Action::GoToTab(2));
        assert_eq!(app.active, 3);
        // ⌘4 no existe en la fila de B: nada cambia.
        let _ = app.action(crate::bindings::Action::GoToTab(4));
        assert_eq!(app.active, 3);
        // La pestaña siguiente da la vuelta dentro de B.
        let _ = app.action(crate::bindings::Action::NextTab);
        assert_eq!(app.active, 4);
        let _ = app.action(crate::bindings::Action::NextTab);
        assert_eq!(app.active, 1);
        // En la paleta, la tecla de cada pestaña es la de su lugar en la fila; las de A no tienen.
        let notes: Vec<String> = app
            .finder_entries()
            .into_iter()
            .filter(|e| matches!(e.does, crate::finder::Does::Pane(_)))
            .map(|e| e.note)
            .collect();
        let key = |n| crate::input::shortcut(app.os, crate::bindings::Action::GoToTab(n));
        assert_eq!(notes, ["", key(1), "", key(2), key(3)]);

        // La vista de verdad: tres fichas y el `+` tras la tercera; donde irían las de A no hay nada.
        let _ = app.update(Message::Frame(app.now + MEDIO));
        let size = iced::Size::new(app.window.width, app.window.height);
        let pixels = render(app.view(), size);
        let still = app.header_layout(&Growth::default());
        assert_eq!(still.xs.len(), 3);
        let w = size.width;
        let top = app.chrome.header.y + PILL_Y;
        // Hasta el botón del explorador, que va en la orilla.
        let right = app
            .boton_del_explorador_rect()
            .map_or(app.chrome.header.x + app.chrome.header.w, |r| r.x);
        let plate = px(&pixels, w, right - 4.0, top + PILL_H / 2.0);
        let differs = |(x, y, fw, fh): (f32, f32, f32, f32)| {
            (y as usize..(y + fh) as usize).any(|row| {
                (x as usize..(x + fw) as usize)
                    .any(|col| px(&pixels, w, col as f32, row as f32) != plate)
            })
        };
        for (&x, &fw) in still.xs.iter().zip(&still.widths) {
            assert!(
                differs((x + 2.0, top + 2.0, fw - 4.0, PILL_H - 4.0)),
                "sin ficha en {x}"
            );
        }
        assert!(differs((still.add_x + 2.0, top + 2.0, 36.0, PILL_H - 4.0)));
        let after = still.add_x + 40.0 + 2.0;
        assert!(
            !differs((after, top + 2.0, right - 4.0 - after, PILL_H - 4.0)),
            "algo se dibuja tras el `+`"
        );
    }

    fn raton(app: &mut App, ev: iced::mouse::Event) {
        let _ = app.update(Message::Pointer(ev, iced::event::Status::Captured));
    }

    fn mover(app: &mut App, x: f32) {
        let position = iced::Point::new(x, 20.0);
        raton(app, iced::mouse::Event::CursorMoved { position });
    }

    /// Aprieta el botón sobre la ficha `i`, con los mensajes de iced en su orden.
    fn apretar(app: &mut App, i: usize) {
        let still = app.header_layout(&Growth::default());
        mover(app, still.xs[i] + still.widths[i] / 2.0);
        let _ = app.update(Message::HoverTab(i));
        let _ = app.update(Message::SelectTab(i));
        raton(
            app,
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
        );
    }

    /// El centro de la ranura de la × de la ficha `r` de la fila quieta, en la ventana.
    fn centro_de_la_cruz(app: &App, r: usize) -> iced::Point {
        let (x, w) = quieta(app, r);
        let y = app.chrome.header.y + crate::header::PILL_Y + crate::header::PILL_H / 2.0;
        iced::Point::new(
            crate::header::ranura_de_la_cruz(x, w) + crate::header::SLOT / 2.0,
            y,
        )
    }

    #[test]
    fn pressing_the_x_does_not_lift_the_ficha() {
        let mut app = with_tabs(&["a", "bbbb"], 0);
        app.hover = Some(0);
        app.pointer = centro_de_la_cruz(&app, 0);
        assert!(
            app.ficha_pulsada(iced::event::Status::Captured).is_none(),
            "la × no levanta su ficha"
        );
        // En el centro de la ficha, sobre su texto, sigue quedando lista para arrastrarse.
        let (x, w) = quieta(&app, 0);
        app.pointer.x = x + w / 2.0;
        assert!(app.ficha_pulsada(iced::event::Status::Captured).is_some());
    }

    #[test]
    fn the_x_of_an_inactive_ficha_closes_it() {
        use iced::mouse::{Button, Cursor, Event};

        use crate::tocable::tests::Viva;

        let app = with_tabs(&["a", "bbbb"], 0);
        let p = centro_de_la_cruz(&app, 1);
        let encima = Cursor::Available(p);
        let mut v = Viva::de(app.view(), app.window);
        v.cuadro(app.now, encima);
        v.raton(Event::CursorMoved { position: p }, encima);
        v.raton(Event::ButtonPressed(Button::Left), encima);
        assert!(
            !v.mensajes.iter().any(|m| matches!(m, Message::CloseTab(_))),
            "al apretar todavía no cierra"
        );
        v.raton(Event::ButtonReleased(Button::Left), encima);
        assert!(
            v.mensajes
                .iter()
                .any(|m| matches!(m, Message::CloseTab(101))),
            "cierra la 1 al soltar"
        );
        assert!(
            !v.mensajes
                .iter()
                .any(|m| matches!(m, Message::SelectTab(_))),
            "no la elige"
        );
    }

    const SUELTA: iced::mouse::Event =
        iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left);

    #[test]
    fn a_tab_is_dragged_to_its_place() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        apretar(&mut app, 0);
        // Un temblor no la mueve; pasar la mitad de las otras dos, sí, y sigue siendo la activa.
        let x = app.pointer.x;
        mover(&mut app, x + 3.0);
        assert_eq!(row(&app), ["a", "b", "c"]);
        mover(&mut app, 5_000.0);
        assert_eq!(row(&app), ["b", "c", "a"]);
        assert_eq!(app.active, 2);
        raton(&mut app, SUELTA);
        // Ya suelta, el mouse no la lleva.
        mover(&mut app, 0.0);
        assert_eq!(row(&app), ["b", "c", "a"]);
        // Y de regreso, hasta el principio.
        apretar(&mut app, 2);
        mover(&mut app, 0.0);
        assert_eq!(row(&app), ["a", "b", "c"]);
        assert_eq!(app.active, 0);
        // Si el botón se suelta en otra app, aquí no se supo: al irse la ventana, deja de seguirlo.
        let _ = app.update(Message::Window(iced::window::Event::Unfocused));
        mover(&mut app, 5_000.0);
        assert_eq!(row(&app), ["a", "b", "c"]);
    }

    /// Como lo reparte iced, con la ventana dibujada: la ficha se elige y se arrastra con el mismo clic.
    #[test]
    fn a_tab_is_dragged_through_the_widgets() {
        use iced::mouse::Event::{ButtonPressed, CursorMoved};
        let mut app = with_tabs(&["a", "b", "c"], 0);
        app.window = iced::Size::new(1_200.0, 700.0);
        app.chrome = crate::chrome::Chrome::new(app.window, app.os);
        let _ = app.update(Message::Expire);
        let mut ui = crate::palette::tests::Ui::new(&app);
        let still = app.header_layout(&Growth::default());
        let en = |r: usize| {
            let x = still.xs[r] + still.widths[r] / 2.0;
            iced::Point::new(x, crate::chrome::AXIS)
        };
        ui.mouse(&mut app, CursorMoved { position: en(1) });
        ui.mouse(&mut app, ButtonPressed(iced::mouse::Button::Left));
        assert_eq!(app.active, 1);
        let x = en(1).x;
        for paso in 1..=20 {
            let x = x + paso as f32 * (en(2).x + 20.0 - x) / 20.0;
            let position = iced::Point::new(x, crate::chrome::AXIS);
            ui.mouse(&mut app, CursorMoved { position });
        }
        assert_eq!(row(&app), ["a", "c", "b"]);
        ui.mouse(&mut app, SUELTA);
        assert!(app.arrastre.is_none());
    }

    /// Las fichas como se ven ahora: el x de cada una, y la levantada.
    fn se_ven(app: &App) -> (Vec<f32>, Option<usize>) {
        let mut fila = app.header_layout(&app.growth());
        let levantada = app.mover_fichas(&mut fila);
        (fila.xs, levantada)
    }

    #[test]
    fn a_lifted_tab_follows_the_mouse_and_settles() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        let still = app.header_layout(&Growth::default());
        let (xs, w) = (still.xs.clone(), still.widths[0]);
        apretar(&mut app, 0);
        let x = app.pointer.x;
        // Sigue al mouse desde donde se tomó, con su forma pegada, y las demás no se mueven todavía.
        mover(&mut app, x + 10.0);
        assert_eq!(se_ven(&app), (vec![xs[0] + 10.0, xs[1], xs[2]], Some(0)));
        assert_eq!(
            app.slide.as_ref().map(|s| s.at(app.now)),
            Some((xs[0] + 10.0, w))
        );
        // Al tapar bastante de la vecina toma su lugar. La vecina no brinca: sale de donde estaba.
        mover(&mut app, x + 0.7 * w);
        assert_eq!(row(&app), ["b", "a", "c"]);
        assert_eq!(app.hover, Some(1));
        let (ahora, levantada) = se_ven(&app);
        assert_eq!(levantada, Some(1));
        assert!((ahora[0] - xs[1]).abs() < 0.01, "{ahora:?}");
        assert!((ahora[1] - (xs[0] + 0.7 * w)).abs() < 0.01, "{ahora:?}");
        assert!(app.moving());
        let _ = app.update(Message::Frame(app.now + MEDIO));
        assert_eq!(se_ven(&app).0[0], xs[0]);
        // Un temblor en la orilla no las regresa.
        mover(&mut app, x + 0.65 * w);
        assert_eq!(row(&app), ["b", "a", "c"]);
        // Al soltarla se acomoda desde donde quedó, con su forma.
        let antes = se_ven(&app).0[1];
        raton(&mut app, SUELTA);
        let (ahora, levantada) = se_ven(&app);
        assert_eq!(levantada, None);
        assert!((ahora[1] - antes).abs() < 0.01);
        assert!((app.slide.as_ref().unwrap().at(app.now).0 - antes).abs() < 0.01);
        let _ = app.update(Message::Frame(app.now + MEDIO));
        let still = app.header_layout(&Growth::default());
        assert_eq!(se_ven(&app).0, still.xs);
        assert_eq!(app.slide.as_ref().unwrap().at(app.now).0, still.xs[1]);
        assert!(!app.moving());
    }

    /// El arrastre, cuadro por cuadro y a 2x:
    /// `TSUBA_ARRASTRE_PNG=arrastre.png cargo test -p tsuba paints_the_drag -- --ignored`.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_drag() {
        const ZOOM: u32 = 2;
        crate::palette::tests::space_mono();
        let out = std::env::var("TSUBA_ARRASTRE_PNG").expect("falta TSUBA_ARRASTRE_PNG");
        let mut app = with_tabs(&["caja", "pagos", "recibos"], 0);
        app.window = iced::Size::new(760.0, 120.0);
        app.chrome = crate::chrome::Chrome::new(app.window, app.os);
        for (tab, programa) in app.tabs.iter().zip(["claude", "codex", "zsh"]) {
            app.told.insert(tab.focus, (None, Some(programa.into())));
        }
        let mut todo = Vec::new();
        let (w, h) = (760 * ZOOM, 56 * ZOOM);
        let mut cuadro = |app: &App| {
            let vista = app.view();
            let mut tree = iced::advanced::widget::Tree::new(vista.as_widget());
            let tema = iced::Theme::Dark;
            let px = crate::header::tests::render_a(ZOOM, &tema, &mut tree, vista, app.window);
            todo.extend_from_slice(&px[..(w * h * 4) as usize]);
        };
        apretar(&mut app, 0);
        let x = app.pointer.x;
        cuadro(&app);
        for px in [30.0, 60.0, 90.0] {
            mover(&mut app, x + px);
            cuadro(&app);
        }
        for _ in 0..2 {
            let _ = app.update(Message::Frame(app.now + MEDIO / 4));
            cuadro(&app);
        }
        raton(&mut app, SUELTA);
        let _ = app.update(Message::Frame(app.now + MEDIO / 4));
        cuadro(&app);
        let _ = app.update(Message::Frame(app.now + MEDIO));
        cuadro(&app);
        let color = ::image::ExtendedColorType::Rgba8;
        ::image::save_buffer(out, &todo, w, h * 8, color).unwrap();
    }

    #[test]
    fn a_lifted_tab_stays_in_the_row() {
        let mut app = with_tabs(&["a", "b"], 0);
        let first = app.header_layout(&Growth::default()).xs[0];
        apretar(&mut app, 0);
        mover(&mut app, -5_000.0);
        assert_eq!(se_ven(&app).0[0], first - ORILLA);
        // Con «reducir movimiento», al soltarla queda en su lugar sin camino.
        app.reducir = true;
        raton(&mut app, SUELTA);
        assert_eq!(se_ven(&app).0[0], first);
        assert!(!app.moving());
    }

    #[test]
    fn the_shortcut_moves_the_tab_you_are_in() {
        use crate::bindings::Action::MoverPestana;
        let mut app = with_tabs(&["a", "b", "c"], 1);
        let xs = app.header_layout(&Growth::default()).xs;
        let _ = app.action(MoverPestana(Lado::Despues));
        assert_eq!(row(&app), ["a", "c", "b"]);
        assert_eq!(app.active, 2);
        // Ninguna brinca: salen de donde estaban, y la forma va con la suya.
        let (ahora, _) = se_ven(&app);
        assert!((ahora[2] - xs[1]).abs() < 0.01 && (ahora[1] - xs[2]).abs() < 0.01);
        let _ = app.update(Message::Frame(app.now + MEDIO));
        assert_eq!(se_ven(&app).0, app.header_layout(&Growth::default()).xs);
        // En la punta se queda.
        let _ = app.action(MoverPestana(Lado::Despues));
        assert_eq!(row(&app), ["a", "c", "b"]);
        for _ in 0..3 {
            let _ = app.action(MoverPestana(Lado::Antes));
        }
        assert_eq!(row(&app), ["b", "a", "c"]);
        assert_eq!(app.active, 0);
    }

    #[test]
    fn dragging_stays_in_its_project() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("a2", &a)], 0);
        apretar(&mut app, 0);
        mover(&mut app, 5_000.0);
        assert_eq!(row(&app), ["a2", "a1"]);
        assert_eq!(app.tabs[1].proyecto, b, "la del otro proyecto no se movió");
        assert_eq!(app.active, 2);
    }

    #[test]
    fn a_double_click_renames_the_tab() {
        let mut app = with_tabs(&["a", "b"], 0);
        let series: Vec<u64> = app.tabs.iter().map(|t| t.serie).collect();
        apretar(&mut app, 1);
        raton(&mut app, SUELTA);
        let _ = app.update(Message::SelectTab(1));
        let _ = app.update(Message::RenombrarFicha(1));
        raton(
            &mut app,
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
        );
        assert_eq!(app.renaming.as_ref().map(|(t, _)| *t), Some(1));
        // El mouse que sigue moviéndose no arrastra la ficha que se renombra.
        mover(&mut app, 0.0);
        assert_eq!(app.tabs.iter().map(|t| t.serie).collect::<Vec<_>>(), series);
    }

    #[test]
    fn a_tab_wears_its_agent() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.tabs[0].focus;
        let de = |app: &App| app.agente_de(&app.tabs[0]);
        assert_eq!(de(&app), None);
        for (programa, agente) in [
            ("claude", Some(Agente::Claude)),
            ("2.1.346", Some(Agente::Claude)),
            ("codex", Some(Agente::Codex)),
            ("agy", Some(Agente::Antigravity)),
            ("nvim", None),
        ] {
            app.told.insert(pane, (None, Some(programa.into())));
            assert_eq!(de(&app), agente, "{programa}");
        }
    }

    #[test]
    fn switching_projects_keeps_each_active_tab() {
        let (a, b) = (repo_id("a"), repo_id("b"));
        let mut app = with_projects(
            &[("a1", &a), ("a2", &a), ("b1", &b), ("b2", &b), ("b3", &b)],
            4,
        );
        // B en su 3.ª; a A, que nunca se eligió: su primera.
        let _ = app.cambiar_proyecto(a.clone());
        let _ = app.update(Message::Expire);
        assert_eq!((app.proyecto_activo.clone(), app.active), (a.clone(), 0));
        // La fila cambia con la transición de las fichas: las de B se encogen y las de A nacen, y el contorno se
        // desliza a la activa.
        let gone: Vec<&str> = app.leaving.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(gone, ["b1", "b2", "b3"]);
        assert!(app.tabs[0].grow.is_some() && app.tabs[1].grow.is_some());
        assert!(app.moving());
        let _ = app.update(Message::Frame(app.now + MEDIO));
        assert!(app.leaving.is_empty());
        assert!(!app.moving());
        let (now, _, active) = outline(&app);
        assert_eq!(now, active);
        assert_eq!(row(&app), ["a1", "a2"]);

        // En A, la 2.ª; de vuelta en B, su 3.ª; y de nuevo en A, su 2.ª.
        let _ = app.action(crate::bindings::Action::GoToTab(2));
        let _ = app.cambiar_proyecto(b.clone());
        assert_eq!(app.active, 4);
        let _ = app.cambiar_proyecto(a.clone());
        assert_eq!(app.active, 1);
        // Un proyecto sin pestañas no se elige.
        let _ = app.cambiar_proyecto(repo_id("c"));
        assert_eq!((app.proyecto_activo.clone(), app.active), (a.clone(), 1));
        // Cambiar a un proyecto lo toca en la lista.
        assert!(app.proyectos.todos.iter().any(|p| p.id == b && p.usado > 0));
    }

    #[test]
    fn a_worktree_tab_is_named_after_its_branch() {
        use crate::proyecto::tests::{TempDir, git, repo};

        let tmp = TempDir::new();
        let root = repo(&tmp, "repo");
        let wt = tmp.dir("repo-feat-x");
        git(
            &root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                wt.to_str().unwrap(),
            ],
        );
        let mut app = app();
        ready(&mut app);
        assert_eq!(app.tabs.len(), 1, "la primera, en «Sueltas»");
        assert_eq!(app.tabs[0].proyecto, ProyectoId::Sueltas);
        // `abrir_en` no abre nada todavía: ubica la carpeta en un hilo.
        let ubicar = app.abrir_en(wt.clone(), None);
        assert_eq!(ubicar.units(), 1);
        assert_eq!(app.tabs.len(), 1);
        // Tampoco el `open_tab` de un plugin: su carpeta se ubica igual.
        let ubicar = app.on_plugin(
            "agentes".into(),
            tsuba_plugin::FromPlugin::OpenTab {
                cwd: Some(wt.clone()),
                text: None,
            },
        );
        assert_eq!(ubicar.units(), 1);
        assert_eq!(app.tabs.len(), 1);
        // Lo que vuelve del hilo abre la pestaña: del proyecto principal, con la rama por nombre.
        let _ = app.update(ubicada(wt.clone(), None));
        assert_eq!(app.tabs.len(), 2);
        let principal = ProyectoId::Repo(root);
        let tab = &app.tabs[app.active];
        assert_eq!(tab.proyecto, principal);
        assert_eq!(tab.rama.as_deref(), Some("feat/x"));
        assert_eq!(app.label_of(tab), "feat/x");
        assert_eq!(app.cwd_of(tab.focus).as_deref(), Some(wt.as_path()));
        // La fila pasó a ese proyecto, que entró a la lista.
        assert_eq!(app.proyecto_activo, principal);
        assert_eq!(app.visibles(), vec![1]);
        assert_eq!(row(&app), ["feat/x"]);
        assert!(app.proyectos.todos.iter().any(|p| p.id == principal));
        // Un nombre puesto gana a la rama.
        let active = app.active;
        app.tabs[active].name = Some("api".into());
        assert_eq!(row(&app), ["api"]);
    }

    #[test]
    fn an_automatic_switch_keeps_the_recency() {
        let (a, b, c) = (repo_id("a"), repo_id("b"), repo_id("c"));
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("c1", &c)], 1);
        app.proyectos.tocar(&a, None, 10);
        app.proyectos.tocar(&b, None, 30);
        app.proyectos.tocar(&c, None, 20);
        let usado = |app: &App, id: &ProyectoId| {
            app.proyectos
                .todos
                .iter()
                .find(|p| &p.id == id)
                .unwrap()
                .usado
        };
        // Se cierra la última de B: la fila pasa a C sola, y nadie se toca (como cuando se cae la sesión y se cierran
        // todas, una por una).
        let _ = app.update(Message::CloseTab(101));
        assert_eq!(app.proyecto_activo, c);
        assert_eq!((usado(&app, &a), usado(&app, &c)), (10, 20));
        assert!(!app.proyectos_changed);
        let _ = app.update(Message::CloseTab(102));
        assert_eq!(app.proyecto_activo, a);
        assert_eq!(usado(&app, &a), 10);
        // Un cambio pedido sí: A vuelve a C con un clic (`cambiar_proyecto`) y C se toca.
        let mut app = with_projects(&[("a1", &a), ("c1", &c)], 0);
        app.proyectos.tocar(&c, None, 20);
        let _ = app.update(Message::ElegirProyecto(c.clone()));
        assert!(usado(&app, &c) > 20);
    }

    #[test]
    fn closing_the_last_tab_goes_to_the_next_project() {
        let (a, b, c) = (repo_id("a"), repo_id("b"), repo_id("c"));
        // La única de B: la fila pasa a A, la otra que queda.
        let mut app = with_projects(&[("a1", &a), ("a2", &a), ("b1", &b)], 2);
        let _ = app.update(Message::CloseTab(102));
        assert_eq!(app.proyecto_activo, a);
        assert_eq!(app.active, 0);
        assert_eq!(row(&app), ["a1", "a2"]);
        // La ficha de B se encoge y las de A nacen.
        let gone: Vec<&str> = app.leaving.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(gone, ["b1"]);
        assert!(app.tabs.iter().all(|t| t.grow.is_some()));

        // Con varios, al más reciente de la lista: C, aunque sus pestañas vayan después.
        let mut app = with_projects(&[("a1", &a), ("b1", &b), ("c1", &c), ("c2", &c)], 1);
        app.proyectos.tocar(&a, None, 10);
        app.proyectos.tocar(&c, None, 20);
        // C en su 2.ª, que recuerda al volver.
        let _ = app.cambiar_proyecto(c.clone());
        let _ = app.action(crate::bindings::Action::GoToTab(2));
        let _ = app.cambiar_proyecto(b.clone());
        app.proyectos.tocar(&a, None, 10);
        app.proyectos.tocar(&c, None, 20);
        let _ = app.update(Message::CloseTab(101));
        assert_eq!(app.proyecto_activo, c);
        assert_eq!(app.label_of(&app.tabs[app.active]), "c2");

        // Empatados, el de la primera pestaña: B, aunque A también tenga.
        let mut app = with_projects(&[("b1", &b), ("a1", &a), ("c1", &c)], 2);
        app.proyectos.tocar(&a, None, 5);
        app.proyectos.tocar(&b, None, 5);
        let _ = app.update(Message::CloseTab(102));
        assert_eq!((app.proyecto_activo.clone(), app.active), (b, 0));
        // Sin otro proyecto, la última pestaña cierra la app como siempre (`close_tab` → `quit`).
        let _ = app.update(Message::CloseTab(100));
        assert_eq!((app.proyecto_activo.clone(), app.active), (a, 0));
        let _ = app.update(Message::CloseTab(101));
        assert!(app.tabs.is_empty());
    }

    #[test]
    fn typed_text_waits_for_output_and_silence() {
        let t0 = Instant::now();
        let mut p = PorEscribir {
            texto: "cargo test".into(),
            desde: t0,
            salida: None,
        };
        // El cuadro en blanco de un panel que se activa no es salida.
        p.cuadro(false, t0 + Duration::from_millis(10));
        assert!(!p.listo(t0 + Duration::from_secs(1)));
        // La primera salida, y luego `SILENCIO` sin otra.
        let sale = t0 + Duration::from_secs(1);
        p.cuadro(true, sale);
        assert!(!p.listo(sale + SILENCIO - Duration::from_millis(1)));
        assert!(p.listo(sale + SILENCIO));
        // Otro cuadro, aunque no muestre nada nuevo, vuelve a empezar el silencio.
        p.cuadro(false, sale + Duration::from_millis(100));
        assert!(!p.listo(sale + SILENCIO));
        assert!(p.listo(sale + Duration::from_millis(100) + SILENCIO));
        // Sin ninguna salida, a los 5 s se escribe igual.
        let callado = PorEscribir {
            texto: "x".into(),
            desde: t0,
            salida: None,
        };
        assert!(!callado.listo(t0 + SIN_SALIDA - Duration::from_millis(1)));
        assert!(callado.listo(t0 + SIN_SALIDA));
    }

    #[test]
    fn a_real_shell_gets_the_text_after_its_prompt() {
        // Con una shell de verdad: el texto se escribe tras su primera salida, mucho antes del tope de 5 s.
        let tmp = crate::proyecto::tests::TempDir::new();
        let root = tmp.dir("repo");
        let a = ProyectoId::Repo(root.clone());
        let mut app = with_projects(&[("b1", &crate::panel_proyecto::tests::repo_id("b"))], 0);
        ready(&mut app);
        let _ = app.abrir_con_texto(root, a, "echo hola".into());
        let pane = app.tabs[app.active].focus;
        assert!(app.por_escribir.contains_key(&pane));
        let antes = Instant::now();
        let escrito = |app: &App| {
            app.sent
                .borrow()
                .iter()
                .any(|(id, c)| *id == pane && matches!(c, tsuba_term::Cmd::Input(_)))
        };
        let mut vio_salida = false;
        while !escrito(&app) && antes.elapsed() < SIN_SALIDA * 2 {
            let _ = app.update(Message::Wake);
            vio_salida |= app
                .por_escribir
                .get(&pane)
                .is_some_and(|p| p.salida.is_some());
            let _ = app.update(Message::PorEscribir);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(escrito(&app));
        assert!(vio_salida, "se escribió por el tope, no tras la salida");
        assert!(antes.elapsed() < SIN_SALIDA, "{:?}", antes.elapsed());
        assert!(app.por_escribir.is_empty());
    }

    /// Lo que espera a la shell de la pestaña que abre un `open_tab` con `text`, ya de vuelta de su hilo.
    fn espera(app: &mut App, cwd: Option<PathBuf>, text: &str) -> Option<String> {
        let tabs = app.tabs.len();
        let abre = tsuba_plugin::FromPlugin::OpenTab {
            cwd,
            text: Some(text.into()),
        };
        let abre = app.on_plugin("agentes".into(), abre);
        if let Some(m) = crate::ajustes::temas::tests::primer_mensaje(abre) {
            let _ = app.update(m);
        }
        assert_eq!(app.tabs.len(), tabs + 1, "la pestaña se abre");
        let nueva = app.tabs[app.active].focus;
        assert!(app.por_escribir.keys().all(|pane| *pane == nueva));
        app.por_escribir.remove(&nueva).map(|p| p.texto)
    }

    #[test]
    fn a_tab_of_a_plugin_writes_without_enter() {
        let tmp = crate::proyecto::tests::TempDir::new();
        let obra = crate::proyecto::tests::repo(&tmp, "kiosko-api");
        let texto = "claude 'Toma el mando kiosko'";
        let mut app = app();
        ready(&mut app);
        let dice = espera(&mut app, Some(obra.clone()), texto);
        assert_eq!(dice.as_deref(), Some(texto), "tal cual, sin salto de línea");
        let tab = &app.tabs[app.active];
        assert_eq!(app.cwd_of(tab.focus), Some(obra.clone()));
        assert_eq!(tab.proyecto, ProyectoId::Repo(obra));
        // En una carpeta que ya no existe la pestaña se abre igual, con su texto.
        let borrada = tmp.dir("borrada");
        std::fs::remove_dir(&borrada).unwrap();
        let dice = espera(&mut app, Some(borrada), texto);
        assert_eq!(dice.as_deref(), Some(texto));
        // Sin carpeta y sin casa, la pestaña se abre aquí mismo.
        app.home = None;
        assert_eq!(espera(&mut app, None, texto).as_deref(), Some(texto));
    }

    #[test]
    fn a_text_with_controls_is_not_written() {
        let tmp = crate::proyecto::tests::TempDir::new();
        let obra = tmp.dir("kiosko-api");
        let mut app = app();
        ready(&mut app);
        for texto in ["ls\n", "ls\r", "a\x1b[2J", "a\u{202e}b"] {
            assert_eq!(espera(&mut app, Some(obra.clone()), texto), None);
        }
    }

    /// La ficha `r` de la fila quieta: su x y su ancho.
    fn quieta(app: &App, r: usize) -> (f32, f32) {
        let still = app.header_layout(&Growth::default());
        (still.xs[r], still.widths[r])
    }

    // Lo que sigue al primer `HoverTab` va por `handle` y un `Frame`: `update` pondría el reloj en `Instant::now()`,
    // antes de los instantes de la prueba.

    #[test]
    fn hovering_an_inactive_ficha_frames_it_and_the_active_does_not() {
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        let _ = app.update(Message::HoverTab(1));
        let t = app.now;
        let _ = app.update(Message::Frame(t + MEDIO));
        let (x, w) = quieta(&app, 1);
        assert_eq!(app.marco.at(app.now), Some((x, w, 1.0)));
        assert!(!app.moving());
        let _ = app.handle(Message::HoverTab(0));
        let _ = app.update(Message::Frame(t + MEDIO));
        let _ = app.update(Message::Frame(t + MEDIO * 2));
        assert_eq!(app.marco.at(app.now), None);
        assert!(!app.moving(), "en reposo no se piden cuadros");
    }

    #[test]
    fn with_settings_in_front_the_active_ficha_is_framed_too() {
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        app.ajustes.enfocada = true;
        let _ = app.update(Message::HoverTab(0));
        let t = app.now;
        let _ = app.update(Message::Frame(t + MEDIO));
        let (x, w) = quieta(&app, 0);
        assert_eq!(app.marco.at(app.now), Some((x, w, 1.0)));
    }

    #[test]
    fn closing_the_pointed_ficha_fades_the_frame() {
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        let _ = app.update(Message::HoverTab(2));
        let t = app.now + MEDIO;
        let _ = app.update(Message::Frame(t));
        let (x, w) = quieta(&app, 2);
        assert_eq!(app.marco.at(t), Some((x, w, 1.0)));
        let _ = app.handle(Message::CloseTab(102));
        let _ = app.update(Message::Frame(t));
        let _ = app.update(Message::Frame(t + MEDIO / 2));
        let (en, _, alfa) = app.marco.at(app.now).expect("aún se ve");
        assert_eq!(en, x, "se funde donde estaba");
        assert!((alfa - (1.0 - ease(0.5))).abs() < 1e-3, "{alfa}");
        let _ = app.update(Message::Frame(t + MEDIO));
        assert_eq!(app.marco.at(app.now), None);
    }

    #[test]
    fn a_ficha_born_before_the_pointed_one_glides_the_frame_with_the_row() {
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        let _ = app.update(Message::HoverTab(2));
        let t = app.now + MEDIO;
        let _ = app.update(Message::Frame(t));
        let (antes, w) = quieta(&app, 2);
        assert_eq!(app.marco.at(t), Some((antes, w, 1.0)));
        // Nace una ficha en el lugar 1. `hover` es un lugar de la fila, no una pestaña: el mouse sigue sobre el 2, que
        // ahora es «bbbb», corrida a la derecha por la nueva. La fila se acomoda y el marco va de donde estaba el lugar
        // 2 a donde queda deslizándose (`ConLaFila`), no salta.
        let mut tab = Tab::new(103, ProyectoId::Sueltas);
        tab.name = Some("nueva".to_owned());
        let (_, ancho) = ficha_width(&app.label_of(&tab), app.ui_advance);
        tab.grow = Some(Grow::birth(ancho, t));
        app.tabs.insert(1, tab);
        let _ = app.update(Message::Frame(t));
        let (despues, w) = quieta(&app, 2);
        assert!(despues > antes);
        let _ = app.update(Message::Frame(t + MEDIO / 2));
        let (x, _, alfa) = app.marco.at(app.now).expect("se ve");
        assert_eq!(alfa, 1.0);
        assert!(x > antes && x < despues, "{antes} < {x} < {despues}");
        let _ = app.update(Message::Frame(t + LENTO));
        assert_eq!(app.marco.at(app.now), Some((despues, w, 1.0)));
    }

    #[test]
    fn a_lifted_ficha_has_no_frame() {
        let mut app = with_tabs(&["a", "bbbb", "c"], 0);
        let (x, _) = quieta(&app, 1);
        app.pointer.x = x + 10.0;
        app.arrastre = Some(Arrastre {
            serie: app.tabs[1].serie,
            desde: x,
            agarre: 10.0,
            levantada: true,
            movida: false,
        });
        app.hover = Some(1);
        let t = app.now + Duration::from_millis(1);
        let _ = app.update(Message::Frame(t));
        let _ = app.update(Message::Frame(t + MEDIO));
        assert_eq!(app.marco.at(app.now), None);
    }
}
