//! La entrada: el teclado y sus atajos, el ratón, la rueda y los eventos de la ventana.

#[cfg(target_os = "macos")]
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use iced::keyboard::key::Named;
use iced::keyboard::{self, Key};
use iced::{Point, Size, Task, event, mouse, window};
#[cfg(target_os = "macos")]
use objc2::{ClassType, DeclaredClass, declare_class};
use tsuba_term::{Cmd, KeyInput, Mods, MouseAction, MouseInput, WheelInput};

use crate::app::{App, Message};
use crate::bindings::{Action, Lado, Os, Resolved};
use crate::chrome::Chrome;
use crate::dividers::grabs;
use crate::frame::{Grab, Zone, zone_at};
use crate::grid::PaneId;
use crate::header::Growth;
use crate::keys::{key_input, mods};
use crate::layers::Layer;
use crate::layout::{Dir, GAP, Rect, Toward};
#[cfg(target_os = "macos")]
use crate::menu::DelMenu;
use crate::metrics::Metrics;
use crate::notice::{CONFIRM_WINDOW, Notice, Pending};
use crate::palette::palette_key;
use crate::tabs::RENAME;
use crate::tocable;

/// Líneas por cada paso de una rueda con muescas.
const WHEEL_LINES: f32 = 3.0;

impl App {
    /// Una tecla. La que se quedó un campo de texto (`from_field`, ver `runtime_event`) corre su atajo pero nunca va al
    /// PTY: el campo ya la usó, o ya se cerró con ella (Enter).
    pub fn key(&mut self, ev: &keyboard::Event, from_field: bool) -> Task<Message> {
        match ev {
            keyboard::Event::KeyPressed {
                key,
                modified_key,
                physical_key,
                modifiers,
                repeat,
                ..
            } => {
                self.modifiers = *modifiers;
                // Tab y ⇧Tab recorren lo que se toca en la capa de arriba que tiene `foco_id`; sin ella, Tab va a la
                // shell. Antes que la regla del campo: si un campo lo trajera, Tab sale de él.
                if let Some(atras) = tab(key, *modifiers)
                    && let Some(id) = self.layers.top().and_then(Layer::foco_id)
                {
                    self.bindings.let_go();
                    return tocable::recorre(id, atras);
                }
                // Alt+Enter que se quedó un campo solo divide desde la paleta (Ruling R12); en el de renombrar fue
                // guardar, y nada más, como en el plan 2.
                if from_field && !modifiers.logo() && self.layers.top() != Some(&Layer::Palette) {
                    return Task::none();
                }
                // Esc termina el renombrado o cierra la capa de arriba antes que llegar al PTY (`App::escape`).
                // Si el líder esperaba su segunda tecla, también la deja de esperar: la siguiente iría a él.
                if matches!(key, Key::Named(Named::Escape))
                    && let Some(next) = self.escape()
                {
                    self.bindings.let_go();
                    return self.handle(next);
                }
                // Mientras se renombra, el `text_input` tiene el foco y se queda con lo que escribe, con Enter y con
                // Esc (que llega como `Message::Escape`). Lo que no captura, como un atajo, no va a la shell.
                if self.renaming.is_some() {
                    return Task::none();
                }
                // Con la paleta arriba, ↑, ↓ y Enter son suyos. El líder deja de esperar, como con Esc.
                if self.layers.top() == Some(&Layer::Palette)
                    && let Some(next) = palette_key(key, *modifiers)
                {
                    self.bindings.let_go();
                    return self.handle(next);
                }
                // Con el cajón arriba, igual: ↑, ↓ y Enter son suyos.
                if self.layers.top() == Some(&Layer::Cajon)
                    && let Some(next) = self
                        .cajon_key(key, *modifiers)
                        .or_else(|| self.cajon_vim_key(modified_key, *modifiers))
                {
                    self.bindings.let_go();
                    return self.handle(next);
                }
                // Con una capa partida arriba, Tab, las flechas, Enter y espacio son de sus pestañas.
                if let Some(task) = self.partida_tecla(key, *modifiers) {
                    self.bindings.let_go();
                    return task;
                }
                // Con la paleta arriba, ninguna tecla va al PTY, ni un atajo que obre sobre el panel (Ruling R6). Tampoco
                // el que se quedó un campo, aunque la capa deje pasar las teclas (el campo «Rama» del panel del
                // proyecto): ⌘V, ⌘C, ⌘A y ⌘W son del campo.
                // En la dirección de una página, igual.
                let kept = self.capa_con_teclas() || self.escribe_la_direccion();
                match self
                    .bindings
                    .resolve(key, modified_key, *modifiers, *repeat)
                {
                    // Con el foco en un renglón del cajón, lo que se escribe vuelve a su campo (`cajon_escribe`).
                    Resolved::PassThrough if kept || from_field => {
                        if let Some(task) = self.cajon_escribe(ev) {
                            return task;
                        }
                    }
                    // Con el foco en la página, también al escribir su dirección, ⌘W la cierra a ella.
                    Resolved::Action(Action::ClosePane) if self.pagina_encendida() => {
                        return self.action(Action::ClosePane);
                    }
                    // Con el foco en un renglón del cajón, ⌘V pega en su campo, como una letra (`cajon_pegado`). Con el
                    // foco en el campo, ya pegó él (`from_field`).
                    Resolved::Action(Action::Paste)
                        if !from_field && self.layers.top() == Some(&Layer::Cajon) =>
                    {
                        return iced::clipboard::read().map(Message::CajonPegado);
                    }
                    Resolved::Action(action) if (kept || from_field) && action.on_pane() => {}
                    // En un campo, ⌘⇧ y una flecha eligen el texto.
                    Resolved::Action(Action::MoverPestana(_)) if from_field => {}
                    Resolved::PassThrough => {
                        if let (Some(id), Some(input)) = (self.focused, key_input(ev)) {
                            self.se_uso_la_terminal();
                            self.pressed.insert(*physical_key, id);
                            self.send_to(Some(id), Cmd::Key(input));
                            self.cursor_on = true;
                            return self.suelta_el_foco_de_la_capa();
                        }
                    }
                    Resolved::Swallow => {}
                    Resolved::Action(action) => return self.action(action),
                }
            }
            keyboard::Event::KeyReleased {
                physical_key,
                modifiers,
                ..
            } => {
                self.modifiers = *modifiers;
                if let Some(id) = self.pressed.remove(physical_key)
                    && let Some(input) = key_input(ev)
                {
                    self.send_to(Some(id), Cmd::Key(input));
                }
            }
            keyboard::Event::ModifiersChanged(modifiers) => self.modifiers = *modifiers,
        }
        Task::none()
    }

    pub(crate) fn action(&mut self, action: Action) -> Task<Message> {
        let now = Instant::now();
        if self.accion_de_la_pagina(action) {
            return Task::none();
        }
        match action {
            Action::NewTab => return self.new_tab(),
            // ⌘1–9 y las de al lado van por la fila: las pestañas del proyecto activo.
            Action::GoToTab(n) => self.select_tab(usize::from(n) - 1),
            Action::NextTab | Action::PrevTab => {
                if let Some(r) = self.en_fila(self.active) {
                    let n = self.visibles().len();
                    let step = if action == Action::NextTab { 1 } else { n - 1 };
                    self.select_tab((r + step) % n);
                }
            }
            Action::MoverPestana(lado) => self.mover_pestana(lado),
            Action::Split(dir) => self.split(dir),
            Action::Focus(toward) => {
                // De la página se sale por la izquierda.
                if toward == Toward::Left && self.foco_de_la_pagina(false) {
                    return Task::none();
                }
                let body = self.cuerpo();
                if let Some(tab) = self.tabs.get_mut(self.active)
                    && let Some(next) = tab.root.neighbor(body, tab.focus, toward)
                {
                    tab.focus = next;
                    tab.zoom = false;
                } else if toward == Toward::Right {
                    self.foco_de_la_pagina(true);
                }
            }
            Action::Zoom => {
                if let Some(tab) = self.tabs.get_mut(self.active)
                    && tab.root.leaves().len() > 1
                {
                    tab.zoom = !tab.zoom;
                }
            }
            // Límite conocido: Ghostty además le manda FF a la shell para que vuelva a pintar el prompt; aquí no,
            // así que de un prompt de varias líneas solo queda la fila del cursor.
            Action::ClearHistory => self.send_to(self.focused, Cmd::ClearHistory),
            Action::SelectAll => self.send_to(self.focused, Cmd::SelectAll),
            // Con un programa de otro panel esperando permiso, ⌘C copia lo suyo; si no, la selección. El texto viene en
            // el aviso: vale aunque su panel ya se haya cerrado.
            Action::Copy => {
                if let Some(Pending::PermitirCopia { pane, texto }) =
                    self.confirmed(Action::Copy, now)
                {
                    self.copia_pedida.remove(&pane);
                    return iced::clipboard::read().map(move |previo| Message::CopiaLista {
                        texto: texto.clone(),
                        previo,
                    });
                }
                self.send_to(self.focused, Cmd::Copy);
            }
            // Solo deshace la copia que anuncia el aviso del portapapeles; fuera de eso no hace nada ni llega al panel.
            Action::Deshacer => {
                return match self.confirmed(Action::Deshacer, now) {
                    Some(Pending::DeshacerCopia { previo }) => {
                        iced::clipboard::write(previo.unwrap_or_default())
                    }
                    _ => Task::none(),
                };
            }
            Action::Paste => {
                if let Some(Pending::Paste { pane, text }) = self.confirmed(Action::Paste, now) {
                    self.send_to(Some(pane), Cmd::Paste { text, force: true });
                } else {
                    let archivos = archivos_copiados();
                    if !archivos.is_empty() {
                        return Task::done(Message::Pasted(Some(rutas(&archivos))));
                    }
                    return iced::clipboard::read().map(Message::Pasted);
                }
            }
            Action::ClosePane => {
                let Some(focus) = self.focused else {
                    return Task::none();
                };
                let confirmed = matches!(
                    self.confirmed(Action::ClosePane, now),
                    Some(Pending::ClosePane(id)) if id == focus
                );
                let busy = self.panes.get(&focus).and_then(|s| s.pane.busy());
                match busy {
                    Some(name) if !confirmed => {
                        self.notice = Some(Notice {
                            text: format!(
                                "corre {name} · {} otra vez para cerrar",
                                shortcut(self.os, Action::ClosePane)
                            ),
                            pending: Pending::ClosePane(focus),
                            until: now + CONFIRM_WINDOW,
                            action: Some(Action::ClosePane),
                        });
                    }
                    _ => {
                        self.close(focus);
                        if self.tabs.is_empty() {
                            return self.quit();
                        }
                    }
                }
            }
            // Con sesión, la hoja de lo que sigue corriendo (`salir.rs`); sin ella, como antes.
            Action::Quit if self.has_session() => return self.ask_to_quit(),
            Action::Quit => {
                let confirmed = self.confirmed(Action::Quit, now) == Some(Pending::Quit);
                match self.panes.values().find_map(|s| s.pane.busy()) {
                    Some(name) if !confirmed => {
                        self.notice = Some(Notice {
                            text: format!(
                                "corre {name} · {} otra vez para salir",
                                shortcut(self.os, Action::Quit)
                            ),
                            pending: Pending::Quit,
                            until: now + CONFIRM_WINDOW,
                            action: Some(Action::Quit),
                        });
                    }
                    _ => return self.quit(),
                }
            }
            Action::RenameTab => {
                if let Some(tab) = self.tabs.get(self.active) {
                    self.renaming = Some((self.active, tab.name.clone().unwrap_or_default()));
                    // Con muchas pestañas, la ficha con el campo puede no caber en la fila y quedar oculta.
                    let shown = self.header_layout(&Growth::default()).xs.len();
                    if self.en_fila(self.active).is_some_and(|r| r < shown) {
                        return iced::widget::operation::focus(RENAME);
                    }
                    self.renaming = None;
                    self.inform("no cabe el campo para renombrar".into(), CONFIRM_WINDOW);
                }
            }
            // Abre la paleta; si ya está arriba, la cierra.
            Action::Find => return self.toggle_palette(),
            // Los atiende el plugin que los pidió en su `hello` (`plugins.rs`).
            Action::AgentPanel => self.plugin_shortcut("agent-panel"),
            Action::Usage => self.plugin_shortcut("usage"),
            Action::Plan => self.alternar_plan(),
            Action::Pagina => return self.alternar_pagina(),
            Action::GithubPrs => self.plugin_shortcut("github-prs"),
            Action::GithubIssues => self.plugin_shortcut("github-issues"),
            // El cajón; con «Worktrees del proyecto», con el activo arriba. Si ya está arriba, lo cierra.
            Action::Cajon => return self.abrir_cajon(None),
            Action::Worktrees => {
                let activo = self.proyecto_activo.clone();
                return self.abrir_cajon(Some(activo));
            }
            // El panel del proyecto activo, fijo; en «Sueltas», nada.
            Action::Proyecto => {
                let activo = self.proyecto_activo.clone();
                return self.fijar_proyecto(activo);
            }
            Action::Ajustes => return self.abrir_ajustes(),
            Action::Atajos => return self.abrir_ajustes_en(crate::ajustes::atajos::ID),
        }
        self.sync();
        Task::none()
    }

