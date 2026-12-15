//! Lo común de las hojas como dossier (boceto `panel-proyecto-v2.html`): el rótulo (`.rotulo`), el título de una
//! sección con su raya (`.sec`), los renglones «etiqueta · línea · valor» (`.data`), el kanji apenas visible detrás
//! (`.bk`) y el grabado (`.arte`). Lo usan el resumen del proyecto (`panel_vista.rs`), la hoja de salir y la ficha del
//! agente.
//!
//! Los textos sobre el grabado llevan un halo del color del fondo (`Halo`, Ruling R11): iced no tiene `text-shadow`,
//! así que cada uno se dibuja antes ocho veces en el fondo, corrido 1 px en cada dirección; los valores tenues que caen
//! sobre un grabado, dieciséis, a 1 y 2 px (`con_halo_fuerte`).

use iced::advanced::widget::{Operation, Tree, Widget, operation, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, layout, overlay, renderer, widget};
use iced::gradient::{self, Gradient};
use std::sync::OnceLock;

use iced::widget::canvas::{self, Frame, Geometry};
use iced::widget::image::Handle;
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{canvas as canvas_widget, container, row, space, stack, text};
use iced::{
    Center, Color, Element, Event, Fill, Font, Length, Padding, Pixels, Point, Radians, Rectangle,
    Renderer, Size, Theme, Vector, mouse,
};

use crate::app::Message;
use crate::grabados::{Grabado, TODOS};
use crate::header::{cells, cortar, text_width};
use crate::look::{self, GHOST_FONT, UI_FONT, UI_SIZE, fade};
use crate::tema::Tema;
use crate::tinte::{Forma, Tenida};
use crate::tocable;

/// El rótulo (`.rotulo`).
pub(crate) const ROTULO: f32 = 11.0;
/// El título de una sección (`.sec`: 14 px arriba, 4 abajo, letra de 10.5) y entre él y su raya.
pub(crate) const SEC_TOP: f32 = 14.0;
pub(crate) const SEC_BOTTOM: f32 = 4.0;
pub(crate) const SEC_LABEL: f32 = 10.5;
pub(crate) const SEC_LABEL_H: f32 = 11.0;
const SEC_GAP: f32 = 10.0;
/// Un renglón (`.data`: 6 px arriba y abajo de una línea de 12.5): su etiqueta, su valor, lo que hay entre los tres y
/// lo menos que mide la línea del medio.
pub(crate) const ROW_H: f32 = 25.0;
pub(crate) const LABEL: f32 = 11.0;
pub(crate) const VALOR: f32 = 12.5;
pub(crate) const VALOR_H: f32 = 13.0;
pub(crate) const ROW_GAP: f32 = 12.0;
pub(crate) const LINEA_MIN: f32 = 16.0;
/// Las ocho direcciones en que se corre cada copia del halo, de largo uno: `Halo` las escala por cada `paso` hasta su
/// `alcance`.
const HALO: [(f32, f32); 8] = [
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
    (-1.0, 0.0),
    (1.0, 0.0),
    (-1.0, 1.0),
    (0.0, 1.0),
    (1.0, 1.0),
];

/// El rótulo de una hoja (`.rotulo`): `texto` en mayúsculas de 11 px, en `look::apagado`.
pub(crate) fn rotulo<'a>(texto: String, alpha: f32) -> Element<'a, Message> {
    linea(
        texto.to_uppercase(),
        UI_FONT,
        ROTULO,
        ROTULO,
        look::apagado(),
        alpha,
    )
}

/// El título de una sección y su raya `look::linea_suave` hasta el margen derecho (`.sec`): el título en mayúsculas de
/// 10.5 px. Con `titulo` vacío, solo la raya, como la del resumen.
pub(crate) fn seccion<'a>(titulo: String, alpha: f32) -> Element<'a, Message> {
    let mut r = row![].spacing(SEC_GAP).align_y(Center);
    if !titulo.is_empty() {
        r = r.push(linea(
            titulo.to_uppercase(),
            UI_FONT,
            SEC_LABEL,
            SEC_LABEL_H,
            look::apagado(),
            alpha,
        ));
    }
    container(r.push(raya(Fill, 1.0, fade(look::linea_suave(), alpha))))
        .padding(Padding {
            top: SEC_TOP,
            bottom: SEC_BOTTOM,
            ..Padding::ZERO
        })
        .height(SEC_TOP + SEC_LABEL_H + SEC_BOTTOM)
        .align_y(Center)
        .into()
}

