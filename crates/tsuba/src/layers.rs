//! La pila de capas: qué capa está abierta, cuál se va, cuánto se ve cada una, y el teclado y los clics mientras hay
//! capa. Una capa entra fundiéndose en `LENTO` con `ease` y sube `LAYER_RISE` px a su lugar con `sale`, como `.agent` del
//! boceto; sale igual, al revés. El vistazo se funde en `MEDIO` y sube `VISTAZO_SUBE` px (`.sube` del pie). Con
//! «reducir movimiento» solo se funde. Lo que dibuja cada capa es de su módulo; aquí solo la hoja donde va (`sheet`).

use std::time::Instant;

use iced::animation::Easing;
use iced::widget::{Id, container, opaque, pin, scrollable, stack};
use iced::{Animation, Background, Border, Color, Element, Point, Shadow, Task, event};
use tsuba_plugin::LayerId;
use tsuba_sesion::OtraVersion;
use tsuba_term::{MouseAction, MouseInput};

use crate::app::{App, Message};
use crate::frame::contains;
use crate::grid::PaneId;
use crate::layout::Rect;
use crate::look::{self, LAYER_RISE, LENTO, MEDIO, ease, fade, sale};
use crate::nombre_y_cara::hoja;
use crate::panel_proyecto::panel;
use crate::proyecto::ProyectoId;
use crate::salir::{hoja_otra, hoja_salir, velo};
use crate::vistazo::{self, Mira, VISTAZO_SUBE};

/// El id de una vista previa: cada una abierta lleva uno nuevo.
pub type PreviewId = u64;

/// Una capa sobre la terminal.
#[derive(Clone, Debug, PartialEq)]
pub enum Layer {
    Palette,
    Preview(PreviewId),
    /// Una capa que describe un plugin: el nombre del plugin y el id que le dio. Su hoja está en `App::sheets`.
    Plugin(String, LayerId),
    /// La hoja de salir (`salir.rs`): lo que sigue corriendo está en `App::salir`.
    Salir,
    /// La hoja de un `tsuba-sesion` de otra versión con terminales (`salir::hoja_otra`), al abrir.
    Otra(OtraVersion),
    /// El cajón de proyectos (`cajon.rs`): lo que busca y lo que leyó está en `App::cajon`.
    Cajon,
    /// La hoja «Nombre y cara» de un proyecto (`nombre_y_cara.rs`): lo que se edita está en `App::edicion`.
    NombreYCara,
    /// El panel fijo de un proyecto (`panel_proyecto.rs`): lo que se leyó está en `App::paneles`. Solo Esc y su botón lo
    /// cierran; las teclas van al panel con foco, como con la vista previa.
    Proyecto(ProyectoId),
    /// Lo que se abre encima de una pieza del pie (`vistazo.rs`). Las letras siguen a la terminal y le quitan el foco a
    /// su renglón; Esc y Tab, a él, y Enter, al renglón enfocado.
    Vistazo(Mira),
    /// Una hoja sola en un rect de la ventana, para probar la pila sin el contenido de una capa.
    #[cfg(test)]
    Sheet(Rect),
}

impl Layer {
    /// Si la capa se queda con las teclas: con la paleta, el cajón, la hoja «Nombre y cara» o una de las hojas de las
    /// sesiones abiertas ninguna llega al PTY; con la vista previa, todas menos Esc; con el vistazo, todas menos Esc y
    /// Tab.
    pub fn keeps_keys(&self) -> bool {
        matches!(
            self,
            Layer::Palette | Layer::Cajon | Layer::NombreYCara | Layer::Salir | Layer::Otra(_)
        )
    }

    /// El id del contenedor de la capa, para Tab (`tocable::recorre`): las que se quedan con las teclas, menos la paleta,
    /// que ya recorre su lista con ↑ y ↓ (D5), y el vistazo, que deja las letras a la terminal pero recorre sus
    /// renglones con Tab (P7); con las demás, Tab va a la shell. Cada una con el suyo, para que la que
    /// se va y la que llega no compartan `scope`, salvo dos vistazos al cambiar de uno a otro: el que se va es inerte y
    /// no es enfocable, y su renglón enfocado suelta el foco al cerrarse (`Tocable::suelta_el_foco`).
    pub fn foco_id(&self) -> Option<Id> {
        let id = match self {
            Layer::Cajon => "capa-cajon",
            Layer::NombreYCara => "capa-nyc",
            Layer::Salir => "capa-salir",
            Layer::Otra(_) => "capa-otra",
            Layer::Vistazo(_) => "capa-vistazo",
            Layer::Palette | Layer::Preview(_) | Layer::Plugin(..) | Layer::Proyecto(_) => {
                return None;
            }
            #[cfg(test)]
            Layer::Sheet(_) => return None,
        };
        Some(Id::new(id))
    }
}

/// La capa de arriba, la que recibe teclas, y las que se van mientras se funden.
#[derive(Default)]
pub struct Layers {
    top: Option<(Layer, Entrada)>,
    leaving: Vec<(Layer, Entrada)>,
}

impl Layers {
    /// Abre `layer` arriba, fundiéndose desde cero. La que estaba arriba se va fundiéndose desde donde iba; si la que
    /// se abre se estaba yendo, vuelve desde donde iba, sin saltar. Abrir la que ya está arriba no hace nada.
    pub fn open(&mut self, layer: Layer, now: Instant) {
        if self.top.as_ref().is_some_and(|(l, _)| *l == layer) {
            return;
        }
        self.close(now);
        let fade = match self.leaving.iter().position(|(l, _)| *l == layer) {
            Some(i) => self.leaving.remove(i).1.go(1.0, now),
            None => fade_in(&layer, now),
        };
        self.top = Some((layer, fade));
    }

    /// La de arriba deja de recibir teclas y se va fundiéndose desde donde iba.
    pub fn close(&mut self, now: Instant) {
        if let Some((layer, fade)) = self.top.take() {
            self.leaving.push((layer, fade.go(0.0, now)));
        }
    }

    /// La capa abierta, la que recibe teclas; no la que se va.
    pub fn top(&self) -> Option<&Layer> {
        self.top.as_ref().map(|(l, _)| l)
    }