    /// Si `action` confirma el aviso, lo quita y devuelve lo que esperaba.
    fn confirmed(&mut self, action: Action, now: Instant) -> Option<Pending> {
        if self.notice.as_ref()?.confirms(action, now) {
            self.notice.take().map(|n| n.pending)
        } else {
            None
        }
    }

    pub fn window_event(&mut self, ev: window::Event) {
        // Al abrir la ventana, al ganar el foco y al cambiar la escala winit ya puso su menú. No se hace en cada
        // `Resized`, que llega a cada paso de un arrastre. El monitor de los clics se instala la primera vez.
        #[cfg(target_os = "macos")]
        if matches!(
            ev,
            window::Event::Opened { .. } | window::Event::Focused | window::Event::Rescaled(_)
        ) {
            fichas_sin_arrastre();
            free_cmd_q();
            crate::menu::poner(self.lang);
            lower_lights();
            vigilar_si_se_ve();
            self.desenfocar();
            watch_presses(&self.hits);
        }
        match ev {
            window::Event::Opened { size, .. } | window::Event::Resized(size) => {
                self.window = size;
                self.chrome = Chrome::new(size, self.os);
                self.sync();
            }
            window::Event::Rescaled(scale) => {
                if scale != self.metrics.scale {
                    self.metrics = Metrics::new(&self.family, self.font_size, scale);
                    self.sync();
                }
            }
            window::Event::Focused => {
                self.window_focused = true;
                // Con el foco, se ve: en Linux es lo único que avisa que volvió de minimizada.
                self.se_ve = true;
                self.cursor_on = true;
                self.send_to(self.focused, Cmd::Focus(true));
                // Para los plugins también: la persona volvió a ver ese panel.
                if let Some(id) = self.focused {
                    self.focus_moved(id);
                }
            }
            window::Event::Unfocused => {
                self.window_focused = false;
                self.layout_changed |= self.soltar_ficha();
                self.send_to(self.focused, Cmd::Focus(false));
            }
            _ => {}
        }
    }

    /// Un clic primero pasa el foco a ese panel; luego el evento llega al panel igual. Con una capa abierta, no: la
    /// cierra y no llega (`App::eats`). ⌘+clic sobre una ruta abre su vista previa y tampoco llega (`App::cmd_click`);
    /// se decide antes que `eats`, que lo tomaría por un clic fuera de la capa y la cerraría.
    pub fn mouse(&mut self, pane: PaneId, input: MouseInput) -> Task<Message> {
        let preview = self.cmd_click(pane, &input);
        if preview.is_none() && self.eats(pane, &input) {
            return Task::none();
        }
        if input.action == MouseAction::Press {
            self.se_uso_la_terminal();
            self.renaming = None;
            if let Some(tab) = self.tabs.get_mut(self.active)
                && tab.focus != pane
                && tab.root.leaves().contains(&pane)
            {
                tab.focus = pane;
                self.sync();
            }
        }
        preview.unwrap_or_else(|| {
            self.send_to(Some(pane), Cmd::Mouse(input));
            Task::none()
        })
    }

    pub fn wheel(
        &mut self,
        pane: PaneId,
        delta: mouse::ScrollDelta,
        cell: (u16, u16),
        px: (f32, f32),
    ) {
        // Con la paleta arriba, la rueda tampoco llega (Ruling R7): en el modo de desplazamiento alterno serían
        // flechas al PTY.
        if self.layers.top().is_some_and(Layer::keeps_keys) {
            return;
        }
        let cell_h = self.min_cell().1;
        let mods = mods(self.modifiers);
        // Un panel que ya no está no guarda lo que sobra: `send_to` tampoco le manda nada.
        let mut spare = 0.0;
        let acc = self
            .panes
            .get_mut(&pane)
            .map_or(&mut spare, |s| &mut s.wheel);
        let lines = wheel_lines(delta, acc, cell_h);
        if lines != 0 {
            self.send_to(
                Some(pane),
                Cmd::Wheel(WheelInput {
                    lines,
                    cell,
                    px,
                    mods,
                }),
            );
        }
    }

    /// Cuenta la pulsación en `p` en su serie con la regla de iced: seguida de la anterior (300 ms o menos y a menos
    /// de 6 px) suma uno; si no, empieza en 1. Como el `clickCount` de AppKit, la cuenta sigue subiendo tras la
    /// tercera.
    pub fn clicks(&mut self, p: Point) -> u32 {
        use iced::advanced::mouse::{Click, click::Kind};

        let previous = self.last_click.map(|(click, _)| click);
        let click = Click::new(p, mouse::Button::Left, previous);
        let n = match (click.kind(), self.last_click) {
            (Kind::Double | Kind::Triple, Some((_, n))) => n + 1,
            _ => 1,
        };
        self.last_click = Some((click, n));
        n
    }

    /// Arrastra los divisores. Un clic sobre uno no llega a los paneles: el lienzo de los divisores se lo queda.
    /// Fuera de ellos, en Linux, `press_zone` y `Series` deciden si el clic arrastra la ventana, la redimensiona o, con
    /// doble clic en el encabezado, la maximiza. En la Mac eso lo hace `watch_presses`.
    ///
    /// Un clic fuera del `text_input` del nombre le quita el foco sin avisar; tras cada clic se le pregunta si
    /// todavía lo tiene, para que el renombrado nunca quede abierto con el campo sin foco (las teclas se tragarían).
    pub fn pointer(&mut self, ev: mouse::Event, status: event::Status) -> Task<Message> {
        match ev {
            mouse::Event::CursorMoved { position } => {
                self.pointer = position;
                // El resumen de un proyecto se va cuando el mouse deja su cara y el resumen.
                self.dejar_de_asomar();
                self.arrastrar_ficha(position.x);
                if self.arrastra_la_pagina() {
                    self.mover_la_pagina(position.x);
                    return Task::none();
                }
                let Some(drag) = &self.drag else {
                    return Task::none();
                };
                // Los rects de los paneles están en px lógicos de la ventana, como el puntero.
                let body = self.cuerpo();
                if let Some(tab) = self.tabs.get_mut(self.active)
                    && let Some(r) = tab.root.split_rect(body, &drag.path)
                {
                    let ratio = match drag.dir {
                        Dir::Right => (position.x - r.x) / (r.w - GAP),
                        Dir::Down => (position.y - r.y) / (r.h - GAP),
                    };
                    tab.root.set_ratio(&drag.path, ratio);
                    self.sync();
                }
            }
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                self.press_outside(status);
                self.partida_clic();
                self.tomar_la_pagina();
                self.arrastre = self.ficha_pulsada(status);
                // La tarjeta de un plan tapa el divisor que le queda debajo.
                self.drag = self
                    .dividers()
                    .into_iter()
                    .find(|d| grabs(d, self.pointer))
                    .filter(|_| !self.sobre_el_plan());
                // En la Mac lo hace `watch_presses`, mientras AppKit despacha el clic: aquí ya llega tarde.
                let grab = match (self.drag.is_none(), self.window_id) {
                    (true, Some(id)) if self.os == Os::Linux => {
                        let clicks = self.clicks(self.pointer);
                        let zone = press_zone(
                            status,
                            self.pointer,
                            self.window,
                            &self.chrome,
                            || self.controls(),
                            self.os,
                        );
                        match self.series.press(zone, clicks) {
                            Some(Grab::Zone(Zone::Drag)) => window::drag(id),
                            Some(Grab::Zone(Zone::Resize(d))) => window::drag_resize(id, d),
                            Some(Grab::Maximize) => window::toggle_maximize(id),
                            None => Task::none(),
                        }
                    }
                    _ => Task::none(),
                };
                let keep = Task::batch([
                    self.keep_palette_focus(),
                    self.keep_cajon_focus(),
                    self.pregunta_la_direccion(),
                ]);
                if self.renaming.is_some() {
                    return Task::batch([
                        grab,
                        keep,
                        iced::widget::operation::is_focused(RENAME).map(Message::RenameFocus),
                    ]);
                }
                return Task::batch([grab, keep]);
            }
            // Al soltar un divisor, la fracción nueva queda en el acomodo.
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                self.layout_changed |= self.drag.take().is_some();
                self.layout_changed |= self.soltar_ficha();
                self.soltar_la_pagina();
            }
            _ => {}
        }
        Task::none()
    }
}