/// `izquierda`, la raya y `derecha` en un renglón de `room` (`.data`).
pub(crate) fn fila<'a>(
    izquierda: impl Into<Element<'a, Message>>,
    derecha: impl Into<Element<'a, Message>>,
    room: f32,
    alpha: f32,
) -> Element<'a, Message> {
    container(
        row![
            izquierda.into(),
            raya(Fill, 1.0, fade(look::linea_suave(), alpha)),
            derecha.into()
        ]
        .spacing(ROW_GAP)
        .align_y(Center),
    )
    .width(room)
    .height(ROW_H)
    .align_y(Center)
    .into()
}

/// La etiqueta y el valor de un renglón de `room`, cortados con «…» para que quepan con la raya entre ellos: el valor
/// se queda entero si deja al menos un tercio del renglón a la etiqueta (o lo que esta mida); si no, se corta él.
/// `advance` es lo que mide una celda de la letra de la interfaz a `UI_SIZE` (`App::ui_advance`).
pub(crate) fn cortados(
    advance: f32,
    (l, l_size): (&str, f32),
    (v, v_size): (&str, f32),
    room: f32,
) -> (String, String) {
    let (la, va) = (advance * l_size / UI_SIZE, advance * v_size / UI_SIZE);
    let libre = room - 2.0 * ROW_GAP - LINEA_MIN;
    let lw = text_width(cells(l), la);
    let valor = cortar(v, va, libre - lw.min(libre / 3.0));
    let label = cortar(l, la, libre - text_width(cells(&valor), va));
    (label, valor)
}

/// Un valor de un renglón en tinta. Con `color`, solo su último tramo « · » va en él: en «3 cambios · PR #43 · CI
/// falla», solo «CI falla» (spec 4.3).
pub(crate) fn valor_con_tono<'a>(
    valor: String,
    color: Option<Color>,
    alpha: f32,
) -> Element<'a, Message> {
    match color {
        None => linea(valor, UI_FONT, VALOR, VALOR_H, look::tinta(), alpha),
        Some(c) => match valor.rsplit_once(" · ") {
            Some((antes, ultimo)) => row![
                linea(
                    format!("{antes} · "),
                    UI_FONT,
                    VALOR,
                    VALOR_H,
                    look::tinta(),
                    alpha
                ),
                linea(ultimo.to_owned(), UI_FONT, VALOR, VALOR_H, c, alpha),
            ]
            .into(),
            None => linea(valor, UI_FONT, VALOR, VALOR_H, c, alpha),
        },
    }
}

/// Un rectángulo liso de `color`.
pub(crate) fn raya<'a>(
    w: impl Into<iced::Length>,
    h: impl Into<iced::Length>,
    color: Color,
) -> Element<'a, Message> {
    container(space())
        .width(w)
        .height(h)
        .style(move |_| container::Style::default().background(color))
        .into()
}

/// Un texto de un renglón en `font` a `size`, con renglón de `alto`, sin partirse, sobre `look::alzado`, con su halo
/// (`con_halo`); los dos, fundidos con `alpha`.
pub(crate) fn linea<'a>(
    content: impl Into<String>,
    font: Font,
    size: f32,
    alto: f32,
    color: Color,
    alpha: f32,
) -> Element<'a, Message> {
    con_halo(
        content.into(),
        font,
        size,
        alto,
        fade(color, alpha),
        fade(look::alzado(), alpha),
    )
}

/// `texto` de un renglón en `font` a `size`, con renglón de `alto`, sin partirse, en `color`, con su halo en `fondo`
/// (`Halo`): 1 px alrededor.
pub(crate) fn con_halo<'a>(
    texto: String,
    font: Font,
    size: f32,
    alto: f32,
    color: Color,
    fondo: Color,
) -> Element<'a, Message> {
    halo_de(texto, font, size, alto, Some(color), fondo, 1)
}

/// Como `con_halo`, con el halo a 1 y 2 px (16 copias): para los valores tenues que caen sobre un grabado (`.encima
/// .v` del boceto), que con el de 1 px bajan a ~2.9:1 en las rayas claras.
pub(crate) fn con_halo_fuerte<'a>(
    texto: String,
    font: Font,
    size: f32,
    alto: f32,
    color: Color,
    fondo: Color,
) -> Element<'a, Message> {
    halo_de(texto, font, size, alto, Some(color), fondo, 2)
}