    /// Cuánto se ve `layer` en `now`, de 0 a 1; 0 si no está.
    pub fn alpha(&self, layer: &Layer, now: Instant) -> f32 {
        self.top
            .iter()
            .chain(&self.leaving)
            .find(|(l, _)| l == layer)
            .map_or(0.0, |(_, e)| e.alfa(now))
    }

    /// Cuánto le falta subir a `layer` en `now`: `LAYER_RISE` sin verse (`VISTAZO_SUBE` el vistazo), cero ya abierta.
    /// Con `reducir` («reducir movimiento», R-34) no sube: solo se funde, como las hojas (`hojas::en`).
    pub fn rise(&self, layer: &Layer, now: Instant, reducir: bool) -> f32 {
        if reducir {
            return 0.0;
        }
        let arriba = self
            .top
            .iter()
            .chain(&self.leaving)
            .find(|(l, _)| l == layer)
            .map_or(0.0, |(_, e)| e.arriba(now));
        let sube = match layer {
            Layer::Vistazo(_) => VISTAZO_SUBE,
            _ => LAYER_RISE,
        };
        sube * (1.0 - arriba)
    }

    /// Las capas que se ven en `now`, de abajo arriba: las que se van y, encima, la abierta.
    pub fn visible(&self, now: Instant) -> Vec<Layer> {
        self.leaving
            .iter()
            .filter(|(_, fade)| fade.is_animating(now))
            .chain(&self.top)
            .map(|(l, _)| l.clone())
            .collect()
    }

    /// Si alguna capa se funde en `now`: mientras tanto se piden cuadros.
    pub fn moving(&self, now: Instant) -> bool {
        self.top
            .iter()
            .chain(&self.leaving)
            .any(|(_, fade)| fade.is_animating(now))
    }

    /// Suelta las que terminaron de irse.
    pub fn tick(&mut self, now: Instant) {
        self.leaving.retain(|(_, fade)| fade.is_animating(now));
    }
}

/// Cómo entra o se va una capa, como `.agent` del boceto: cuánto se ve (de 0 a 1 en `LENTO` con `ease`, la curva de
/// los fundidos) y cuánto subió (de 0 a 1 en `LENTO` con `sale`, la de lo que se mueve). Las dos van y vuelven juntas;
/// a medio camino, cada una sigue desde donde iba.
struct Entrada {
    alfa: Animation<f32>,
    sube: Animation<f32>,
}

impl Entrada {
    fn go(self, v: f32, now: Instant) -> Entrada {
        Entrada {
            alfa: self.alfa.go(v, now),
            sube: self.sube.go(v, now),
        }
    }

    fn alfa(&self, now: Instant) -> f32 {
        self.alfa.interpolate_with(|v| v, now)
    }

    fn arriba(&self, now: Instant) -> f32 {
        self.sube.interpolate_with(|v| v, now)
    }

    fn is_animating(&self, now: Instant) -> bool {
        self.alfa.is_animating(now) || self.sube.is_animating(now)
    }
}

/// Una capa que entra: sin verse y abajo, hacia entera y en su lugar. El vistazo se funde en `MEDIO` y sube en `LENTO`
/// (`.sube` del boceto `pie-tocable.html`); las demás, las dos cosas en `LENTO`.
fn fade_in(layer: &Layer, now: Instant) -> Entrada {
    let desde_cero = |tiempo, curva: fn(f32) -> f32| {
        Animation::new(0.0)
            .duration(tiempo)
            .easing(Easing::Custom(curva))
    };
    let funde = match layer {
        Layer::Vistazo(_) => MEDIO,
        _ => LENTO,
    };
    Entrada {
        alfa: desde_cero(funde, ease),
        sube: desde_cero(LENTO, sale),
    }
    .go(1.0, now)
}

impl App {
    /// Lo que hace Esc, venga como `Message::Key` o de un `text_input` que se lo quedó (`Message::Escape`), en este
    /// orden: termina el renombrado; si no hay, cierra el campo «Rama» del panel del proyecto fijo (R12, como en el
    /// cajón) o el menú de una capa partida; si tampoco, cierra la capa de arriba; si tampoco, quita el aviso al
    /// volver; si tampoco, `None`, y Esc va al PTY (solo el que no capturó nadie).
    pub(crate) fn escape(&self) -> Option<Message> {
        if self.renaming.is_some() {
            Some(Message::RenameCancel)
        } else if matches!(self.layers.top(), Some(Layer::Proyecto(_))) && self.panel_rama.is_some()
        {
            Some(Message::PanelRamaCerrar)
        } else if let Some(cerrar) = self.partida_menu_abierto() {
            Some(cerrar)
        } else if self.cajon_escribiendo() {
            Some(Message::CajonVista)
        } else if self.layers.top().is_some() {
            Some(Message::CloseLayer)
        } else if self.aviso_abierto() {
            Some(Message::AvisoVisto)
        } else {
            None
        }
    }

    /// Si la capa de arriba se queda con las teclas: las que lo dicen (`Layer::keeps_keys`) y una capa partida, que
    /// tapa la terminal entera.
    pub(crate) fn capa_con_teclas(&self) -> bool {
        self.layers.top().is_some_and(Layer::keeps_keys) || self.partida_arriba().is_some()
    }

    /// Algo llegó a la terminal (una tecla, lo pegado, el ⌃V de una imagen): es de la shell. Con un vistazo arriba, su
    /// renglón enfocado con Tab suelta el foco, y el espacio o el Enter que siguen no lo aprietan (I1, N1, N1b). Como
    /// las flechas en Ajustes (F11). Las capas que se quedan con las teclas no mandan nada a la terminal.
    pub(crate) fn suelta_el_foco_de_la_capa(&self) -> Task<Message> {
        match self.layers.top().and_then(Layer::foco_id) {
            Some(capa) => crate::tocable::quita_foco(capa, None),
            None => Task::none(),
        }
    }