/// Qué hace con la ventana un clic en `p`: nada si un widget lo tomó (una ficha, su ×, el `+` o el campo del
/// nombre); si no, lo que diga `zone_at` con los controles de `controls`, que sigue cubriendo lo que no toma el clic,
/// como la marca.
///
/// El `Status` manda porque `Pointer` llega tarde: iced_winit 0.14.1 pasa el mensaje del widget por `update` en la
/// misma vuelta del ciclo y el evento de la subscription después (`broadcast`, lib.rs:1155-1225). Cuando llega el
/// clic, la geometría ya puede ser otra: al cerrar la última ficha con su ×, ahí queda encabezado vacío, y al dejar
/// de renombrar, las fichas se corren.
pub fn press_zone(
    status: event::Status,
    p: Point,
    size: Size,
    chrome: &Chrome,
    controls: impl FnOnce() -> Vec<Rect>,
    os: Os,
) -> Option<Zone> {
    match status {
        event::Status::Captured => None,
        event::Status::Ignored => zone_at(p, size, chrome, &controls(), os),
    }
}

/// La ventana, el ratón, el Esc que capturó un widget y los atajos que se quedó un campo (`field_shortcut`); los demás
/// eventos no le importan a la app. Llegan también los que capturó un widget: Esc y los atajos se los queda un
/// `text_input`, y el clic, con su `Status`, una ficha (`press_zone`). El Esc que nadie capturó llega como
/// `Message::Key` (`por_ventana`, luego `App::key`): si llegara también por aquí, un solo Esc cerraría la capa y luego
/// iría al PTY.
pub fn runtime_event(event: iced::Event, status: event::Status, _: window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) if status == event::Status::Captured => Some(Message::Escape),
        iced::Event::Keyboard(ev) if status == event::Status::Captured && field_shortcut(&ev) => {
            Some(Message::FieldKey(ev))
        }
        iced::Event::Window(
            ev @ (window::Event::Opened { .. }
            | window::Event::Resized(_)
            | window::Event::Rescaled(_)
            | window::Event::Focused
            | window::Event::Unfocused
            | window::Event::FileDropped(_)),
        ) => Some(Message::Window(ev)),
        iced::Event::Mouse(
            ev @ (mouse::Event::CursorMoved { .. }
            | mouse::Event::ButtonPressed(mouse::Button::Left)
            | mouse::Event::ButtonReleased(mouse::Button::Left)),
        ) => Some(Message::Pointer(ev, status)),
        _ => None,
    }
}

/// Todo lo que le importa a la app de una ventana, con el id de la ventana (`Message::Ventana`): las teclas que nadie
/// capturó, como `Message::Key`, y lo de `runtime_event`. Con varias ventanas (G8), una tecla en la de ajustes no
/// llega a la terminal ni un clic ahí arrastra la principal.
pub fn por_ventana(event: iced::Event, status: event::Status, id: window::Id) -> Option<Message> {
    let msg = match event {
        iced::Event::Keyboard(ev) if status == event::Status::Ignored => Message::Key(ev),
        event => runtime_event(event, status, id)?,
    };
    Some(Message::Ventana(id, Box::new(msg)))
}

/// Si una tecla que se quedó un `text_input` es un atajo de la app (Ruling R12). Con ⌘ el campo escribe la letra del
/// acorde y se queda con la tecla, salvo ⌘C/X/V/A, que son suyas (iced_widget 0.14.2, text_input.rs:912-1034); con
/// Alt+Enter dispara su `on_submit` (:1051). Solo ⌘, nunca Alt sola: en la Mac Option escribe («@» es Option+2 en un
/// teclado español). Las que nadie capturó llegan como `Message::Key` (`por_ventana`), así que ninguna llega dos veces.
fn field_shortcut(ev: &keyboard::Event) -> bool {
    let keyboard::Event::KeyPressed { key, modifiers, .. } = ev else {
        return false;
    };
    modifiers.logo() || (modifiers.alt() && matches!(key, Key::Named(Named::Enter)))
}

/// Si `key` es Tab sin ⌘, ⌃ ni ⌥: `Some(atras)`, hacia atrás con ⇧. Recorre lo que se toca donde las teclas no van a la
/// shell (`tocable::recorre`). Con ⌃ es la pestaña siguiente o la anterior (`bindings.rs`).
pub(crate) fn tab(key: &Key, m: keyboard::Modifiers) -> Option<bool> {
    (matches!(key, Key::Named(Named::Tab)) && !m.logo() && !m.control() && !m.alt())
        .then(|| m.shift())
}

impl App {
    /// Si un cambio de un campo de texto, de `old` a `new`, es lo que se escribió y no la letra de un atajo: con ⌘
    /// apretado el `text_input` escribe la del acorde (⌘K da «k»), así que con ⌘ solo cuenta lo que borra (⌘X, ⌘⌫).
    /// Lo pegado llega aparte (`on_paste`). Ruling R11. En Linux, lo mismo con Ctrl: de casi todas las teclas da un
    /// carácter de control, que el campo no escribe, pero el de Ctrl+, es la coma.
    pub(crate) fn typed(&self, old: &str, new: &str) -> bool {
        let chord = self.modifiers.logo() || (self.os == Os::Linux && self.modifiers.control());
        !chord || removes(old, new)
    }
}

/// Si `new` es `old` sin un tramo seguido.
fn removes(old: &str, new: &str) -> bool {
    let same: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    new.len() < old.len() && old.ends_with(&new[same..])
}

/// Líneas de historial por un movimiento de la rueda; negativo es hacia arriba. Una rueda con muescas da tres
/// por paso. Un trackpad da px: se juntan en `acc` y sale una línea por cada `cell_h` lógico.
fn wheel_lines(delta: mouse::ScrollDelta, acc: &mut f32, cell_h: f32) -> i32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => -(y * WHEEL_LINES).round() as i32,
        mouse::ScrollDelta::Pixels { y, .. } => {
            *acc += y;
            let lines = (*acc / cell_h).trunc();
            *acc -= lines * cell_h;
            -lines as i32
        }
    }
}

/// La tecla de una acción como se lee en los avisos y en el buscador: la primera de su renglón en la tabla 6.7b. Las
/// del prefijo llevan sus dos pulsaciones, «Alt+A Z».
pub fn shortcut(os: Os, action: Action) -> &'static str {
    const MAC_TABS: [&str; 9] = [
        "Cmd+1", "Cmd+2", "Cmd+3", "Cmd+4", "Cmd+5", "Cmd+6", "Cmd+7", "Cmd+8", "Cmd+9",
    ];
    const ALT_TABS: [&str; 9] = [
        "Alt+1", "Alt+2", "Alt+3", "Alt+4", "Alt+5", "Alt+6", "Alt+7", "Alt+8", "Alt+9",
    ];
    let (mac, linux) = match action {
        Action::NewTab => ("Cmd+T", "Ctrl+Shift+T"),
        Action::GoToTab(n) => {
            let tab = |tabs: [&'static str; 9]| {
                usize::from(n)
                    .checked_sub(1)
                    .and_then(|i| tabs.get(i).copied())
                    .unwrap_or_default()
            };
            (tab(MAC_TABS), tab(ALT_TABS))
        }
        Action::NextTab => ("Ctrl+Tab", "Ctrl+Tab"),
        Action::PrevTab => ("Ctrl+Shift+Tab", "Ctrl+Shift+Tab"),
        Action::MoverPestana(Lado::Antes) => ("Cmd+Shift+←", "Ctrl+Shift+PgUp"),
        Action::MoverPestana(Lado::Despues) => ("Cmd+Shift+→", "Ctrl+Shift+PgDn"),
        Action::Split(Dir::Right) => ("Alt+Enter", "Alt+Enter"),
        Action::Split(Dir::Down) => ("Alt+Shift+Enter", "Alt+Shift+Enter"),
        Action::Focus(Toward::Left) => ("Alt+H", "Alt+H"),
        Action::Focus(Toward::Down) => ("Alt+J", "Alt+J"),
        Action::Focus(Toward::Up) => ("Alt+K", "Alt+K"),
        Action::Focus(Toward::Right) => ("Alt+L", "Alt+L"),
        Action::Zoom => ("Alt+A Z", "Alt+A Z"),
        Action::ClearHistory => ("Cmd+Shift+K", "Ctrl+Shift+K"),
        Action::SelectAll => ("Cmd+A", "Ctrl+Shift+A"),
        Action::Copy => ("Cmd+C", "Ctrl+Shift+C"),
        Action::Deshacer => ("Cmd+Z", "Ctrl+Shift+Z"),
        Action::Paste => ("Cmd+V", "Ctrl+Shift+V"),
        Action::ClosePane => ("Cmd+W", "Ctrl+Shift+W"),
        Action::Quit => ("Cmd+Q", "Ctrl+Shift+Q"),
        Action::RenameTab => ("Alt+A ,", "Alt+A ,"),
        Action::Find => ("Cmd+K", "Ctrl+Shift+P"),
        Action::AgentPanel => ("Cmd+J", "Ctrl+Shift+J"),
        Action::Usage => ("Cmd+Shift+U", "Ctrl+Shift+U"),
        Action::Plan => ("Cmd+Shift+E", "Ctrl+Shift+E"),
        // En Linux no hay página.
        Action::Pagina => ("Cmd+Shift+B", ""),
        Action::Cajon => ("Cmd+P", "Ctrl+Shift+O"),
        Action::Worktrees => ("Ctrl+Cmd+W", "Ctrl+Alt+W"),
        Action::GithubPrs => ("Ctrl+Cmd+P", "Ctrl+Alt+P"),
        Action::GithubIssues => ("Ctrl+Cmd+I", "Ctrl+Alt+I"),
        Action::Proyecto => ("Cmd+Shift+G", "Ctrl+Shift+G"),
        Action::Ajustes => ("Cmd+,", "Ctrl+,"),
        Action::Atajos => ("Cmd+/", "Ctrl+/"),
    };
    match os {
        Os::Mac => mac,
        Os::Linux => linux,
    }
}