/// Como `con_halo` (`alcance` 1) o `con_halo_fuerte` (2), pero la letra toma el color del que la contiene: la de un
/// `Tocable`, que cambia con su estado. El halo se queda en `fondo`.
pub(crate) fn con_halo_heredado<'a>(
    texto: String,
    font: Font,
    size: f32,
    alto: f32,
    fondo: Color,
    alcance: u8,
) -> Element<'a, Message> {
    halo_de(texto, font, size, alto, None, fondo, alcance)
}

/// `texto` sobre su halo de `alcance` px, en `color` o, sin él, en el del que lo contiene.
fn halo_de<'a>(
    texto: String,
    font: Font,
    size: f32,
    alto: f32,
    color: Option<Color>,
    fondo: Color,
    alcance: u8,
) -> Element<'a, Message> {
    let mut encima = text(texto.clone())
        .font(font)
        .size(size)
        .line_height(LineHeight::Absolute(alto.into()))
        .wrapping(Wrapping::None);
    if let Some(color) = color {
        encima = encima.color(color);
    }
    let halo = Halo {
        content: texto,
        font,
        size,
        alto,
        color: fondo,
        alcance,
    };
    stack![encima]
        .push_under(canvas_widget(halo).width(Fill).height(Fill))
        .into()
}

/// El halo de un texto (Ruling R11, el `text-shadow` del boceto): el mismo texto en el color del fondo, corrido en las
/// ocho direcciones (`HALO`) a cada px hasta `alcance`, bajo el de verdad. Su marco pasa `alcance` px de la caja del
/// texto para que no se corte.
pub(crate) struct Halo {
    content: String,
    font: Font,
    size: f32,
    alto: f32,
    color: Color,
    alcance: u8,
}

impl canvas::Program<Message> for Halo {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let a = f32::from(self.alcance);
        let mut frame = Frame::with_bounds(
            renderer,
            Rectangle::new(
                Point::new(-a, -a),
                Size::new(bounds.width + 2.0 * a, bounds.height + 2.0 * a),
            ),
        );
        for paso in 1..=self.alcance {
            let paso = f32::from(paso);
            for (dx, dy) in HALO {
                frame.fill_text(canvas::Text {
                    content: self.content.clone(),
                    position: Point::new(dx * paso, dy * paso),
                    color: self.color,
                    size: Pixels(self.size),
                    line_height: LineHeight::Absolute(self.alto.into()),
                    font: self.font,
                    ..canvas::Text::default()
                });
            }
        }
        vec![frame.into_geometry()]
    }
}

/// El kanji `k` detrás del grabado (`.bk`): en `look::kanji_tenue`, opaco, en `[x, y, tamaño]`. Sin kanji, nada.
pub(crate) fn fantasma<'a>(
    k: Option<char>,
    [x, y, size]: [f32; 3],
    alpha: f32,
) -> Element<'a, Message> {
    canvas_widget(Fantasma {
        kanji: k,
        at: Point::new(x, y),
        size,
        color: fade(look::kanji_tenue(), alpha),
    })
    .width(Fill)
    .height(Fill)
    .into()
}

struct Fantasma {
    kanji: Option<char>,
    at: Point,
    size: f32,
    color: Color,
}

impl canvas::Program<Message> for Fantasma {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let Some(k) = self.kanji else {
            return Vec::new();
        };
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_text(canvas::Text {
            content: k.to_string(),
            position: self.at,
            color: self.color,
            size: Pixels(self.size),
            line_height: LineHeight::Relative(1.0),
            font: GHOST_FONT,
            ..canvas::Text::default()
        });
        vec![frame.into_geometry()]
    }
}

/// El grabado `g` en `lugar`, en la tinta del tema y a `opacidad`: un lienzo propio, que lo corta en el borde de la
/// hoja.
pub(crate) fn lamina<'a>(g: Grabado, lugar: Rectangle, opacidad: f32) -> Element<'a, Message> {
    lamina_de(g.handle_en(look::tinta()), lugar, opacidad)
}