    /// Con una capa abierta, un clic en un panel la cierra y no le llega (Ruling R1). Tampoco le llegan el arrastre ni
    /// la suelta de ese botón: el programa vería un arrastre o una suelta sin su pulsación. Los de otro botón sí
    /// llegan, y no lo sueltan. Con el panel del proyecto fijo, el clic llega y el panel se queda. Si se queda con el
    /// evento, `true`.
    pub(crate) fn eats(&mut self, pane: PaneId, input: &MouseInput) -> bool {
        let held = input.button.map(|b| (pane, b));
        let eaten = held.is_some() && self.eaten == held;
        // El panel del proyecto fijo no se cierra con un clic fuera: el clic llega al panel de la terminal.
        let closes = self
            .layers
            .top()
            .is_some_and(|l| !matches!(l, Layer::Proyecto(_)));
        match input.action {
            MouseAction::Press if closes => {
                self.layers.close(self.now);
                self.eaten = held;
                true
            }
            // Otra pulsación del mismo botón: el que se comió ya se soltó, aunque su suelta no haya llegado.
            MouseAction::Press => {
                if eaten {
                    self.eaten = None;
                }
                false
            }
            MouseAction::Release if eaten => {
                self.eaten = None;
                true
            }
            MouseAction::Motion => eaten,
            _ => false,
        }
    }

    /// Un clic que no cae en un panel (el encabezado, el riel, el pie, un divisor) cierra la capa abierta si cae fuera
    /// de ella, y además hace lo de siempre: la ficha se elige y el hueco del encabezado arrastra (Ruling R1). El de
    /// un panel ya lo decidió `eats`, que llega antes por `Message::Mouse`. El que se quedó un botón del pie (`status`
    /// capturado), el del evento, no la cierra: va al plugin que mandó ese evento, que decide qué hacer con su capa;
    /// si se cerrara aquí, el plugin oiría `layer_closed` y luego el clic, y no podría usar el evento para cerrarla.
    pub(crate) fn press_outside(&mut self, status: event::Status) {
        let p = self.pointer;
        let Some(top) = self.layers.top() else {
            return;
        };
        // Al panel del proyecto fijo solo lo cierran Esc y su botón.
        if matches!(top, Layer::Proyecto(_)) {
            return;
        }
        // La tarjeta de un plan va sobre los paneles y se queda con su clic: `eats` no lo vio.
        let on_pane = self.visible().iter().any(|(_, r)| contains(r, p)) && !self.sobre_el_plan();
        let inside = self.layer_controls(top).iter().any(|r| contains(r, p));
        let footer_button = status == event::Status::Captured && contains(&self.chrome.footer, p);
        if !on_pane && !inside && !footer_button {
            self.layers.close(self.now);
        }
    }

    /// Los rects de una capa en px lógicos de la ventana, como `header::controls`: un clic fuera de ellos la cierra.
    pub fn layer_controls(&self, layer: &Layer) -> Vec<Rect> {
        match layer {
            Layer::Palette => vec![self.palette_rect()],
            Layer::Preview(id) => self.preview_rect(*id).into_iter().collect(),
            Layer::Plugin(name, id) => self.plugin_sheet_rect(name, id).into_iter().collect(),
            Layer::Salir => vec![self.salir_rect()],
            Layer::Otra(otra) => vec![self.otra_rect(otra)],
            // El conteo «+N» del riel, que lo abre, cuenta como del cajón: un clic ahí no lo cierra.
            Layer::Cajon => std::iter::once(self.cajon_rect())
                .chain(self.cuenta_rect())
                .collect(),
            Layer::NombreYCara => vec![self.nyc_rect()],
            Layer::Proyecto(id) => vec![self.panel_rect(id)],
            Layer::Vistazo(m) => self.vistazo_rect(m).into_iter().collect(),
            #[cfg(test)]
            Layer::Sheet(at) => vec![*at],
        }
    }

    /// Una capa en el instante del último cuadro, con su fundido. La que tiene `foco_id` va en un contenedor con ese
    /// id: Tab recorre solo lo de adentro.
    pub fn layer_view(&self, layer: &Layer) -> Element<'_, Message> {
        let vista = self.layer_content(layer);
        match layer.foco_id() {
            Some(id) => container(vista).id(id).into(),
            None => vista,
        }
    }

    /// Lo que dibuja `layer`, sin el contenedor de `layer_view`.
    fn layer_content(&self, layer: &Layer) -> Element<'_, Message> {
        match layer {
            Layer::Palette => self.palette_view(),
            Layer::Preview(id) => self.preview_view(*id),
            Layer::Plugin(name, id) => self.plugin_sheet_view(name, id),
            Layer::Cajon => self.cajon_view(),
            // Con el velo del boceto debajo: las hojas de las sesiones y la de «Nombre y cara».
            Layer::Salir => {
                let at = self.salir_rect();
                let alpha = self.layers.alpha(layer, self.now);
                let open = self.layers.top() == Some(layer);
                self.veiled(
                    hoja_salir(&self.salir, at, alpha, open, self.reducir),
                    layer,
                    at,
                )
            }
            Layer::Otra(otra) => {
                let at = self.otra_rect(otra);
                let alpha = self.layers.alpha(layer, self.now);
                let open = self.layers.top() == Some(layer);
                self.veiled(hoja_otra(otra, at, alpha, open, self.reducir), layer, at)
            }
            Layer::NombreYCara => match &self.edicion {
                Some(e) => {
                    let at = self.nyc_rect();
                    let alpha = self.layers.alpha(layer, self.now);
                    let open = self.layers.top() == Some(layer);
                    self.veiled(
                        hoja(e, &self.lados, self.lang, at, alpha, open, self.reducir),
                        layer,
                        at,
                    )
                }
                None => iced::widget::space().into(),
            },
            Layer::Proyecto(id) => panel(self, id, self.layers.alpha(layer, self.now)),
            // Sin su pieza en el pie (`vistazo_rect`) o sin lo que muestra, no se pinta.
            Layer::Vistazo(m) => match (self.contenido(m), self.vistazo_rect(m)) {
                (Some(c), Some(at)) => vistazo::vista(
                    c,
                    at,
                    self.layers.alpha(layer, self.now),
                    self.layers.rise(layer, self.now, self.reducir),
                    self.layers.top() == Some(layer),
                    self.reducir,
                ),
                _ => iced::widget::space().into(),
            },
            #[cfg(test)]
            Layer::Sheet(at) => sheet(
                iced::widget::space(),
                *at,
                self.layers.alpha(layer, self.now),
                self.layers.rise(layer, self.now, self.reducir),
                self.layers.top() == Some(layer),
            ),
        }
    }
}

