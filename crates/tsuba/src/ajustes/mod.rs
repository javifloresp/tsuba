//! La ventana de ajustes (spec principal 6.9, boceto `github-v2.html`, «Vincular GitHub, en los ajustes»): una ventana
//! propia (G8) que se abre con Cmd+, (Ctrl+, en Linux) o con la celda de ajustes del riel. A la izquierda la columna: la
//! marca, el buscador y las secciones numeradas con su kanji. A la derecha un dossier sobre un grabado: la placa y el
//! grabado se quedan quietos y la sección es una hoja que entra por la izquierda (`hojas.rs`).
//!
//! Las secciones las llena el plugin de cada cosa con `SettingsSection` (el de GitHub, la suya); una que no llegó dice
//! «Llega más adelante». Lados (`lados.rs`), Temas (`temas.rs`), Fuente (`fuente.rs`) y Atajos (`atajos.rs`) son de la
//! app: ningún plugin las llena ni se entera de que se ven.
//! Al mostrar una de las demás se les avisa con `SettingsOpened`, y con la de Agentes a la vista, también al volver a
//! la ventana; los clics de su dossier van a su plugin como `Clicked { layer: "settings:<id>" }` y el token de «Usar un
//! token», al confirmarlo con Enter, como `Typed` (R-13). El token es lo que pega la persona: no va a ningún registro.

pub mod atajos;
pub mod fuente;
pub mod lados;
pub mod temas;
mod vista;

use std::collections::HashMap;
use std::fmt;
use std::time::Instant;

use iced::advanced::widget::Id;
use iced::keyboard::key::Named;
use iced::keyboard::{self, Key};
use iced::{Size, Task, event, mouse, window};
use tsuba_plugin::{ButtonId, Dossier, ToPlugin};

use crate::app::{App, Message};
use crate::bindings::{Action, Os, Resolved};
use crate::hojas::{self, Cambio};
use crate::{input, tocable};

use self::fuente::Fuente;
use self::lados::Seccion;
use self::temas::Temas;
pub use self::temas::{Carta, Propio};

/// Las secciones, en el orden del spec 6.9: su id, su grupo (su clave en el catálogo, `idioma.rs`) y su kanji.
pub const SECCIONES: &[(&str, &str, char)] = &[
    ("github", "cuentas", '網'),
    ("claude", "cuentas", '言'),
    ("codex", "cuentas", '符'),
    (lados::ID, "cuentas", '境'),
    ("agentes", "permisos", '許'),
    (temas::ID, "aspecto", '色'),
    (fuente::ID, "aspecto", '字'),
    (atajos::ID, "teclado", '鍵'),
];
/// Las que son de la app y no de un plugin.
const NUCLEO: [&str; 4] = [lados::ID, temas::ID, fuente::ID, atajos::ID];
/// Lo que mide la ventana al abrirse, si cabe en la pantalla (`al_abrir`): así se ve todo sin correr las secciones.
pub const TAMANO: Size = Size::new(1080.0, 915.0);
/// El prefijo de la capa de los clics y del texto de un dossier (R-13).
const CAPA: &str = "settings:";
/// El botón que abre el campo del token y el nombre del campo en `Typed`: «Usar un token» del plugin de GitHub.
const TOKEN: &str = "token";
/// El `text_input` del token.
const TOKEN_ID: &str = "ajustes-token";

/// Una sección que mandó un plugin: el plugin, que recibe sus clics y su texto, la palabra fantasma, el kanji, el título
/// y el dossier.
#[derive(Clone, Debug)]
pub struct Hoja {
    pub plugin: String,
    pub ghost: String,
    pub kanji: char,
    pub title: String,
    pub dossier: Dossier,
}

/// Lo que se escribe en el campo del token: un `Debug` no lo muestra (R-29), como `Api` del plugin.
#[derive(Clone, Default, PartialEq)]
pub struct Secreto(pub String);

impl fmt::Debug for Secreto {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secreto(…)")
    }
}

/// La ventana de ajustes, abierta o no.
#[derive(Debug)]
pub struct Ajustes {
    pub ventana: Option<window::Id>,
    /// La sección que se ve, en `SECCIONES`.
    pub elegida: usize,
    /// El cambio de hoja en curso y la sección que sale.
    pub cambio: Option<(Cambio, usize)>,
    /// Lo que mandó cada plugin, por el id de la sección.
    pub dossiers: HashMap<String, Hoja>,
    /// Si la ventana tiene el foco: mientras tanto la principal se ve inactiva (spec 6.9).
    pub enfocada: bool,
    /// Lo que mide la ventana.
    pub tamano: Size,
    /// El campo del token, abierto, con lo escrito.
    pub token: Option<Secreto>,
    /// Lo escrito en el filtro de los atajos.
    pub filtro: String,
    /// La sección Temas.
    pub temas: Temas,
    /// La sección Fuente.
    pub fuente: Fuente,
    /// La sección Lados: lo de la última lectura (`lados::leer`) y lo que se está haciendo.
    pub lados: Seccion,
}

impl Default for Ajustes {
    fn default() -> Ajustes {
        Ajustes {
            ventana: None,
            elegida: 0,
            cambio: None,
            dossiers: HashMap::new(),
            enfocada: false,
            tamano: TAMANO,
            token: None,
            filtro: String::new(),
            temas: Temas::default(),
            fuente: Fuente::default(),
            lados: Seccion::default(),
        }
    }
}

impl Ajustes {
    /// El id de la sección que se ve.
    fn seccion(&self) -> &'static str {
        SECCIONES[self.elegida].0
    }

    /// Si la hoja todavía se mueve en `ahora`: mientras tanto se piden cuadros.
    pub fn moviendo(&self, ahora: Instant) -> bool {
        self.ventana.is_some()
            && self
                .cambio
                .as_ref()
                .is_some_and(|(c, _)| hojas::moviendo(c, ahora))
    }
}

/// Lo que mide la ventana al abrirse en una pantalla con el área visible `visible`: `TAMANO`, sin pasar de ella de
/// ancho ni de alto. Sin saberla, `TAMANO`.
pub fn al_abrir(visible: Option<Size>) -> Size {
    visible.map_or(TAMANO, |v| {
        Size::new(TAMANO.width.min(v.width), TAMANO.height.min(v.height))
    })
}

/// El área visible de la pantalla donde se abre la ventana, sin la barra de menús ni el Dock. Sin posición, winit
/// la crea en el origen de AppKit, abajo a la izquierda de la primera pantalla (`screens[0]`, la de la barra de
/// menús), y la centra en ella (`window_delegate.rs` de winit 0.30). Fuera del hilo principal, como en las pruebas,
/// no se sabe.
#[cfg(target_os = "macos")]
fn pantalla_visible() -> Option<Size> {
    let mtm = objc2_foundation::MainThreadMarker::new()?;
    let f = objc2_app_kit::NSScreen::screens(mtm)
        .iter()
        .next()?
        .visibleFrame();
    Some(Size::new(f.size.width as f32, f.size.height as f32))
}

/// En Linux winit no da el área visible: se pregunta por el monitor de la principal (`App::abrir_ajustes`).
#[cfg(not(target_os = "macos"))]
fn pantalla_visible() -> Option<Size> {
    None
}

/// En Linux, lo que se le quita al monitor para no pasar de lo que se ve: la barra (Waybar, de unos 26 a 32 px) y los
/// huecos de Hyprland arriba y abajo. A ojo [H]: no se midió en una pantalla de verdad.
pub const MARGEN_LINUX: Size = Size::new(40.0, 72.0);

/// Lo que se ve de un monitor de Linux: sin `MARGEN_LINUX`.
fn sin_margen(monitor: Size) -> Size {
    Size::new(
        monitor.width - MARGEN_LINUX.width,
        monitor.height - MARGEN_LINUX.height,
    )
}

/// La ventana: la de la principal (transparente, con desenfoque y el cierre por la app) en `tamano`.
pub fn ventana(tamano: Size) -> window::Settings {
    window::Settings {
        size: tamano,
        ..crate::window_settings()
    }
}

