//! A dónde va el enlace que tiene el mouse encima: su dirección, abajo a la izquierda de la terminal, como en un navegador.
//! El texto de un enlace de Markdown puede decir una cosa y llevar a otra (Javier, 12-dic).

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, clipboard, layout, overlay, renderer};
use iced::widget::{container, text};
use iced::{
    Background, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse,
};

use crate::app::Message;
use crate::chrome::{FOOT, RAIL};
use crate::look::{self, UI_FONT};

/// Lo que se separa del riel y de la barra de abajo.
const MARGEN: f32 = 8.0;
const LETRA: f32 = 11.0;
const PAD: [f32; 2] = [6.0, 9.0];
const RADIO: f32 = 6.0;
/// Lo más largo que se dice de una dirección: el principio, que es donde está el sitio.
const MAX: usize = 100;

/// `parrafo`, un `rich_text` con enlaces que manda `Message::Enlace`, con la dirección del que tenga el mouse encima.
pub fn con_destino<'a>(parrafo: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Destino(parrafo.into()))
}

struct Destino<'a>(Element<'a, Message>);

#[derive(Default)]
struct Estado {
    /// La dirección que se ve, y con qué se dibuja.
    url: Option<String>,
    etiqueta: Option<(Element<'static, Message>, Tree)>,
    /// Con el botón apretado no se pregunta: ese clic es de la persona.
    apretado: bool,
}

/// `url` como se dice: sin lo que no se ve o cambia el orden de las letras, que podría disfrazar el sitio.
fn dicho(url: &str) -> String {
    let limpia = |c: char| {
        if c.is_ascii() || c.is_alphanumeric() {
            c
        } else {
            '\u{fffd}'
        }
    };
    let mut dice: String = url.chars().take(MAX).map(limpia).collect();
    if url.chars().count() > MAX {
        dice.push('…');
    }
    dice
}

fn etiqueta(url: &str) -> Element<'static, Message> {
    container(
        text(dicho(url))
            .font(UI_FONT)
            .size(LETRA)
            .color(look::tinta()),
    )
    .padding(PAD)
    .style(|_| container::Style {
        background: Some(Background::Color(look::alzado())),
        border: iced::Border {
            color: look::borde(),
            width: 1.0,
            radius: RADIO.into(),
        },
        ..container::Style::default()
    })
    .into()
}

impl Destino<'_> {
    /// La dirección del enlace bajo `cursor`. iced sabe cuál es pero no lo dice: se le hace un clic de mentira, que no sale
    /// de aquí, y se lee a dónde iba.
    fn bajo(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        viewport: &Rectangle,
    ) -> Option<String> {
        let parrafo = self.0.as_widget_mut();
        if parrafo.mouse_interaction(tree, layout, cursor, viewport, renderer)
            != mouse::Interaction::Pointer
        {
            return None;
        }
        let mut mensajes = Vec::new();
        for clic in [
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            parrafo.update(
                tree,
                &Event::Mouse(clic),
                layout,
                cursor,
                renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut mensajes),
                viewport,
            );
        }
        mensajes.into_iter().find_map(|m| match m {
            Message::Enlace(url) => Some(url.to_string()),
            _ => None,
        })
    }
}

impl Widget<Message, Theme, Renderer> for Destino<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Estado>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Estado::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn size(&self) -> Size<Length> {
        self.0.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.0
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.0
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        let hijo = &mut tree.children[0];
        self.0.as_widget_mut().update(
            hijo, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
        let estado = tree.state.downcast_mut::<Estado>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                estado.apretado = true;
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                estado.apretado = false;
            }
            _ => {}
        }
        if estado.apretado {
            return;
        }
        let url = self.bajo(hijo, layout, cursor, renderer, viewport);
        if estado.url != url {
            estado.etiqueta = url.as_deref().map(|url| {
                let etiqueta = etiqueta(url);
                let tree = Tree::new(&etiqueta);
                (etiqueta, tree)
            });
            estado.url = url;
            shell.invalidate_layout();
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.0.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.0
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        _: Layout<'b>,
        _: &Renderer,
        _: &Rectangle,
        _: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let estado = tree.state.downcast_mut::<Estado>();
        let (etiqueta, tree) = estado.etiqueta.as_mut()?;
        Some(overlay::Element::new(Box::new(Abajo { etiqueta, tree })))
    }
}

/// La etiqueta en su lugar, encima de todo.
struct Abajo<'b> {
    etiqueta: &'b mut Element<'static, Message>,
    tree: &'b mut Tree,
}