/// Como `lamina`, con la imagen `imagen`: la de un grabado ya enmascarado (`enmascarado`).
pub(crate) fn lamina_de<'a>(
    imagen: Handle,
    lugar: Rectangle,
    opacidad: f32,
) -> Element<'a, Message> {
    canvas_widget(Lamina {
        imagen,
        lugar,
        opacidad,
    })
    .width(Fill)
    .height(Fill)
    .into()
}

struct Lamina {
    imagen: Handle,
    lugar: Rectangle,
    opacidad: f32,
}

impl canvas::Program<Message> for Lamina {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.draw_image(
            self.lugar,
            canvas::Image::new(self.imagen.clone()).opacity(self.opacidad),
        );
        vec![frame.into_geometry()]
    }
}

/// El desvanecido de un grabado (la `mask` de `.arte`): arriba llega entero al 18 % de su alto y abajo empieza a irse
/// al 72 %; a la izquierda llega entero al 40 % de su ancho.
const FUNDIDO: [f32; 3] = [0.18, 0.72, 0.40];

/// La `mask` de `.arte` en `(fx, fy)`, en fracciones del ancho y el alto del grabado: la vertical por la horizontal.
pub(crate) fn mascara(fx: f32, fy: f32) -> f32 {
    let [arriba, abajo, izquierda] = FUNDIDO;
    let vertical = if fy < arriba {
        fy / arriba
    } else if fy > abajo {
        (1.0 - fy) / (1.0 - abajo)
    } else {
        1.0
    };
    (vertical * (fx / izquierda).min(1.0)).clamp(0.0, 1.0)
}

/// El grabado `g` en `tinta`, ya con la máscara de `.arte` en su alfa: el boceto la hace con una `mask`, que iced no
/// tiene. Cada uno se enmascara una sola vez, la primera que se pide, y como `Grabado::handle_en` conserva su `Handle`
/// mientras la tinta no cambie.
pub(crate) fn enmascarado(g: Grabado, tinta: Color) -> Handle {
    static FORMAS: [OnceLock<Forma>; TODOS.len()] = [const { OnceLock::new() }; TODOS.len()];
    thread_local! {
        static TENIDOS: [Tenida; TODOS.len()] = Default::default();
    }
    let forma = || FORMAS[g as usize].get_or_init(|| g.forma().con_mascara(mascara));
    TENIDOS.with(|t| t[g as usize].en(tinta, || forma().en(tinta)))
}

/// Lo que se funde con el fondo al pie de un `scrollable` con más que ver abajo.
pub(crate) const DESVANECE: f32 = 24.0;

/// `scroll`, un `scrollable` vertical con la barra oculta, con la pista de que hay más (Ruling R8): mientras abajo queda
/// contenido fuera de la vista, sus últimos `DESVANECE` px se funden con `fondo`. Al llegar al final, o si todo cabe,
/// no se funde nada. Cuánto mide lo de adentro sale del layout del `scrollable`; cuánto se corrió, de su estado, que se
/// lee después de cada evento (`Desvanece::update`) y de cada operación (`Desvanece::operate`, que lo mueve sin evento:
/// `snap_to_end`), y empieza en 0, como el del `scrollable`.
pub(crate) fn desvanece<'a>(
    scroll: impl Into<Element<'a, Message>>,
    fondo: Color,
) -> Element<'a, Message> {
    desvanece_redondo(scroll, fondo, 0.0)
}

/// Como `desvanece`, en una hoja con las esquinas de abajo de este `radio`: lo que se funde no las tapa.
pub(crate) fn desvanece_redondo<'a>(
    scroll: impl Into<Element<'a, Message>>,
    fondo: Color,
    radio: f32,
) -> Element<'a, Message> {
    Element::new(Desvanece {
        scroll: scroll.into(),
        fondo,
        radio,
    })
}

struct Desvanece<'a> {
    scroll: Element<'a, Message>,
    fondo: Color,
    radio: f32,
}

/// Cuánto se corrió el `scrollable`, en px.
struct Corrido(f32);

/// Lee cuánto se corrió el primer `scrollable` que encuentra, sin entrar a lo de adentro.
struct LeeCorrido(Option<f32>);

impl Operation for LeeCorrido {
    fn traverse(&mut self, _operate: &mut dyn FnMut(&mut dyn Operation)) {}

    fn scrollable(
        &mut self,
        _id: Option<&widget::Id>,
        _bounds: Rectangle,
        _content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn operation::Scrollable,
    ) {
        self.0.get_or_insert(translation.y);
    }
}