/// El nombre de una sección en la columna y en su título, en `lang`. Los de las cuentas son marcas y no se traducen;
/// el id de los demás es su clave en el catálogo.
pub(crate) fn nombre(id: &'static str, lang: &str) -> &'static str {
    match id {
        "github" => "GitHub",
        "claude" => "Claude",
        "codex" => "Codex",
        otra => crate::idioma::t(lang, otra),
    }
}

/// La capa de la sección `id` en los clics y el texto que van a su plugin: `settings:<id>`.
fn capa(id: &str) -> String {
    format!("{CAPA}{id}")
}

impl App {
    /// Cmd+, o la celda del riel: abre la ventana de ajustes o, si ya está, le da el foco.
    pub(crate) fn abrir_ajustes(&mut self) -> Task<Message> {
        if let Some(id) = self.ajustes.ventana {
            return window::gain_focus(id);
        }
        // En Linux, primero el monitor de la principal, que ya se ve: Hyprland la centra con el tamaño con que nace.
        if let Some(principal) = self.window_id.filter(|_| self.os == Os::Linux) {
            return window::monitor_size(principal).map(Message::AjustesPantalla);
        }
        self.abrir_ajustes_de(al_abrir(pantalla_visible()))
    }

    /// En Linux, lo que mide el monitor de la principal (`abrir_ajustes`): la abre sin pasar de él, menos
    /// `MARGEN_LINUX`. Si ya se abrió, por otro Cmd+, que preguntó mientras tanto, nada.
    pub(crate) fn ajustes_en_pantalla(&mut self, monitor: Option<Size>) -> Task<Message> {
        if self.ajustes.ventana.is_some() {
            return Task::none();
        }
        self.abrir_ajustes_de(al_abrir(monitor.map(sin_margen)))
    }

    /// Abre la ventana de ajustes de `tamano`.
    fn abrir_ajustes_de(&mut self, tamano: Size) -> Task<Message> {
        let (id, abierta) = window::open(ventana(tamano));
        self.ajustes.ventana = Some(id);
        self.ajustes.cambio = None;
        self.ajustes.tamano = tamano;
        Task::batch([abierta.discard(), self.mostrar_seccion()])
    }

    /// En Linux, de respaldo, lo que mide el monitor de la ventana de ajustes `id`, recién abierta: si no cabe en él,
    /// menos `MARGEN_LINUX`, se achica hasta caber. Sin saberlo (en Wayland puede no saberse todavía), nada.
    pub(crate) fn ajustes_en_monitor(
        &mut self,
        id: window::Id,
        monitor: Option<Size>,
    ) -> Task<Message> {
        let Some(m) = monitor.filter(|_| self.ajustes.ventana == Some(id)) else {
            return Task::none();
        };
        let cabe = al_abrir(Some(sin_margen(m)));
        let ahora = self.ajustes.tamano;
        if cabe.width >= ahora.width && cabe.height >= ahora.height {
            return Task::none();
        }
        self.ajustes.tamano = cabe;
        window::resize(id, cabe)
    }

    /// La ventana de ajustes en la sección `id` (Atajos con Cmd+/, Lados desde el vistazo de la cuenta); si ya está
    /// abierta, le da el foco y cambia de sección.
    pub(crate) fn abrir_ajustes_en(&mut self, id: &str) -> Task<Message> {
        let i = SECCIONES.iter().position(|s| s.0 == id);
        let i = i.unwrap_or(self.ajustes.elegida);
        if self.ajustes.ventana.is_none() {
            self.ajustes.elegida = i;
        }
        Task::batch([self.abrir_ajustes(), self.elegir_seccion(i)])
    }

    /// Se mostró la sección elegida: se les avisa a los plugins, o la app prepara la suya.
    fn mostrar_seccion(&mut self) -> Task<Message> {
        let id = self.ajustes.seccion();
        if id == temas::ID {
            return self.leer_temas();
        }
        if id == fuente::ID {
            return self.leer_familias();
        }
        if id == lados::ID {
            return self.leer_lados();
        }
        if !NUCLEO.contains(&id) {
            self.plugins
                .send(&ToPlugin::SettingsOpened { id: id.to_owned() });
        }
        Task::none()
    }

    /// Corre la lista de la sección que se ve, si tiene, hasta lo elegido. Al abrirse la ventana hace falta otra vez: lo
    /// que se pidió antes no encontró qué correr.
    fn mostrar_elegida(&self) -> Task<Message> {
        match self.ajustes.seccion() {
            temas::ID => self.mostrar_elegido(),
            fuente::ID => self.mostrar_familia(),
            _ => Task::none(),
        }
    }

    /// A un plugin que se reinició con la ventana abierta: la sección que se ve (`App::replay`).
    pub(crate) fn decir_seccion_a(&self, plugin: &str) {
        let id = self.ajustes.seccion();
        if self.ajustes.ventana.is_some() && !NUCLEO.contains(&id) {
            self.plugins
                .send_to(plugin, &ToPlugin::SettingsOpened { id: id.to_owned() });
        }
    }

    /// Elige la sección `i`: la vieja sale a la derecha y la nueva entra por la izquierda.
    pub(crate) fn elegir_seccion(&mut self, i: usize) -> Task<Message> {
        let a = &mut self.ajustes;
        if i == a.elegida || i >= SECCIONES.len() {
            return Task::none();
        }
        let (desde, hacia) = hojas::direccion(a.elegida, i, false);
        let cambio = Cambio {
            desde,
            hacia,
            empezo: self.now,
        };
        a.cambio = Some((cambio, a.elegida));
        a.elegida = i;
        a.token = None;
        a.filtro.clear();
        a.lados.olvidar();
        // Por cualquier camino (las flechas, un clic, Cmd+/, «Ajustes → Lados» del vistazo de la cuenta), el anillo de
        // Tab se quedaría en un botón que ya es de otra sección (F11).
        let suelta = tocable::quita_foco(Id::new(vista::AJUSTES_ID), None);
        Task::batch([suelta, self.mostrar_seccion()])
    }

    /// ↑ o ← (−1), ↓ o → (+1): la sección de al lado, dando la vuelta.
    fn mover_seccion(&mut self, paso: i32) -> Task<Message> {
        let n = SECCIONES.len() as i32;
        let i = (self.ajustes.elegida as i32 + paso).rem_euclid(n);
        self.elegir_seccion(i as usize)
    }

    /// Un evento de la ventana de ajustes (`Message::Ventana`).
    pub(crate) fn en_ajustes(&mut self, id: window::Id, m: Message) -> Task<Message> {
        match m {
            Message::Window(window::Event::Focused) => {
                self.ajustes.enfocada = true;
                // Su archivo pudo cambiar mientras tanto: la sección pide correr un comando en la terminal. Las demás
                // no se releen: la de GitHub pediría otro código.
                if self.ajustes.seccion() == "agentes" {
                    return self.mostrar_seccion();
                }
            }
            Message::Window(window::Event::Unfocused) => self.ajustes.enfocada = false,
            Message::Window(window::Event::Opened { size, .. }) => {
                self.ajustes.tamano = size;
                self.desenfocar();
                let elegida = self.mostrar_elegida();
                if self.os != Os::Linux {
                    return elegida;
                }
                let monitor = window::monitor_size(id).map(move |m| Message::AjustesMonitor(id, m));
                return Task::batch([elegida, monitor]);
            }
            Message::Window(window::Event::Resized(size)) => self.ajustes.tamano = size,
            // Cerrar la de ajustes no cierra la app.
            Message::CloseRequested => return self.cerrar_ajustes(),
            Message::Key(ev) | Message::FieldKey(ev) => return self.tecla_ajustes(&ev),
            Message::Escape => return self.esc_ajustes(),
            // En Linux, sin decoraciones, se arrastra desde donde ningún widget tomó el clic. En la Mac la mueve su
            // barra de título.
            Message::Pointer(
                mouse::Event::ButtonPressed(mouse::Button::Left),
                event::Status::Ignored,
            ) if self.os == Os::Linux => return window::drag(id),
            _ => {}
        }
        Task::none()
    }

    /// Cierra la ventana de ajustes. El campo del token y el filtro se olvidan, y lo elegido que esperaba se guarda.
    fn cerrar_ajustes(&mut self) -> Task<Message> {
        let Some(id) = self.ajustes.ventana.take() else {
            return Task::none();
        };
        self.ajustes.enfocada = false;
        self.ajustes.token = None;
        self.ajustes.filtro.clear();
        self.ajustes.lados.olvidar();
        Task::batch([self.asentar_aspecto(), window::close(id)])
    }

    /// Se cerró la ventana `id`: si era la de ajustes, ya no está.
    pub(crate) fn ajustes_cerrada(&mut self, id: window::Id) -> Task<Message> {
        if self.ajustes.ventana != Some(id) {
            return Task::none();
        }
        self.ajustes.ventana = None;
        self.ajustes.enfocada = false;
        self.ajustes.token = None;
        self.ajustes.filtro.clear();
        self.ajustes.lados.olvidar();
        self.asentar_aspecto()
    }

    /// Una tecla en la ventana de ajustes: Esc (`esc_ajustes`), Tab y ⇧Tab, que recorren lo que se toca (Enter y
    /// espacio aprietan el que tiene el foco), y las flechas, que recorren las secciones (dando la vuelta; elegir es
    /// moverse, como en el boceto) y le quitan el foco a lo que lo tenga. En Temas, ← y → recorren los temas (T13); en
    /// Atajos, Cmd+F va al filtro. De los atajos de la app solo valen los que no son de la terminal: Cmd+, (le da el
    /// foco), Cmd+/ (va a Atajos), salir, y Cmd+W, que cierra esta ventana. Nada llega a la terminal.
    fn tecla_ajustes(&mut self, ev: &keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed {
            key,
            modified_key,
            modifiers,
            repeat,
            ..
        } = ev
        else {
            if let keyboard::Event::KeyReleased { modifiers, .. }
            | keyboard::Event::ModifiersChanged(modifiers) = ev
            {
                self.modifiers = *modifiers;
            }
            return Task::none();
        };
        self.modifiers = *modifiers;
        if matches!(key, Key::Named(Named::Escape)) {
            return self.esc_ajustes();
        }
        if let Some(atras) = input::tab(key, *modifiers) {
            self.bindings.let_go();
            return tocable::recorre(Id::new(vista::AJUSTES_ID), atras);
        }
        if modifiers.is_empty() {
            let (paso, de_lado) = match key {
                Key::Named(Named::ArrowUp) => (-1, false),
                Key::Named(Named::ArrowLeft) => (-1, true),
                Key::Named(Named::ArrowDown) => (1, false),
                Key::Named(Named::ArrowRight) => (1, true),
                _ => (0, false),
            };
            if paso != 0 {
                self.bindings.let_go();
                if de_lado && self.ajustes.seccion() == temas::ID {
                    // Mueven lo elegido, no el foco: el anillo de Tab se quedaría en un lugar que ya es otro (F11).
                    // Al cambiar de sección lo suelta `elegir_seccion`.
                    let suelta = tocable::quita_foco(Id::new(vista::AJUSTES_ID), None);
                    return Task::batch([suelta, self.mover_tema(paso, *repeat)]);
                }
                return self.mover_seccion(paso);
            }
        }
        if self.ajustes.seccion() == atajos::ID && atajos::es_filtrar(self.os, key, *modifiers) {
            self.bindings.let_go();
            return iced::widget::operation::focus(atajos::FILTRO_ID);
        }
        let resuelta = self
            .bindings
            .resolve(key, modified_key, *modifiers, *repeat);
        // El prefijo no espera aquí: su segunda tecla no iría a ningún panel.
        self.bindings.let_go();
        match resuelta {
            Resolved::Action(Action::Ajustes) => self.abrir_ajustes(),
            Resolved::Action(Action::Atajos) => self.abrir_ajustes_en(atajos::ID),
            Resolved::Action(Action::ClosePane) => self.cerrar_ajustes(),
            Resolved::Action(Action::Quit) => self.salir_desde_ajustes(),
            _ => Task::none(),
        }
    }

    /// Esc en la ventana de ajustes, igual en la Mac y en Linux (R-35): cierra el campo del token si está abierto,
    /// tenga o no el foco, o el lado nuevo o la pregunta de quitar uno; si no, borra el filtro de los atajos, que se
    /// queda con el foco, y sin nada que borrar, cierra la ventana. Llega como `Message::Escape` si se lo quedó el campo
    /// y como tecla si no. No es la segunda tecla de un prefijo que llegó desde la principal: lo suelta, como cualquier
    /// otra tecla aquí.
    fn esc_ajustes(&mut self) -> Task<Message> {
        self.bindings.let_go();
        if self.ajustes.token.take().is_some() {
            return Task::none();
        }
        if self.ajustes.lados.abierta() {
            self.ajustes.lados.olvidar();
            return Task::none();
        }
        if !self.ajustes.filtro.is_empty() {
            // Con Esc, iced le quita el foco al campo.
            let foco = iced::widget::operation::focus(atajos::FILTRO_ID);
            return Task::batch([self.filtrar_atajos(String::new()), foco]);
        }
        self.cerrar_ajustes()
    }

    /// Salir con los ajustes al frente (Cmd+Q o «Quit» del menú): la hoja de salir, si la hay, se abre en la principal,
    /// así que la principal pasa al frente.
    pub(crate) fn salir_desde_ajustes(&mut self) -> Task<Message> {
        let salir = self.action(Action::Quit);
        match self.window_id {
            Some(principal) => Task::batch([salir, window::gain_focus(principal)]),
            None => salir,
        }
    }

    /// La sección `id` que manda `plugin`: otra igual la reemplaza. Las de la app no se llenan así.
    pub(crate) fn llega_seccion(
        &mut self,
        plugin: String,
        id: String,
        ghost: String,
        kanji: char,
        title: String,
        dossier: Dossier,
    ) {
        if NUCLEO.contains(&id.as_str()) {
            return;
        }
        let hoja = Hoja {
            plugin,
            ghost,
            kanji,
            title,
            dossier,
        };
        self.ajustes.dossiers.insert(id, hoja);
    }

    /// Un clic en un botón del dossier que se ve: va a su plugin (R-13). «Usar un token» además abre el campo.
    pub(crate) fn ajustes_clic(&mut self, button: ButtonId) -> Task<Message> {
        let id = SECCIONES[self.ajustes.elegida].0;
        let Some(hoja) = self.ajustes.dossiers.get(id) else {
            return Task::none();
        };
        if !hoja
            .dossier
            .buttons
            .iter()
            .any(|b| b.button == button && b.off.is_none())
        {
            return Task::none();
        }
        self.plugins.send_to(
            &hoja.plugin,
            &ToPlugin::Clicked {
                layer: capa(id),
                button: button.clone(),
            },
        );
        if button == TOKEN {
            self.ajustes.token = Some(Secreto::default());
            return iced::widget::operation::focus(TOKEN_ID);
        }
        Task::none()
    }

    /// Enter en el campo del token: el texto va solo al plugin de la sección, y el campo se cierra y lo olvida.
    pub(crate) fn ajustes_token_listo(&mut self) {
        let Some(Secreto(texto)) = self.ajustes.token.take() else {
            return;
        };
        let id = SECCIONES[self.ajustes.elegida].0;
        if texto.trim().is_empty() {
            return;
        }
        if let Some(hoja) = self.ajustes.dossiers.get(id) {
            self.plugins.send_to(
                &hoja.plugin,
                &ToPlugin::Typed {
                    layer: capa(id),
                    field: TOKEN.to_owned(),
                    text: texto,
                },
            );
        }
    }
}

pub use vista::vista;

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use iced::advanced::widget::operation::focusable::count;
    use iced::advanced::widget::operation::{Focusable, Outcome};
    use iced::advanced::widget::{Id, Operation};
    use iced::keyboard::Modifiers;
    use iced::keyboard::key::{Code, Physical};
    use iced::widget::{row, text};
    use iced::window::Event as Ev;
    use iced::{Element, Point, Rectangle};
    use iced_runtime::Action as Hace;
    use iced_runtime::futures::futures::{FutureExt, StreamExt};
    use tsuba_plugin::{Button, FromPlugin, Tone};

    use super::*;
    use crate::app::tests::app;
    use crate::header::tests::{is, px, render};
    use crate::header::{PILL_H, PILL_Y};
    use crate::look::{ALZADO, AMBER, DIM, GREEN, INK, NEGRO};
    use crate::palette::tests::Ui;
    use crate::panel_proyecto::tests::{donde, textos_de};
    use crate::tab_life::tests::with_tabs;
    use crate::tocable::tests::Viva;
    use crate::tocable::{self, Tocable};

    /// Las acciones que hace `task` sin esperar nada: abrir o enfocar una ventana, escribir el portapapeles…
    pub(crate) fn acciones(task: Task<Message>) -> Vec<Hace<Message>> {
        let Some(mut s) = iced_runtime::task::into_stream(task) else {
            return Vec::new();
        };
        let mut hechas = Vec::new();
        while let Some(Some(a)) = s.next().now_or_never() {
            hechas.push(a);
        }
        hechas
    }

    pub(crate) fn tecla(key: Key, mods: Modifiers) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(Code::Comma),
            location: keyboard::Location::Standard,
            modifiers: mods,
            text: None,
            repeat: false,
        }
    }

    /// Cmd+, en la Mac, Ctrl+, en Linux.
    fn cmd_coma(app: &App) -> keyboard::Event {
        let mods = match app.os {
            Os::Mac => Modifiers::LOGO,
            Os::Linux => Modifiers::CTRL,
        };
        tecla(Key::Character(",".into()), mods)
    }

    pub(crate) fn flecha(n: Named) -> keyboard::Event {
        tecla(Key::Named(n), Modifiers::empty())
    }

    /// Lo que medía antes al abrirse, como en una pantalla chica: ahí las listas se corren.
    pub(crate) const CHICA: Size = Size::new(900.0, 620.0);

    /// Una app con la ventana de ajustes abierta: su id. En Linux, sin saber el monitor de la principal.
    pub(crate) fn abierta(app: &mut App) -> window::Id {
        let task = app.update(Message::AbrirAjustes);
        let _ = hasta_abrir(app, task);
        app.ajustes.ventana.expect("abierta")
    }

    /// Lo que hace `task`, que abre la ventana de ajustes, sea cual sea el `os` de `app`: en Linux pregunta antes por
    /// el monitor de la principal, y se le contesta que no se sabe; lo que se hace es lo de la respuesta.
    pub(crate) fn hasta_abrir(app: &mut App, task: Task<Message>) -> Task<Message> {
        if app.os != Os::Linux || app.ajustes.ventana.is_some() {
            return task;
        }
        let principal = app.window_id.expect("la principal");
        let hace = acciones(task);
        assert!(pide_monitor(&hace, principal), "{hace:?}");
        app.update(Message::AjustesPantalla(None))
    }

    /// Las ventanas que abren `hace`, con su tamaño.
    fn abren(hace: &[Hace<Message>]) -> Vec<(window::Id, Size)> {
        hace.iter()
            .filter_map(|a| match a {
                Hace::Window(iced_runtime::window::Action::Open(i, s, _)) => Some((*i, s.size)),
                _ => None,
            })
            .collect()
    }

    /// Si `hace` pregunta por el monitor de la ventana `id`.
    fn pide_monitor(hace: &[Hace<Message>], id: window::Id) -> bool {
        hace.iter().any(|a| {
            matches!(a, Hace::Window(iced_runtime::window::Action::GetMonitorSize(i, _)) if *i == id)
        })
    }

    /// En la ventana de ajustes.
    pub(crate) fn en(id: window::Id, m: Message) -> Message {
        Message::Ventana(id, Box::new(m))
    }

    pub(crate) fn seccion(id: &str, status: &str) -> FromPlugin {
        FromPlugin::SettingsSection {
            id: id.into(),
            ghost: "NEXUS".into(),
            kanji: '網',
            title: "GitHub".into(),
            dossier: Box::new(Dossier {
                label: "網 · Vínculo de cuenta".into(),
                status: status.into(),
                sub: "Tus PR, issues y CI, sin salir de la terminal.".into(),
                live: Some(("網 · Esperando el código".into(), Tone::Amber)),
                data: vec![
                    (
                        "Código".into(),
                        "WDJB-MJHT".into(),
                        "escríbelo en github.com/login/device".into(),
                    ),
                    ("Vence en".into(), "14:32".into(), "de 15:00".into()),
                ],
                buttons: vec![
                    Button {
                        text: "Copiar y abrir GitHub".into(),
                        icon: "arrow-square-out".into(),
                        button: "copiar".into(),
                        primary: true,
                        off: None,
                        menu: Vec::new(),
                    },
                    Button {
                        text: "Usar un token".into(),
                        icon: String::new(),
                        button: TOKEN.into(),
                        primary: false,
                        off: None,
                        menu: Vec::new(),
                    },
                ],
                rows: vec![("Permisos".into(), "repo · read:org".into())],
                wave: Some(0.969),
                barcode: Some("TSUBA-GH-WDJB-MJHT".into()),
                pulse: Some("SONDEO 5 S".into()),
                image: Some("crisipo".into()),
                ..Dossier::default()
            }),
        }
    }

    /// La ventana de ajustes de `app` en su `now`, como la dibuja `App::ventana`.
    pub(crate) fn vista_de(app: &App) -> Element<'_, Message> {
        app.ventana(app.ajustes.ventana.expect("abierta"))
    }

    /// Los ajustes abiertos en la sección de ejemplo con los renglones `rows`, sin onda ni código de barras, y con lo
    /// que le haga `cambia`.
    fn con_renglones(rows: &[(&str, &str)], cambia: impl FnOnce(&mut Dossier)) -> App {
        crate::palette::tests::space_mono();
        let mut app = app();
        let _ = abierta(&mut app);
        let mut m = seccion("github", "sin vincular");
        let FromPlugin::SettingsSection { dossier, .. } = &mut m else {
            unreachable!();
        };
        dossier.rows = rows
            .iter()
            .map(|&(e, v)| (e.to_owned(), v.to_owned()))
            .collect();
        dossier.wave = None;
        dossier.barcode = None;
        cambia(dossier);
        let _ = app.update(Message::Plugin("github".into(), m));
        app
    }

    /// La caja de los px que cambian entre lo que dibujan `a` y `b`, sin mirar arriba de `desde`.
    fn cambian(a: &App, b: &App, desde: usize) -> Rectangle {
        let (a, b) = (render(vista_de(a), TAMANO), render(vista_de(b), TAMANO));
        let w = TAMANO.width as usize;
        let (mut x0, mut y0, mut x1, mut y1) = (w, usize::MAX, 0, 0);
        for (i, (p, q)) in a.chunks(4).zip(b.chunks(4)).enumerate().skip(desde * w) {
            if p != q {
                let (x, y) = (i % w, i / w);
                (x0, y0) = (x0.min(x), y0.min(y));
                (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
            }
        }
        assert!(x0 < x1, "no cambia nada");
        Rectangle::new(
            Point::new(x0 as f32, y0 as f32),
            Size::new((x1 - x0) as f32, (y1 - y0) as f32),
        )
    }

    /// La primera columna de la franja `y0..y1` del dossier (de `NAV` a `NAV + 400`) que lleva tinta sobre la placa.
    fn primera_tinta(pixels: &[u8], y0: f32, y1: f32) -> Option<u32> {
        let fondo = crate::look::ALZADO;
        (300..700).find(|&x| {
            (y0 as u32..y1 as u32).any(|y| !is(px(pixels, TAMANO.width, x as f32, y as f32), fondo))
        })
    }

    /// Lo que se le mandó a los plugins: a todos (`None`) o a uno.
    pub(crate) fn mandado(app: &App) -> Vec<(Option<String>, ToPlugin)> {
        app.plugins.sent.borrow().clone()
    }

    #[test]
    fn cmd_comma_opens_once() {
        for os in [Os::Mac, Os::Linux] {
            cmd_comma_opens_once_en(os);
        }
    }

    fn cmd_comma_opens_once_en(os: Os) {
        let mut app = app();
        app.en_os(os);
        app.bindings = crate::bindings::Bindings::new(os);
        let task = app.update(Message::Key(cmd_coma(&app)));
        let primera = acciones(hasta_abrir(&mut app, task));
        let id = app.ajustes.ventana.expect("se abrió");
        let abre: Vec<_> = primera
            .iter()
            .filter_map(|a| match a {
                Hace::Window(iced_runtime::window::Action::Open(i, s, _)) => Some((*i, s.size)),
                _ => None,
            })
            .collect();
        assert_eq!(abre, vec![(id, TAMANO)]);
        assert_eq!(TAMANO, Size::new(1080.0, 915.0));
        assert_eq!(app.ajustes.tamano, TAMANO);
        // La segunda no abre otra: le da el foco a la que ya está.
        let segunda = acciones(app.update(Message::Key(cmd_coma(&app))));
        assert_eq!(app.ajustes.ventana, Some(id));
        assert!(
            matches!(
                segunda.as_slice(),
                [Hace::Window(iced_runtime::window::Action::GainFocus(i))] if *i == id
            ),
            "{segunda:?}"
        );
        // Desde la de ajustes, también.
        let tercera = acciones(app.update(en(id, Message::Key(cmd_coma(&app)))));
        assert!(
            matches!(
                tercera.as_slice(),
                [Hace::Window(iced_runtime::window::Action::GainFocus(_))]
            ),
            "{tercera:?}"
        );
    }

    #[test]
    fn it_opens_within_the_visible_screen() {
        // Sin saber la pantalla, el tamaño entero; con ella, sin pasar de su área visible, de ancho ni de alto.
        assert_eq!(al_abrir(None), TAMANO);
        assert_eq!(al_abrir(Some(Size::new(1512.0, 945.0))), TAMANO);
        assert_eq!(
            al_abrir(Some(Size::new(1280.0, 775.0))),
            Size::new(1080.0, 775.0)
        );
        assert_eq!(
            al_abrir(Some(Size::new(1024.0, 1366.0))),
            Size::new(1024.0, 915.0)
        );
        assert_eq!(
            al_abrir(Some(Size::new(800.0, 600.0))),
            Size::new(800.0, 600.0)
        );
    }

    #[test]
    fn on_linux_it_opens_within_the_main_windows_monitor() {
        let mut app = app();
        app.en_os(Os::Linux);
        let principal = app.window_id.expect("la principal");
        // Antes de abrir se pregunta por el monitor de la principal: así Hyprland la centra ya con su tamaño.
        let hace = acciones(app.update(Message::AbrirAjustes));
        assert!(pide_monitor(&hace, principal), "{hace:?}");
        assert!(abren(&hace).is_empty());
        assert_eq!(app.ajustes.ventana, None);
        // Una laptop de 1920 × 1080 a 1.25 mide 1536 × 864: sin pasar de él, menos la barra.
        let chico = Size::new(1536.0, 864.0);
        let hace = acciones(app.update(Message::AjustesPantalla(Some(chico))));
        let id = app.ajustes.ventana.expect("abierta");
        let cabe = Size::new(1080.0, 864.0 - MARGEN_LINUX.height);
        assert_eq!(abren(&hace), vec![(id, cabe)]);
        assert_eq!(app.ajustes.tamano, cabe);
        // Otra respuesta, de un Cmd+, que preguntó mientras tanto, no abre otra.
        let otra = acciones(app.update(Message::AjustesPantalla(Some(chico))));
        assert!(abren(&otra).is_empty());
        assert_eq!(app.ajustes.ventana, Some(id));
        // Sin saber el monitor, el tamaño entero.
        let mut sin = crate::app::tests::app();
        sin.en_os(Os::Linux);
        let _ = sin.update(Message::AbrirAjustes);
        let hace = acciones(sin.update(Message::AjustesPantalla(None)));
        let id = sin.ajustes.ventana.expect("abierta");
        assert_eq!(abren(&hace), vec![(id, TAMANO)]);
    }

    #[test]
    fn on_linux_it_shrinks_to_its_monitor() {
        let resize = |hace: &[Hace<Message>]| {
            hace.iter().find_map(|a| match a {
                Hace::Window(iced_runtime::window::Action::Resize(i, s)) => Some((*i, *s)),
                _ => None,
            })
        };
        let abre = |app: &mut App, id: window::Id| {
            let opened = window::Event::Opened {
                position: None,
                size: TAMANO,
            };
            acciones(app.update(en(id, Message::Window(opened))))
        };
        // En la Mac ya se acotó al abrir: no se pregunta.
        let mut mac = app();
        mac.en_os(Os::Mac);
        let id = abierta(&mut mac);
        assert!(!pide_monitor(&abre(&mut mac, id), id));
        // En Linux, de respaldo, se pregunta otra vez por el monitor al abrirse (`on_linux_it_opens_within_the_main_windows_monitor`).
        let mut app = app();
        app.en_os(Os::Linux);
        let id = abierta(&mut app);
        assert!(pide_monitor(&abre(&mut app, id), id));
        // Uno grande no la toca.
        let grande =
            acciones(app.update(Message::AjustesMonitor(id, Some(Size::new(2560.0, 1440.0)))));
        assert_eq!(resize(&grande), None);
        assert_eq!(app.ajustes.tamano, TAMANO);
        // Una laptop de 1920 × 1080 a 1.25 mide 1536 × 864: sin pasar de él, menos la barra.
        let chico = Size::new(1536.0, 864.0);
        let hace = acciones(app.update(Message::AjustesMonitor(id, Some(chico))));
        let cabe = Size::new(1080.0, 864.0 - MARGEN_LINUX.height);
        assert_eq!(resize(&hace), Some((id, cabe)));
        assert_eq!(app.ajustes.tamano, cabe);
        // Sin saber el monitor, o de una ventana que ya se cerró, nada.
        assert_eq!(
            resize(&acciones(app.update(Message::AjustesMonitor(id, None)))),
            None
        );
        let otra = window::Id::unique();
        let tarde = acciones(app.update(Message::AjustesMonitor(otra, Some(chico))));
        assert_eq!(resize(&tarde), None);
    }

    #[test]
    fn the_rail_cell_opens_settings() {
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["a"], 0);
        let footer = app.chrome.footer;
        let p = Point::new(crate::chrome::RAIL / 2.0, footer.y + footer.h / 2.0);
        let sent = crate::sheet_spec::tests::sends(&mut app, p);
        assert!(
            matches!(sent.as_slice(), [Message::AbrirAjustes]),
            "{sent:?}"
        );
    }

    #[test]
    fn arrows_wrap_the_sections() {
        let mut app = app();
        let id = abierta(&mut app);
        let atajos = SECCIONES.len() - 1;
        assert_eq!(SECCIONES[atajos].0, "atajos");
        let _ = app.update(Message::AjustesElegir(atajos));
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowDown))));
        assert_eq!(app.ajustes.elegida, 0, "↓ desde Atajos va a GitHub");
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowUp))));
        assert_eq!(app.ajustes.elegida, atajos, "↑ desde GitHub va a Atajos");
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowRight))));
        assert_eq!(app.ajustes.elegida, 0);
        // En la principal, las flechas no son de los ajustes.
        let principal = app.window_id.expect("la principal");
        let _ = app.update(en(principal, Message::Key(flecha(Named::ArrowDown))));
        assert_eq!(app.ajustes.elegida, 0);
    }

    #[test]
    fn a_section_change_slides_from_the_left() {
        let mut app = app();
        let _ = abierta(&mut app);
        assert!(app.ajustes.cambio.is_none(), "al abrir no hay cambio");
        for (de, a) in [(0, 1), (1, 0), (0, 5), (5, 2)] {
            let _ = app.update(Message::AjustesElegir(a));
            let (c, sale) = app.ajustes.cambio.expect("un cambio");
            assert_eq!((c.desde, c.hacia), hojas::direccion(de, a, false));
            assert_eq!((c.desde, c.hacia), (-40.0, 40.0), "{de} → {a}");
            assert_eq!(sale, de);
            assert_eq!(c.empezo, app.now);
            assert!(app.moving(), "se piden cuadros mientras se mueve");
        }
        // Elegir la que ya se ve no mueve nada.
        let antes = app.ajustes.cambio;
        let _ = app.update(Message::AjustesElegir(2));
        assert_eq!(app.ajustes.cambio, antes);
    }

    /// La pestaña de la sección `i` en la columna: de lado a lado de la columna (22 px de margen a cada lado de sus
    /// 299), 30 de alto, centrada en su nombre.
    fn pestana(app: &App, i: usize) -> Rectangle {
        let nombre = nombre(SECCIONES[i].0, app.lang);
        let (_, r) = textos_de(vista_de(app), TAMANO)
            .into_iter()
            .find(|(s, r)| s == nombre && r.x < 300.0)
            .unwrap_or_else(|| panic!("no está «{nombre}» en la columna"));
        let y = r.center_y();
        Rectangle::new(Point::new(22.0, y - 15.0), Size::new(255.0, 30.0))
    }

    /// Un px del fondo de la pestaña `caja`: a la izquierda de su letra, lejos de las esquinas.
    fn fondo_de(pixels: &[u8], caja: Rectangle) -> [u8; 3] {
        px(pixels, TAMANO.width, caja.x + 4.0, caja.center_y())
    }

    /// Si `p` está estrictamente entre `a` y `b` en cada canal que cambia, y no es ninguno de los dos.
    fn entre(p: [u8; 3], a: iced::Color, b: iced::Color) -> bool {
        let (a, b) = (a.into_rgba8(), b.into_rgba8());
        (0..3).all(|i| a[i].min(b[i]) <= p[i] && p[i] <= a[i].max(b[i]))
            && (0..3).any(|i| p[i].abs_diff(a[i]) > 3)
            && (0..3).any(|i| p[i].abs_diff(b[i]) > 3)
    }

    #[test]
    fn the_chosen_section_wears_rust_on_its_marks() {
        crate::palette::tests::space_mono();
        let mut app = app();
        let _ = abierta(&mut app);
        let temas = SECCIONES
            .iter()
            .position(|s| s.0 == temas::ID)
            .expect("Temas");
        let _ = app.update(Message::AjustesElegir(temas));
        let pixels = render(vista_de(&app), TAMANO);
        let oxido = crate::look::oxido().into_rgba8();
        let es_oxido = |p: [u8; 3]| (0..3).all(|i| p[i].abs_diff(oxido[i]) <= 8);
        let hay_oxido = |r: Rectangle| {
            (r.y as u32..(r.y + r.height).ceil() as u32).any(|y| {
                (r.x as u32..(r.x + r.width).ceil() as u32)
                    .any(|x| es_oxido(px(&pixels, TAMANO.width, x as f32, y as f32)))
            })
        };
        let marca = textos_de(vista_de(&app), TAMANO)
            .into_iter()
            .find(|(s, r)| s == "//" && r.x < 300.0)
            .expect("el «//» en la columna")
            .1;
        assert!(pestana(&app, temas).contains(marca.center()), "{marca:?}");
        assert!(hay_oxido(marca), "sin óxido en el «//»");
        for i in (0..SECCIONES.len()).filter(|&i| i != temas) {
            assert!(!hay_oxido(pestana(&app, i)), "óxido en la sección {i}");
        }
    }

    #[test]
    fn choosing_a_section_crosses_in_medio() {
        use iced::window::RedrawRequest;

        use crate::look::{MEDIO, claro, sobre, tinta};
        use crate::palette::tests::Ui;
        use crate::tocable::FONDO_ENCIMA;

        crate::palette::tests::space_mono();
        let mut app = app();
        let id = abierta(&mut app);
        assert_eq!(app.ajustes.elegida, 0);
        let (vieja, nueva) = (pestana(&app, 0), pestana(&app, 1));
        let mut ui = Ui::de(&app, id);
        let t0 = std::time::Instant::now();
        ui.cuadro(&mut app, t0);
        ui.mouse(
            &mut app,
            mouse::Event::CursorMoved {
                position: nueva.center(),
            },
        );
        ui.cuadro(&mut app, t0);
        ui.cuadro(&mut app, t0 + MEDIO);
        let encima = sobre(tinta(), FONDO_ENCIMA, ALZADO);
        let p = fondo_de(&ui.pixeles(&app), nueva);
        assert!(is(p, encima), "{p:?}");
        // Clic: la 2 pasa a elegida y la vieja deja de serlo, las dos en `MEDIO`.
        let t1 = t0 + Duration::from_millis(500);
        ui.mouse(&mut app, mouse::Event::ButtonPressed(mouse::Button::Left));
        ui.mouse(&mut app, mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(app.ajustes.elegida, 1);
        ui.cuadro(&mut app, t1);
        ui.cuadro(&mut app, t1 + MEDIO / 2);
        let pixels = ui.pixeles(&app);
        // La 2, del 6 % hacia la pastilla encendida (`claro`); la vieja, de la pastilla hacia nada.
        let (n, v) = (fondo_de(&pixels, nueva), fondo_de(&pixels, vieja));
        assert!(entre(n, encima, claro()), "{n:?}");
        assert!(entre(v, tinta(), ALZADO), "{v:?}");
        // En `MEDIO` llegan, y ninguna pide más cuadros.
        assert_eq!(ui.cuadro(&mut app, t1 + MEDIO), RedrawRequest::Wait);
        let pixels = ui.pixeles(&app);
        let (n, v) = (fondo_de(&pixels, nueva), fondo_de(&pixels, vieja));
        assert!(is(n, claro()), "{n:?}");
        assert!(is(v, ALZADO), "{v:?}");
    }

    #[test]
    fn a_section_is_a_hand_and_lights_on_hover() {
        use crate::look::{MEDIO, sobre, tinta};
        use crate::tocable::FONDO_ENCIMA;

        crate::palette::tests::space_mono();
        let mut app = app();
        let _ = abierta(&mut app);
        let caja = pestana(&app, 1);
        let mut v = Viva::de(vista_de(&app), TAMANO);
        let (fuera, sobre_ella) = (
            mouse::Cursor::Unavailable,
            mouse::Cursor::Available(caja.center()),
        );
        assert_eq!(mano(&v, sobre_ella), mouse::Interaction::Pointer);
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        assert!(is(fondo_de(&v.pixeles(fuera), caja), ALZADO));
        v.raton(
            mouse::Event::CursorMoved {
                position: caja.center(),
            },
            sobre_ella,
        );
        v.cuadro(t0, sobre_ella);
        v.cuadro(t0 + MEDIO, sobre_ella);
        let p = fondo_de(&v.pixeles(sobre_ella), caja);
        assert!(is(p, sobre(tinta(), FONDO_ENCIMA, ALZADO)), "{p:?}");
    }

    #[test]
    fn a_plugin_fills_its_section() {
        crate::palette::tests::space_mono();
        let mut app = app();
        let _ = abierta(&mut app);
        let pinta = |app: &App| render(vista_de(app), TAMANO);
        let vacia = pinta(&app);
        assert!(app.ajustes.dossiers.is_empty());
        let _ = app.update(Message::Plugin(
            "github".into(),
            seccion("github", "sin vincular"),
        ));
        let hoja = &app.ajustes.dossiers["github"];
        assert_eq!(
            (hoja.plugin.as_str(), hoja.ghost.as_str()),
            ("github", "NEXUS")
        );
        let llena = pinta(&app);
        assert_ne!(vacia, llena, "el dossier reemplaza «Llega más adelante»");
        // Otra igual la reemplaza.
        let _ = app.update(Message::Plugin(
            "github".into(),
            seccion("github", "Conectado como @ana"),
        ));
        assert_eq!(app.ajustes.dossiers.len(), 1);
        assert_eq!(
            app.ajustes.dossiers["github"].dossier.status,
            "Conectado como @ana"
        );
        assert_ne!(pinta(&app), llena);
        // Si el plugin se apaga, su sección vuelve a «Llega más adelante».
        let _ = app.update(Message::PluginOff("github".into(), "se apagó".into()));
        assert!(app.ajustes.dossiers.is_empty());
    }

    #[test]
    fn opening_a_section_tells_the_plugin() {
        let mut app = app();
        let abierta_con = |id: &str| ToPlugin::SettingsOpened { id: id.into() };
        let _ = abierta(&mut app);
        assert_eq!(mandado(&app), vec![(None, abierta_con("github"))]);
        let _ = app.update(Message::AjustesElegir(1));
        let _ = app.update(Message::AjustesElegir(0));
        assert_eq!(
            mandado(&app)[1..],
            [(None, abierta_con("claude")), (None, abierta_con("github"))]
        );
        // Dar el foco a la que ya está no vuelve a avisar.
        let _ = app.update(Message::AbrirAjustes);
        assert_eq!(mandado(&app).len(), 3);
    }

    #[test]
    fn coming_back_reads_the_agents_section_again() {
        let mut app = app();
        let id = abierta(&mut app);
        for (i, (seccion, ..)) in SECCIONES.iter().enumerate() {
            let _ = app.update(Message::AjustesElegir(i));
            let _ = app.update(en(id, Message::Window(Ev::Unfocused)));
            let antes = mandado(&app).len();
            let _ = app.update(en(id, Message::Window(Ev::Focused)));
            assert!(app.ajustes.enfocada);
            // Las demás no: la de GitHub pediría otro código.
            let pide = ToPlugin::SettingsOpened {
                id: "agentes".into(),
            };
            let esperado = if *seccion == "agentes" {
                vec![(None, pide)]
            } else {
                Vec::new()
            };
            assert_eq!(mandado(&app)[antes..], esperado, "{seccion}");
        }
    }

    #[test]
    fn copy_reaches_the_clipboard() {
        let mut app = app();
        let hechas = acciones(app.update(Message::Plugin(
            "github".into(),
            FromPlugin::Copy {
                text: "WDJB-MJHT".into(),
            },
        )));
        assert!(
            matches!(
                hechas.as_slice(),
                [Hace::Clipboard(iced_runtime::clipboard::Action::Write { contents, .. })]
                    if contents == "WDJB-MJHT"
            ),
            "{hechas:?}"
        );
    }

    #[test]
    fn the_main_window_highlights_no_tab_without_focus() {
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["uno", "dos"], 0);
        let _ = app.update(Message::Frame(app.now + crate::look::LENTO));
        let (x, w) = app.slide.as_ref().expect("pastilla").at(app.now);
        let y = app.chrome.header.y + PILL_Y + PILL_H / 2.0;
        let resaltada = |app: &App| {
            let pixels = render(app.view(), app.window);
            is(px(&pixels, app.window.width, x + 2.0, y), NEGRO) && w > 4.0
        };
        assert!(resaltada(&app), "la activa va unida a la terminal");
        let id = abierta(&mut app);
        let _ = app.update(en(id, Message::Window(Ev::Focused)));
        assert!(
            !resaltada(&app),
            "con los ajustes al frente, ninguna resaltada"
        );
        let _ = app.update(en(id, Message::Window(Ev::Unfocused)));
        assert!(resaltada(&app));
        // Un `Focused` de la principal no es el de los ajustes.
        let _ = app.update(en(id, Message::Window(Ev::Focused)));
        let principal = app.window_id.expect("la principal");
        let _ = app.update(en(principal, Message::Window(Ev::Unfocused)));
        assert!(app.ajustes.enfocada && !app.window_focused);
        assert!(!resaltada(&app));
    }

    #[test]
    fn closing_settings_keeps_the_app() {
        let mut app = app();
        let id = abierta(&mut app);
        let _ = app.update(en(id, Message::Window(Ev::Focused)));
        let hechas = acciones(app.update(en(id, Message::CloseRequested)));
        assert!(
            matches!(
                hechas.as_slice(),
                [Hace::Window(iced_runtime::window::Action::Close(i))] if *i == id
            ),
            "{hechas:?}"
        );
        assert_eq!(app.ajustes.ventana, None);
        assert!(!app.ajustes.enfocada);
        // Lo que llegue después de esa ventana no va a la principal.
        let _ = app.update(en(id, Message::Window(Ev::Unfocused)));
        assert!(app.window_focused);
        // Cerrar la principal sale de la app (y con ella se van las dos).
        let principal = app.window_id.expect("la principal");
        let _ = abierta(&mut app);
        let hechas = acciones(app.update(en(principal, Message::CloseRequested)));
        assert!(hechas.iter().any(|a| matches!(a, Hace::Exit)), "{hechas:?}");
    }

    #[test]
    fn dossier_clicks_and_the_token_go_only_to_their_plugin() {
        let mut app = app();
        let id = abierta(&mut app);
        let _ = app.update(Message::Plugin(
            "github".into(),
            seccion("github", "sin vincular"),
        ));
        app.plugins.sent.borrow_mut().clear();
        let _ = app.update(Message::AjustesClic("copiar".into()));
        assert_eq!(
            mandado(&app),
            vec![(
                Some("github".into()),
                ToPlugin::Clicked {
                    layer: "settings:github".into(),
                    button: "copiar".into()
                }
            )]
        );
        // Un botón que el dossier no trae no manda nada.
        let _ = app.update(Message::AjustesClic("otro".into()));
        assert_eq!(mandado(&app).len(), 1);
        // «Usar un token» abre el campo; lo escrito solo se manda con Enter, y solo a su plugin.
        let _ = app.update(Message::AjustesClic(TOKEN.into()));
        assert_eq!(app.ajustes.token, Some(Secreto::default()));
        let _ = app.update(Message::AjustesTokenPegado(Secreto("ghp_secreto".into())));
        // Ni el estado ni el mensaje lo muestran en un `Debug` (R-29).
        assert!(!format!("{:?}", app.ajustes).contains("ghp_secreto"));
        let pegado = Message::AjustesTokenPegado(Secreto("ghp_secreto".into()));
        assert!(!format!("{pegado:?}").contains("ghp_secreto"));
        let escrito = Message::AjustesToken(Secreto("ghp_secreto".into()));
        assert!(!format!("{escrito:?}").contains("ghp_secreto"));
        assert_eq!(mandado(&app).len(), 2, "letra por letra no se manda");
        let _ = app.update(Message::AjustesTokenListo);
        assert_eq!(
            mandado(&app).last(),
            Some(&(
                Some("github".into()),
                ToPlugin::Typed {
                    layer: "settings:github".into(),
                    field: "token".into(),
                    text: "ghp_secreto".into()
                }
            ))
        );
        assert_eq!(app.ajustes.token, None, "el campo lo olvida");
        // Esc en el campo lo cierra sin mandar nada.
        let _ = app.update(Message::AjustesClic(TOKEN.into()));
        let _ = app.update(Message::AjustesTokenPegado(Secreto("ghp_otro".into())));
        let _ = app.update(en(id, Message::Escape));
        assert_eq!(app.ajustes.token, None);
        // También el Esc que no capturó el campo (el campo abierto, sin el foco).
        let _ = app.update(Message::AjustesClic(TOKEN.into()));
        let _ = app.update(en(id, Message::Key(flecha(Named::Escape))));
        assert_eq!(app.ajustes.token, None);
        let _ = app.update(Message::AjustesTokenListo);
        assert!(
            !mandado(&app)
                .iter()
                .any(|(_, m)| matches!(m, ToPlugin::Typed { text, .. } if text == "ghp_otro"))
        );
    }

    #[test]
    fn settings_follow_the_language() {
        crate::palette::tests::space_mono();
        let mut app = app();
        let id = abierta(&mut app);
        let _ = app.update(Message::AjustesElegir(temas::tests::lugar("agentes")));
        let _ = app.update(Message::Frame(app.now + crate::look::LENTO * 2));
        assert_eq!(app.titulo(id), "Ajustes");
        let espanol = render(vista_de(&app), TAMANO);
        let _ = app.update(Message::DelSistema {
            lang: "en",
            reducir: false,
        });
        assert_eq!(app.titulo(id), "Settings");
        assert!(
            render(vista_de(&app), TAMANO) != espanol,
            "«Agents», «Accounts»…"
        );
        assert_eq!(nombre("agentes", "en"), "Agents");
        assert_eq!(nombre("github", "en"), "GitHub");
        // El grupo de cada sección también.
        assert_eq!(
            SECCIONES
                .iter()
                .map(|s| crate::idioma::t("en", s.1))
                .collect::<Vec<_>>(),
            [
                "Accounts",
                "Accounts",
                "Accounts",
                "Accounts",
                "Permissions",
                "Appearance",
                "Appearance",
                "Keyboard"
            ]
        );
    }

    #[test]
    fn reduced_motion_only_fades_the_settings_sheet() {
        crate::palette::tests::space_mono();
        // El título grande de una sección sin dossier: `HOJA.top + ROTULO + TITULO[2]` y su alto. De Claude a Codex, las
        // dos empiezan con «C».
        let (y0, y1) = (57.0, 118.0);
        let tinta =
            |app: &App| primera_tinta(&render(vista_de(app), TAMANO), y0, y1).expect("el título");
        for reducir in [false, true] {
            let mut app = app();
            let _ = abierta(&mut app);
            let _ = app.update(Message::AjustesElegir(1));
            let _ = app.update(Message::Frame(app.now + crate::look::LENTO * 2));
            let quieta = tinta(&app);
            app.reducir = reducir;
            let _ = app.update(Message::AjustesElegir(2));
            let _ = app.update(Message::Frame(app.now + Duration::from_millis(30)));
            let a_los_30 = tinta(&app);
            if reducir {
                // Las dos hojas están en su lugar y solo se funden.
                assert!(a_los_30.abs_diff(quieta) <= 1, "{a_los_30} y {quieta}");
            } else {
                // La nueva todavía viene de la izquierda.
                assert!(a_los_30 + 10 < quieta, "{a_los_30} y {quieta}");
            }
        }
        // `Message::DelSistema` lo prende; `[look] reduce_motion` ya lo había prendido y no se apaga.
        let mut app = app();
        let _ = app.update(Message::DelSistema {
            lang: "es",
            reducir: true,
        });
        assert!(app.reducir);
        let _ = app.update(Message::DelSistema {
            lang: "es",
            reducir: false,
        });
        assert!(app.reducir);
    }

    #[test]
    fn esc_closes_the_token_then_the_window() {
        for os in [Os::Mac, Os::Linux] {
            // El Esc que se quedó el campo (`Message::Escape`) y el que nadie capturó (`Message::Key`).
            let escs = [Message::Escape, Message::Key(flecha(Named::Escape))];
            for esc in escs {
                let mut app = app();
                app.en_os(os);
                app.bindings = crate::bindings::Bindings::new(os);
                let id = abierta(&mut app);
                let _ = app.update(Message::Plugin("github".into(), seccion("github", "")));
                let _ = app.update(Message::AjustesClic(TOKEN.into()));
                assert!(app.ajustes.token.is_some());
                // Con el campo abierto, Esc solo lo cierra.
                let hechas = acciones(app.update(en(id, esc.clone())));
                assert_eq!(app.ajustes.token, None, "{os:?} {esc:?}");
                assert_eq!(app.ajustes.ventana, Some(id), "{os:?} {esc:?}");
                assert!(hechas.is_empty(), "{os:?} {esc:?}: {hechas:?}");
                // Sin el campo, cierra la ventana.
                let hechas = acciones(app.update(en(id, esc.clone())));
                assert_eq!(app.ajustes.ventana, None, "{os:?} {esc:?}");
                assert!(
                    matches!(
                        hechas.as_slice(),
                        [Hace::Window(iced_runtime::window::Action::Close(i))] if *i == id
                    ),
                    "{os:?} {esc:?}: {hechas:?}"
                );
            }
        }
    }

    #[test]
    fn a_pending_prefix_does_not_outlive_settings() {
        // Esc con el campo del token abierto (lo cierra), Esc sin él (cierra la ventana) y una flecha.
        for (segunda, token) in [
            (Message::Escape, true),
            (Message::Key(flecha(Named::Escape)), true),
            (Message::Key(flecha(Named::Escape)), false),
            (Message::Key(flecha(Named::ArrowDown)), false),
        ] {
            let mut app = with_tabs(&["a"], 0);
            let pane = app.focused.expect("panel con foco");
            let id = abierta(&mut app);
            if token {
                let _ = app.update(Message::Plugin("github".into(), seccion("github", "")));
                let _ = app.update(Message::AjustesClic(TOKEN.into()));
                assert!(app.ajustes.token.is_some());
            }
            let principal = app.window_id.expect("la principal");
            // El prefijo (Alt+a) en la principal; luego Esc o una flecha en ajustes.
            let _ = app.update(en(
                principal,
                Message::Key(tecla(Key::Character("a".into()), Modifiers::ALT)),
            ));
            let _ = app.update(en(id, segunda.clone()));
            // La «x» que sigue en la principal ya no es «cerrar el panel»: llega al panel.
            let antes = app.sent.borrow().len();
            let _ = app.update(en(
                principal,
                Message::Key(tecla(Key::Character("x".into()), Modifiers::empty())),
            ));
            assert!(
                app.sent.borrow()[antes..]
                    .iter()
                    .any(|(p, c)| *p == pane && matches!(c, tsuba_term::Cmd::Key(_))),
                "{segunda:?} (token {token}): la x no llegó al panel"
            );
        }
    }

    /// `TSUBA_AJUSTES_PNG=ajustes.png cargo test -p tsuba paints_the_settings -- --ignored`: la ventana con la sección de
    /// GitHub esperando el código, como en el boceto.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_settings() {
        crate::palette::tests::space_mono();
        let out = std::env::var("TSUBA_AJUSTES_PNG").expect("falta TSUBA_AJUSTES_PNG");
        let mut app = app();
        let _ = abierta(&mut app);
        let _ = app.update(Message::Plugin(
            "github".into(),
            seccion("github", "sin vincular · 04:57"),
        ));
        let pixels = render(vista_de(&app), TAMANO);
        ::image::save_buffer(
            out,
            &pixels,
            TAMANO.width as u32,
            TAMANO.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }

    #[test]
    fn keys_in_settings_never_reach_the_pane() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let id = abierta(&mut app);
        let antes = app.sent.borrow().len();
        let _ = app.update(en(
            id,
            Message::Key(tecla(Key::Character("x".into()), Modifiers::empty())),
        ));
        let _ = app.update(en(id, Message::Key(flecha(Named::ArrowDown))));
        for mods in [Modifiers::empty(), Modifiers::SHIFT] {
            let _ = app.update(en(id, Message::Key(tecla(Key::Named(Named::Tab), mods))));
        }
        let nuevos: Vec<_> = app.sent.borrow()[antes..]
            .iter()
            .filter(|(p, _)| *p == pane)
            .cloned()
            .collect();
        assert!(nuevos.is_empty(), "{nuevos:?}");
    }

    /// Las operaciones que pide la app con Tab (⇧Tab con `atras`) en su ventana de ajustes `id`, para correrlas sobre
    /// una `Viva` con `corre`. Antes de armar la `Viva`, que toma prestada la app.
    fn tab_de(app: &mut App, id: window::Id, atras: bool) -> Vec<Box<dyn Operation>> {
        let mods = if atras {
            Modifiers::SHIFT
        } else {
            Modifiers::empty()
        };
        let tab = tecla(Key::Named(Named::Tab), mods);
        acciones(app.update(en(id, Message::Key(tab))))
            .into_iter()
            .filter_map(|hace| match hace {
                Hace::Widget(op) => Some(op),
                _ => None,
            })
            .collect()
    }

    /// Corre `ops` sobre lo que dibuja `v`, como iced: también lo que encadenan.
    fn corre(v: &mut Viva<'_>, ops: Vec<Box<dyn Operation>>) {
        assert!(!ops.is_empty(), "Tab pide recorrer");
        for mut op in ops {
            v.opera(op.as_mut());
        }
    }

    /// Cada enfocable de lo que dibuja `v`, en el orden de Tab: dónde está y si tiene el foco.
    fn enfocables(v: &mut Viva<'_>) -> Vec<(Rectangle, bool)> {
        struct Todos(Vec<(Rectangle, bool)>);
        impl Operation<Vec<(Rectangle, bool)>> for Todos {
            fn focusable(&mut self, _: Option<&Id>, r: Rectangle, state: &mut dyn Focusable) {
                self.0.push((r, state.is_focused()));
            }

            fn traverse(
                &mut self,
                operate: &mut dyn FnMut(&mut dyn Operation<Vec<(Rectangle, bool)>>),
            ) {
                operate(self);
            }

            fn finish(&self) -> Outcome<Vec<(Rectangle, bool)>> {
                Outcome::Some(self.0.clone())
            }
        }
        v.opera(&mut Todos(Vec::new())).unwrap_or_default()
    }

    /// Cuáles de `todos` tienen el foco.
    fn con_foco(todos: &[(Rectangle, bool)]) -> Vec<usize> {
        (0..todos.len()).filter(|&i| todos[i].1).collect()
    }

    #[test]
    fn tab_walks_the_settings() {
        crate::palette::tests::space_mono();
        let mut app = app();
        let id = abierta(&mut app);
        let (uno, dos) = (tab_de(&mut app, id, false), tab_de(&mut app, id, false));
        let mut v = Viva::de(vista_de(&app), TAMANO);
        corre(&mut v, uno);
        corre(&mut v, dos);
        assert_eq!(v.opera(&mut count()).and_then(|c| c.focused), Some(1));
        // Empieza por la columna, de arriba abajo: la primera es la pestaña de la primera sección.
        let todos = enfocables(&mut v);
        assert_eq!(con_foco(&todos), [1]);
        assert!(todos[0].0.contains(pestana(&app, 0).center()), "{todos:?}");
        assert!(todos[1].0.contains(pestana(&app, 1).center()), "{todos:?}");
    }

    #[test]
    fn tab_in_settings_stays_in_settings() {
        // La otra ventana, a cada lado: iced corre cada operación en todas las ventanas a la vez.
        crate::palette::tests::space_mono();
        let mut app = app();
        let id = abierta(&mut app);
        let (atras, adelante) = (tab_de(&mut app, id, true), tab_de(&mut app, id, false));
        let fuera = || {
            Element::new(
                Tocable::new(text("x"), tocable::secundario())
                    .width(40.0)
                    .height(30.0)
                    .on_press(Some(Message::AjustesElegir(0))),
            )
        };
        let arbol = row![fuera(), vista_de(&app), fuera()];
        let mut v = Viva::de(arbol.into(), Size::new(TAMANO.width + 80.0, TAMANO.height));
        let n = enfocables(&mut v).len();
        // La primera de fuera ya tiene el foco, de un Tab en la otra ventana: lo conserva.
        v.opera(&mut tocable::rodea::<()>(false));
        assert_eq!(con_foco(&enfocables(&mut v)), [0]);
        // Sin foco en ajustes, ⇧Tab va a la última de ajustes y Tab, dando la vuelta, a la primera; las de fuera, nunca.
        corre(&mut v, atras);
        assert_eq!(con_foco(&enfocables(&mut v)), [0, n - 2]);
        corre(&mut v, adelante);
        assert_eq!(con_foco(&enfocables(&mut v)), [0, 1]);
    }

    #[test]
    fn tab_in_settings_asks_to_walk_its_window() {
        crate::palette::tests::space_mono();
        let mut app = app();
        let id = abierta(&mut app);
        let mut ui = Ui::de(&app, id);
        let pulsa = |app: &mut App, ui: &mut Ui, mods| {
            let task = app.update(en(id, Message::Key(tecla(Key::Named(Named::Tab), mods))));
            ui.hace(app, task);
            match ui.run(app, &mut count()) {
                Outcome::Some(c) => c.focused,
                _ => None,
            }
        };
        assert_eq!(pulsa(&mut app, &mut ui, Modifiers::empty()), Some(0));
        assert_eq!(pulsa(&mut app, &mut ui, Modifiers::empty()), Some(1));
        assert_eq!(pulsa(&mut app, &mut ui, Modifiers::SHIFT), Some(0));
        // ⌃Tab no recorre: es la pestaña siguiente de la principal, y en ajustes no hace nada.
        assert_eq!(pulsa(&mut app, &mut ui, Modifiers::CTRL), Some(0));
    }

    #[test]
    fn arrows_put_the_tab_focus_away() {
        // ↓ cambia de sección y el anillo de Tab se quedaría en un botón que ya es otro (F11): lo suelta.
        crate::palette::tests::space_mono();
        let mut app = app();
        let id = abierta(&mut app);
        let mut ui = Ui::de(&app, id);
        let pulsa = |app: &mut App, ui: &mut Ui, key| {
            let task = app.update(en(id, Message::Key(tecla(key, Modifiers::empty()))));
            ui.hace(app, task);
            match ui.run(app, &mut count()) {
                Outcome::Some(c) => c.focused,
                _ => None,
            }
        };
        assert_eq!(pulsa(&mut app, &mut ui, Key::Named(Named::Tab)), Some(0));
        assert_eq!(pulsa(&mut app, &mut ui, Key::Named(Named::Tab)), Some(1));
        let antes = app.ajustes.elegida;
        assert_eq!(pulsa(&mut app, &mut ui, Key::Named(Named::ArrowDown)), None);
        assert_ne!(app.ajustes.elegida, antes);
        // Quitar el anillo no deja nada pidiendo cuadros: pasado el cruce de la pestaña elegida, en reposo.
        let t = app.now;
        ui.cuadro(&mut app, t);
        let despues = t + std::time::Duration::from_secs(1);
        ui.cuadro(&mut app, despues);
        assert_eq!(
            ui.cuadro(&mut app, despues),
            iced::window::RedrawRequest::Wait
        );
    }

    #[test]
    fn going_to_a_section_puts_the_tab_focus_away() {
        // Cmd+/ o «Ajustes → Lados» del vistazo de la cuenta cambian de sección como las flechas: el anillo de Tab se
        // quedaría en un botón que ya es otro (F11), y lo suelta. Con Atajos, que no lee nada al mostrarse.
        crate::palette::tests::space_mono();
        let mut app = app();
        let id = abierta(&mut app);
        let mut ui = Ui::de(&app, id);
        let enfocado = |app: &App, ui: &mut Ui| match ui.run(app, &mut count()) {
            Outcome::Some(c) => c.focused,
            _ => None,
        };
        for _ in 0..2 {
            let tab = tecla(Key::Named(Named::Tab), Modifiers::empty());
            let task = app.update(en(id, Message::Key(tab)));
            ui.hace(&app, task);
        }
        assert_eq!(enfocado(&app, &mut ui), Some(1));
        let antes = app.ajustes.elegida;
        let task = app.abrir_ajustes_en(atajos::ID);
        assert_ne!(app.ajustes.elegida, antes);
        ui.hace(&app, task);
        assert_eq!(enfocado(&app, &mut ui), None);
    }

    #[test]
    fn many_buttons_wrap_and_stay_whole() {
        // «Usar la sesión de gh» agrega un botón por cuenta; con los de siempre no caben en un renglón de 360 px.
        crate::palette::tests::space_mono();
        let mut app = app();
        abierta(&mut app);
        let largo = format!("Usar la sesión de gh · @{}", "a".repeat(39));
        let nombres = [
            "Copiar y abrir GitHub",
            "Usar un token",
            "Usar la sesión de gh · @ana",
            &largo,
        ];
        let FromPlugin::SettingsSection {
            id,
            ghost,
            kanji,
            title,
            mut dossier,
        } = seccion("github", "")
        else {
            unreachable!();
        };
        for (i, n) in nombres.iter().enumerate().skip(2) {
            dossier.buttons.push(Button {
                text: (*n).into(),
                icon: String::new(),
                button: format!("gh:{i}"),
                primary: false,
                off: None,
                menu: Vec::new(),
            });
        }
        let seccion = FromPlugin::SettingsSection {
            id,
            ghost,
            kanji,
            title,
            dossier,
        };
        let _ = app.update(Message::Plugin("github".into(), seccion));
        let ts = textos_de(vista_de(&app), TAMANO);
        let en = |t: &str| donde(&ts, t);
        // Los dos de siempre, juntos; los de `gh`, cada uno en su renglón y entero.
        assert_eq!(en(nombres[0]).y, en(nombres[1]).y);
        assert!(en(nombres[1]).y + 32.0 <= en(nombres[2]).y);
        let (_, mas) = ts
            .iter()
            .find(|(t, _)| t.starts_with("Usar la sesión de gh · @aaa") && t.ends_with('…'))
            .expect("el nombre largo, cortado con «…»");
        assert!(en(nombres[2]).y + 32.0 <= mas.y);
        // La columna del texto: 300 de las secciones, 64 de margen y 360.
        let derecha = 300.0 + 64.0 + 360.0 - 13.0;
        for r in [en(nombres[0]), en(nombres[1]), en(nombres[2]), *mas] {
            assert!(r.x + r.width <= derecha, "{r:?}");
        }
        // Lo de abajo baja con ellos.
        assert!(en("Permisos").y > mas.y + mas.height);
    }

    /// La sección de ejemplo con solo «Copiar y abrir GitHub», sin renglones, y lo que le haga `cambia`.
    fn con_un_boton(cambia: impl FnOnce(&mut Button)) -> App {
        con_renglones(&[], |d| {
            d.buttons.truncate(1);
            cambia(&mut d.buttons[0]);
        })
    }

    /// La caja de ese botón: lo que cambia al apagarlo.
    fn caja_del_boton() -> Rectangle {
        let apagado = con_un_boton(|b| b.off = Some("porque sí".into()));
        cambian(&con_un_boton(|_| {}), &apagado, 0)
    }

    /// Lo que pone el puntero sobre `v`.
    fn mano(v: &Viva<'_>, cursor: mouse::Cursor) -> mouse::Interaction {
        v.element.as_widget().mouse_interaction(
            &v.tree,
            iced::advanced::Layout::new(&v.node),
            cursor,
            &Rectangle::with_size(v.size),
            &v.renderer,
        )
    }

    #[test]
    fn a_plugin_button_answers_with_time() {
        let caja = caja_del_boton();
        let app = con_un_boton(|_| {});
        let mut v = Viva::de(vista_de(&app), TAMANO);
        let c = caja.center();
        let (fuera, encima) = (mouse::Cursor::Unavailable, mouse::Cursor::Available(c));
        // Su fondo, a la izquierda del ícono.
        let fondo =
            |v: &mut Viva<'_>, cursor| px(&v.pixeles(cursor), TAMANO.width, caja.x + 5.0, c.y);
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        let reposo = fondo(&mut v, fuera);
        assert_eq!(mano(&v, encima), mouse::Interaction::Pointer);
        v.raton(mouse::Event::CursorMoved { position: c }, encima);
        v.cuadro(t0, encima);
        v.cuadro(t0 + crate::look::MEDIO / 2, encima);
        let medio = fondo(&mut v, encima);
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let lleno = fondo(&mut v, encima);
        assert_ne!(reposo, lleno);
        for i in 0..3 {
            let (a, b) = (reposo[i].min(lleno[i]), reposo[i].max(lleno[i]));
            assert!(
                (a..=b).contains(&medio[i]),
                "{reposo:?} {medio:?} {lleno:?}"
            );
        }
        assert!(
            medio != reposo && medio != lleno,
            "{reposo:?} {medio:?} {lleno:?}"
        );
        // Soltarlo encima manda su clic al plugin.
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(&v.mensajes[..], [Message::AjustesClic(b)] if b == "copiar"),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn a_disabled_plugin_button_is_off_and_says_why() {
        // Secundario: sin relleno, su borde se mide solo. El renderer de las pruebas pinta el borde encima del relleno,
        // y en uno relleno el 40 % se apilaría (64 %).
        let caja = caja_del_boton();
        let apagado = con_un_boton(|b| {
            b.primary = false;
            b.off = Some("porque sí".into());
        });
        let activo = con_un_boton(|b| b.primary = false);
        let c = caja.center();
        let (fuera, encima) = (mouse::Cursor::Unavailable, mouse::Cursor::Available(c));
        // Lo más claro de su borde izquierdo, sobre la placa.
        let f = crate::look::alzado();
        let placa: u32 = [f.r, f.g, f.b]
            .map(|c| (c * 255.0).round() as u32)
            .iter()
            .sum();
        let luz = |pixels: &[u8]| {
            (caja.y as u32 + 1..(caja.y + caja.height) as u32 - 1)
                .map(|y| {
                    let p = px(pixels, TAMANO.width, caja.x, y as f32);
                    p.map(u32::from).iter().sum::<u32>().saturating_sub(placa)
                })
                .max()
                .unwrap_or(0)
        };
        let mut v = Viva::de(vista_de(&apagado), TAMANO);
        let t0 = std::time::Instant::now();
        v.cuadro(t0, fuera);
        let quieto = v.pixeles(fuera);
        let mut vivo = Viva::de(vista_de(&activo), TAMANO);
        vivo.cuadro(t0, fuera);
        let (a, b) = (luz(&quieto), luz(&vivo.pixeles(fuera)));
        assert!(f64::from(a) <= 0.45 * f64::from(b), "{a} {b}");
        // Sin mano, y no se queda con el clic.
        assert_eq!(mano(&v, encima), mouse::Interaction::default());
        v.raton(mouse::Event::CursorMoved { position: c }, encima);
        v.cuadro(t0, encima);
        let (_, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        assert_eq!(status, event::Status::Ignored);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        // Encima, sale su globo arriba y el botón no se enciende: lo único que cambia es el globo, del ancho de «porque
        // sí» con su aire (9 de cada lado).
        v.cuadro(t0 + crate::look::MEDIO, encima);
        let con_globo = v.pixeles(encima);
        let w = TAMANO.width as usize;
        let (mut x0, mut y0, mut x1, mut y1) = (w, usize::MAX, 0, 0);
        for (i, (p, q)) in quieto.chunks(4).zip(con_globo.chunks(4)).enumerate() {
            if p != q {
                let (x, y) = (i % w, i / w);
                (x0, y0) = (x0.min(x), y0.min(y));
                (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
            }
        }
        assert!(x0 < x1, "no salió el globo");
        assert!(y1 as f32 <= caja.y, "{y1} {caja:?}");
        let texto = "porque sí".chars().count() as f32 * crate::font::ui_advance() * 11.0
            / crate::look::UI_SIZE;
        let ancho = (x1 - x0) as f32;
        assert!((ancho - (texto + 18.0)).abs() <= 1.5, "{ancho} {texto}");
    }

    #[test]
    fn while_the_sheet_changes_its_buttons_do_nothing() {
        crate::palette::tests::space_mono();
        let b = Button {
            text: "Usar un token".into(),
            icon: String::new(),
            button: TOKEN.into(),
            primary: false,
            off: None,
            menu: Vec::new(),
        };
        let clic = Message::AjustesClic(TOKEN.into());
        let estilo = crate::tocable::secundario();
        let avance = crate::font::ui_advance();
        let boton = vista::boton_que(&b, estilo, 1.0, avance, false, false, clic);
        let mut v = Viva::de(boton, Size::new(200.0, 40.0));
        let encima = mouse::Cursor::Available(Point::new(20.0, 16.0));
        v.cuadro(std::time::Instant::now(), encima);
        v.raton(
            mouse::Event::CursorMoved {
                position: Point::new(20.0, 16.0),
            },
            encima,
        );
        assert_eq!(mano(&v, encima), mouse::Interaction::default());
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    }

    /// El borde derecho de la columna del texto: 300 de las secciones, 64 de margen y 360 de ancho.
    const DERECHA: f32 = 724.0;

    #[test]
    fn a_row_without_a_value_is_a_title() {
        let filas = [
            ("Consulta en línea", "nunca"),
            ("Otras cuentas", ""),
            ("norte", "semana 41 %"),
        ];
        let sin = con_renglones(&filas, |_| {});
        let ts = textos_de(vista_de(&sin), TAMANO);
        let titulo = donde(&ts, "OTRAS CUENTAS");
        assert_eq!(titulo.height, crate::dossier::SEC_LABEL_H);
        assert!(donde(&ts, "Consulta en línea").y < titulo.y && titulo.y < donde(&ts, "norte").y);
        // Su raya llega hasta el borde derecho: no le deja lugar a un valor.
        let hasta_la_fila = con_renglones(&filas[..1], |_| {});
        let caja = cambian(&hasta_la_fila, &con_renglones(&filas[..2], |_| {}), 0);
        assert_eq!(caja.x + caja.width, DERECHA, "{caja:?}");
        // La onda va entre el último renglón y el título, que baja lo que ella ocupa.
        let con = con_renglones(&filas, |d| d.wave = Some(0.39));
        let onda = textos_de(vista_de(&con), TAMANO);
        assert_eq!(donde(&onda, "nunca").y, donde(&ts, "nunca").y);
        assert_eq!(donde(&onda, "OTRAS CUENTAS").y, titulo.y + 24.0);
        assert_eq!(donde(&onda, "norte").y, donde(&ts, "norte").y + 24.0);
        // Sin títulos, va después de los renglones.
        let onda = con_renglones(&filas[..1], |d| d.wave = Some(0.39));
        let caja = cambian(&hasta_la_fila, &onda, 0);
        let fila = donde(&ts, "nunca").center_y() + crate::dossier::ROW_H / 2.0;
        assert!(caja.y >= fila + 12.0 && caja.y + caja.height <= fila + 24.0);
    }

    #[test]
    fn a_row_without_a_label_has_no_line() {
        let filas = [("norte", "semana 41 %"), ("", "y 3 más")];
        let app = con_renglones(&filas, |_| {});
        let ts = textos_de(vista_de(&app), TAMANO);
        let mas = donde(&ts, "y 3 más");
        assert!((mas.x + mas.width - DERECHA).abs() <= 1.0, "{mas:?}");
        let paso = mas.center_y() - donde(&ts, "norte").center_y();
        assert_eq!(paso, crate::dossier::ROW_H);
        // Solo se dibuja el valor, con su halo.
        let caja = cambian(&con_renglones(&filas[..1], |_| {}), &app, 0);
        assert!(caja.x >= mas.x - 2.0, "{caja:?} y {mas:?}");
    }

    /// Hasta dónde llega la tinta de los renglones `rows`: iced recorta la caja de un texto, pero no su tinta. Solo los
    /// px que se aclaran: la tinta es clara, y el halo del texto oscurece lo que tiene detrás, como el grabado.
    fn tinta_hasta(rows: &[(&str, &str)]) -> f32 {
        let pinta = |app: &App| render(vista_de(app), TAMANO);
        let (a, b) = (
            pinta(&con_renglones(&[], |_| {})),
            pinta(&con_renglones(rows, |_| {})),
        );
        let w = TAMANO.width as usize;
        let hasta = a
            .chunks(4)
            .zip(b.chunks(4))
            .enumerate()
            .filter(|(_, (p, q))| q[..3].iter().zip(&p[..3]).all(|(q, p)| q >= p) && p != q)
            .map(|(i, _)| i % w + 1)
            .max();
        hasta.expect("no cambia nada") as f32
    }

    #[test]
    fn a_long_value_is_not_cut_while_it_fits() {
        let filas = [
            ("norte", "semana 41 % · hace 2 días"),
            ("Javier Flores", "— · se reinició el 24 nov"),
        ];
        let ts = textos_de(vista_de(&con_renglones(&filas, |_| {})), TAMANO);
        donde(&ts, "semana 41 % · hace 2 días");
        donde(&ts, "— · se reinició el 24 nov");
        // Si choca con su etiqueta, se corta él; ella, solo si ni así caben los dos: desde 24 letras.
        for n in [39, 20, 23, 24] {
            let etiqueta = "o".repeat(n);
            let filas = [(etiqueta.as_str(), "semana 41 % · hace 2 días")];
            let hasta = tinta_hasta(&filas);
            assert!(hasta <= DERECHA, "con {n} letras llega a {hasta}");
            let ts = textos_de(vista_de(&con_renglones(&filas, |_| {})), TAMANO);
            let cortado = |inicio: &str| {
                ts.iter()
                    .any(|(t, _)| t.starts_with(inicio) && t.ends_with('…'))
            };
            assert!(cortado("semana 41 % · hace"), "{n} letras");
            assert_eq!(cortado("ooooooooooooooo"), n >= 24, "{n} letras");
        }
    }

    #[test]
    fn a_long_title_stays_in_its_column() {
        let hasta = tinta_hasta(&[(&"o".repeat(70), "")]);
        assert!(hasta <= DERECHA, "llega a {hasta}");
    }

    #[test]
    fn without_network_the_pulse_is_flat() {
        // El trazo: 190 × 34 a 24 px de la derecha y 22 de abajo, con su base a 30.
        let arriba = TAMANO.height as usize - 22 - 34;
        let base = arriba as f32 + 30.0;
        let con = |still: Option<bool>| {
            con_renglones(&[], |d| {
                d.pulse = still.map(|_| "SIN RED".into());
                d.still = still == Some(true);
            })
        };
        let sin_pulso = con(None);
        let plana = cambian(&sin_pulso, &con(Some(true)), arriba);
        assert!(plana.y >= base - 1.0 && plana.y + plana.height <= base + 1.0);
        // Empieza a la derecha de la columna, para no parecer el subrayado del último renglón.
        assert!(plana.x > DERECHA, "{plana:?}");
        let late = cambian(&sin_pulso, &con(Some(false)), arriba);
        assert!(late.y < base - 20.0, "{late:?}");
        assert_eq!((late.x, late.width), (TAMANO.width - 24.0 - 190.0, 190.0));
        assert_eq!(plana.x + plana.width, late.x + late.width);
    }

    #[test]
    fn claude_fits_with_every_row() {
        let cuentas = [
            ("Cuenta", "personal · Max 5x"),
            ("Se lee de", "~/.claude"),
            ("Consulta en línea", "nunca"),
            ("Otras cuentas · lo último que se leyó", ""),
            ("norte", "semana 41 % · hace 2 días"),
            ("ana", "semana 7 % · hace 5 h"),
            ("leo", "— · se reinició el lunes"),
        ];
        // Tres cuentas, o dos y la onda: con tres, el plugin no la manda.
        // En una pantalla chica: con la ventana entera sobra lugar.
        for (n, wave) in [(7, None), (6, Some(0.39))] {
            let mut app = con_renglones(&cuentas[..n], |d| {
                d.wave = wave;
                d.buttons[0].text = "Abrir ~/.claude".into();
                d.buttons[1].text = "Volver a leer".into();
            });
            app.ajustes.tamano = CHICA;
            let ts = textos_de(vista_de(&app), CHICA);
            // Nada se aplasta para caber: cada cuenta baja un renglón entero.
            let centros: Vec<f32> = cuentas[4..n]
                .iter()
                .map(|(nombre, _)| donde(&ts, nombre).center_y())
                .collect();
            for par in centros.windows(2) {
                assert_eq!(par[1] - par[0], crate::dossier::ROW_H, "{centros:?}");
            }
            let fin = centros[n - 5] + crate::dossier::ROW_H / 2.0;
            assert!(fin <= CHICA.height - 24.0, "termina en {fin}");
        }
    }

    /// Si algún px de `r` es del color `c`.
    fn hay_color(app: &App, r: Rectangle, c: iced::Color) -> bool {
        let pixels = render(vista_de(app), TAMANO);
        (r.y as usize..(r.y + r.height) as usize).any(|y| {
            (r.x as usize..(r.x + r.width) as usize)
                .any(|x| is(px(&pixels, TAMANO.width, x as f32, y as f32), c))
        })
    }

    /// La sección con la caja de código `lineas` y un renglón debajo.
    fn con_codigo(lineas: &[(&str, Tone)]) -> App {
        con_renglones(&[("Permisos", "en la terminal")], |d| {
            d.code = lineas
                .iter()
                .map(|(l, t)| ((*l).to_owned(), t.clone()))
                .collect();
        })
    }

    #[test]
    fn a_removed_line_is_struck_through() {
        let despues = ("ahora", Tone::Green);
        let entera = con_codigo(&[("  antes", Tone::Dim), despues.clone()]);
        let tachada = con_codigo(&[("-   antes", Tone::Dim), despues.clone()]);
        // Lo único que cambia es la raya de la primera: ni se ve el «- », ni se tacha la sangría o la línea de junto.
        let raya = cambian(&entera, &tachada, 0);
        assert_eq!(raya.height, 1.0, "{raya:?}");
        let letra = crate::font::ui_advance() * 11.0 / crate::look::UI_SIZE;
        assert!((raya.width - 5.0 * letra).abs() <= 1.0, "{raya:?}");
        assert!((raya.x - (364.0 + 13.0 + 2.0 * letra)).abs() <= 1.0);
        // Cada una en su tono.
        assert!(hay_color(&tachada, raya, DIM));
        let abajo = Rectangle {
            y: raya.y + 8.0,
            height: 16.0,
            ..raya
        };
        assert!(hay_color(&tachada, abajo, GREEN));
    }

    #[test]
    fn a_long_code_line_goes_on_below() {
        let renglon = |linea: &str| {
            let app = con_codigo(&[(linea, Tone::Green)]);
            let ts = textos_de(vista_de(&app), TAMANO);
            // Sin renglones, lo único que cambia es la caja: de borde a borde de la columna, sin letras fuera y debajo
            // del botón.
            let code = vec![(linea.to_owned(), Tone::Green)];
            let caja = cambian(
                &con_renglones(&[], |_| {}),
                &con_renglones(&[], |d| d.code = code),
                0,
            );
            assert_eq!((caja.x, caja.x + caja.width), (364.0, DERECHA), "{caja:?}");
            let boton = donde(&ts, "Usar un token");
            assert!(caja.y >= boton.y + boton.height, "{caja:?} y {boton:?}");
            donde(&ts, "Permisos").y
        };
        // En la caja caben 49 letras, aunque no haya un espacio donde partir.
        let una = renglon(&"o".repeat(49));
        assert_eq!(renglon(&"o".repeat(50)), una + 16.0);
        assert_eq!(renglon(&"o".repeat(99)), una + 32.0);
    }

    #[test]
    fn a_hint_goes_beside_the_buttons_or_below() {
        let en_una = |tamano: Size, hint: &str| {
            let mut app = con_renglones(&[("Permisos", "en la terminal")], |d| {
                d.buttons.truncate(1);
                d.buttons[0].text = "Quitar lo de antes".into();
                d.hint = hint.into();
            });
            app.ajustes.tamano = tamano;
            let ts = textos_de(vista_de(&app), tamano);
            let donde = |t: &str| donde(&ts, t);
            (
                donde("Quitar lo de antes"),
                donde(hint),
                donde("Permisos").y,
            )
        };
        // En una pantalla chica: a su lado aunque juntos pasen de la columna, como en el boceto: caben hasta el borde
        // de la hoja.
        let en = |hint: &str| en_una(CHICA, hint);
        let (_, _, fila) = en("lo deshace");
        let (boton, nota, junto) = en("deja el settings.json como estaba");
        assert_eq!(nota.center_y(), boton.center_y());
        assert!(nota.x > boton.x + boton.width);
        assert!(nota.x + nota.width > DERECHA && nota.x + nota.width <= CHICA.width - 48.0);
        assert_eq!(junto, fila);
        // La que ni así cabe va abajo.
        let largo = "deja el settings.json de Claude Code como estaba";
        let (boton, nota, mas_abajo) = en(largo);
        assert!(nota.x < boton.x && nota.y > boton.y + boton.height);
        assert!(nota.x + nota.width <= DERECHA);
        assert!(mas_abajo > fila, "los renglones bajan con ella");
        // Con la ventana entera, esa también cabe al lado.
        let (boton, nota, junto) = en_una(TAMANO, largo);
        assert_eq!(nota.center_y(), boton.center_y());
        assert!(nota.x + nota.width <= TAMANO.width - 48.0);
        assert_eq!(junto, fila);
    }

    #[test]
    fn a_note_tints_its_row() {
        let filas = [("Raccoon", "también pregunta"), ("Fuera de Tsuba", "pasa")];
        let nota = "Si los dos preguntan, contesta en cualquiera.";
        let con = |notes: &[(usize, &str)]| {
            con_renglones(&filas, |d| {
                d.notes = notes
                    .iter()
                    .map(|&(i, n)| (i, n.to_owned(), Tone::Amber))
                    .collect();
            })
        };
        let (sin, vacia, llena) = (con(&[]), con(&[(0, "")]), con(&[(0, nota)]));
        let ts = textos_de(vista_de(&sin), TAMANO);
        let valor = donde(&ts, "también pregunta");
        assert!(!hay_color(&sin, valor, AMBER));
        // Vacía, solo tiñe ese valor.
        assert!(hay_color(&vacia, valor, AMBER));
        let caja = cambian(&sin, &vacia, 0);
        assert!(caja.x >= valor.x - 1.0 && caja.y + caja.height <= valor.y + valor.height + 1.0);
        // Con texto, va entre su renglón y el que sigue, que baja.
        let ts = textos_de(vista_de(&llena), TAMANO);
        let abajo = donde(&ts, nota);
        assert!(hay_color(&llena, valor, AMBER) && hay_color(&llena, abajo, AMBER));
        assert!(abajo.y >= valor.y + valor.height);
        assert!(abajo.y + abajo.height <= donde(&ts, "Fuera de Tsuba").y);
        // La de un renglón que no existe no hace nada.
        let nadie = con(&[(2, nota)]);
        assert!(render(vista_de(&sin), TAMANO) == render(vista_de(&nadie), TAMANO));
    }

    /// Lo que manda `tsuba-agentes` en la sección Agentes, en sus casos más altos: una prueba suya compara este archivo
    /// con lo que arma de verdad (`the_tall_cases_are_the_ones_the_app_measures`).
    const PERMISOS: &str = include_str!("../../../tsuba-agentes/tests/ajustes-permisos.jsonl");

    #[test]
    fn permissions_fit_at_620() {
        crate::palette::tests::space_mono();
        let agentes = SECCIONES.iter().position(|s| s.0 == "agentes").unwrap();
        // Caben en una pantalla chica (`CHICA`). En una ventana más alta nada se aplasta para caber: se ve hasta dónde
        // llega de verdad.
        let alta = Size::new(CHICA.width, 1000.0);
        assert!(PERMISOS.lines().count() >= 20);
        for caso in PERMISOS.lines() {
            let m: FromPlugin = tsuba_plugin::decode(caso).unwrap();
            let FromPlugin::SettingsSection { dossier, .. } = &m else {
                panic!("{m:?}");
            };
            let (vivo, _) = dossier.live.clone().unwrap();
            let notas: Vec<_> = dossier.data.iter().map(|(.., n)| n.clone()).collect();
            let titulos = dossier.rows.iter().filter(|(_, v)| v.is_empty());
            let titulos: Vec<_> = titulos.map(|(t, _)| t.clone()).collect();
            let ultimo = dossier.rows.last().map(|(e, v)| format!("{e} {v}"));
            // Los valores de los renglones y sus notas.
            let valores = dossier.rows.iter().map(|(_, v)| v.clone());
            let de_renglones = dossier.notes.iter().map(|(_, n, _)| n.clone());
            let enteros: Vec<_> = valores
                .chain(de_renglones)
                .filter(|t| !t.is_empty())
                .collect();
            let mut app = app();
            let _ = abierta(&mut app);
            app.ajustes.elegida = agentes;
            app.ajustes.tamano = alta;
            let _ = app.update(Message::Plugin("agentes".into(), m));
            let ts = textos_de(vista_de(&app), alta);
            // Los textos de la columna; el kanji del fondo empieza antes. Un renglón mide 6 px más que su letra.
            let fin = ts
                .iter()
                .filter(|(_, r)| (364.0..DERECHA).contains(&r.x))
                .map(|(_, r)| r.y + r.height + 6.0)
                .fold(0.0, f32::max);
            println!("{fin:>5} px · {vivo} · {ultimo:?}");
            assert!(fin <= CHICA.height - 24.0, "termina en {fin}: {caso}");
            // Los títulos caben enteros, y las notas de las cifras no pasan de la hoja.
            for titulo in &titulos {
                donde(&ts, &titulo.to_uppercase());
            }
            for n in &notas {
                let nota = donde(&ts, n);
                assert!(nota.x + nota.width <= CHICA.width - 48.0, "{n}: {nota:?}");
            }
            // Los valores de los renglones y sus notas, enteros: sin cortar.
            for texto in &enteros {
                donde(&ts, texto);
            }
            // El aviso cabe en su renglón.
            let vivo = donde(&ts, &vivo.to_uppercase());
            assert!(vivo.x + vivo.width <= DERECHA, "{vivo:?}");
        }
    }

    /// La sección Agentes abierta en `tamano` con el primer caso de `PERMISOS` (es) cuyo dossier cumple `cual`.
    fn agentes_con(cual: impl Fn(&Dossier) -> bool, tamano: Size) -> App {
        agentes_cambiada(cual, tamano, |_| {})
    }

    /// Como `agentes_con`, con lo que le haga `cambia` al dossier.
    fn agentes_cambiada(
        cual: impl Fn(&Dossier) -> bool,
        tamano: Size,
        cambia: impl FnOnce(&mut Dossier),
    ) -> App {
        crate::palette::tests::space_mono();
        let agentes = SECCIONES.iter().position(|s| s.0 == "agentes").unwrap();
        let mut m = PERMISOS
            .lines()
            .step_by(2)
            .map(|caso| tsuba_plugin::decode(caso).unwrap())
            .find(|m| matches!(m, FromPlugin::SettingsSection { dossier, .. } if cual(dossier)))
            .expect("el caso");
        if let FromPlugin::SettingsSection { dossier, .. } = &mut m {
            cambia(dossier);
        }
        let mut app = app();
        let _ = abierta(&mut app);
        app.ajustes.elegida = agentes;
        app.ajustes.tamano = tamano;
        let _ = app.update(Message::Plugin("agentes".into(), m));
        app
    }

    fn quita_lo_de_antes(d: &Dossier) -> bool {
        d.buttons.iter().any(|b| b.button == "quitar-antes")
    }

    /// Después de «Quitar lo de antes»: sin botón y con la caja de a dónde fue.
    fn ya_quitado(d: &Dossier) -> bool {
        d.buttons.is_empty() && !d.code.is_empty()
    }

    /// Las letras de la caja de código, cambiadas por otras del mismo largo: la caja queda igual de alta.
    fn otras_letras(d: &mut Dossier) {
        for (l, _) in &mut d.code {
            let tachada = l.starts_with("- ");
            *l = "x".repeat(l.chars().count());
            if tachada {
                l.replace_range(..2, "- ");
            }
        }
    }

    #[test]
    fn the_remove_old_button_is_a_hand_and_rows_are_not() {
        let app = agentes_con(quita_lo_de_antes, TAMANO);
        // Dónde están las letras de la caja: lo único que cambia con otras.
        let caja = cambian(
            &app,
            &agentes_cambiada(quita_lo_de_antes, TAMANO, otras_letras),
            0,
        );
        assert!(caja.height > 100.0, "{caja:?}");
        let ts = textos_de(vista_de(&app), TAMANO);
        let boton = donde(&ts, "Quitar lo de antes");
        assert!(caja.y > boton.y + boton.height, "{caja:?} {boton:?}");
        let mut v = Viva::de(vista_de(&app), TAMANO);
        let sobre = |r: Rectangle| mouse::Cursor::Available(r.center());
        assert_eq!(mano(&v, sobre(boton)), mouse::Interaction::Pointer);
        // Lo inerte no: el aviso, la nota del botón, la caja de lo que se quita y los renglones.
        let primera = Rectangle {
            height: 8.0,
            ..caja
        };
        for (inerte, r) in [
            "許 · QUEDÓ LO DE ANTES EN CLAUDE CODE",
            "se respalda antes; fuera de Tsuba ya nada cambia",
            "Permisos",
            "en Tsuba",
        ]
        .map(|t| (t, donde(&ts, t)))
        .into_iter()
        .chain([("la caja", caja), ("su primer renglón", primera)])
        {
            assert_eq!(
                mano(&v, sobre(r)),
                mouse::Interaction::default(),
                "{inerte}: {r:?}"
            );
        }
        // Soltarlo encima manda su clic al plugin.
        let encima = sobre(boton);
        v.raton(
            mouse::Event::CursorMoved {
                position: boton.center(),
            },
            encima,
        );
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), encima);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), encima);
        assert!(
            matches!(&v.mensajes[..], [Message::AjustesClic(b)] if b == "quitar-antes"),
            "{:?}",
            v.mensajes
        );
        // Después, sin lo de antes, no hay botón: ni la caja de lo que se quitó ni sus renglones dan la mano.
        let sin = agentes_con(ya_quitado, TAMANO);
        let caja = cambian(&sin, &agentes_cambiada(ya_quitado, TAMANO, otras_letras), 0);
        let ts = textos_de(vista_de(&sin), TAMANO);
        let v = Viva::de(vista_de(&sin), TAMANO);
        for (inerte, r) in [
            ("la caja", caja),
            ("Fuera de Tsuba", donde(&ts, "Fuera de Tsuba")),
        ] {
            assert_eq!(
                mano(&v, sobre(r)),
                mouse::Interaction::default(),
                "{inerte}"
            );
        }
    }

    /// `TSUBA_AJUSTES_ANTES=<carpeta> cargo test -p tsuba paints_the_old_setup -- --ignored`: la sección Agentes en una
    /// pantalla chica, con lo de antes (`antes.png`), después de quitarlo (`quitado.png`), tras un clic que no pudo con
    /// todo (`a-medias.png`), con la copia que se queda (`se-queda.png`) y con una sesión que no cargó el plugin, sola
    /// (`sin-cargar.png`) y justo tras quitar lo de antes (`quitado-sin-cargar.png`), para verla a ojo.
    #[test]
    #[ignore = "escribe dos PNG para verlos a ojo"]
    fn paints_the_old_setup() {
        let dir = std::path::PathBuf::from(
            std::env::var("TSUBA_AJUSTES_ANTES").expect("falta TSUBA_AJUSTES_ANTES"),
        );
        let casos = [
            ("antes.png", quita_lo_de_antes as fn(&Dossier) -> bool),
            ("quitado.png", ya_quitado),
            ("a-medias.png", |d| {
                d.live.as_ref().is_some_and(|(l, _)| l.contains("No pude"))
                    && d.code.iter().any(|(l, _)| l.contains("lo que sí quité"))
            }),
            ("se-queda.png", |d| {
                quita_lo_de_antes(d)
                    && d.code
                        .iter()
                        .any(|(l, _)| l.contains("se queda: la llama un hook"))
            }),
            ("sin-cargar.png", |d| {
                d.rows.iter().any(|(e, _)| e.starts_with("Claude Code ")) && d.code.is_empty()
            }),
            ("quitado-sin-cargar.png", |d| {
                ya_quitado(d) && d.rows.iter().any(|(e, _)| e.starts_with("Claude Code "))
            }),
        ];
        for (nombre, cual) in casos {
            let app = agentes_con(cual, CHICA);
            let pixels = render(vista_de(&app), CHICA);
            ::image::save_buffer(
                dir.join(nombre),
                &pixels,
                CHICA.width as u32,
                CHICA.height as u32,
                ::image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        }
    }

    #[test]
    fn figures_can_go_abreast() {
        let notas = [
            "luego pregunta en la terminal",
            "reglas desde que abriste Tsuba",
        ];
        let con = |abreast| {
            con_renglones(&[("Permisos", "en la terminal")], |d| {
                d.data = vec![
                    ("Espera".into(), "10 min".into(), notas[0].into()),
                    ("«Siempre»".into(), "2".into(), notas[1].into()),
                ];
                d.abreast = abreast;
            })
        };
        let (una_sobre_otra, juntas) = (con(false), con(true));
        let antes = textos_de(vista_de(&una_sobre_otra), TAMANO);
        let ts = textos_de(vista_de(&juntas), TAMANO);
        let [espera, siempre] = notas.map(|n| donde(&ts, n));
        assert_eq!(espera.y, siempre.y);
        assert!(espera.x + espera.width < siempre.x);
        // Enteras, aunque pasen del ancho de la columna.
        for (n, r) in notas.iter().zip([espera, siempre]) {
            assert_eq!(r.width, donde(&antes, n).width);
        }
        assert!(siempre.x + siempre.width > DERECHA);
        // Los renglones suben lo que medía la segunda.
        assert!(donde(&ts, "Permisos").y + 60.0 < donde(&antes, "Permisos").y);
        // Sin las líneas al grabado: a la derecha de las cifras no hay nada suyo.
        let sin = con_renglones(&[("Permisos", "en la terminal")], |d| d.data.clear());
        let hasta = |app: &App| {
            let caja = cambian(&sin, app, 0);
            caja.x + caja.width
        };
        assert!(hasta(&una_sobre_otra) > 780.0);
        assert!(hasta(&juntas) <= siempre.x + siempre.width + 1.0);
    }

    #[test]
    fn a_dim_live_has_a_hollow_dot() {
        let con = |tono| con_renglones(&[], |d| d.live = Some(("許 · Agentes".into(), tono)));
        let apagado = con(Tone::Dim);
        let texto = donde(&textos_de(vista_de(&apagado), TAMANO), "許 · AGENTES");
        // El punto, de 6 px, al principio de la columna: su centro y su orilla izquierda.
        let y = texto.center_y().round();
        let centro = Rectangle::new(Point::new(366.0, y - 1.0), Size::new(2.0, 2.0));
        assert!(hay_color(&apagado, centro, ALZADO), "hueco");
        let orilla = px(&render(vista_de(&apagado), TAMANO), TAMANO.width, 364.0, y);
        assert!(!is(orilla, ALZADO), "su aro");
        assert!(!hay_color(&apagado, texto, INK));
        // En verde va lleno, y su texto en tinta; en otro tono, lleno y con el texto apagado.
        let vivo = con(Tone::Green);
        assert!(hay_color(&vivo, centro, GREEN) && hay_color(&vivo, texto, INK));
        let espera = con(Tone::Amber);
        assert!(hay_color(&espera, centro, AMBER) && !hay_color(&espera, texto, INK));
    }

    #[test]
    fn a_tab_opened_from_the_settings_shows_the_main_window() {
        let mut app = app();
        crate::tab_life::tests::ready(&mut app);
        // Sin casa, la pestaña se abre aquí mismo y no en un hilo.
        app.home = None;
        let principal = app.window_id.expect("la principal");
        let id = abierta(&mut app);
        let abre = |app: &mut App| {
            let antes = app.tabs.len();
            let m = FromPlugin::OpenTab {
                cwd: None,
                text: None,
            };
            let hechas = acciones(app.update(Message::Plugin("agentes".into(), m)));
            assert_eq!(app.tabs.len(), antes + 1);
            hechas
        };
        let _ = app.update(en(id, Message::Window(Ev::Focused)));
        let hechas = abre(&mut app);
        assert!(
            matches!(
                hechas.as_slice(),
                [Hace::Window(iced_runtime::window::Action::GainFocus(i))] if *i == principal
            ),
            "{hechas:?}"
        );
        // Con carpeta, además de ubicarla en su hilo.
        let m = FromPlugin::OpenTab {
            cwd: Some("/no/existe".into()),
            text: None,
        };
        assert_eq!(app.on_plugin("agentes".into(), m).units(), 2);
        // Con el campo del token abierto, no: el resto de lo que se escribe caería en la shell.
        let _ = app.update(Message::Plugin(
            "github".into(),
            seccion("github", "sin vincular"),
        ));
        let _ = app.update(Message::AjustesClic(TOKEN.into()));
        assert!(app.ajustes.token.is_some());
        let hechas = abre(&mut app);
        assert!(hechas.is_empty(), "{hechas:?}");
        let _ = app.update(en(id, Message::Escape));
        assert_eq!(abre(&mut app).len(), 1);
        // Con la principal al frente, aunque los ajustes sigan abiertos, nada de más.
        let _ = app.update(en(id, Message::Window(Ev::Unfocused)));
        let hechas = abre(&mut app);
        assert!(hechas.is_empty(), "{hechas:?}");
    }
}