impl overlay::Overlay<Message, Theme, Renderer> for Abajo<'_> {
    fn layout(&mut self, renderer: &Renderer, ventana: Size) -> layout::Node {
        let x = RAIL + MARGEN;
        let lugar = Size::new((ventana.width - x - MARGEN).max(0.0), ventana.height);
        let node = self.etiqueta.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, lugar),
        );
        let y = (ventana.height - FOOT - MARGEN - node.size().height).max(0.0);
        node.move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.etiqueta.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::layout::Limits;
    use iced::window;

    use super::*;
    use crate::header::tests::headless;
    use crate::md;

    const VENTANA: Size = Size::new(800.0, 600.0);

    /// La dirección que se ve tras cada evento con el cursor en su punto, sobre `texto`, y los mensajes que salieron.
    fn tras(texto: &str, eventos: &[(mouse::Event, Point)]) -> (Vec<Option<String>>, Vec<Message>) {
        crate::palette::tests::space_mono();
        let items = md::leer(texto);
        let mut vista = md::ver(&items, 600.0, UI_FONT, 1.0, false, true);
        let renderer = headless();
        let mut tree = Tree::new(vista.as_widget());
        let node =
            vista
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, VENTANA));
        let (mut dicen, mut mensajes) = (Vec::new(), Vec::new());
        for (evento, p) in eventos {
            // Como en la app: tras cada evento llega un cuadro.
            let cuadro = window::Event::RedrawRequested(std::time::Instant::now());
            for evento in [Event::Mouse(*evento), Event::Window(cuadro)] {
                vista.as_widget_mut().update(
                    &mut tree,
                    &evento,
                    Layout::new(&node),
                    mouse::Cursor::Available(*p),
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut mensajes),
                    &Rectangle::with_size(VENTANA),
                );
            }
            dicen.push(busca(&tree));
            // Se dibuja abajo a la izquierda, dentro de la ventana.
            let encima = vista.as_widget_mut().overlay(
                &mut tree,
                Layout::new(&node),
                &renderer,
                &Rectangle::with_size(VENTANA),
                Vector::ZERO,
            );
            assert_eq!(encima.is_some(), dicen.last().unwrap().is_some());
            if let Some(mut encima) = encima {
                let at = encima.as_overlay_mut().layout(&renderer, VENTANA);
                let at = at.children().first().unwrap_or(&at).bounds();
                assert_eq!(at.x, RAIL + MARGEN);
                assert_eq!(at.y + at.height, VENTANA.height - FOOT - MARGEN);
                assert!(at.x + at.width <= VENTANA.width, "{at:?}");
            }
        }
        (dicen, mensajes)
    }

    fn busca(tree: &Tree) -> Option<String> {
        if tree.tag == tree::Tag::of::<Estado>()
            && let Some(url) = &tree.state.downcast_ref::<Estado>().url
        {
            return Some(url.clone());
        }
        tree.children.iter().find_map(busca)
    }

    fn a(x: f32) -> (mouse::Event, Point) {
        let p = Point::new(x, 12.0);
        (mouse::Event::CursorMoved { position: p }, p)
    }

    #[test]
    fn hovering_a_link_says_where_it_goes() {
        let texto = "[https://github.com](https://otro.dev) y más texto";
        let (dicen, mensajes) = tras(texto, &[a(20.0), a(320.0), a(20.0)]);
        let otro = Some("https://otro.dev".to_owned());
        assert_eq!(dicen, [otro.clone(), None, otro]);
        // Preguntar no abre nada.
        assert!(mensajes.is_empty(), "{mensajes:?}");
    }

    #[test]
    fn a_real_click_still_opens_once() {
        let p = Point::new(20.0, 12.0);
        let clic = [
            a(20.0),
            (mouse::Event::ButtonPressed(mouse::Button::Left), p),
            (mouse::Event::ButtonReleased(mouse::Button::Left), p),
        ];
        let (_, mensajes) = tras("[un enlace largo](https://x.dev)", &clic);
        assert!(
            matches!(&mensajes[..], [Message::Enlace(url)] if url == "https://x.dev"),
            "{mensajes:?}"
        );
    }

    #[test]
    fn a_long_or_odd_address_shows_its_site() {
        let largo = format!("https://x.dev/{}", "a".repeat(300));
        assert!(dicho(&largo).starts_with("https://x.dev/a"));
        assert_eq!(dicho(&largo).chars().count(), MAX + 1);
        // U+202E voltea lo que sigue: se ve que hay algo raro.
        assert_eq!(
            dicho("https://x.dev/\u{202e}moc"),
            "https://x.dev/\u{fffd}moc"
        );
        assert_eq!(
            tras(&format!("[un enlace largo]({largo})"), &[a(20.0)]).0,
            [Some(largo)]
        );
    }
}
