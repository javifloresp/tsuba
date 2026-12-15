//! Lo que se toca (`.t` del boceto `interaccion.html`): la pieza común que da a cada botón sus estados con tiempo.
//! Encima, presionado y apagado salen de un `Estilo` con tres `Aspecto` (reposo, encima y presionado), uno por pieza
//! del boceto. El estado vive en el árbol del widget (`Pulso`): pide sus propios cuadros solo mientras algo se mueve, y
//! en reposo ninguno.
//!
//! Al presionar se encoge sobre su centro (`.t:active { transform: scale(…) }`): se dibuja con
//! `with_transformation`, así que ni el layout ni el lugar donde recibe el clic cambian. El texto escalado se vuelve a
//! rasterizar a su tamaño (tiny-skia y wgpu), y no sale borroso (`the_shrunk_text_stays_sharp`).
//!
//! Los colores van con `ease` y lo que se mueve (el encogido) con `sale`, cada curva sobre el tiempo de su tramo, como
//! una `transition` de CSS: al apretar y al soltar sale rápido y se asienta. En `MEDIO` al entrar o salir el puntero y
//! al soltar, y en `RAPIDO` al presionar. Con «reducir movimiento», todo llega en el primer cuadro.

use std::time::{Duration, Instant};

use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, layout, renderer};
use iced::{
    Border, Color, Element, Event, Length, Padding, Rectangle, Renderer, Size, Theme,
    Transformation, mouse, touch, window,
};

use crate::app::Message;
use crate::look::{self, MEDIO, RAPIDO, ease, fade, sale};
use crate::motion::Tramo;
use crate::registro_vista::mezcla;

/// El fondo encima: tinta al 6 % (`--fondo-encima`).
pub(crate) const FONDO_ENCIMA: f32 = 0.06;
/// El fondo presionado: tinta al 16 % (`--fondo-presion`).
pub(crate) const FONDO_PRESION: f32 = 0.16;
/// El borde encima: tinta al 70 % (`--borde-encima`).
pub(crate) const BORDE_ENCIMA: f32 = 0.70;
/// Lo apagado: todo al 40 % (`--apagado`).
pub(crate) const APAGADO: f32 = 0.4;
/// Lo que encoge un botón al presionarlo (`--encoger: 0.97`).
pub(crate) const ENCOGE: f32 = 0.97;
/// Lo que encogen el «–» y la «×» al presionarlos (`.ctl { --encoger: 0.94 }`).
pub(crate) const ENCOGE_ICONO: f32 = 0.94;
/// Lo que encoge un renglón al presionarlo (`.renglon { --encoger: 0.99 }`).
pub(crate) const ENCOGE_RENGLON: f32 = 0.99;

/// Cómo se ve en un estado: su fondo, su borde de 1 px, la letra de lo que lleva sin color propio, su escala sobre el
/// centro y lo que se corre su flecha a la derecha, en px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Aspecto {
    pub(crate) fondo: Color,
    pub(crate) borde: Color,
    pub(crate) tinta: Color,
    pub(crate) escala: f32,
    pub(crate) flecha: f32,
}

impl Aspecto {
    /// De este a `otro` en `t`: los colores canal por canal y lo demás en línea recta.
    fn hacia(&self, otro: &Aspecto, t: f32) -> Aspecto {
        let recta = |a: f32, b: f32| a + (b - a) * t;
        Aspecto {
            fondo: mezcla(self.fondo, otro.fondo, t),
            borde: mezcla(self.borde, otro.borde, t),
            tinta: mezcla(self.tinta, otro.tinta, t),
            escala: recta(self.escala, otro.escala),
            flecha: recta(self.flecha, otro.flecha),
        }
    }
}

/// Los tres aspectos de una pieza.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Estilo {
    pub(crate) reposo: Aspecto,
    pub(crate) encima: Aspecto,
    pub(crate) presionado: Aspecto,
}

impl Estilo {
    /// El aspecto con `encima` y `presionado` de 0 a 1: de reposo hacia encima con `encima`, y de ahí hacia presionado
    /// con `presionado`. En línea recta: las curvas ya vienen en lo que lleva cada tramo (`Pulso`).
    pub(crate) fn en(&self, encima: f32, presionado: f32) -> Aspecto {
        self.reposo
            .hacia(&self.encima, encima)
            .hacia(&self.presionado, presionado)
    }
}

/// El «–» y la «×» (pieza 9, `.ctl`): un cuadro con borde al 36 % que marca el blanco antes de apuntar. Encima, la letra
/// sube a tinta, el fondo al 6 % y el borde al 70 %; presionado, el borde en tinta, el fondo al 16 %, la letra vuelve a
/// `suave` y se encoge a `ENCOGE_ICONO`.
pub(crate) fn ctl() -> Estilo {
    let tinta = look::tinta();
    let reposo = Aspecto {
        fondo: fade(tinta, 0.0),
        borde: look::borde(),
        tinta: look::suave(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            borde: fade(tinta, BORDE_ENCIMA),
            tinta,
            ..reposo
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            borde: tinta,
            tinta: look::suave(),
            escala: ENCOGE_ICONO,
            flecha: 0.0,
        },
    }
}

/// El botón secundario (pieza 2, `.btn`): sin relleno, con borde al 36 %. Encima, la letra sube de `suave` a tinta, el
/// fondo al 6 % y el borde al 70 %; presionado, el borde en tinta, el fondo al 16 %, la letra vuelve a `suave` y se
/// encoge a `ENCOGE`.
pub(crate) fn secundario() -> Estilo {
    let tinta = look::tinta();
    let reposo = Aspecto {
        fondo: fade(tinta, 0.0),
        borde: look::borde(),
        tinta: look::suave(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            borde: fade(tinta, BORDE_ENCIMA),
            tinta,
            ..reposo
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            borde: tinta,
            tinta: look::suave(),
            escala: ENCOGE,
            flecha: 0.0,
        },
    }
}