impl App {
    /// La hoja de `layer` en `at` con `content` adentro y el velo debajo.
    fn veiled<'a>(
        &self,
        content: Element<'a, Message>,
        layer: &Layer,
        at: Rect,
    ) -> Element<'a, Message> {
        let alpha = self.layers.alpha(layer, self.now);
        stack![
            velo(alpha),
            sheet(
                content,
                at,
                alpha,
                self.layers.rise(layer, self.now, self.reducir),
                self.layers.top() == Some(layer),
            ),
        ]
        .into()
    }
}

/// La hoja de una capa con `content` adentro, en `at` (px lógicos de la ventana): `look::capa` con borde
/// `look::linea_fuerte` de 1 px, los dos escalados con `alpha` (sin opacidad de grupo), y `rise` px más abajo de su
/// lugar (más arriba si es negativo). La capa abierta
/// (`open`) se queda con los clics que caen en ella, que así no llegan al panel de debajo; la que se va los deja
/// pasar.
pub fn sheet<'a>(
    content: impl Into<Element<'a, Message>>,
    at: Rect,
    alpha: f32,
    rise: f32,
    open: bool,
) -> Element<'a, Message> {
    let fill = fade(look::capa(), alpha);
    let edge = fade(look::linea_fuerte(), alpha);
    let body = container(content)
        .width(at.w)
        .height(at.h)
        .style(move |_| container::Style {
            background: Some(fill.into()),
            border: Border {
                color: edge,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..container::Style::default()
        });
    let body: Element<'a, Message> = if open { opaque(body) } else { body.into() };
    pin(body).position(Point::new(at.x, at.y + rise)).into()
}