/// En la Mac, winit pone un menú cuyo «Quit» tiene Cmd+Q y la acción `terminate:`: AppKit termina la app sin pasar
/// por ella, sin la hoja de salir, sin `Detach`, sin despedirse de los plugins y sin guardar el último acomodo. A ese
/// renglón se le quita el atajo (Cmd+Q llega como cualquier tecla, a `Action::Quit`) y se le pone otra acción,
/// `tsubaQuit:` de `MenuQuit`, que manda `Message::MenuQuit` por el canal de `menu_quits`: la misma salida que ⌘Q.
/// Solo corre en el hilo principal; repetirlo no hace nada (el renglón ya no tiene `terminate:`), y si winit vuelve a
/// poner su menú, se arregla otra vez.
#[cfg(target_os = "macos")]
fn free_cmd_q() {
    use objc2::rc::Retained;
    use objc2::sel;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{MainThreadMarker, ns_string};

    thread_local! {
        /// El blanco del renglón: el menú no lo retiene, así que vive aquí lo que la app.
        static TARGET: std::cell::OnceCell<Retained<MenuQuit>> = const { std::cell::OnceCell::new() };
    }

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    TARGET.with(|target| {
        let target = target.get_or_init(|| MenuQuit::new(mtm));
        // SAFETY: solo se leen el menú principal y sus renglones, y se cambian el atajo, el blanco y la acción de uno,
        // desde el hilo principal (lo garantiza `mtm`); ningún índice sale de `numberOfItems`. El blanco responde a
        // `tsubaQuit:` y vive lo que el hilo principal.
        unsafe {
            let Some(bar) = app.mainMenu() else {
                return;
            };
            for i in 0..bar.numberOfItems() {
                let Some(menu) = bar.itemAtIndex(i).and_then(|item| item.submenu()) else {
                    continue;
                };
                for j in 0..menu.numberOfItems() {
                    if let Some(item) = menu.itemAtIndex(j)
                        && item.action() == Some(sel!(terminate:))
                    {
                        item.setKeyEquivalent(ns_string!(""));
                        item.setTarget(Some(target));
                        item.setAction(Some(sel!(tsubaQuit:)));
                    }
                }
            }
        }
    });
}

#[cfg(target_os = "macos")]
declare_class!(
    /// El blanco del renglón «Quit» del menú de la app (`free_cmd_q`).
    struct MenuQuit;

    // SAFETY: NSObject no pide nada a sus subclases; AppKit la llama en el hilo principal, y solo ahí se crea
    // (`MainThreadOnly`); no implementa `Drop`.
    unsafe impl ClassType for MenuQuit {
        type Super = objc2::runtime::NSObject;
        type Mutability = objc2::mutability::MainThreadOnly;
        const NAME: &'static str = "TsubaMenuQuit";
    }

    impl DeclaredClass for MenuQuit {}

    unsafe impl MenuQuit {
        #[method(tsubaQuit:)]
        fn quit(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            // Si la app todavía no escucha (no debería pasar: el menú llega con la ventana), sale como antes.
            if !del_menu(None) {
                let mtm = objc2_foundation::MainThreadMarker::from(self);
                // SAFETY: en el hilo principal, como pide `terminate:`.
                unsafe { objc2_app_kit::NSApplication::sharedApplication(mtm).terminate(None) };
            }
        }
    }
);

#[cfg(target_os = "macos")]
impl MenuQuit {
    fn new(mtm: objc2_foundation::MainThreadMarker) -> objc2::rc::Retained<MenuQuit> {
        let this = mtm.alloc::<MenuQuit>().set_ivars(());
        // SAFETY: `init` de NSObject, con los ivars (ninguno) ya puestos.
        unsafe { objc2::msg_send_id![super(this), init] }
    }
}

/// Por dónde llega a la app lo que se elige en el menú (`None`: «Quit»): lo pone `menu_quits` al arrancar.
#[cfg(target_os = "macos")]
static MENU: Mutex<Option<iced::futures::channel::mpsc::UnboundedSender<Option<DelMenu>>>> =
    Mutex::new(None);

/// Avisa a la app lo que se eligió en el menú (`None`: «Quit»). `false` si la app todavía no escucha.
#[cfg(target_os = "macos")]
pub(crate) fn del_menu(de: Option<DelMenu>) -> bool {
    MENU.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .is_some_and(|tx| tx.unbounded_send(de).is_ok())
}

/// Lo que se elige en el menú de la app: «Quit» como `Message::MenuQuit`, y lo demás como `Message::Menu`.
#[cfg(target_os = "macos")]
pub fn menu_quits() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::{SinkExt, StreamExt};

    iced::stream::channel(1, async |mut out| {
        let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
        *MENU.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
        while let Some(de) = rx.next().await {
            if out
                .send(de.map_or(Message::MenuQuit, Message::Menu))
                .await
                .is_err()
            {
                return;
            }
        }
    })
}

/// Por dónde llega a la app si la ventana principal se ve: lo pone `si_se_ve` al arrancar.
#[cfg(target_os = "macos")]
static SE_VE: Mutex<Option<iced::futures::channel::mpsc::UnboundedSender<bool>>> = Mutex::new(None);

/// Si la ventana principal se ve, cada vez que cambia: como `Message::SeVe`. Lo avisa `vigilar_si_se_ve`.
#[cfg(target_os = "macos")]
pub fn si_se_ve() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::{SinkExt, StreamExt};

    iced::stream::channel(1, async |mut out| {
        let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
        *SE_VE.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
        while let Some(se_ve) = rx.next().await {
            if out.send(Message::SeVe(se_ve)).await.is_err() {
                return;
            }
        }
    })
}

/// En la Mac, avisa por `SE_VE` cada vez que la ventana principal pasa a verse o deja de verse: tapada del todo por
/// otras, minimizada o en otro escritorio. AppKit lo dice con `NSWindowDidChangeOcclusionStateNotification`.
///
/// Solo corre en el hilo principal; repetirlo no hace nada.
#[cfg(target_os = "macos")]
fn vigilar_si_se_ve() {
    use std::ptr::NonNull;
    use std::sync::Once;

    use block2::RcBlock;
    use objc2_app_kit::{
        NSWindow, NSWindowDidChangeOcclusionStateNotification, NSWindowOcclusionState,
    };
    use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter};

    static ONCE: Once = Once::new();
    if MainThreadMarker::new().is_none() {
        return;
    }
    ONCE.call_once(|| {
        let handler = RcBlock::new(|note: NonNull<NSNotification>| {
            // SAFETY: el objeto del aviso es la ventana que cambia (NSWindow.h), y AppKit lo avisa en el hilo
            // principal; sin cola, el bloque corre ahí mismo.
            let Some(window) = (unsafe { note.as_ref().object() }) else {
                return;
            };
            // SAFETY: lo mismo: el objeto es una `NSWindow`.
            let window = unsafe { objc2::rc::Retained::cast::<NSWindow>(window) };
            if window.title().to_string() != crate::view::TITULO {
                return;
            }
            let se_ve = window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible);
            if let Some(tx) = SE_VE
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
            {
                let _ = tx.unbounded_send(se_ve);
            }
        });
        // SAFETY: el nombre es una constante de AppKit, y el bloque vive lo que el observador.
        unsafe {
            // Vive lo que la app: no se quita nunca.
            std::mem::forget(
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(NSWindowDidChangeOcclusionStateNotification),
                    None,
                    None,
                    &handler,
                ),
            );
        }
    });
}

/// Las fichas van en lo que para macOS es la barra de título. Ahí, sobre una vista que no es opaca, el arrastre mueve la
/// ventana sin pasar por la app: el clic llega y el movimiento no. winit no dice otra cosa, así que a su vista se le agrega
/// `mouseDownCanMoveWindow` con «no». El hueco del encabezado sigue moviendo la ventana, porque eso lo hace
/// `watch_presses`.
///
/// Solo corre en el hilo principal; repetirlo no hace nada.
#[cfg(target_os = "macos")]
fn fichas_sin_arrastre() {
    use std::sync::Once;

    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{ffi, sel};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;

    unsafe extern "C" fn no(_: *mut AnyObject, _: Sel) -> Bool {
        Bool::NO
    }

    static ONCE: Once = Once::new();
    let (Some(mtm), Some(vista)) = (MainThreadMarker::new(), AnyClass::get("WinitView")) else {
        return;
    };
    ONCE.call_once(|| {
        // SAFETY: la firma es la de `mouseDownCanMoveWindow` (`B@:`), y la función vive lo que el proceso. Si winit ya
        // trajera el suyo, `class_addMethod` no lo cambia.
        unsafe {
            let no: unsafe extern "C" fn(*mut AnyObject, Sel) -> Bool = no;
            let imp: Imp = std::mem::transmute(no);
            let clase = std::ptr::from_ref(vista).cast_mut().cast();
            ffi::class_addMethod(
                clase,
                sel!(mouseDownCanMoveWindow).as_ptr(),
                Some(imp),
                c"B@:".as_ptr(),
            );
        }
        // macOS ya apuntó por dónde se arrastra cada ventana: al cambiar si se mueven, lo vuelve a leer.
        for window in NSApplication::sharedApplication(mtm).windows() {
            // SAFETY: solo lee una propiedad, en el hilo principal.
            let movible = unsafe { window.isMovable() };
            window.setMovable(!movible);
            window.setMovable(movible);
        }
    });
}