impl Widget<Message, Theme, Renderer> for Desvanece<'_> {
    fn size(&self) -> Size<Length> {
        self.scroll.as_widget().size()
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Corrido>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Corrido(0.0))
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.scroll)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.scroll));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.scroll
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        self.scroll.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let vista = layout.bounds();
        let Some(adentro) = layout.children().next().map(|l| l.bounds()) else {
            return;
        };
        let corrido = tree.state.downcast_ref::<Corrido>().0;
        if adentro.height - corrido - vista.height <= 0.5 {
            return;
        }
        let alto = DESVANECE.min(vista.height);
        let banda = Rectangle {
            y: vista.y + vista.height - alto,
            height: alto,
            ..vista
        };
        // De negro transparente al fondo, lo de en medio sale más oscuro que los dos: en un tema claro, gris, y en uno
        // oscuro, una banda. En hueso son unos 5 niveles, y se queda como siempre (T6).
        let arriba = if look::tema() == Tema::hueso() {
            Color::TRANSPARENT
        } else {
            fade(self.fondo, 0.0)
        };
        // En una capa aparte, para que quede encima de los textos de adentro.
        renderer.with_layer(banda, |r| {
            r.fill_quad(
                renderer::Quad {
                    bounds: banda,
                    border: iced::border::rounded(iced::border::bottom(self.radio)),
                    ..renderer::Quad::default()
                },
                Gradient::Linear(
                    gradient::Linear::new(Radians(std::f32::consts::PI))
                        .add_stop(0.0, arriba)
                        .add_stop(1.0, self.fondo),
                ),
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
        self.scroll.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let mut lee = LeeCorrido(None);
        self.scroll
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut lee);
        if let Some(y) = lee.0 {
            tree.state.downcast_mut::<Corrido>().0 = y;
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        // Lo que se funde al pie, para que `tocable::muestra` no deje ahí lo enfocado. Antes de su `scrollable`.
        let alto = DESVANECE.min(layout.bounds().height);
        operation.custom(None, layout.bounds(), &mut tocable::FundeAbajo(alto));
        self.scroll
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
        // Una operación puede haberlo movido (`snap_to_end`, `scroll_to`) sin evento: se vuelve a leer.
        let mut lee = LeeCorrido(None);
        self.scroll
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, &mut lee);
        if let Some(y) = lee.0 {
            tree.state.downcast_mut::<Corrido>().0 = y;
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.scroll.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.scroll.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use iced::widget::scrollable::{Direction, Scrollbar};
    use iced::widget::{container, scrollable};
    use iced::{Color, Size};

    use super::*;
    use crate::header::tests::{headless, is, px, render};
    use crate::look::{ALZADO, INK};

    /// El fondo del halo en las pruebas: rojo, para no confundirlo ni con el texto ni con lo de alrededor.
    const FONDO: Color = Color::from_rgb(1.0, 0.0, 0.0);
    const AFUERA: Color = Color::BLACK;
    const LIENZO: Size = Size::new(60.0, 40.0);

    /// La columna más a la izquierda con un px del halo, con «I» dibujada por `dibujar` a 10 px del borde.
    fn primera_columna_del_halo(
        dibujar: fn(String, Font, f32, f32, Color, Color) -> Element<'static, Message>,
    ) -> usize {
        let e = container(dibujar("I".into(), UI_FONT, 20.0, 20.0, INK, FONDO))
            .padding(10)
            .width(Fill)
            .height(Fill)
            .style(|_| container::Style::default().background(AFUERA));
        let pixels = render(e.into(), LIENZO);
        (0..LIENZO.width as usize)
            .find(|&x| {
                (0..LIENZO.height as usize)
                    .any(|y| is(px(&pixels, LIENZO.width, x as f32, y as f32), FONDO))
            })
            .expect("hay halo")
    }

    #[test]
    fn the_masked_engraving_takes_the_ink() {
        use crate::tinte::tests::{decodificado, rgba, tintas};

        let aztlan = crate::tema::tests::tema("aztlan").tinta;
        // Un PNG RGBA y uno con paleta.
        for g in [Grabado::Hoplita, Grabado::Seneca] {
            assert_eq!(tintas(&enmascarado(g, aztlan)), [[0xed, 0xe0, 0xc8]]);
            // Con hueso, los px del PNG con la máscara en su alfa; y en aztlan, la misma forma.
            let (w, h, png) = decodificado(g.png());
            let (hueso, otra) = (rgba(&enmascarado(g, INK)), rgba(&enmascarado(g, aztlan)));
            assert_eq!((hueso.0, hueso.1), (w, h));
            let mut medios = 0;
            for (i, px) in png.chunks_exact(4).enumerate() {
                let (x, y) = (i % w as usize, i / w as usize);
                let m = mascara((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                let a = (f32::from(px[3]) * m).round() as u8;
                let visto = &hueso.2[4 * i..4 * i + 4];
                assert_eq!(visto[3], a, "{g:?} ({x}, {y})");
                assert_eq!(otra.2[4 * i + 3], a, "{g:?} ({x}, {y})");
                // Donde no se ve nada la máscara pudo dejar negro: los px de junto nunca pasan de alfa 1.
                if a != 0 {
                    assert_eq!(visto[..3], px[..3], "{g:?} ({x}, {y})");
                }
                medios += usize::from(!matches!(a, 0 | 255));
            }
            assert!(medios > 1_000, "{g:?}: {medios}");
        }
    }

    #[test]
    fn an_engraving_on_a_sheet_follows_the_theme() {
        // En papel, la tinta es oscura: en hueso casi no se vería.
        let timbre = crate::tema::tests::tema("timbre");
        let _hueso = crate::look::tests::poner(timbre);
        let size = Size::new(140.0, 180.0);
        let hoja = container(lamina(Grabado::Seneca, Rectangle::with_size(size), 1.0))
            .style(move |_| container::Style::default().background(timbre.superficie));
        let pixels = render(hoja.into(), size);
        let oscuros = pixels.chunks_exact(4).filter(|p| p[0] < 100).count();
        assert!(oscuros > 500, "{oscuros}");
    }

    #[test]
    fn the_strong_halo_reaches_two_px() {
        crate::palette::tests::space_mono();
        let uno = primera_columna_del_halo(con_halo);
        let dos = primera_columna_del_halo(con_halo_fuerte);
        assert_eq!(uno, dos + 1, "el halo fuerte llega 1 px más lejos");
    }

    /// `element` dibujado en una ventana de `size` después de la rueda del ratón sobre `sobre`, `dy` px (negativo,
    /// hacia abajo), en el mismo árbol de widgets: así se ve adonde quedó cada `scrollable`.
    pub(crate) fn pinta_tras_rueda(
        mut element: Element<'_, Message>,
        size: Size,
        sobre: Point,
        dy: f32,
    ) -> Vec<u8> {
        use iced::advanced::renderer::{Headless, Style};
        use iced::advanced::{Shell, clipboard};

        let mut renderer = headless();
        let mut tree = Tree::new(element.as_widget());
        let node = element.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        let mut messages = Vec::new();
        element.as_widget_mut().update(
            &mut tree,
            &Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Pixels { x: 0.0, y: dy },
            }),
            Layout::new(&node),
            mouse::Cursor::Available(sobre),
            &renderer,
            &mut clipboard::Null,
            &mut Shell::new(&mut messages),
            &Rectangle::with_size(size),
        );
        element.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Style::default(),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(size),
        );
        Headless::screenshot(
            &mut renderer,
            iced::Size::new(size.width as u32, size.height as u32),
            1.0,
            Color::BLACK,
        )
    }

    /// Si el px se ve como `color`, con 6 de tolerancia por canal.
    pub(crate) fn casi(p: [u8; 3], color: Color) -> bool {
        let [r, g, b, _] = color.into_rgba8();
        p.iter().zip([r, g, b]).all(|(&a, b)| a.abs_diff(b) <= 6)
    }

    /// Una vista de 100 × 100 sobre `ALZADO`, con un bloque `INK` de `alto` px que se desplaza adentro.
    fn bloque<'a>(alto: f32) -> Element<'a, Message> {
        let lleno = container(space())
            .width(100.0)
            .height(alto)
            .style(|_| container::Style::default().background(INK));
        container(desvanece(
            scrollable(lleno)
                .direction(Direction::Vertical(Scrollbar::hidden()))
                .height(Fill),
            ALZADO,
        ))
        .width(100.0)
        .height(100.0)
        .style(|_| container::Style::default().background(ALZADO))
        .into()
    }

    const VISTA: Size = Size::new(100.0, 100.0);

    #[test]
    fn the_bottom_fades_while_there_is_more_below() {
        // Al empezar, con 200 px más abajo: el último renglón de la vista ya es el fondo, y arriba de la franja, tinta.
        let pixels = render(bloque(300.0), VISTA);
        let en = |pixels: &[u8], y: f32| px(pixels, VISTA.width, 50.0, y);
        assert!(casi(en(&pixels, 99.0), ALZADO), "{:?}", en(&pixels, 99.0));
        assert!(is(en(&pixels, 100.0 - DESVANECE - 1.0), INK));
        // A media franja, entre los dos.
        let medio = en(&pixels, 100.0 - DESVANECE / 2.0);
        assert!(!casi(medio, ALZADO) && !casi(medio, INK), "{medio:?}");
        // Corrido hasta el final ya no hay más que ver: nada se funde.
        let sobre = Point::new(50.0, 50.0);
        let al_final = pinta_tras_rueda(bloque(300.0), VISTA, sobre, -1e6);
        assert!(is(en(&al_final, 99.0), INK), "{:?}", en(&al_final, 99.0));
        // A medio camino, todavía hay más: se funde.
        let a_medias = pinta_tras_rueda(bloque(300.0), VISTA, sobre, -100.0);
        assert!(casi(en(&a_medias, 99.0), ALZADO));
    }

    #[test]
    fn the_fade_leaves_no_shadow() {
        // Con lo de adentro ya del color de la hoja, la franja no se nota: ni en un tema claro ni en uno oscuro.
        for tema in ["timbre", "aztlan"].map(crate::tema::tests::tema) {
            let _hueso = crate::look::tests::poner(tema);
            let vacio = scrollable(space().width(100.0).height(300.0))
                .direction(Direction::Vertical(Scrollbar::hidden()))
                .height(Fill);
            let hoja = container(desvanece(vacio, look::alzado()))
                .style(move |_| container::Style::default().background(tema.superficie));
            let pixels = render(hoja.into(), VISTA);
            for y in 0..100 {
                let p = px(&pixels, VISTA.width, 50.0, y as f32);
                assert!(is(p, tema.superficie), "{y}: {p:?}");
            }
        }
    }

    #[test]
    fn a_scroll_by_operation_clears_the_fade() {
        // `snap_to_end` lleva el `scrollable` al final sin evento (como lo deja `App::scroll_sheet`): ya no se funde.
        use iced::advanced::renderer::{Headless, Style};
        use iced::advanced::widget::operation::black_box;
        use iced::advanced::widget::operation::scrollable::{RelativeOffset, snap_to};

        let id = widget::Id::new("dossier.prueba");
        let lleno = container(space())
            .width(100.0)
            .height(300.0)
            .style(|_| container::Style::default().background(INK));
        let mut e: Element<'_, Message> = container(desvanece(
            scrollable(lleno)
                .id(id.clone())
                .direction(Direction::Vertical(Scrollbar::hidden()))
                .height(Fill),
            ALZADO,
        ))
        .width(100.0)
        .height(100.0)
        .into();
        let mut renderer = headless();
        let mut tree = Tree::new(e.as_widget());
        let node = e.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, VISTA),
        );
        let mut fin = snap_to::<()>(
            id,
            RelativeOffset {
                x: None,
                y: Some(1.0),
            },
        );
        e.as_widget_mut().operate(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &mut black_box(&mut fin),
        );
        e.as_widget().draw(
            &tree,
            &mut renderer,
            &Theme::Dark,
            &Style::default(),
            Layout::new(&node),
            mouse::Cursor::Unavailable,
            &Rectangle::with_size(VISTA),
        );
        let pixels =
            Headless::screenshot(&mut renderer, iced::Size::new(100, 100), 1.0, Color::BLACK);
        let abajo = px(&pixels, VISTA.width, 50.0, 99.0);
        assert!(is(abajo, INK), "{abajo:?}");
    }

    #[test]
    fn nothing_fades_when_everything_fits() {
        // Justo del alto de la vista, y más chico: todo cabe.
        for alto in [100.0, 60.0] {
            let pixels = render(bloque(alto), VISTA);
            let abajo = px(&pixels, VISTA.width, 50.0, alto - 1.0);
            assert!(is(abajo, INK), "{alto}: {abajo:?}");
        }
    }
}