/// La barra de desplazamiento de una capa: solo su raya, de `look::linea_fuerte`, fundida con `alpha`.
pub fn barra(alpha: f32) -> scrollable::Style {
    let raya = fade(look::linea_fuerte(), alpha);
    let riel = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(raya),
            border: Border::default(),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: riel,
        horizontal_rail: riel,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: Background::Color(Color::TRANSPARENT),
            border: Border::default(),
            shadow: Shadow::default(),
            icon: raya,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use iced::keyboard::key::{Code, Named, Physical};
    use iced::keyboard::{self, Key, Modifiers};
    use iced::{Size, event, mouse};
    use tsuba_term::{Cmd, Mods, MouseButton};

    use super::*;
    use crate::bindings::{Action, Os};
    use crate::header::tests::render;
    use crate::header::{Growth, PILL_H, PILL_Y};
    use crate::notice::{CONFIRM_WINDOW, Notice, Pending};
    use crate::tab_life::tests::with_tabs;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_layer_fades_in_over_swap() {
        let t0 = Instant::now();
        let mut layers = Layers::default();
        assert_eq!(layers.top(), None);
        layers.open(Layer::Palette, t0);
        assert_eq!(layers.top(), Some(&Layer::Palette));
        assert_eq!(layers.alpha(&Layer::Palette, t0), 0.0);
        assert_eq!(layers.rise(&Layer::Palette, t0, false), LAYER_RISE);
        assert!(layers.moving(t0));
        // A la mitad del tiempo, lo que diga cada curva: el fundido con `ease` (≈ 0.802) y la subida con `sale`.
        let half = layers.alpha(&Layer::Palette, t0 + LENTO / 2);
        assert!((half - ease(0.5)).abs() < 0.01, "{half}");
        let rise = layers.rise(&Layer::Palette, t0 + LENTO / 2, false);
        assert!(
            (rise - LAYER_RISE * (1.0 - sale(0.5))).abs() < 0.05,
            "{rise}"
        );
        assert_eq!(layers.alpha(&Layer::Palette, t0 + LENTO), 1.0);
        assert_eq!(layers.rise(&Layer::Palette, t0 + LENTO, false), 0.0);
        assert!(!layers.moving(t0 + LENTO));
        assert_eq!(layers.visible(t0 + LENTO), [Layer::Palette]);
        // Una capa que no está no se ve.
        assert_eq!(layers.alpha(&Layer::Preview(1), t0 + LENTO), 0.0);
    }

    #[test]
    fn reduced_motion_only_fades() {
        let t0 = Instant::now();
        let mut layers = Layers::default();
        layers.open(Layer::Palette, t0);
        // Se funde igual, pero no sube: ni al entrar ni al irse.
        for t in [t0, t0 + LENTO / 2] {
            assert_eq!(layers.rise(&Layer::Palette, t, true), 0.0);
        }
        let half = layers.alpha(&Layer::Palette, t0 + LENTO / 2);
        assert!((half - ease(0.5)).abs() < 0.01, "{half}");
        let t1 = t0 + LENTO;
        layers.close(t1);
        assert_eq!(layers.rise(&Layer::Palette, t1 + LENTO / 2, true), 0.0);
        assert!(layers.alpha(&Layer::Palette, t1 + LENTO / 2) > 0.0);
    }

    #[test]
    fn closing_fades_out_then_drops() {
        let t0 = Instant::now();
        let mut layers = Layers::default();
        layers.open(Layer::Palette, t0);
        let t1 = t0 + ms(400);
        layers.tick(t1);
        layers.close(t1);
        // Ya no recibe teclas, pero se sigue viendo mientras se va.
        assert_eq!(layers.top(), None);
        assert_eq!(layers.alpha(&Layer::Palette, t1), 1.0);
        assert_eq!(layers.visible(t1), [Layer::Palette]);
        assert!(layers.moving(t1));
        let half = layers.alpha(&Layer::Palette, t1 + LENTO / 2);
        assert!((half - (1.0 - ease(0.5))).abs() < 0.01, "{half}");
        let rise = layers.rise(&Layer::Palette, t1 + LENTO / 2, false);
        assert!((rise - LAYER_RISE * sale(0.5)).abs() < 0.05, "{rise}");
        assert_eq!(layers.alpha(&Layer::Palette, t1 + LENTO), 0.0);
        assert_eq!(layers.rise(&Layer::Palette, t1 + LENTO, false), LAYER_RISE);
        assert!(!layers.moving(t1 + LENTO));
        layers.tick(t1 + LENTO);
        assert!(layers.visible(t1 + LENTO).is_empty());
        // Cerrar sin capa no hace nada.
        layers.close(t1 + LENTO);
        assert_eq!(layers.top(), None);
    }

    #[test]
    fn opening_another_replaces_the_top() {
        let t0 = Instant::now();
        let mut layers = Layers::default();
        layers.open(Layer::Palette, t0);
        let t1 = t0 + LENTO;
        layers.open(Layer::Preview(1), t1);
        assert_eq!(layers.top(), Some(&Layer::Preview(1)));
        // La paleta se va debajo de la nueva, desde donde estaba.
        assert_eq!(layers.visible(t1), [Layer::Palette, Layer::Preview(1)]);
        assert_eq!(layers.alpha(&Layer::Palette, t1), 1.0);
        assert_eq!(layers.alpha(&Layer::Preview(1), t1), 0.0);
        layers.tick(t1 + ms(100));
        assert_eq!(
            layers.visible(t1 + ms(100)),
            [Layer::Palette, Layer::Preview(1)]
        );
        layers.tick(t1 + LENTO);
        assert_eq!(layers.visible(t1 + LENTO), [Layer::Preview(1)]);
        assert_eq!(layers.alpha(&Layer::Preview(1), t1 + LENTO), 1.0);
    }

    /// Una tecla pulsada, sin modificadores.
    fn press(key: Key, code: Code, text: Option<&str>) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: text.map(Into::into),
            repeat: false,
        }
    }

    fn esc() -> keyboard::Event {
        press(Key::Named(Named::Escape), Code::Escape, None)
    }

    fn letter() -> keyboard::Event {
        press(Key::Character("a".into()), Code::KeyA, Some("a"))
    }

    /// Cuántos `Cmd` que cumplen `what` se le mandaron a `pane`.
    fn sent(app: &App, pane: PaneId, what: fn(&Cmd) -> bool) -> usize {
        app.sent
            .borrow()
            .iter()
            .filter(|(id, cmd)| *id == pane && what(cmd))
            .count()
    }

    fn keys(app: &App, pane: PaneId) -> usize {
        sent(app, pane, |c| matches!(c, Cmd::Key(_)))
    }

    fn clicks(app: &App, pane: PaneId) -> usize {
        sent(app, pane, |c| matches!(c, Cmd::Mouse(_)))
    }

    #[test]
    fn only_the_main_window_types_into_the_pane() {
        use crate::input::por_ventana;
        use iced::{event, window};

        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let tecla = |id| por_ventana(iced::Event::Keyboard(letter()), event::Status::Ignored, id);
        // Una tecla de otra ventana (la de ajustes, o una que ya se cerró) no llega a la terminal.
        let _ = app.update(tecla(window::Id::unique()).expect("una tecla"));
        assert_eq!(keys(&app, pane), 0);
        let principal = app.window_id.expect("la principal");
        let _ = app.update(tecla(principal).expect("una tecla"));
        assert_eq!(keys(&app, pane), 1);
        // Una que capturó un widget no llega como tecla.
        let capturada = por_ventana(
            iced::Event::Keyboard(letter()),
            event::Status::Captured,
            principal,
        );
        assert!(capturada.is_none(), "{capturada:?}");
    }

    #[test]
    fn keys_while_a_layer_is_open() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");

        app.layers.open(Layer::Palette, app.now);
        assert!(matches!(app.escape(), Some(Message::CloseLayer)));
        let _ = app.update(Message::Key(letter()));
        assert_eq!(
            keys(&app, pane),
            0,
            "con la paleta, lo escrito no va al PTY"
        );
        let _ = app.update(Message::Key(esc()));
        assert_eq!(app.layers.top(), None, "Esc cierra la paleta");
        assert_eq!(keys(&app, pane), 0, "y no llega al PTY");

        app.layers.open(Layer::Preview(1), app.now);
        assert!(matches!(app.escape(), Some(Message::CloseLayer)));
        let _ = app.update(Message::Key(letter()));
        assert_eq!(
            keys(&app, pane),
            1,
            "con la vista previa, las letras sí van"
        );
        let _ = app.update(Message::Key(esc()));
        assert_eq!(app.layers.top(), None, "Esc cierra la vista previa");
        assert_eq!(keys(&app, pane), 1, "y no llega al PTY");

        // Sin capa abierta (la vista previa todavía se está yendo), Esc va al PTY como siempre.
        assert!(app.escape().is_none());
        let _ = app.update(Message::Key(esc()));
        assert_eq!(keys(&app, pane), 2);
    }

    #[test]
    fn layers_that_walk_with_tab_have_a_focus_id() {
        let otra = Layer::Otra(OtraVersion {
            version: 1,
            pid: 2,
            terminales: 3,
        });
        // Las que se quedan con las teclas, y el vistazo, que deja las letras a la shell pero recorre sus renglones.
        let vistazo = Layer::Vistazo(crate::vistazo::Mira::Carpeta);
        let con: Vec<_> = [
            Layer::Cajon,
            Layer::NombreYCara,
            Layer::Salir,
            otra,
            vistazo,
        ]
        .iter()
        .map(|l| l.foco_id().expect("recorre con Tab"))
        .collect();
        // Cada una con el suyo: la que se va y la que llega no comparten `scope`.
        for (i, a) in con.iter().enumerate() {
            assert!(con[i + 1..].iter().all(|b| a != b), "{con:?}");
        }
        // La paleta recorre su lista con ↑ y ↓; las demás dejan pasar las teclas a la shell (D5).
        for sin in [
            Layer::Palette,
            Layer::Preview(1),
            Layer::Plugin("github".into(), "prs".into()),
            Layer::Proyecto(ProyectoId::Sueltas),
        ] {
            assert_eq!(sin.foco_id(), None, "{sin:?}");
        }
    }

    #[test]
    fn tab_without_a_layer_still_reaches_the_shell() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let tab = || press(Key::Named(Named::Tab), Code::Tab, Some("\t"));
        let _ = app.update(Message::Key(tab()));
        assert_eq!(keys(&app, pane), 1, "sin capa, Tab va a la shell");
        app.layers.open(Layer::Cajon, app.now);
        let _ = app.update(Message::Key(tab()));
        assert_eq!(keys(&app, pane), 1, "con el cajón, no");
    }

    /// La pulsación del atajo de `c` («v», «a»…): Cmd+c en la Mac y Ctrl+Shift+c en Linux.
    fn shortcut(os: Os, c: &str) -> keyboard::Event {
        let modifiers = match os {
            Os::Mac => Modifiers::LOGO,
            Os::Linux => Modifiers::CTRL | Modifiers::SHIFT,
        };
        keyboard::Event::KeyPressed {
            key: Key::Character(c.into()),
            modified_key: Key::Character(c.into()),
            physical_key: Physical::Code(Code::KeyV),
            location: keyboard::Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn shortcuts_on_the_pane_wait_for_the_palette() {
        for os in [Os::Mac, Os::Linux] {
            shortcuts_wait_for_the_palette(os);
        }
    }

    /// Con los atajos de `os`, aunque las pruebas corran en otro.
    fn shortcuts_wait_for_the_palette(os: Os) {
        let mut app = with_tabs(&["a", "b"], 0);
        app.en_os(os);
        let pane = app.focused.expect("panel con foco");
        // Lo que ya recibió el panel, como el foco al elegir su pestaña.
        let before = sent(&app, pane, |_| true);
        let to_pane = |app: &App| sent(app, pane, |_| true) - before;
        // Un pegado que espera confirmación: ⌘V lo mandaría al PTY sin pasar por el portapapeles.
        let confirm_paste = |app: &mut App| {
            app.notice = Some(Notice {
                text: "pegar".into(),
                pending: Pending::Paste {
                    pane,
                    text: "rm -rf x\n".into(),
                },
                until: app.now + CONFIRM_WINDOW,
                action: Some(Action::Paste),
            });
        };

        app.layers.open(Layer::Palette, app.now);
        confirm_paste(&mut app);
        let _ = app.update(Message::Key(shortcut(app.os, "v")));
        let _ = app.update(Message::Key(shortcut(app.os, "a")));
        assert_eq!(
            to_pane(&app),
            0,
            "{os:?}: con la paleta, ⌘V y ⌘A no tocan el panel"
        );
        assert!(app.notice.is_some(), "{os:?}: el pegado sigue esperando");
        // Lo que no toca el panel sí corre: Alt+2, que es de las dos columnas, lleva a la segunda pestaña.
        let alt_2 = keyboard::Event::KeyPressed {
            key: Key::Character("2".into()),
            modified_key: Key::Character("™".into()),
            physical_key: Physical::Code(Code::Digit2),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::ALT,
            text: None,
            repeat: false,
        };
        let _ = app.update(Message::Key(alt_2));
        assert_eq!(app.active, 1, "{os:?}");
        let _ = app.update(Message::SelectTab(0));

        // Con la vista previa, los atajos como siempre.
        app.layers.open(Layer::Preview(1), app.now);
        let _ = app.update(Message::Key(shortcut(app.os, "v")));
        let _ = app.update(Message::Key(shortcut(app.os, "a")));
        let got = app.sent.borrow();
        // Sin el foco, que va y viene con Alt+2 y la vuelta a la primera pestaña.
        let cmds: Vec<_> = got
            .iter()
            .filter(|(id, c)| *id == pane && !matches!(c, Cmd::Focus(_)))
            .collect();
        assert!(
            matches!(
                cmds[..],
                [(_, Cmd::Paste { force: true, .. }), (_, Cmd::SelectAll)]
            ),
            "{os:?}: {cmds:?}"
        );
    }

    #[test]
    fn escape_on_the_palette_lets_go_of_the_leader() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let leader = keyboard::Event::KeyPressed {
            key: Key::Character("a".into()),
            modified_key: Key::Character("å".into()),
            physical_key: Physical::Code(Code::KeyA),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::ALT,
            text: None,
            repeat: false,
        };
        app.layers.open(Layer::Palette, app.now);
        let _ = app.update(Message::Key(leader.clone()));
        let _ = app.update(Message::Key(esc()));
        assert_eq!(app.layers.top(), None);
        // La «z» siguiente es una letra para el PTY, no la segunda tecla del líder (zoom).
        let _ = app.update(Message::Key(press(
            Key::Character("z".into()),
            Code::KeyZ,
            Some("z"),
        )));
        assert_eq!(keys(&app, pane), 1);
        // Igual con el Esc que se queda un `text_input` (`Message::Escape`).
        app.layers.open(Layer::Palette, app.now);
        let _ = app.update(Message::Key(leader));
        let _ = app.update(Message::Escape);
        assert_eq!(app.layers.top(), None);
        let _ = app.update(Message::Key(letter()));
        assert_eq!(keys(&app, pane), 2);
    }

    #[test]
    fn a_paste_on_its_way_is_dropped_under_the_palette() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let pastes = |app: &App| sent(app, pane, |c| matches!(c, Cmd::Paste { .. }));
        // El portapapeles se leyó antes de abrir la paleta y llega con ella arriba: no se pega.
        app.layers.open(Layer::Palette, app.now);
        let _ = app.update(Message::Pasted(Some("ls\n".into())));
        assert_eq!(pastes(&app), 0);
        // Con la vista previa, como siempre.
        app.layers.open(Layer::Preview(1), app.now);
        let _ = app.update(Message::Pasted(Some("ls".into())));
        assert_eq!(pastes(&app), 1);
    }

    #[test]
    fn pasting_an_image_is_for_the_agent() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let manda = |app: &App| {
            let sent = app.sent.borrow();
            let de = sent.iter().filter(|(id, _)| *id == pane);
            de.map(|(_, cmd)| cmd.clone()).collect::<Vec<_>>()
        };
        // Sin texto en el portapapeles y con la shell: nada.
        let antes = manda(&app).len();
        let _ = app.update(Message::Pasted(None));
        assert_eq!(manda(&app).len(), antes);
        // Con Claude, también por su versión, un Ctrl+V: él lee la imagen.
        for programa in ["claude", "2.1.346", "codex"] {
            app.told.insert(pane, (None, Some(programa.into())));
            let _ = app.update(Message::Pasted(None));
            let ultimo = manda(&app).pop();
            assert!(
                matches!(ultimo, Some(Cmd::Key(k)) if k == crate::input::ctrl_v()),
                "{programa}"
            );
        }
        // Con la paleta arriba, no.
        let antes = manda(&app).len();
        app.layers.open(Layer::Palette, app.now);
        let _ = app.update(Message::Pasted(None));
        assert_eq!(manda(&app).len(), antes);
    }

    #[test]
    fn the_palette_keeps_the_wheel() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let wheels = |app: &App| sent(app, pane, |c| matches!(c, Cmd::Wheel(_)));
        let wheel = Message::Wheel {
            pane,
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
            cell: (3, 2),
            px: (30.0, 40.0),
        };
        app.layers.open(Layer::Palette, app.now);
        let _ = app.update(wheel.clone());
        assert_eq!(wheels(&app), 0, "con la paleta, la rueda no llega");
        app.layers.open(Layer::Preview(1), app.now);
        let _ = app.update(wheel.clone());
        assert_eq!(wheels(&app), 1, "con la vista previa, sí");
        app.layers.close(app.now);
        let _ = app.update(wheel);
        assert_eq!(wheels(&app), 2);
    }

    #[test]
    fn escape_ends_renaming_before_the_layer() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        app.layers.open(Layer::Palette, app.now);
        app.renaming = Some((0, "x".into()));
        // El Esc que se quedó el campo del nombre: primero termina el renombrado.
        let _ = app.update(Message::Escape);
        assert_eq!(app.renaming, None);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        // El siguiente cierra la capa.
        let _ = app.update(Message::Escape);
        assert_eq!(app.layers.top(), None);
        // Y uno capturado sin nada que cerrar no va al PTY: lo tomó un widget.
        let _ = app.update(Message::Escape);
        assert_eq!(keys(&app, pane), 0);
    }

    fn click(pane: PaneId, action: MouseAction) -> Message {
        Message::Mouse {
            pane,
            input: MouseInput {
                action,
                button: Some(MouseButton::Left),
                cell: (3, 2),
                px: (30.0, 40.0),
                mods: Mods::default(),
                clicks: 1,
            },
        }
    }

    /// El ratón de toda la ventana: se mueve a `p` y aprieta ahí, con lo que diga `status` del widget de debajo.
    fn press_at(app: &mut App, p: Point, status: event::Status) {
        let _ = app.update(Message::Pointer(
            mouse::Event::CursorMoved { position: p },
            event::Status::Ignored,
        ));
        let _ = app.update(Message::Pointer(
            mouse::Event::ButtonPressed(mouse::Button::Left),
            status,
        ));
    }

    #[test]
    fn a_click_outside_closes_the_layer() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        // Sobre el riel y el panel.
        let at = Rect {
            x: 10.0,
            y: 200.0,
            w: 400.0,
            h: 100.0,
        };

        // En el panel: la cierra, y ni el clic ni su arrastre ni su suelta le llegan.
        app.layers.open(Layer::Sheet(at), app.now);
        let _ = app.update(click(pane, MouseAction::Press));
        assert_eq!(app.layers.top(), None);
        let _ = app.update(click(pane, MouseAction::Motion));
        let _ = app.update(click(pane, MouseAction::Release));
        assert_eq!(clicks(&app, pane), 0);
        // Sin capa, el siguiente clic sí llega.
        let _ = app.update(click(pane, MouseAction::Press));
        let _ = app.update(click(pane, MouseAction::Release));
        assert_eq!(clicks(&app, pane), 2);
        // Con el izquierdo que se comió todavía apretado, el derecho llega, y su suelta también.
        app.layers.open(Layer::Sheet(at), app.now);
        let _ = app.update(click(pane, MouseAction::Press));
        let right = |action| match click(pane, action) {
            Message::Mouse { pane, mut input } => {
                input.button = Some(MouseButton::Right);
                Message::Mouse { pane, input }
            }
            other => other,
        };
        let _ = app.update(right(MouseAction::Press));
        let _ = app.update(right(MouseAction::Release));
        assert_eq!(clicks(&app, pane), 4);
        // El izquierdo sigue siendo el que se comió: su arrastre y su suelta tampoco llegan.
        let _ = app.update(click(pane, MouseAction::Motion));
        let _ = app.update(click(pane, MouseAction::Release));
        assert_eq!(clicks(&app, pane), 4);
        // Y el siguiente clic izquierdo sí.
        let _ = app.update(click(pane, MouseAction::Press));
        let _ = app.update(click(pane, MouseAction::Release));
        assert_eq!(clicks(&app, pane), 6);

        // En el hueco del encabezado: la cierra.
        app.layers.open(Layer::Sheet(at), app.now);
        press_at(&mut app, Point::new(900.0, 30.0), event::Status::Ignored);
        assert_eq!(app.layers.top(), None);
        // En una ficha, que se queda con el clic: también.
        app.layers.open(Layer::Sheet(at), app.now);
        press_at(&mut app, Point::new(900.0, 30.0), event::Status::Captured);
        assert_eq!(app.layers.top(), None);
        // En el riel, fuera de la capa: también.
        app.layers.open(Layer::Sheet(at), app.now);
        press_at(&mut app, Point::new(20.0, 500.0), event::Status::Ignored);
        assert_eq!(app.layers.top(), None);
        // En el riel, dentro de la capa: sigue abierta.
        app.layers.open(Layer::Sheet(at), app.now);
        press_at(&mut app, Point::new(20.0, 250.0), event::Status::Captured);
        assert_eq!(app.layers.top(), Some(&Layer::Sheet(at)));
        assert_eq!(clicks(&app, pane), 6);
    }

    /// Si algún px de `[x, x + w) × [y, y + h)` tiene un canal de más de 60: tinta o una línea marcada, no la placa,
    /// que sobre negro no pasa de 20.
    fn bright(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        let width = width as usize;
        (y as usize..(y + h) as usize).any(|row| {
            (x as usize..(x + w) as usize).any(|col| {
                let at = (row * width + col) * 4;
                pixels[at..at + 3].iter().any(|&c| c > 60)
            })
        })
    }

    #[test]
    fn the_view_draws_an_open_layer_over_the_frame() {
        // La ventana de `with_tabs`.
        let size = Size::new(1200.0, 800.0);
        let mut app = with_tabs(&["uno", "dos"], 0);
        let at = Rect {
            x: 300.0,
            y: 200.0,
            w: 400.0,
            h: 200.0,
        };
        let t0 = app.now;
        app.layers.open(Layer::Sheet(at), t0);
        let w = size.width;
        let edges = |rise: f32| {
            [
                (at.x, at.y + rise + 10.0, 1.0, 20.0),
                (at.x + at.w - 1.0, at.y + rise + 10.0, 1.0, 20.0),
                (at.x + 10.0, at.y + rise, 20.0, 1.0),
                (at.x + 10.0, at.y + rise + at.h - 1.0, 20.0, 1.0),
            ]
        };

        // Al abrir todavía no se ve.
        let pixels = render(app.view(), size);
        for edge in edges(LAYER_RISE) {
            assert!(!bright(&pixels, w, edge), "se ve al abrir: {edge:?}");
        }

        // Ya entró: el borde en su lugar, los cuatro lados, y nada afuera.
        let _ = app.update(Message::Frame(t0 + LENTO));
        let pixels = render(app.view(), size);
        for edge in edges(0.0) {
            assert!(bright(&pixels, w, edge), "sin borde en {edge:?}");
        }
        assert!(!bright(&pixels, w, (at.x - 4.0, at.y + 10.0, 2.0, 20.0)));
        assert!(!bright(
            &pixels,
            w,
            (at.x + 10.0, at.y + at.h + 2.0, 20.0, 2.0)
        ));
        // Por dentro, la hoja tapa la placa: ni tinta ni negro.
        let inside = ((at.y + 50.0) as usize * w as usize + (at.x + 50.0) as usize) * 4;
        assert!(
            pixels[inside] > 0 && pixels[inside] <= 60,
            "{:?}",
            &pixels[inside..inside + 4]
        );

        // El encabezado y sus fichas siguen ahí, con la capa en la pila (la lección del plan 2: el `stack` mide lo
        // que su primer hijo).
        let header = app.chrome.header;
        let row = app.header_layout(&Growth::default());
        assert_eq!(row.xs.len(), 2);
        for (&x, &fw) in row.xs.iter().zip(&row.widths) {
            let ficha = (
                header.x + x + 1.0,
                header.y + PILL_Y + 1.0,
                fw - 2.0,
                PILL_H - 2.0,
            );
            assert!(bright(&pixels, w, ficha), "sin ficha en {x}");
        }
    }

    #[test]
    fn a_split_layer_covers_the_terminal_box() {
        use tsuba_plugin::{Anchor, Art, Conn, FromPlugin, Half, Load, Sheet, Split, Tone};

        let mut app = with_tabs(&["a"], 0);
        let mitad = || Half {
            state: Load::Loading,
            filters: Vec::new(),
            items: Vec::new(),
            top: None,
            blocks: Vec::new(),
            foot: Vec::new(),
            buttons: Vec::new(),
        };
        let split = Split {
            face: None,
            owner: "ana".into(),
            name: "tsuba".into(),
            conn: Conn {
                text: "pidiendo PR…".into(),
                tone: Tone::Dim,
                hollow: true,
                since: None,
            },
            tabs: Vec::new(),
            list: mitad(),
            detail: mitad(),
            art: Art {
                kanji: None,
                ring: false,
                image: None,
            },
        };
        let capa = || {
            Message::Plugin(
                "github".into(),
                FromPlugin::Layer {
                    id: "github".into(),
                    anchor: Anchor::Center,
                    sheet: Sheet {
                        label: "GITHUB".into(),
                        title: "ana/tsuba".into(),
                        max_h: 120.0,
                        split: Some(Box::new(split.clone())),
                        ..Sheet::default()
                    },
                },
            )
        };
        let _ = app.update(capa());
        let layer = Layer::Plugin("github".into(), "github".into());
        assert_eq!(app.layers.top(), Some(&layer));
        // Cubre la terminal (`partida_rect`), no lo que pide `max_h` ni el ancho de la paleta.
        let caja = app.partida_rect();
        assert_eq!(app.layer_controls(&layer), [caja]);
        // Un clic dentro, lejos de lo que ocuparía una capa al centro, la deja abierta; uno en el riel la cierra.
        press_at(
            &mut app,
            Point::new(caja.x + 30.0, caja.y + caja.h - 30.0),
            event::Status::Captured,
        );
        assert_eq!(app.layers.top(), Some(&layer));
        press_at(&mut app, Point::new(20.0, 500.0), event::Status::Ignored);
        assert_eq!(app.layers.top(), None);
        // Al volver a abrirse, Esc la cierra, y mientras carga se piden cuadros para el latido.
        let _ = app.update(capa());
        assert!(app.moving());
        let _ = app.update(Message::Key(esc()));
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn reopening_a_leaving_layer_turns_it_back() {
        let t0 = Instant::now();
        let mut layers = Layers::default();
        layers.open(Layer::Palette, t0);
        let t1 = t0 + LENTO;
        layers.close(t1);
        let t2 = t1 + ms(60);
        let was = layers.alpha(&Layer::Palette, t2);
        assert!(was > 0.0 && was < 1.0, "{was}");
        // Vuelve desde donde iba, sin dos paletas a la vez y sin saltar a cero.
        layers.open(Layer::Palette, t2);
        assert_eq!(layers.top(), Some(&Layer::Palette));
        assert_eq!(layers.visible(t2), [Layer::Palette]);
        assert!((layers.alpha(&Layer::Palette, t2) - was).abs() < 1e-3);
        assert!(layers.alpha(&Layer::Palette, t2 + ms(10)) > was);
        assert_eq!(layers.alpha(&Layer::Palette, t2 + LENTO), 1.0);
        // Abrir la que ya está arriba no la reinicia.
        layers.open(Layer::Palette, t2 + LENTO);
        assert!(!layers.moving(t2 + LENTO));
    }
}