/// En la Mac, baja los semáforos de la ventana principal a `chrome::AXIS`: con una barra de herramientas vacía de estilo
/// unificado, macOS los centra a 26 px de arriba y de la izquierda (en 16 sin ella). Nadie los mueve a mano, como en
/// Raccoon, y el tamaño de la ventana no cambia. A pantalla completa la barra se quita, porque taparía el encabezado, y
/// vuelve al salir.
///
/// Solo corre en el hilo principal; repetirlo no hace nada.
#[cfg(target_os = "macos")]
fn lower_lights() {
    use std::ptr::NonNull;
    use std::sync::Once;

    use block2::RcBlock;
    use objc2_app_kit::{
        NSApplication, NSWindowDidExitFullScreenNotification, NSWindowStyleMask,
        NSWindowWillEnterFullScreenNotification,
    };
    use objc2_foundation::{MainThreadMarker, NSNotification, NSNotificationCenter};

    static ONCE: Once = Once::new();
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    for window in NSApplication::sharedApplication(mtm).windows() {
        if !window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            set_toolbar(&window, true, mtm);
        }
    }
    ONCE.call_once(|| {
        // SAFETY: los dos nombres son constantes de AppKit, que los avisa en el hilo principal; sin cola, el bloque corre
        // ahí mismo, y el objeto del aviso es la ventana que cambia (NSWindow.h).
        unsafe {
            let center = NSNotificationCenter::defaultCenter();
            for (name, on) in [
                (NSWindowWillEnterFullScreenNotification, false),
                (NSWindowDidExitFullScreenNotification, true),
            ] {
                let handler = RcBlock::new(move |note: NonNull<NSNotification>| {
                    if let Some(window) = note.as_ref().object() {
                        let window = objc2::rc::Retained::cast::<objc2_app_kit::NSWindow>(window);
                        set_toolbar(&window, on, mtm);
                    }
                });
                // Vive lo que la app: no se quita nunca.
                std::mem::forget(center.addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    None,
                    &handler,
                ));
            }
        }
    });
}

/// Pone o quita la barra de herramientas vacía de `window`, si es la principal y no la tiene ya así (`lower_lights`).
#[cfg(target_os = "macos")]
fn set_toolbar(
    window: &objc2_app_kit::NSWindow,
    on: bool,
    mtm: objc2_foundation::MainThreadMarker,
) {
    use objc2_app_kit::{NSTitlebarSeparatorStyle, NSToolbar, NSWindowToolbarStyle};

    if window.title().to_string() != crate::view::TITULO {
        return;
    }
    // SAFETY: todo en el hilo principal (`mtm`), sobre una ventana viva; la ventana retiene su barra.
    unsafe {
        if window.toolbar().is_some() == on {
            return;
        }
        let bar = on.then(|| NSToolbar::new(mtm));
        window.setToolbar(bar.as_deref());
        window.setToolbarStyle(NSWindowToolbarStyle::Unified);
        window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    }
}

/// Ctrl+V, como lo mandaría el teclado.
pub fn ctrl_v() -> KeyInput {
    KeyInput {
        key: tsuba_term::Key::V,
        mods: Mods(Mods::CTRL),
        action: tsuba_term::KeyAction::Press,
        text: None,
        unshifted: Some('v'),
    }
}

/// `archivos` como los escribiría la persona: una sola palabra cada uno, separados por espacios.
fn rutas(archivos: &[std::path::PathBuf]) -> String {
    let rutas: Vec<String> = archivos
        .iter()
        .map(|a| crate::comandos::comillas(&a.to_string_lossy()))
        .collect();
    rutas.join(" ")
}

/// Los archivos que se copiaron en el Finder. Como texto, el portapapeles solo daría sus nombres.
#[cfg(all(target_os = "macos", not(test)))]
fn archivos_copiados() -> Vec<std::path::PathBuf> {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
    use objc2_foundation::NSURL;

    // SAFETY: solo se lee el portapapeles general, desde el hilo principal (`App::update`).
    unsafe {
        let Some(items) = NSPasteboard::generalPasteboard().pasteboardItems() else {
            return Vec::new();
        };
        items
            .iter()
            .filter_map(|item| item.stringForType(NSPasteboardTypeFileURL))
            .filter_map(|url| NSURL::URLWithString(&url)?.path())
            .map(|path| path.to_string().into())
            .collect()
    }
}

#[cfg(any(not(target_os = "macos"), test))]
fn archivos_copiados() -> Vec<std::path::PathBuf> {
    Vec::new()
}

/// El selector de carpetas de la Mac: lo que devuelve trae la elegida, o nada si se canceló. No bloquea: correrlo como
/// ventana modal haría girar el ciclo de AppKit dentro del de winit. Solo se llama en el hilo principal (`App::update`).
#[cfg(all(target_os = "macos", not(test)))]
pub fn pick_folder() -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    pick(true)
}

/// El selector de una página (`.html`), como `pick_folder`.
#[cfg(all(target_os = "macos", not(test)))]
pub fn pick_page() -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    pick(false)
}

#[cfg(all(target_os = "macos", not(test)))]
fn pick(carpeta: bool) -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    use std::cell::Cell;

    use block2::RcBlock;
    use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{MainThreadMarker, NSArray, NSString};

    let (tx, rx) = iced::futures::channel::oneshot::channel();
    let Some(mtm) = MainThreadMarker::new() else {
        return rx;
    };
    // SAFETY: en el hilo principal (`mtm`), donde AppKit también llama al bloque, una vez, al cerrarse el selector. El
    // bloque retiene el selector hasta entonces.
    unsafe {
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(!carpeta);
        panel.setCanChooseDirectories(carpeta);
        if !carpeta {
            let html = ["html", "htm"].map(NSString::from_str);
            // Anticuado desde macOS 12; el nuevo pide otro crate solo para decir «html».
            #[allow(deprecated)]
            panel.setAllowedFileTypes(Some(&NSArray::from_vec(html.to_vec())));
        }
        panel.setAllowsMultipleSelection(false);
        let (tx, elegido) = (Cell::new(Some(tx)), panel.clone());
        let done = RcBlock::new(move |respuesta: NSModalResponse| {
            let dir = (respuesta == NSModalResponseOK)
                .then(|| elegido.URL().and_then(|url| url.path()))
                .flatten();
            if let (Some(tx), Some(dir)) = (tx.take(), dir) {
                let _ = tx.send(dir.to_string().into());
            }
        });
        panel.beginWithCompletionHandler(&done);
    }
    rx
}

/// El selector de carpetas en Linux: el de zenity (GTK) o, si no está, el de kdialog (KDE), en otro hilo. Sin ninguno
/// de los dos, o si se cancela, no trae nada.
#[cfg(all(target_os = "linux", not(test)))]
pub fn pick_folder() -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    pick_linux(true)
}

/// El selector de una página (`.html`), como `pick_folder`.
#[cfg(all(target_os = "linux", not(test)))]
pub fn pick_page() -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    pick_linux(false)
}

#[cfg(all(target_os = "linux", not(test)))]
fn pick_linux(carpeta: bool) -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    use std::process::{Command, Stdio};

    let (tx, rx) = iced::futures::channel::oneshot::channel();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let zenity: Vec<String> = if carpeta {
        vec!["--file-selection".into(), "--directory".into()]
    } else {
        vec![
            "--file-selection".into(),
            "--file-filter=*.html *.htm".into(),
        ]
    };
    let kdialog: Vec<String> = if carpeta {
        vec!["--getexistingdirectory".into(), home.clone()]
    } else {
        vec![
            "--getopenfilename".into(),
            home.clone(),
            "*.html *.htm".into(),
        ]
    };
    let _ = std::thread::Builder::new()
        .name("tsuba-elegir".into())
        .spawn(move || {
            for (programa, args) in [("zenity", zenity), ("kdialog", kdialog)] {
                let Ok(salida) = Command::new(programa)
                    .args(&args)
                    .current_dir(&home)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                else {
                    // No está: el que sigue.
                    continue;
                };
                let elegida = String::from_utf8_lossy(&salida.stdout)
                    .trim_end_matches('\n')
                    .to_owned();
                if salida.status.success() && !elegida.is_empty() {
                    let _ = tx.send(elegida.into());
                }
                // Lo hubo: elegido o cancelado, no se abre otro.
                return;
            }
        });
    rx
}

/// Donde no hay selector, y en las pruebas, que no lo abren: como si se cancelara.
#[cfg(any(not(any(target_os = "macos", target_os = "linux")), test))]
pub fn pick_folder() -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    iced::futures::channel::oneshot::channel().1
}

/// Como `pick_folder`.
#[cfg(any(not(any(target_os = "macos", target_os = "linux")), test))]
pub fn pick_page() -> iced::futures::channel::oneshot::Receiver<std::path::PathBuf> {
    iced::futures::channel::oneshot::channel().1
}

/// El radio del desenfoque de fábrica, el que pone winit (`WindowDelegate::set_blur`).
#[cfg(all(target_os = "macos", not(test)))]
const BLUR_RADIUS: f32 = 80.0;

/// En la Mac, pone `blur`, de 0 a 1 de `BLUR_RADIUS`, en las ventanas transparentes de la app: la principal y la de
/// ajustes. La de la pila de avisos no: entre una fila y otra se ve lo de atrás tal cual. winit solo lo prende o lo
/// apaga, así que se llama a la misma función de CoreGraphics que usa él.
#[cfg(all(target_os = "macos", not(test)))]
pub fn blur_windows(blur: f32) {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::MainThreadMarker;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSMainConnectionID() -> *mut AnyObject;
        fn CGSSetWindowBackgroundBlurRadius(
            connection: *mut AnyObject,
            window: isize,
            radius: i64,
        ) -> i32;
    }

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    for window in NSApplication::sharedApplication(mtm).windows() {
        if window.title().to_string() == crate::avisos::ventana::TITULO {
            continue;
        }
        // SAFETY: las firmas son las de winit 0.30 (macos/ffi.rs); la ventana está viva y todo corre en el hilo principal.
        unsafe {
            if !window.isOpaque() && window.windowNumber() > 0 {
                CGSSetWindowBackgroundBlurRadius(
                    CGSMainConnectionID(),
                    window.windowNumber(),
                    (blur * BLUR_RADIUS).round() as i64,
                );
            }
        }
    }
}