/// Un chip del rango del consumo (`.rango button`): sin caja, la pastilla la dibuja el rango. Su letra en `reposo` y,
/// encima y presionado, en `encima`; presionado se encoge a `ENCOGE`.
pub(crate) fn selector(reposo: Color, encima: Color) -> Estilo {
    let nada = fade(look::tinta(), 0.0);
    let quieto = Aspecto {
        fondo: nada,
        borde: nada,
        tinta: reposo,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieto,
        encima: Aspecto {
            tinta: encima,
            ..quieto
        },
        presionado: Aspecto {
            tinta: encima,
            escala: ENCOGE,
            ..quieto
        },
    }
}

/// Un proyecto del consumo (`.registro .proy`): sin caja ni letra propia (lo que lleva trae su color, y sus marcas las
/// enciende `Tocable::marcas`); presionado, solo se encoge a `ENCOGE_RENGLON`.
pub(crate) fn proyecto() -> Estilo {
    let nada = fade(look::tinta(), 0.0);
    let quieto = Aspecto {
        fondo: nada,
        borde: nada,
        tinta: nada,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieto,
        encima: quieto,
        presionado: Aspecto {
            escala: ENCOGE_RENGLON,
            ..quieto
        },
    }
}

/// Algo que se toca, con su `Estilo`. Sin `on_press` está apagado: en reposo al 40 %, sin mano y sin quedarse con los
/// eventos. Inerte (su hoja se va o aún no responde) tampoco responde, y lo que traía vuelve a reposo a su tiempo. No
/// reenvía el `overlay` de su contenido: un globo va por fuera, con un `tooltip` que lo envuelve.
///
/// Se vuelve `Element` con `Element::new`, como los demás widgets propios, y no con un `impl From<Tocable> for
/// Element<Message>`: rustc tomaría ese `impl` (un rasgo y un tipo públicos de iced) por alcanzable desde fuera, y con
/// él `Message` y todas sus variantes, que dejarían de contar como código muerto (`expect(dead_code)` de Linux).
pub(crate) struct Tocable<'a> {
    content: Element<'a, Message>,
    estilo: Estilo,
    on_press: Option<Message>,
    inerte: bool,
    width: Length,
    height: Length,
    alfa: f32,
    reducir: bool,
    marcas: Vec<Rectangle>,
    marca: [Color; 2],
}

/// Lo que recuerda un `Tocable` entre cuadros.
pub(crate) struct Pulso {
    apretado: bool,
    /// Lo encendido y lo presionado de los colores, de 0 a 1 con `ease`.
    encima: Tramo,
    presionado: Tramo,
    /// Lo presionado de la escala: el mismo camino que `presionado`, con `sale`.
    encoge: Tramo,
    /// A dónde van desde el último evento: arrancan en el siguiente cuadro.
    quiere: (f32, f32),
    now: Option<Instant>,
}

impl Pulso {
    fn reposo() -> Pulso {
        Pulso {
            apretado: false,
            encima: Tramo::new(0.0).con(ease),
            presionado: Tramo::new(0.0).con(ease),
            encoge: Tramo::new(0.0).con(sale),
            quiere: (0.0, 0.0),
            now: None,
        }
    }

    /// Lo encendido y lo presionado de los colores en `now`, ya con `ease`.
    pub(crate) fn en(&self, now: Instant) -> (f32, f32) {
        (self.encima.at(now), self.presionado.at(now))
    }

    /// Lo presionado de la escala en `now`, ya con `sale`.
    pub(crate) fn encogido(&self, now: Instant) -> f32 {
        self.encoge.at(now)
    }

    /// Lo que hace un evento a lo que responde: apretar encima lo captura; soltar después de apretar lo captura y, si
    /// sigue encima, manda `on_press`. Y a dónde van sus tramos.
    fn atiende(
        &mut self,
        event: &Event,
        sobre: bool,
        on_press: &Option<Message>,
        shell: &mut Shell<'_, Message>,
    ) {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if sobre =>
            {
                self.apretado = true;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. })
                if self.apretado =>
            {
                self.apretado = false;
                if let Some(m) = on_press.clone().filter(|_| sobre) {
                    shell.publish(m);
                }
                shell.capture_event();
            }
            Event::Touch(touch::Event::FingerLost { .. }) => self.apretado = false,
            _ => {}
        }
        self.quiere = (
            f32::from(u8::from(sobre)),
            f32::from(u8::from(sobre && self.apretado)),
        );
    }

    fn moving(&self, now: Instant) -> bool {
        self.encima.moving(now) || self.presionado.moving(now) || self.encoge.moving(now)
    }
}

impl<'a> Tocable<'a> {
    pub(crate) fn new(content: impl Into<Element<'a, Message>>, estilo: Estilo) -> Tocable<'a> {
        Tocable {
            content: content.into(),
            estilo,
            on_press: None,
            inerte: false,
            width: Length::Shrink,
            height: Length::Shrink,
            alfa: 1.0,
            reducir: false,
            marcas: Vec::new(),
            marca: [fade(look::tinta(), 0.0); 2],
        }
    }

    /// Lo que manda al soltarlo encima. `None`: apagado.
    pub(crate) fn on_press(mut self, m: Option<Message>) -> Self {
        self.on_press = m;
        self
    }

    /// No responde: su hoja se va o aún no recibe. Lo que traía (encendido, presionado) vuelve a reposo a su tiempo.
    pub(crate) fn inerte(mut self, si: bool) -> Self {
        self.inerte = si;
        self
    }

    pub(crate) fn width(mut self, w: impl Into<Length>) -> Self {
        self.width = w.into();
        self
    }

    pub(crate) fn height(mut self, h: impl Into<Length>) -> Self {
        self.height = h.into();
        self
    }

    /// El fundido de su hoja: multiplica el alfa de su fondo, su borde y su letra.
    pub(crate) fn alfa(mut self, a: f32) -> Self {
        self.alfa = a;
        self
    }

    pub(crate) fn reducir(mut self, r: bool) -> Self {
        self.reducir = r;
        self
    }

    /// Rectángulos (desde su esquina) que pinta sobre su contenido en `reposo` y, encima, en `encima`, y que se encogen
    /// con él: las marcas de un proyecto. Van en esos colores tal cual, como lo que trae color propio: sin `alfa` ni
    /// apagado.
    pub(crate) fn marcas(mut self, r: Vec<Rectangle>, reposo: Color, encima: Color) -> Self {
        self.marcas = r;
        self.marca = [reposo, encima];
        self
    }

    /// Si responde: con `on_press` y sin `inerte`.
    fn responde(&self) -> bool {
        self.on_press.is_some() && !self.inerte
    }
}

impl Widget<Message, Theme, Renderer> for Tocable<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Pulso>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Pulso::reposo())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::padded(limits, self.width, self.height, Padding::ZERO, |limits| {
            self.content
                .as_widget_mut()
                .layout(&mut tree.children[0], renderer, limits)
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout.children().next().expect("su contenido"),
                renderer,
                operation,
            );
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().expect("su contenido"),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let pulso = tree.state.downcast_mut::<Pulso>();
        if !self.responde() {
            // No responde ni se queda con nada, pero lo que traía vuelve a reposo a su tiempo, sin saltar: el «×» que
            // cerró su hoja se suelta mientras ella se funde.
            pulso.apretado = false;
            pulso.quiere = (0.0, 0.0);
        } else if shell.is_event_captured() {
            return;
        } else {
            pulso.atiende(
                event,
                cursor.is_over(layout.bounds()),
                &self.on_press,
                shell,
            );
        }
        if let Event::Window(window::Event::RedrawRequested(at)) = event {
            let at = *at;
            pulso.now = Some(at);
            let (encima, presionado) = pulso.quiere;
            let dura = |d: Duration| if self.reducir { Duration::ZERO } else { d };
            pulso.encima.ir(encima, dura(MEDIO), at);
            let baja = presionado > pulso.presionado.destino();
            let dura = dura(if baja { RAPIDO } else { MEDIO });
            pulso.presionado.ir(presionado, dura, at);
            pulso.encoge.ir(presionado, dura, at);
            if pulso.moving(at) {
                shell.request_redraw();
            }
        } else if pulso.quiere != (pulso.encima.destino(), pulso.presionado.destino()) {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let pulso = tree.state.downcast_ref::<Pulso>();
        let (encima, presionado, encogido) = match pulso.now {
            Some(now) => {
                let (e, p) = pulso.en(now);
                (e, p, pulso.encogido(now))
            }
            None => (
                pulso.encima.destino(),
                pulso.presionado.destino(),
                pulso.encoge.destino(),
            ),
        };
        let color = self.estilo.en(encima, presionado);
        let escala = self.estilo.en(encima, encogido).escala;
        let alfa = if self.on_press.is_some() {
            self.alfa
        } else {
            self.alfa * APAGADO
        };
        let marca = mezcla(self.marca[0], self.marca[1], encima);
        let b = layout.bounds();
        let pinta = |r: &mut Renderer| {
            r.fill_quad(
                renderer::Quad {
                    bounds: b,
                    border: Border {
                        color: fade(color.borde, alfa),
                        width: 1.0,
                        radius: 0.0.into(),
                    },
                    ..renderer::Quad::default()
                },
                fade(color.fondo, alfa),
            );
            self.content.as_widget().draw(
                &tree.children[0],
                r,
                theme,
                &renderer::Style {
                    text_color: fade(color.tinta, alfa),
                },
                layout.children().next().expect("su contenido"),
                cursor,
                viewport,
            );
            for m in &self.marcas {
                r.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle {
                            x: b.x + m.x,
                            y: b.y + m.y,
                            ..*m
                        },
                        ..renderer::Quad::default()
                    },
                    marca,
                );
            }
        };
        if escala == 1.0 {
            pinta(renderer);
        } else {
            let c = b.center();
            renderer.with_transformation(
                Transformation::translate(c.x, c.y)
                    * Transformation::scale(escala)
                    * Transformation::translate(-c.x, -c.y),
                pinta,
            );
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if self.responde() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::{Duration, Instant};

    use iced::advanced::Layout as Placement;
    use iced::advanced::layout::{Limits, Node};
    use iced::advanced::overlay::Nested;
    use iced::advanced::renderer::{Headless, Style};
    use iced::advanced::widget::Tree;
    use iced::advanced::{Shell, clipboard};
    use iced::event::Status;
    use iced::widget::container;
    use iced::widget::text::{LineHeight, Wrapping};
    use iced::window::RedrawRequest;
    use iced::{Color, Element, Event, Fill, Point, Rectangle, Size, Theme, Vector, mouse};

    use super::*;
    use crate::app::Message;
    use crate::header::tests::{headless, is, px, render_a};
    use crate::look::{self, UI_FONT, fade, sobre};
    use crate::tema::Tema;

    /// Una vista con su árbol de widgets, para mandarle eventos con su instante y ver cómo queda.
    pub(crate) struct Viva<'a> {
        pub(crate) element: Element<'a, Message>,
        pub(crate) tree: Tree,
        pub(crate) node: Node,
        pub(crate) renderer: iced::Renderer,
        pub(crate) mensajes: Vec<Message>,
        pub(crate) size: Size,
    }

    impl<'a> Viva<'a> {
        pub(crate) fn de(mut element: Element<'a, Message>, size: Size) -> Viva<'a> {
            let renderer = headless();
            let mut tree = Tree::new(element.as_widget());
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &Limits::new(Size::ZERO, size),
            );
            Viva {
                element,
                tree,
                node,
                renderer,
                mensajes: Vec::new(),
                size,
            }
        }

        /// Le manda `ev`: los cuadros que pide y si alguien se quedó con el evento.
        pub(crate) fn manda(
            &mut self,
            ev: Event,
            cursor: mouse::Cursor,
        ) -> (RedrawRequest, Status) {
            let mut shell = Shell::new(&mut self.mensajes);
            self.element.as_widget_mut().update(
                &mut self.tree,
                &ev,
                Placement::new(&self.node),
                cursor,
                &self.renderer,
                &mut clipboard::Null,
                &mut shell,
                &Rectangle::with_size(self.size),
            );
            (shell.redraw_request(), shell.event_status())
        }

        pub(crate) fn cuadro(
            &mut self,
            t: Instant,
            cursor: mouse::Cursor,
        ) -> (RedrawRequest, Status) {
            self.manda(
                Event::Window(iced::window::Event::RedrawRequested(t)),
                cursor,
            )
        }

        pub(crate) fn raton(
            &mut self,
            ev: mouse::Event,
            cursor: mouse::Cursor,
        ) -> (RedrawRequest, Status) {
            self.manda(Event::Mouse(ev), cursor)
        }

        /// Lo dibujado, con lo que va encima (los globos de los `tooltip`), cada vez en un renderer nuevo: el de pruebas
        /// junta lo dibujado antes.
        pub(crate) fn pixeles(&mut self, cursor: mouse::Cursor) -> Vec<u8> {
            self.renderer = headless();
            let viewport = Rectangle::with_size(self.size);
            self.element.as_widget().draw(
                &self.tree,
                &mut self.renderer,
                &Theme::Dark,
                &Style::default(),
                Placement::new(&self.node),
                cursor,
                &viewport,
            );
            let capa = self.element.as_widget_mut().overlay(
                &mut self.tree,
                Placement::new(&self.node),
                &self.renderer,
                &viewport,
                Vector::ZERO,
            );
            if let Some(capa) = capa {
                let mut capa = Nested::new(capa);
                let node = capa.layout(&self.renderer, self.size);
                capa.draw(
                    &mut self.renderer,
                    &Theme::Dark,
                    &Style::default(),
                    Placement::new(&node),
                    cursor,
                );
            }
            let shot = Size::new(self.size.width as u32, self.size.height as u32);
            Headless::screenshot(&mut self.renderer, shot, 1.0, Color::BLACK)
        }
    }

    /// Donde se dibuja: el `Tocable` de prueba mide `W` × `H` desde la esquina, y sobra lugar para apuntar afuera.
    const VENTANA: Size = Size::new(200.0, 60.0);
    const W: f32 = 100.0;
    const H: f32 = 30.0;
    const CENTRO: Point = Point::new(W / 2.0, H / 2.0);
    const ENCIMA: mouse::Cursor = mouse::Cursor::Available(CENTRO);
    const FUERA: mouse::Cursor = mouse::Cursor::Available(Point::new(150.0, 45.0));
    /// Un px del fondo: lejos de la letra y del borde, y adentro aun encogido.
    const FONDO: (f32, f32) = (10.0, 15.0);

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// `s` en Space Mono de 12, de un renglón, sin color propio.
    fn letra<'a>(s: &'a str) -> iced::widget::Text<'a> {
        crate::palette::tests::space_mono();
        iced::widget::text(s)
            .font(UI_FONT)
            .size(12.0)
            .line_height(LineHeight::Absolute(12.0.into()))
            .wrapping(Wrapping::None)
    }

    /// Un «×» con `ctl()` de `W` × `H`, sin `on_press`.
    fn equis<'a>() -> Tocable<'a> {
        look::poner_tema(Tema::hueso());
        Tocable::new(container(letra("×")).center(Fill), ctl())
            .width(W)
            .height(H)
    }

    /// El mismo, que cierra la capa.
    fn viva<'a>() -> Tocable<'a> {
        equis().on_press(Some(Message::CloseLayer))
    }

    fn pulso<'b>(v: &'b Viva<'_>) -> &'b Pulso {
        v.tree.state.downcast_ref::<Pulso>()
    }

    /// Los colores de `ctl()` en `t`.
    fn color_en(v: &Viva<'_>, t: Instant) -> Aspecto {
        let (e, p) = pulso(v).en(t);
        ctl().en(e, p)
    }

    /// La escala de `ctl()` en `t`.
    fn escala_en(v: &Viva<'_>, t: Instant) -> f32 {
        let (e, _) = pulso(v).en(t);
        ctl().en(e, pulso(v).encogido(t)).escala
    }

    fn mano(v: &Viva<'_>, cursor: mouse::Cursor) -> mouse::Interaction {
        v.element.as_widget().mouse_interaction(
            &v.tree,
            Placement::new(&v.node),
            cursor,
            &Rectangle::with_size(v.size),
            &v.renderer,
        )
    }

    /// El puntero entra en `t0` y se queda: en `t0 + MEDIO` ya está encendido del todo.
    fn encendida<'a>(t: Tocable<'a>, t0: Instant) -> Viva<'a> {
        let mut v = Viva::de(Element::new(t), VENTANA);
        v.cuadro(t0, mouse::Cursor::Unavailable);
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
        v.cuadro(t0, ENCIMA);
        v.cuadro(t0 + MEDIO, ENCIMA);
        v
    }

    fn el_px(pixels: &[u8], (x, y): (f32, f32)) -> [u8; 3] {
        px(pixels, VENTANA.width, x, y)
    }

    /// Lo más claro de la columna `x` de la caja: la suma de los canales del px más claro.
    fn columna(pixels: &[u8], x: f32) -> u32 {
        (0..H as u32)
            .map(|y| {
                el_px(pixels, (x, y as f32))
                    .iter()
                    .map(|&c| u32::from(c))
                    .sum()
            })
            .max()
            .unwrap_or(0)
    }

    /// La tinta al `alpha` sobre el negro de la captura.
    fn tinta_al(alpha: f32) -> Color {
        sobre(look::tinta(), alpha, Color::BLACK)
    }

    /// Un estilo quieto en `escala`, con la letra en tinta y sin fondo ni borde: solo cuenta el texto.
    fn quieto_en(escala: f32) -> Estilo {
        let a = Aspecto {
            fondo: fade(look::tinta(), 0.0),
            borde: fade(look::tinta(), 0.0),
            tinta: look::tinta(),
            escala,
            flecha: 0.0,
        };
        Estilo {
            reposo: a,
            encima: a,
            presionado: a,
        }
    }

    /// «Instalar» a 12 px en un `Tocable` de 120 × 30 a `escala`, dibujado a 2×.
    fn instalar(escala: f32) -> Vec<u8> {
        let tocable = Tocable::new(container(letra("Instalar")).center(Fill), quieto_en(escala))
            .width(120.0)
            .height(30.0)
            .on_press(Some(Message::CloseLayer));
        render_a(
            2,
            &Theme::Dark,
            &mut Tree::empty(),
            Element::new(tocable),
            Size::new(120.0, 30.0),
        )
    }

    /// La luminancia de cada px de una captura RGBA.
    fn lumas(pixels: &[u8]) -> Vec<f32> {
        pixels
            .chunks_exact(4)
            .map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
            .collect()
    }

    /// Lo que cuenta como tinta sobre el negro de la captura.
    const TINTA: f32 = 8.0;

    /// La media de `|Δ luminancia|` entre px vecinos en horizontal, sobre los pares donde alguno tiene tinta: cuanto más
    /// nítido, más brusco el paso de la letra al fondo.
    fn nitidez(pixels: &[u8], ancho: usize) -> f32 {
        let l = lumas(pixels);
        let (mut suma, mut n) = (0.0, 0u32);
        for fila in l.chunks_exact(ancho) {
            for par in fila.windows(2) {
                if par[0] > TINTA || par[1] > TINTA {
                    suma += (par[0] - par[1]).abs();
                    n += 1;
                }
            }
        }
        suma / n.max(1) as f32
    }

    #[test]
    fn the_shrunk_text_stays_sharp() {
        let ancho = 240;
        let entero = instalar(1.0);
        for escala in [ENCOGE, ENCOGE_ICONO] {
            let encogido = instalar(escala);
            let (e, n) = (nitidez(&encogido, ancho), nitidez(&entero, ancho));
            assert!(e >= 0.9 * n, "{escala}: {e} {n}");
        }
    }

    #[test]
    fn a_style_mixes_its_three_states() {
        look::poner_tema(Tema::hueso());
        let e = ctl();
        assert_eq!(e.en(0.0, 0.0), e.reposo);
        assert_eq!(e.en(1.0, 0.0), e.encima);
        assert_eq!(e.en(1.0, 1.0), e.presionado);
        assert!(
            (e.en(0.5, 0.0).fondo.a - (e.reposo.fondo.a + e.encima.fondo.a) / 2.0).abs() < 1e-6
        );
    }

    #[test]
    fn ctl_follows_the_mock() {
        look::poner_tema(Tema::hueso());
        let tinta = look::tinta();
        let suave = look::suave();
        assert_eq!(
            ctl(),
            Estilo {
                reposo: Aspecto {
                    fondo: fade(tinta, 0.0),
                    borde: look::borde(),
                    tinta: suave,
                    escala: 1.0,
                    flecha: 0.0,
                },
                encima: Aspecto {
                    fondo: fade(tinta, FONDO_ENCIMA),
                    borde: fade(tinta, BORDE_ENCIMA),
                    tinta,
                    escala: 1.0,
                    flecha: 0.0,
                },
                presionado: Aspecto {
                    fondo: fade(tinta, FONDO_PRESION),
                    borde: tinta,
                    tinta: suave,
                    escala: ENCOGE_ICONO,
                    flecha: 0.0,
                },
            }
        );
    }

    #[test]
    fn secondary_follows_the_mock() {
        look::poner_tema(Tema::hueso());
        let tinta = look::tinta();
        let suave = look::suave();
        assert_eq!(
            secundario(),
            Estilo {
                reposo: Aspecto {
                    fondo: fade(tinta, 0.0),
                    borde: look::borde(),
                    tinta: suave,
                    escala: 1.0,
                    flecha: 0.0,
                },
                encima: Aspecto {
                    fondo: fade(tinta, FONDO_ENCIMA),
                    borde: fade(tinta, BORDE_ENCIMA),
                    tinta,
                    escala: 1.0,
                    flecha: 0.0,
                },
                presionado: Aspecto {
                    fondo: fade(tinta, FONDO_PRESION),
                    borde: tinta,
                    tinta: suave,
                    escala: ENCOGE,
                    flecha: 0.0,
                },
            }
        );
    }

    #[test]
    fn the_range_and_a_project_have_no_box() {
        look::poner_tema(Tema::hueso());
        let nada = fade(look::tinta(), 0.0);
        let (r, e) = (look::apagado(), look::suave());
        let s = selector(r, e);
        let p = proyecto();
        for a in [
            s.reposo,
            s.encima,
            s.presionado,
            p.reposo,
            p.encima,
            p.presionado,
        ] {
            assert_eq!((a.fondo, a.borde, a.flecha), (nada, nada, 0.0));
        }
        assert_eq!(
            [s.reposo.tinta, s.encima.tinta, s.presionado.tinta],
            [r, e, e]
        );
        assert_eq!(
            [p.reposo.tinta, p.encima.tinta, p.presionado.tinta],
            [nada; 3]
        );
        assert_eq!(
            [s.reposo.escala, s.encima.escala, s.presionado.escala],
            [1.0, 1.0, ENCOGE]
        );
        assert_eq!(
            [p.reposo.escala, p.encima.escala, p.presionado.escala],
            [1.0, 1.0, ENCOGE_RENGLON]
        );
    }

    #[test]
    fn the_marks_light_on_hover_and_shrink_with_it() {
        look::poner_tema(Tema::hueso());
        let marca = Rectangle::new(Point::new(0.0, 10.0), Size::new(10.0, 10.0));
        let (reposo, encima) = (fade(look::tinta(), 0.3), look::tinta());
        let t0 = Instant::now();
        let fila = Tocable::new(iced::widget::space(), proyecto())
            .width(W)
            .height(H)
            .on_press(Some(Message::CloseLayer))
            .marcas(vec![marca], reposo, encima);
        let mut v = Viva::de(Element::new(fila), VENTANA);
        v.cuadro(t0, mouse::Cursor::Unavailable);
        let p = el_px(&v.pixeles(mouse::Cursor::Unavailable), (5.0, 15.0));
        assert!(is(p, tinta_al(0.3)), "{p:?}");
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
        v.cuadro(t0, ENCIMA);
        v.cuadro(t0 + MEDIO, ENCIMA);
        let p = el_px(&v.pixeles(ENCIMA), (5.0, 15.0));
        assert!(is(p, look::tinta()), "{p:?}");
        // Se dibujan con lo demás, encogidas sobre el centro: a la mitad, la marca de la orilla va de 25 a 30.
        let mitad = Tocable::new(iced::widget::space(), quieto_en(0.5))
            .width(W)
            .height(H)
            .on_press(Some(Message::CloseLayer))
            .marcas(vec![marca], encima, encima);
        let mut v = Viva::de(Element::new(mitad), VENTANA);
        let pixels = v.pixeles(mouse::Cursor::Unavailable);
        assert!(is(el_px(&pixels, (2.0, 15.0)), Color::BLACK));
        assert!(is(el_px(&pixels, (27.0, 15.0)), look::tinta()));
    }

    #[test]
    fn hover_reaches_six_percent_in_medio() {
        let t0 = Instant::now();
        let mut v = Viva::de(Element::new(viva()), VENTANA);
        v.cuadro(t0, mouse::Cursor::Unavailable);
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
        v.cuadro(t0, ENCIMA);
        let medio = color_en(&v, t0 + ms(90)).fondo.a;
        assert!((medio - FONDO_ENCIMA * ease(0.5)).abs() < 1e-5, "{medio}");
        assert!((color_en(&v, t0 + MEDIO).fondo.a - FONDO_ENCIMA).abs() < 1e-5);
        // Y así se dibuja.
        v.cuadro(t0 + MEDIO, ENCIMA);
        let p = el_px(&v.pixeles(ENCIMA), FONDO);
        assert!(is(p, tinta_al(FONDO_ENCIMA)), "{p:?}");
    }

    #[test]
    fn a_press_shrinks_in_rapido_and_returns_in_medio() {
        let t0 = Instant::now();
        let mut v = encendida(viva(), t0);
        let t1 = t0 + ms(500);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
        v.cuadro(t1, ENCIMA);
        let medio = escala_en(&v, t1 + ms(60));
        assert!(
            (medio - (1.0 - (1.0 - ENCOGE_ICONO) * sale(0.5))).abs() < 1e-5,
            "{medio}"
        );
        assert!((escala_en(&v, t1 + RAPIDO) - ENCOGE_ICONO).abs() < 1e-5);
        // Asentado, su fondo al 16 %.
        v.cuadro(t1 + RAPIDO, ENCIMA);
        let p = el_px(&v.pixeles(ENCIMA), FONDO);
        assert!(is(p, tinta_al(FONDO_PRESION)), "{p:?}");
        // Al soltar también sale rápido y se asienta: a la mitad ya recorrió más de la mitad.
        let t2 = t1 + ms(300);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), ENCIMA);
        v.cuadro(t2, ENCIMA);
        let vuelta = escala_en(&v, t2 + ms(90));
        assert!(
            (vuelta - (ENCOGE_ICONO + (1.0 - ENCOGE_ICONO) * sale(0.5))).abs() < 1e-5,
            "{vuelta}"
        );
        assert!(vuelta > (1.0 + ENCOGE_ICONO) / 2.0, "{vuelta}");
        assert!((escala_en(&v, t2 + MEDIO) - 1.0).abs() < 1e-5);
        assert!(
            matches!(v.mensajes.as_slice(), [Message::CloseLayer]),
            "{:?}",
            v.mensajes
        );
    }

    #[test]
    fn the_shrink_is_drawn_about_the_center() {
        let t0 = Instant::now();
        let mut v = encendida(viva(), t0);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
        v.cuadro(t0 + ms(500), ENCIMA);
        v.cuadro(t0 + ms(800), ENCIMA);
        let pixels = v.pixeles(ENCIMA);
        // Encogido a 0.94 sobre su centro: el borde se corre 100 × 0.06 / 2 = 3 px hacia adentro.
        assert_eq!(columna(&pixels, 0.0), 0);
        assert!(columna(&pixels, 3.0) > 400, "{}", columna(&pixels, 3.0));
        // Donde se recibe el clic no se encoge: en la esquina, fuera de lo dibujado, sigue presionado, con mano, y al
        // soltar ahí cierra; y otro apretar en la esquina también es suyo.
        let esquina = Point::new(1.0, 1.0);
        let en_esquina = mouse::Cursor::Available(esquina);
        v.raton(mouse::Event::CursorMoved { position: esquina }, en_esquina);
        v.cuadro(t0 + ms(900), en_esquina);
        let pixels = v.pixeles(en_esquina);
        assert_eq!(columna(&pixels, 0.0), 0);
        assert!(columna(&pixels, 3.0) > 400, "{}", columna(&pixels, 3.0));
        assert_eq!(mano(&v, en_esquina), mouse::Interaction::Pointer);
        v.raton(
            mouse::Event::ButtonReleased(mouse::Button::Left),
            en_esquina,
        );
        assert!(
            matches!(v.mensajes.as_slice(), [Message::CloseLayer]),
            "{:?}",
            v.mensajes
        );
        let (_, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), en_esquina);
        assert_eq!(status, Status::Captured);
    }

    #[test]
    fn at_rest_it_asks_for_no_frames() {
        let t0 = Instant::now();
        let mut v = Viva::de(Element::new(viva()), VENTANA);
        assert_eq!(v.cuadro(t0, FUERA).0, RedrawRequest::Wait);
        assert_eq!(
            v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA)
                .0,
            RedrawRequest::NextFrame
        );
        assert_eq!(v.cuadro(t0, ENCIMA).0, RedrawRequest::NextFrame);
        assert_eq!(v.cuadro(t0 + ms(90), ENCIMA).0, RedrawRequest::NextFrame);
        // Asentado encima, ni un cuadro más ni el puntero quieto piden nada.
        assert_eq!(v.cuadro(t0 + MEDIO, ENCIMA).0, RedrawRequest::Wait);
        assert_eq!(v.cuadro(t0 + ms(400), ENCIMA).0, RedrawRequest::Wait);
        assert_eq!(
            v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA)
                .0,
            RedrawRequest::Wait
        );
        // Al salir se mueve, y asentado afuera tampoco pide nada.
        let afuera = Point::new(150.0, 45.0);
        assert_eq!(
            v.raton(mouse::Event::CursorMoved { position: afuera }, FUERA)
                .0,
            RedrawRequest::NextFrame
        );
        let t1 = t0 + ms(500);
        assert_eq!(v.cuadro(t1, FUERA).0, RedrawRequest::NextFrame);
        assert_eq!(v.cuadro(t1 + MEDIO, FUERA).0, RedrawRequest::Wait);
        assert_eq!(v.cuadro(t1 + ms(400), FUERA).0, RedrawRequest::Wait);
        assert_eq!(
            v.raton(mouse::Event::CursorMoved { position: afuera }, FUERA)
                .0,
            RedrawRequest::Wait
        );
    }

    #[test]
    fn going_inert_returns_to_rest_without_a_jump() {
        let t0 = Instant::now();
        let mut v = encendida(viva(), t0);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
        let t1 = t0 + ms(500);
        v.cuadro(t1, ENCIMA);
        v.cuadro(t1 + RAPIDO, ENCIMA);
        let presionada = el_px(&v.pixeles(ENCIMA), FONDO);
        // Su clic cerró la hoja: la vista se vuelve a armar con el mismo árbol, ya inerte.
        v.element = Element::new(viva().inerte(true));
        v.tree.diff(v.element.as_widget());
        let t2 = t0 + ms(800);
        assert_eq!(v.cuadro(t2, ENCIMA).0, RedrawRequest::NextFrame);
        // A la mitad, entre presionado y reposo, en la escala y en lo dibujado.
        let medio = t2 + ms(90);
        assert_eq!(v.cuadro(medio, ENCIMA).0, RedrawRequest::NextFrame);
        let escala = escala_en(&v, medio);
        assert!(ENCOGE_ICONO < escala && escala < 1.0, "{escala}");
        let fondo = color_en(&v, medio).fondo.a;
        assert!(0.0 < fondo && fondo < FONDO_PRESION, "{fondo}");
        let p = el_px(&v.pixeles(ENCIMA), FONDO);
        let suma = |p: [u8; 3]| p.iter().map(|&c| u32::from(c)).sum::<u32>();
        assert!(
            0 < suma(p) && suma(p) < suma(presionada),
            "{p:?} {presionada:?}"
        );
        // Al final, en reposo y sin pedir cuadros: como uno que nunca se tocó.
        assert_eq!(v.cuadro(t2 + MEDIO, ENCIMA).0, RedrawRequest::Wait);
        assert_eq!(pulso(&v).en(t2 + MEDIO), (0.0, 0.0));
        assert_eq!(pulso(&v).encogido(t2 + MEDIO), 0.0);
        let quieta = v.pixeles(ENCIMA);
        let mut nueva = Viva::de(Element::new(viva()), VENTANA);
        assert!(quieta == nueva.pixeles(mouse::Cursor::Unavailable));
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    }

    #[test]
    fn with_reduce_motion_it_arrives_on_the_first_frame() {
        let t0 = Instant::now();
        let mut v = Viva::de(Element::new(viva().reducir(true)), VENTANA);
        v.cuadro(t0, mouse::Cursor::Unavailable);
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
        assert_eq!(v.cuadro(t0, ENCIMA).0, RedrawRequest::Wait);
        assert!((color_en(&v, t0).fondo.a - FONDO_ENCIMA).abs() < 1e-5);
        let p = el_px(&v.pixeles(ENCIMA), FONDO);
        assert!(is(p, tinta_al(FONDO_ENCIMA)), "{p:?}");
    }

    #[test]
    fn without_on_press_it_is_off() {
        let mut v = Viva::de(Element::new(equis()), VENTANA);
        assert_eq!(mano(&v, ENCIMA), mouse::Interaction::default());
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
        let (_, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
        assert_eq!(status, Status::Ignored);
        let apagada = columna(&v.pixeles(ENCIMA), 0.0);
        let mut vivo = Viva::de(Element::new(viva()), VENTANA);
        let viva = columna(&vivo.pixeles(mouse::Cursor::Unavailable), 0.0);
        assert!(
            f64::from(apagada) <= 0.45 * f64::from(viva),
            "{apagada} {viva}"
        );
    }

    #[test]
    fn an_inert_one_looks_alive_but_does_nothing() {
        let t0 = Instant::now();
        let mut v = Viva::de(Element::new(viva().inerte(true)), VENTANA);
        v.cuadro(t0, ENCIMA);
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
        let (r, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
        assert_eq!((r, status), (RedrawRequest::Wait, Status::Ignored));
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), ENCIMA);
        v.cuadro(t0 + MEDIO, ENCIMA);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        assert_eq!(mano(&v, ENCIMA), mouse::Interaction::default());
        let inerte = v.pixeles(ENCIMA);
        let mut vivo = Viva::de(Element::new(viva()), VENTANA);
        assert!(inerte == vivo.pixeles(mouse::Cursor::Unavailable));
    }

    #[test]
    fn an_inert_disabled_one_stays_at_forty() {
        let mut v = Viva::de(Element::new(equis().inerte(true)), VENTANA);
        let mut apagado = Viva::de(Element::new(equis()), VENTANA);
        let mut vivo = Viva::de(Element::new(viva()), VENTANA);
        let inerte = v.pixeles(mouse::Cursor::Unavailable);
        assert!(inerte == apagado.pixeles(mouse::Cursor::Unavailable));
        assert!(inerte != vivo.pixeles(mouse::Cursor::Unavailable));
    }

    #[test]
    fn dragging_out_and_releasing_does_not_click() {
        let t0 = Instant::now();
        let mut v = encendida(viva(), t0);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
        v.cuadro(t0 + ms(300), ENCIMA);
        let t1 = t0 + ms(500);
        assert_eq!(pulso(&v).en(t1), (1.0, 1.0));
        v.raton(
            mouse::Event::CursorMoved {
                position: Point::new(150.0, 45.0),
            },
            FUERA,
        );
        v.cuadro(t1, FUERA);
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), FUERA);
        v.cuadro(t1 + ms(10), FUERA);
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        assert_eq!(pulso(&v).en(t1 + MEDIO), (0.0, 0.0));
    }

    #[test]
    fn leaving_the_window_turns_it_off() {
        let t0 = Instant::now();
        let mut v = encendida(viva(), t0);
        let t1 = t0 + ms(500);
        assert_eq!(pulso(&v).en(t1).0, 1.0);
        v.cuadro(t1, mouse::Cursor::Unavailable);
        assert_eq!(pulso(&v).en(t1 + MEDIO).0, 0.0);
    }

    #[test]
    fn a_quick_tap_does_not_jump() {
        let t0 = Instant::now();
        let mut v = encendida(viva(), t0);
        let t1 = t0 + ms(500);
        v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
        v.cuadro(t1, ENCIMA);
        let suelta = t1 + ms(30);
        let antes = escala_en(&v, suelta);
        assert!(ENCOGE_ICONO < antes && antes < 1.0, "{antes}");
        v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), ENCIMA);
        v.cuadro(suelta, ENCIMA);
        let despues = escala_en(&v, suelta);
        assert!((antes - despues).abs() < 1e-5, "{antes} {despues}");
    }

    #[test]
    fn the_sheet_fade_reaches_the_button() {
        let t0 = Instant::now();
        let mut v = encendida(viva().alfa(0.5), t0);
        let p = el_px(&v.pixeles(ENCIMA), FONDO);
        // A la mitad de su hoja: ni al 6 % entero ni sin fondo.
        assert!(is(p, tinta_al(0.5 * FONDO_ENCIMA)), "{p:?}");
        assert!(
            !is(p, tinta_al(FONDO_ENCIMA)) && !is(p, Color::BLACK),
            "{p:?}"
        );
    }

    #[test]
    fn the_pointer_shows_only_where_it_acts() {
        let v = Viva::de(Element::new(viva()), VENTANA);
        assert_eq!(mano(&v, ENCIMA), mouse::Interaction::Pointer);
        assert_eq!(mano(&v, FUERA), mouse::Interaction::default());
    }
}