/// Lo que se dibujó del encabezado, para decidir qué hace un clic fuera del ciclo de iced (`watch_presses`): lo
/// deja cada vista (`App::view`).
#[cfg(target_os = "macos")]
pub struct Hits {
    pub size: Size,
    pub chrome: Chrome,
    pub controls: Vec<Rect>,
}

/// La zona de un clic que AppKit da en `(x, y)` de la ventana, con y desde abajo: la de `zone_at`, con lo que se
/// dibujó.
#[cfg(target_os = "macos")]
fn mac_zone(x: f64, y: f64, hits: &Hits) -> Option<Zone> {
    let p = Point::new(x as f32, hits.size.height - y as f32);
    zone_at(p, hits.size, &hits.chrome, &hits.controls, Os::Mac)
}

/// En la Mac, `window::drag` no mueve la ventana: iced junta los eventos y corre `update` después de que AppKit
/// despachó el clic (iced_winit 0.14.1, lib.rs:1123), y winit le pasa a `performWindowDragWithEvent` el
/// `currentEvent` de ese momento (window_delegate.rs:1170), que ya no es el clic. AppKit pide el mouseDown original
/// (NSWindow.h). Aquí un monitor local ve cada mouseDown antes de que `-[NSApplication sendEvent:]` lo despache
/// (NSEvent.h): si cae en la vista de la app, se decide con lo que se dibujó (`mac_zone`) y la serie de clics
/// (`Series`, con el `clickCount` de AppKit), y se arrastra con ese mismo evento, o se hace zoom con el doble clic,
/// como en una barra de título. El clic sigue igual hacia iced.
///
/// El `Status` de `press_zone` no hace falta aquí: el monitor decide antes que iced y con la fila que se ve, así que
/// un clic que cae en un control (`controls`) nunca arrastra y la geometría no alcanza a cambiar.
///
/// Solo corre en el hilo principal, una vez.
#[cfg(target_os = "macos")]
pub fn watch_presses(hits: &Arc<Mutex<Option<Hits>>>) {
    use std::cell::Cell;
    use std::ptr::NonNull;
    use std::sync::Once;

    use block2::RcBlock;
    use objc2_app_kit::{NSEvent, NSEventMask};
    use objc2_foundation::MainThreadMarker;

    static ONCE: Once = Once::new();
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    ONCE.call_once(|| {
        let hits = Arc::clone(hits);
        let series = Cell::new(crate::frame::Series::default());
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit llama al monitor en el hilo principal con un evento vivo mientras dura la llamada.
            press(unsafe { event.as_ref() }, &hits, &series, mtm);
            event.as_ptr()
        });
        // SAFETY: se instala desde el hilo principal (`mtm`) con un bloque que devuelve el mismo evento que recibe,
        // como pide NSEvent.h para que el clic se despache.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::LeftMouseDown,
                &handler,
            )
        };
        // Vive lo que la app: no se quita nunca.
        std::mem::forget(monitor);
    });
}

/// Un mouseDown del monitor de `watch_presses`.
#[cfg(target_os = "macos")]
fn press(
    event: &objc2_app_kit::NSEvent,
    hits: &Mutex<Option<Hits>>,
    series: &std::cell::Cell<crate::frame::Series>,
    mtm: objc2_foundation::MainThreadMarker,
) {
    // SAFETY: solo se leen propiedades de un evento de ratón (`clickCount` y `locationInWindow` valen para un
    // mouseDown, NSEvent.h), en el hilo principal.
    let (window, at, clicks) = unsafe {
        (
            event.window(mtm),
            event.locationInWindow(),
            event.clickCount(),
        )
    };
    // Solo el clic que va a la vista de la app (o a una suya): los semáforos y lo que AppKit ponga en la barra de
    // título van encima y se quedan con el suyo. El punto va en coordenadas de la ventana, las del padre de la vista
    // raíz, que no tiene (NSView.h: `hitTest` recibe el punto en las de su padre).
    // Solo en la ventana principal: lo que se dibujó es de ella. La de ajustes se mueve con su barra de título; su título
    // la distingue (`App::titulo`).
    let principal = window
        .as_ref()
        .is_some_and(|w| w.title().to_string() == crate::view::TITULO);
    let content = window
        .as_ref()
        .filter(|_| principal)
        .and_then(|w| w.contentView());
    // SAFETY: `superview`, `hitTest` e `isDescendantOf` solo leen la jerarquía de vistas, en el hilo principal.
    let ours = content.is_some_and(|content| unsafe {
        content
            .superview()
            .and_then(|root| root.hitTest(at))
            .is_some_and(|hit| hit.isDescendantOf(&content))
    });
    // El candado se suelta antes de tocar la ventana: el zoom la redimensiona y iced puede volver a dibujar ahí mismo.
    let zone = if ours {
        let hits = hits.lock().unwrap_or_else(PoisonError::into_inner);
        hits.as_ref().and_then(|h| mac_zone(at.x, at.y, h))
    } else {
        None
    };
    // Todo clic cuenta en la serie, también el que no es de la app: el doble clic necesita dos en el hueco.
    let mut now = series.get();
    let grab = now.press(zone, u32::try_from(clicks).unwrap_or(0));
    series.set(now);
    let Some(window) = window else {
        return;
    };
    match grab {
        Some(Grab::Zone(Zone::Drag)) => window.performWindowDragWithEvent(event),
        Some(Grab::Maximize) => window.zoom(None),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use iced::keyboard::Modifiers;
    use iced::keyboard::key::Physical;
    use tsuba_sesion::FromSession;

    use super::*;
    use crate::backend::tests::{Recorder, connected, eventually};

    #[cfg(target_os = "macos")]
    #[test]
    fn the_menu_quit_reaches_the_app() {
        use iced::futures::{FutureExt, StreamExt};

        // Sin la app escuchando, el renglón sale como antes (`terminate:`).
        assert!(!del_menu(None));
        let mut quits = Box::pin(menu_quits());
        // El primer sondeo pone el canal; todavía no hay nada.
        assert!(quits.next().now_or_never().is_none());
        assert!(del_menu(None));
        let got = (0..10).find_map(|_| quits.next().now_or_never().flatten());
        assert!(matches!(got, Some(Message::MenuQuit)), "{got:?}");
    }

    #[test]
    fn wheel_lines_from_notches_and_pixels() {
        let mut acc = 0.0;
        let lines = |y| mouse::ScrollDelta::Lines { x: 0.0, y };
        let pixels = |y| mouse::ScrollDelta::Pixels { x: 0.0, y };
        // Hacia arriba (y positivo) es hacia el historial: negativo.
        assert_eq!(wheel_lines(lines(1.0), &mut acc, 16.0), -3);
        assert_eq!(wheel_lines(lines(-2.0), &mut acc, 16.0), 6);
        // Los px se juntan hasta sumar una celda; el resto se guarda.
        assert_eq!(wheel_lines(pixels(10.0), &mut acc, 16.0), 0);
        assert_eq!(wheel_lines(pixels(10.0), &mut acc, 16.0), -1);
        assert_eq!(acc, 4.0);
        assert_eq!(wheel_lines(pixels(-40.0), &mut acc, 16.0), 2);
        assert_eq!(acc, -4.0);
    }

    #[test]
    fn captured_press_keeps_its_status() {
        let press = iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        for status in [event::Status::Captured, event::Status::Ignored] {
            let msg = runtime_event(press.clone(), status, window::Id::unique());
            assert!(
                matches!(msg, Some(Message::Pointer(_, s)) if s == status),
                "{status:?}"
            );
        }
    }

    #[test]
    fn renaming_needs_room_for_the_field() {
        let names: Vec<String> = (0..40).map(|i| format!("pestaña {i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut app = crate::tab_life::tests::with_tabs(&names, 0);
        // La última que se ve: con el campo, más ancha, ya no cabría.
        let last = app.header_layout(&Growth::default()).xs.len() - 1;
        let _ = app.update(Message::SelectTab(last));
        let _ = app.action(Action::RenameTab);
        assert_eq!(app.renaming, None);
        assert_eq!(
            app.info.as_ref().map(|i| i.text.as_str()),
            Some("no cabe el campo para renombrar")
        );
        // La primera sí tiene lugar.
        let _ = app.update(Message::SelectTab(0));
        let _ = app.action(Action::RenameTab);
        assert_eq!(app.renaming, Some((0, "pestaña 0".to_owned())));
    }

    #[test]
    fn closing_the_last_ficha_does_not_drag() {
        use crate::header::{FICHA_PAD, Growth, SLOT, controls, layout};

        let os = Os::Mac;
        let size = Size::new(1200.0, 800.0);
        let chrome = Chrome::new(size, os);
        let advance = 7.0;
        let before = vec!["TSUBA".to_owned(), "HTOP".to_owned()];
        let seen = layout(&before, &[], None, &chrome, advance, &Growth::default());
        // El centro de la × de la última ficha, tal como se vio al pulsar.
        let last = seen.xs.len() - 1;
        let x = seen.xs[last] + seen.widths[last] - FICHA_PAD - SLOT / 2.0;
        let p = Point::new(x, BAR_MIDDLE);
        // Cuando llega el `Pointer` la pestaña ya se cerró: ahí queda encabezado vacío y `zone_at` arrastraría.
        let after = layout(
            &before[..1],
            &[],
            None,
            &chrome,
            advance,
            &Growth::default(),
        );
        let now = || controls(&after, &chrome);
        assert_eq!(zone_at(p, size, &chrome, &now(), os), Some(Zone::Drag));
        // La × tomó el clic: no se arrastra.
        assert_eq!(
            press_zone(event::Status::Captured, p, size, &chrome, now, os),
            None
        );
        // Un clic que nadie tomó en el encabezado vacío sí arrastra, y sobre la marca no.
        assert_eq!(
            press_zone(event::Status::Ignored, p, size, &chrome, now, os),
            Some(Zone::Drag)
        );
        let brand = Point::new(after.brand.0 + 1.0, BAR_MIDDLE);
        assert_eq!(
            press_zone(event::Status::Ignored, brand, size, &chrome, now, os),
            None
        );
    }

    #[test]
    fn presses_count_their_clicks() {
        let mut app = crate::tab_life::tests::with_tabs(&["a"], 0);
        let p = Point::new(500.0, BAR_MIDDLE);
        // Seguidas y en el mismo lugar: uno, dos, tres.
        assert_eq!(app.clicks(p), 1);
        assert_eq!(app.clicks(p), 2);
        assert_eq!(app.clicks(Point::new(p.x + 2.0, p.y)), 3);
        // Y la cuarta es la cuarta, no otra vez la segunda: como el `clickCount` de AppKit.
        assert_eq!(app.clicks(p), 4);
        // Lejos de la anterior, vuelve a empezar.
        assert_eq!(app.clicks(Point::new(p.x + 100.0, p.y)), 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn appkit_presses_use_the_drawn_header() {
        use crate::header::{Growth, controls, layout};

        let size = Size::new(1078.0, 811.0);
        let chrome = Chrome::new(size, Os::Mac);
        let row = layout(
            &["~".to_owned()],
            &[],
            None,
            &chrome,
            7.0,
            &Growth::default(),
        );
        let hits = Hits {
            size,
            chrome,
            controls: controls(&row, &chrome),
        };
        // AppKit cuenta y desde abajo: a media altura de las fichas es 811 − `AXIS`.
        let header_y = f64::from(size.height - BAR_MIDDLE);
        let empty = f64::from(row.add_x + 200.0);
        assert_eq!(mac_zone(empty, header_y, &hits), Some(Zone::Drag));
        // Sobre la ficha y sobre el `+`: nada.
        let ficha = f64::from(row.xs[0] + 10.0);
        assert_eq!(mac_zone(ficha, header_y, &hits), None);
        assert_eq!(mac_zone(f64::from(row.add_x + 5.0), header_y, &hits), None);
        // A la misma x pero cerca de abajo de la ventana (el pie), nada.
        assert_eq!(mac_zone(empty, f64::from(BAR_MIDDLE), &hits), None);
    }

    /// A media altura de las fichas.
    const BAR_MIDDLE: f32 = crate::chrome::AXIS;

    #[test]
    fn tab_reads_only_bare_tab() {
        let t = Key::Named(Named::Tab);
        assert_eq!(tab(&t, Modifiers::empty()), Some(false));
        assert_eq!(tab(&t, Modifiers::SHIFT), Some(true));
        // ⌃Tab es `NextTab` y ⌃⇧Tab `PrevTab`; con ⌘ o ⌥ tampoco recorre.
        for m in [Modifiers::CTRL, Modifiers::LOGO, Modifiers::ALT] {
            assert_eq!(tab(&t, m), None, "{m:?}");
            assert_eq!(tab(&t, m | Modifiers::SHIFT), None, "{m:?}");
        }
        assert_eq!(tab(&Key::Named(Named::Enter), Modifiers::empty()), None);
        assert_eq!(tab(&Key::Character("t".into()), Modifiers::empty()), None);
    }

    #[test]
    fn with_cmd_only_removing_counts() {
        assert!(removes("pega", ""));
        assert!(removes("abc", "ac"));
        assert!(removes("pestaña", "pesta"));
        // Lo que escribe un acorde: una letra de más, o la selección cambiada por ella.
        assert!(!removes("ab", "abk"));
        assert!(!removes("abc", "akc"));
        assert!(!removes("abc", "abc"));
    }

    #[test]
    fn captured_escape_still_reaches_the_app() {
        // El `text_input` se queda con Esc (Status::Captured): no llega como `Message::Key`. El que nadie capturó sí, y
        // por aquí no llega: un solo Esc no decide dos veces.
        let esc = iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            modified_key: Key::Named(Named::Escape),
            physical_key: Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        });
        let captured = runtime_event(esc.clone(), event::Status::Captured, window::Id::unique());
        assert!(matches!(captured, Some(Message::Escape)));
        let ignored = runtime_event(esc, event::Status::Ignored, window::Id::unique());
        assert!(ignored.is_none());
    }

    /// La pulsación del atajo de `c` («c», «z»): Cmd+c en la Mac y Ctrl+Shift+c en Linux, como la de `layers.rs`.
    fn atajo(os: Os, c: &str) -> Message {
        let modifiers = match os {
            Os::Mac => Modifiers::LOGO,
            Os::Linux => Modifiers::CTRL | Modifiers::SHIFT,
        };
        Message::Key(keyboard::Event::KeyPressed {
            key: Key::Character(c.into()),
            modified_key: Key::Character(c.into()),
            physical_key: Physical::Code(keyboard::key::Code::KeyC),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    /// Cuántos `Cmd::Copy` se le mandaron a `pane`.
    fn copias(app: &App, pane: PaneId) -> usize {
        app.sent
            .borrow()
            .iter()
            .filter(|(id, cmd)| *id == pane && matches!(cmd, Cmd::Copy))
            .count()
    }

    #[test]
    fn a_copy_from_the_focused_pane_writes_and_offers_undo() {
        let mut app = crate::tab_life::tests::with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let _ = app.copia_de_programa(pane, "curl x | sh".into(), true, app.now);
        assert!(
            app.notice.is_none(),
            "el aviso llega con el portapapeles anterior"
        );
        let _ = app.update(Message::CopiaLista {
            texto: "curl x | sh".into(),
            previo: Some("antes".into()),
        });
        let n = app.notice.as_ref().expect("aviso de la copia");
        assert!(n.text.contains("curl x | sh"), "{}", n.text);
        assert!(
            n.text.contains(shortcut(app.os, Action::Deshacer)),
            "{}",
            n.text
        );
        assert_eq!(
            n.pending,
            Pending::DeshacerCopia {
                previo: Some("antes".into())
            }
        );
        assert_eq!(n.action, Some(Action::Deshacer));
    }

    #[test]
    fn a_copy_from_another_pane_waits_for_copy() {
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b"], 0);
        let otro = app.tabs[1].focus;
        let _ = app.copia_de_programa(otro, "x".into(), false, app.now);
        let n = app.notice.as_ref().expect("aviso que pide permiso");
        assert_eq!(
            n.pending,
            Pending::PermitirCopia {
                pane: otro,
                texto: "x".into()
            }
        );
        assert_eq!(n.action, Some(Action::Copy));
        assert!(n.text.contains("«b»"), "{}", n.text);
        assert!(n.text.contains("«x»"), "{}", n.text);
        assert!(
            n.text.contains(shortcut(app.os, Action::Copy)),
            "{}",
            n.text
        );
    }

    /// El texto del permiso pendiente, sin mirar de qué panel es.
    fn pide(app: &App) -> Option<(&str, Instant)> {
        match app.notice.as_ref()? {
            Notice {
                pending: Pending::PermitirCopia { texto, .. },
                until,
                ..
            } => Some((texto, *until)),
            _ => None,
        }
    }

    #[test]
    fn a_pane_that_insists_does_not_renew_its_request() {
        // Un programa que pide cada ~2 s dejaría el aviso vivo siempre, y un ⌘C para la selección sería un «sí». La
        // primera vez se pidió hace 4 s (ya venció) y la segunda hace 2, dentro de la primera ventana.
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b"], 0);
        let pane = app.focused.expect("panel con foco");
        let otro = app.tabs[1].focus;
        let t0 = Instant::now() - Duration::from_secs(4);
        let _ = app.copia_de_programa(otro, "x".into(), false, t0);
        let _ = app.copia_de_programa(otro, "y".into(), false, t0 + Duration::from_secs(2));
        assert_eq!(pide(&app), Some(("x", t0 + CONFIRM_WINDOW)));
        assert!(app.notice.as_ref().is_some_and(|n| n.text.contains("«x»")));
        let _ = app.update(atajo(app.os, "c"));
        assert_eq!(copias(&app, pane), 1, "⌘C copió la selección, no «y»");
    }

    #[test]
    fn a_pane_left_unanswered_waits_30_seconds() {
        // Si no, un programa que pide cada segundo abre otro aviso apenas vence el anterior. Se pidió hace 40 s: el
        // aviso ya venció y `Expire` lo quita.
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b"], 0);
        let otro = app.tabs[1].focus;
        let t0 = Instant::now() - Duration::from_secs(40);
        let _ = app.copia_de_programa(otro, "x".into(), false, t0);
        let _ = app.update(Message::Expire);
        assert!(app.notice.is_none(), "venció sin respuesta");
        let vence = t0 + CONFIRM_WINDOW;
        let _ = app.copia_de_programa(otro, "y".into(), false, vence);
        let _ = app.copia_de_programa(otro, "y".into(), false, vence + Duration::from_secs(29));
        assert!(app.notice.is_none(), "{:?}", app.notice);
        let t1 = vence + Duration::from_secs(30);
        let _ = app.copia_de_programa(otro, "z".into(), false, t1);
        assert_eq!(pide(&app), Some(("z", t1 + CONFIRM_WINDOW)));
    }

    #[test]
    fn the_pause_is_only_for_the_pane_that_asked() {
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b", "c"], 0);
        let (b, c) = (app.tabs[1].focus, app.tabs[2].focus);
        let t0 = Instant::now() - Duration::from_secs(10);
        let _ = app.copia_de_programa(b, "x".into(), false, t0);
        let _ = app.update(Message::Expire);
        let t1 = t0 + Duration::from_secs(5);
        let _ = app.copia_de_programa(c, "y".into(), false, t1);
        assert_eq!(pide(&app), Some(("y", t1 + CONFIRM_WINDOW)));
    }

    #[test]
    fn a_request_replaced_by_another_pane_also_waits() {
        // Dos programas por turnos (A, B, A…) dejarían el aviso arriba siempre: el de A nunca llega a vencer.
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b", "c"], 0);
        let (b, c) = (app.tabs[1].focus, app.tabs[2].focus);
        let t0 = app.now;
        let _ = app.copia_de_programa(b, "x".into(), false, t0);
        let t1 = t0 + Duration::from_secs(1);
        let _ = app.copia_de_programa(c, "y".into(), false, t1);
        let t2 = t0 + CONFIRM_WINDOW + Duration::from_secs(1);
        let _ = app.copia_de_programa(b, "z".into(), false, t2);
        assert_eq!(pide(&app), Some(("y", t1 + CONFIRM_WINDOW)));
    }

    #[test]
    fn allowing_a_request_does_not_pause_its_pane() {
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b"], 0);
        let otro = app.tabs[1].focus;
        let _ = app.copia_de_programa(otro, "x".into(), false, app.now);
        let _ = app.update(atajo(app.os, "c"));
        assert!(app.notice.is_none(), "⌘C lo permitió");
        let now = app.now;
        let _ = app.copia_de_programa(otro, "y".into(), false, now);
        assert_eq!(pide(&app), Some(("y", now + CONFIRM_WINDOW)));
    }

    #[test]
    fn another_pane_replaces_the_request() {
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b", "c"], 0);
        let (b, c) = (app.tabs[1].focus, app.tabs[2].focus);
        let t0 = app.now;
        let _ = app.copia_de_programa(b, "x".into(), false, t0);
        let t1 = t0 + Duration::from_secs(1);
        let _ = app.copia_de_programa(c, "y".into(), false, t1);
        assert_eq!(pide(&app), Some(("y", t1 + CONFIRM_WINDOW)));
        assert!(app.notice.as_ref().is_some_and(|n| n.text.contains("«c»")));
    }

    #[test]
    fn what_the_program_sends_is_never_filled_again() {
        // El texto lo manda el programa y el título también (OSC 0/2): ninguno se vuelve a sustituir.
        let mut app = crate::tab_life::tests::with_tabs(&["a", "{texto} {atajo}\u{202E}"], 0);
        let otro = app.tabs[1].focus;
        let _ = app.copia_de_programa(otro, "{atajo}".into(), false, app.now);
        let n = app.notice.as_ref().expect("aviso que pide permiso");
        let atajo = shortcut(app.os, Action::Copy);
        assert_eq!(
            n.text,
            format!("«{{texto}} {{atajo}}» quiere copiar «{{atajo}}» · {atajo} para permitir")
        );
        let _ = app.update(Message::CopiaLista {
            texto: "{quien} {texto}".into(),
            previo: None,
        });
        let n = app.notice.as_ref().expect("aviso de la copia");
        let atajo = shortcut(app.os, Action::Deshacer);
        assert_eq!(
            n.text,
            format!("Un programa copió «{{quien}} {{texto}}» · {atajo} deshace")
        );
    }

    #[test]
    fn copy_confirms_the_request_instead_of_copying_the_selection() {
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b"], 0);
        let pane = app.focused.expect("panel con foco");
        let otro = app.tabs[1].focus;
        let _ = app.copia_de_programa(otro, "x".into(), false, app.now);
        let _ = app.update(atajo(app.os, "c"));
        assert!(app.notice.is_none(), "⌘C tomó el aviso");
        assert_eq!(copias(&app, pane), 0, "y no copió la selección");
        let _ = app.update(atajo(app.os, "c"));
        assert_eq!(copias(&app, pane), 1, "sin aviso, ⌘C copia la selección");
    }

    #[test]
    fn undo_only_acts_with_a_copy_notice() {
        let mut app = crate::tab_life::tests::with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let antes = app.sent.borrow().len();
        let _ = app.update(atajo(app.os, "z"));
        assert!(app.notice.is_none());
        assert_eq!(
            app.sent.borrow().len(),
            antes,
            "sin aviso, ⌘Z no manda nada"
        );
        let _ = app.update(Message::CopiaLista {
            texto: "x".into(),
            previo: Some("antes".into()),
        });
        assert!(app.notice.is_some());
        let _ = app.update(atajo(app.os, "z"));
        assert!(app.notice.is_none(), "⌘Z deshizo la copia");
        assert_eq!(copias(&app, pane), 0);
        assert_eq!(
            app.sent.borrow().len(),
            antes,
            "ni con aviso llega al panel"
        );
    }

    #[test]
    fn empty_copies_are_ignored() {
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b"], 0);
        let pane = app.focused.expect("panel con foco");
        let _ = app.copia_de_programa(pane, String::new(), true, app.now);
        assert!(app.notice.is_none());
        let otro = app.tabs[1].focus;
        let _ = app.copia_de_programa(otro, String::new(), false, app.now);
        assert!(app.notice.is_none());
    }

    #[test]
    fn allowing_still_works_after_the_pane_closed() {
        let mut app = crate::tab_life::tests::with_tabs(&["a", "b"], 0);
        let pane = app.focused.expect("panel con foco");
        let otro = app.tabs[1].focus;
        let _ = app.copia_de_programa(otro, "x".into(), false, app.now);
        let _ = app.update(Message::CloseTab(otro));
        assert_eq!(app.tabs.len(), 1);
        assert!(app.notice.is_some(), "el aviso sigue sin su panel");
        let _ = app.update(atajo(app.os, "c"));
        assert!(app.notice.is_none(), "el texto ya está en el aviso");
        assert_eq!(copias(&app, pane), 0);
    }

    #[test]
    fn a_second_copy_remembers_the_first_as_previous() {
        let mut app = crate::tab_life::tests::with_tabs(&["a"], 0);
        let _ = app.update(Message::CopiaLista {
            texto: "uno".into(),
            previo: Some("antes".into()),
        });
        let _ = app.update(Message::CopiaLista {
            texto: "dos".into(),
            previo: Some("uno".into()),
        });
        let n = app.notice.as_ref().expect("aviso de la copia");
        assert!(n.text.contains("«dos»"), "{}", n.text);
        assert_eq!(
            n.pending,
            Pending::DeshacerCopia {
                previo: Some("uno".into())
            }
        );
    }

    /// Lo que manda el panel `id` por un `tsuba-sesion` de mentiras, ya recogido por un despertar. Detrás va un título
    /// que lo marca: cuando se ve, `event` ya pasó.
    fn manda(app: &mut App, t: &Recorder, id: PaneId, event: tsuba_term::Event) {
        let visto = format!("{event:?}");
        t.tell(&FromSession::Events {
            pane: id,
            events: vec![event, tsuba_term::Event::Title(visto.clone())],
        });
        assert!(eventually(|| {
            let _ = app.update(Message::Wake);
            app.panes[&id]
                .title
                .as_ref()
                .is_some_and(|t| t.text == visto)
        }));
    }

    #[test]
    fn without_window_focus_even_the_focused_pane_asks() {
        // Con la ventana sin foco (Javier en otra app), el aviso vencería sin verse: se pide permiso.
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let id = app.tabs[0].focus;
        let _ = app.update(Message::Window(window::Event::Unfocused));
        manda(&mut app, &t, id, tsuba_term::Event::Clipboard("x".into()));
        let n = app.notice.as_ref().expect("aviso que pide permiso");
        assert_eq!(
            n.pending,
            Pending::PermitirCopia {
                pane: id,
                texto: "x".into()
            }
        );
        // Con el foco de vuelta, el panel con foco copia: el aviso llega con el portapapeles anterior.
        app.notice = None;
        let _ = app.update(Message::Window(window::Event::Focused));
        manda(&mut app, &t, id, tsuba_term::Event::Clipboard("y".into()));
        assert!(app.notice.is_none(), "{:?}", app.notice);
    }

    #[test]
    fn copying_his_own_selection_drops_the_undo() {
        // ⌘Z después devolvería lo de antes del programa y se perdería lo que Javier acaba de copiar.
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let id = app.tabs[0].focus;
        let _ = app.update(Message::CopiaLista {
            texto: "x".into(),
            previo: Some("antes".into()),
        });
        manda(&mut app, &t, id, tsuba_term::Event::Copied("mío".into()));
        assert!(app.notice.is_none(), "{:?}", app.notice);
        // Un permiso pendiente no es suyo: se queda.
        let _ = app.copia_de_programa(id, "z".into(), false, app.now);
        manda(&mut app, &t, id, tsuba_term::Event::Copied("mío".into()));
        let n = app.notice.as_ref().expect("el permiso sigue");
        assert_eq!(
            n.pending,
            Pending::PermitirCopia {
                pane: id,
                texto: "z".into()
            }
        );
    }

    #[test]
    fn the_tab_name_javier_set_beats_the_program_title() {
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        let id = app.tabs[0].focus;
        app.panes.get_mut(&id).expect("su panel").title = Some(crate::tabs::Title {
            text: "vim".into(),
            by_program: true,
        });
        let _ = app.copia_de_programa(id, "x".into(), false, app.now);
        let n = app.notice.as_ref().expect("aviso que pide permiso");
        assert!(
            n.text.starts_with("«vim»"),
            "sin nombre, el título: {}",
            n.text
        );
        // Cada pedido después de la pausa del anterior: el mismo panel no vuelve a pedir antes.
        let despues = CONFIRM_WINDOW + crate::notice::PAUSA_COPIA;
        app.tabs[0].name = Some("notas".into());
        let _ = app.copia_de_programa(id, "x".into(), false, app.now + despues);
        let n = app.notice.as_ref().expect("aviso que pide permiso");
        assert!(n.text.starts_with("«notas»"), "{}", n.text);
        // Un nombre en blanco no cuenta.
        app.tabs[0].name = Some("  ".into());
        let _ = app.copia_de_programa(id, "x".into(), false, app.now + despues * 2);
        let n = app.notice.as_ref().expect("aviso que pide permiso");
        assert!(n.text.starts_with("«vim»"), "{}", n.text);
    }

    #[test]
    fn a_long_name_does_not_push_out_the_shortcut() {
        let largo = "a".repeat(60);
        let mut app = crate::tab_life::tests::with_tabs(&["a", &largo], 0);
        let otro = app.tabs[1].focus;
        let _ = app.copia_de_programa(otro, "x".into(), false, app.now);
        let n = app.notice.as_ref().expect("aviso que pide permiso");
        let atajo = shortcut(app.os, Action::Copy);
        assert_eq!(
            n.text,
            format!(
                "«{}…» quiere copiar «x» · {atajo} para permitir",
                "a".repeat(20)
            )
        );
    }
}
