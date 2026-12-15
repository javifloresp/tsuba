//! La paleta de ⌘K: un campo a un cuarto del alto del cuerpo que encuentra paneles y acciones (`finder`), con hasta
//! `PALETTE_ROWS` renglones debajo. ↑ y ↓ eligen y dan la vuelta; Enter lleva al panel o corre la acción, y la cierra.

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::text::{IntoFragment, Span, Text, Wrapping};
use iced::widget::{column, container, operation, rich_text, row, span, text, text_input};
use iced::{Background, Border, Center, Color, Element, Fill, Font, Task};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Message};
use crate::finder::{Does, Entry, Found, find};
use crate::frame::contains;
use crate::grid::PaneId;
use crate::layers::{Layer, sheet};
use crate::layout::Rect;
use crate::look::{self, UI_FONT, UI_SIZE, fade};

/// El ancho de la paleta.
pub const PALETTE_W: f32 = 520.0;
/// Los renglones que se ven a la vez; con más, la lista corre para que se vea el elegido.
pub const PALETTE_ROWS: usize = 9;
/// El alto del campo y de cada renglón.
pub const ROW_H: f32 = 28.0;
/// El `text_input` de la paleta.
pub const PALETTE: &str = "tsuba.palette";
/// El margen del texto a los lados de cada renglón.
const PAD: f32 = 12.0;
/// Lo que dice el campo vacío.
const PLACEHOLDER: &str = "buscar";
/// El renglón cuando lo pedido no está en ninguna entrada.
const NOTHING: &str = "nada coincide";

/// Lo que se busca y lo que se encontró. Se queda al cerrar la paleta, para dibujarla mientras se funde.
#[derive(Default)]
pub struct Palette {
    pub asked: String,
    /// El renglón elegido, en `found`.
    pub chosen: usize,
    /// Las entradas del buscador, armadas al abrir (una consulta al sistema por panel): cada tecla solo vuelve a
    /// buscar en ellas.
    entries: Vec<Entry>,
    /// Lo que encuentra `asked` en `entries`.
    pub found: Vec<Found>,
}

impl Palette {
    /// Sin nada pedido: todas las entradas, en su orden.
    fn new(entries: Vec<Entry>) -> Palette {
        Palette {
            found: find(&entries, ""),
            entries,
            ..Palette::default()
        }
    }
}

/// Dónde empieza la paleta: a un cuarto del alto del cuerpo.
fn top(body: Rect) -> f32 {
    (body.y + body.h / 4.0).round()
}

/// Cuántos renglones se ven con `found` encontradas: hasta `PALETTE_ROWS`, uno («nada coincide») si no hay ninguna, y
/// solo los que caben entre el campo y el fondo del cuerpo. Así la hoja no llega al fondo de la ventana, donde `pin`
/// la encogería por lo que le falta subir.
pub fn rows(found: usize, body: Rect) -> usize {
    let room = body.y + body.h - top(body) - ROW_H - 2.0;
    let fit = (room / ROW_H).floor().max(0.0) as usize;
    found.clamp(1, PALETTE_ROWS).min(fit)
}

/// La hoja de la paleta en px lógicos de la ventana, ya en su lugar: centrada en el cuerpo, con el campo y `rows`
/// renglones, más el borde de 1 px arriba y abajo.
pub fn palette_rect(body: Rect, rows: usize) -> Rect {
    let w = PALETTE_W.min(body.w);
    Rect {
        x: (body.x + (body.w - w) / 2.0).round(),
        y: top(body),
        w,
        h: ROW_H * (rows + 1) as f32 + 2.0,
    }
}

/// El primer renglón que se ve: la lista corre lo justo para que se vea el elegido.
fn first(chosen: usize, rows: usize) -> usize {
    (chosen + 1).saturating_sub(rows)
}

/// El título en tramos, cada uno con si lleva letras pedidas (`marks`, índices de `char`). Va por grafemas: el acento
/// combinante de un título en NFD se marca con su letra.
fn runs<'t>(title: &'t str, marks: &[usize]) -> Vec<(&'t str, bool)> {
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    let mut at = 0;
    for (byte, grapheme) in title.grapheme_indices(true) {
        let chars = grapheme.chars().count();
        let marked = (at..at + chars).any(|c| marks.contains(&c));
        at += chars;
        let end = byte + grapheme.len();
        match runs.last_mut() {
            Some((_, last_end, m)) if *m == marked => *last_end = end,
            _ => runs.push((byte, end, marked)),
        }
    }
    runs.into_iter()
        .map(|(start, end, marked)| (&title[start..end], marked))
        .collect()
}

/// ↑, ↓ y Enter sin modificadores, mientras la paleta está arriba. Enter llega por aquí solo si el campo no tiene el
/// foco: si lo tiene, se lo queda (`on_submit`).
pub fn palette_key(key: &Key, modifiers: Modifiers) -> Option<Message> {
    if !modifiers.is_empty() {
        return None;
    }
    match key {
        Key::Named(Named::ArrowUp) => Some(Message::PaletteMove(-1)),
        Key::Named(Named::ArrowDown) => Some(Message::PaletteMove(1)),
        Key::Named(Named::Enter) => Some(Message::PaletteChoose),
        _ => None,
    }
}

/// La paleta en `body` con lo que encontró (`found`), su fundido (`alpha`, `rise`) y el avance de la letra de la
/// interfaz. Abierta (`open`) lleva el campo; la que se va lo dibuja como texto, sin un campo que se quede con el foco
/// (y con un Esc que debe llegar al PTY) mientras se funde.
pub fn palette<'a>(
    p: &'a Palette,
    found: &'a [Found],
    body: Rect,
    alpha: f32,
    rise: f32,
    advance: f32,
    open: bool,
) -> Element<'a, Message> {
    let (ink, dim) = (fade(look::tinta(), alpha), fade(look::tenue(), alpha));
    let field: Element<'a, Message> = if open {
        text_input(PLACEHOLDER, &p.asked)
            .id(PALETTE)
            .on_input(Message::PaletteInput)
            .on_paste(Message::PalettePaste)
            .on_submit(Message::PaletteChoose)
            .font(UI_FONT)
            .size(UI_SIZE)
            .padding(0)
            .style(move |_, _| text_input::Style {
                background: Background::Color(Color::TRANSPARENT),
                border: Border::default(),
                icon: dim,
                placeholder: dim,
                value: ink,
                selection: fade(look::oxido(), alpha),
            })
            .into()
    } else if p.asked.is_empty() {
        line(PLACEHOLDER, dim).into()
    } else {
        line(p.asked.as_str(), ink).into()
    };
    let shown = rows(found.len(), body);
    let mut list = column![band(field, None)];
    if found.is_empty() && shown > 0 {
        list = list.push(band(line(NOTHING, dim), None));
    }
    for (i, f) in found
        .iter()
        .enumerate()
        .skip(first(p.chosen, shown))
        .take(shown)
    {
        let fill = (i == p.chosen).then(|| fade(look::linea_suave(), alpha));
        list = list.push(band(found_row(f, alpha, advance), fill));
    }
    // El margen de 1 px deja ver el borde de la hoja junto al renglón elegido.
    sheet(
        container(list).padding(1),
        palette_rect(body, shown),
        alpha,
        rise,
        open,
    )
}

/// Un renglón de `ROW_H` con su margen a los lados, el contenido centrado en alto, y el fondo `fill` si lleva.
fn band<'a>(content: impl Into<Element<'a, Message>>, fill: Option<Color>) -> Element<'a, Message> {
    container(content)
        .width(Fill)
        .height(ROW_H)
        .padding([0.0, PAD])
        .align_y(Center)
        .clip(true)
        .style(move |_| container::Style {
            background: fill.map(Background::Color),
            ..container::Style::default()
        })
        .into()
}

/// Una línea en la letra de la interfaz, sin partirse.
fn line<'a>(content: impl IntoFragment<'a>, color: Color) -> Text<'a> {
    text(content)
        .font(UI_FONT)
        .size(UI_SIZE)
        .wrapping(Wrapping::None)
        .color(color)
}

/// Lo que dice un renglón: el título con las letras pedidas en tinta y las demás en tenue, el detalle en tenue y,
/// a la derecha, la nota. Entre uno y otro, dos celdas.
fn found_row<'a>(f: &'a Found, alpha: f32, advance: f32) -> Element<'a, Message> {
    let (ink, dim) = (fade(look::tinta(), alpha), fade(look::tenue(), alpha));
    let spans: Vec<Span<'a, (), Font>> = runs(&f.entry.title, &f.marks)
        .into_iter()
        .map(|(part, marked)| span(part).color(if marked { ink } else { dim }))
        .collect();
    let title = rich_text(spans)
        .font(UI_FONT)
        .size(UI_SIZE)
        .wrapping(Wrapping::None);
    let gap = 2.0 * advance;
    let mut left = row![title].spacing(gap);
    if !f.entry.detail.is_empty() {
        left = left.push(line(f.entry.detail.as_str(), dim));
    }
    let note = line(f.entry.note.as_str(), dim).width(f.entry.note.width() as f32 * advance);
    row![container(left).width(Fill).clip(true), note]
        .spacing(gap)
        .align_y(Center)
        .into()
}

impl App {
    /// ⌘K: abre la paleta vacía, con las entradas del buscador de este momento y el foco en su campo; si ya está
    /// arriba, la cierra. El foco se pide siempre, también al volver a abrir la que se iba: su campo es otro widget
    /// (la que se va no lo lleva, `palette`).
    pub(crate) fn toggle_palette(&mut self) -> Task<Message> {
        if self.palette_open() {
            self.layers.close(self.now);
            return Task::none();
        }
        self.palette = Palette::new(self.finder_entries());
        self.layers.open(Layer::Palette, self.now);
        operation::focus(PALETTE)
    }

    fn palette_open(&self) -> bool {
        self.layers.top() == Some(&Layer::Palette)
    }

    /// Lo escrito: vuelve a buscar en las entradas de cuando se abrió y elige el primero.
    pub(crate) fn palette_input(&mut self, asked: String) {
        if !self.palette_open() {
            return;
        }
        let p = &mut self.palette;
        p.found = find(&p.entries, &asked);
        p.asked = asked;
        p.chosen = 0;
    }

    /// Elige el renglón `step` más abajo (arriba si es negativo), dando la vuelta.
    pub(crate) fn palette_move(&mut self, step: i32) {
        let n = self.palette.found.len();
        if !self.palette_open() || n == 0 {
            return;
        }
        let p = &mut self.palette;
        p.chosen = (p.chosen as i64 + i64::from(step)).rem_euclid(n as i64) as usize;
    }

    /// Cierra la paleta y hace lo del renglón elegido: va a su panel o corre su acción como si se hubiera tecleado.
    /// Sin renglón (nada coincide), no hace nada y la paleta sigue abierta.
    ///
    /// Con ⌘, Alt o Ctrl apretados no elige: el campo dispara su `on_submit` con cualquier Enter (iced_widget 0.14.2,
    /// text_input.rs:1051), y Alt+Enter es dividir, que llega aparte como atajo (`input::field_shortcut`, Ruling R12).
    pub(crate) fn palette_choose(&mut self) -> Task<Message> {
        let m = self.modifiers;
        if !self.palette_open() || m.logo() || m.alt() || m.control() {
            return Task::none();
        }
        let Some(does) = self.palette.found.get(self.palette.chosen) else {
            return Task::none();
        };
        let does = does.entry.does.clone();
        self.layers.close(self.now);
        match does {
            Does::Pane(id) => {
                self.go_to(id);
                Task::none()
            }
            Does::Act(action) => self.action(action),
            Does::NombreYCara(id) => self.editar_proyecto(id),
        }
    }

    /// Va a la pestaña de `id` y le da el foco; si el panel ya se cerró, nada.
    pub(crate) fn go_to(&mut self, id: PaneId) {
        let Some(t) = self.tabs.iter().position(|t| t.root.leaves().contains(&id)) else {
            return;
        };
        let tab = &mut self.tabs[t];
        if tab.focus != id {
            tab.focus = id;
            tab.zoom = false;
        }
        // Si es de otro proyecto, la fila cambia a él, y como se pidió, se toca en la lista.
        let otro = self.tabs[t].proyecto != self.proyecto_activo;
        self.activar(t);
        if otro {
            let id = self.proyecto_activo.clone();
            self.tocar(&id, None);
        }
    }

    /// La hoja de la paleta en px lógicos de la ventana, con los renglones que se ven.
    pub(crate) fn palette_rect(&self) -> Rect {
        let body = self.body();
        palette_rect(body, rows(self.palette.found.len(), body))
    }

    /// El `text_input` suelta el foco con un clic fuera de él, también en los renglones de la paleta: ahí se le
    /// devuelve, para que lo que se escriba siga llegando a la paleta. En el campo no: el clic pone el cursor.
    pub(crate) fn keep_palette_focus(&self) -> Task<Message> {
        let at = self.palette_rect();
        let rows = Rect {
            y: at.y + 1.0 + ROW_H,
            h: at.h - 1.0 - ROW_H,
            ..at
        };
        if self.palette_open() && contains(&rows, self.pointer) {
            operation::focus(PALETTE)
        } else {
            Task::none()
        }
    }

    /// La paleta en el instante del último cuadro.
    pub(crate) fn palette_view(&self) -> Element<'_, Message> {
        let layer = Layer::Palette;
        palette(
            &self.palette,
            &self.palette.found,
            self.body(),
            self.layers.alpha(&layer, self.now),
            self.layers.rise(&layer, self.now, self.reducir),
            self.ui_advance,
            self.palette_open(),
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Instant;

    use iced::advanced::clipboard::{Clipboard, Kind};
    use iced::advanced::layout::Limits;
    use iced::advanced::widget::operation::{Operation, Outcome, TextInput, black_box, focusable};
    use iced::advanced::widget::{Id, Tree};
    use iced::advanced::{Layout, Shell};
    use iced::keyboard::key::{Code, Physical};
    use iced::keyboard::{self, Location};
    use iced::window::RedrawRequest;
    use iced::{Point, Rectangle, Renderer, Size, event, mouse, window};
    use tsuba_term::Cmd;

    use super::*;
    use crate::bindings::{Action, Bindings, Os};
    use crate::finder::{Group, name};
    use crate::header::tests::{headless, render, render_en};
    use crate::input::{por_ventana, runtime_event};
    use crate::layout::Dir;
    use crate::look::LENTO;
    use crate::tab_life::tests::with_tabs;
    use crate::tabs::{RENAME, Tab};

    fn press(key: Key, code: Code, modifiers: Modifiers) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    /// El atajo de buscar: Cmd+K en la Mac y Ctrl+Shift+P en Linux.
    fn find_key(os: Os) -> Message {
        Message::Key(match os {
            Os::Mac => press(Key::Character("k".into()), Code::KeyK, Modifiers::LOGO),
            Os::Linux => press(
                Key::Character("p".into()),
                Code::KeyP,
                Modifiers::CTRL | Modifiers::SHIFT,
            ),
        })
    }

    /// Abre la paleta con su atajo y suelta los modificadores, como al teclearlo.
    fn open(app: &mut App) -> Task<Message> {
        let task = app.update(find_key(app.os));
        let _ = app.update(Message::Key(keyboard::Event::ModifiersChanged(
            Modifiers::empty(),
        )));
        task
    }

    fn named(key: Named, code: Code) -> Message {
        Message::Key(press(Key::Named(key), code, Modifiers::empty()))
    }

    /// Las teclas que recibió `pane`.
    fn keys(app: &App, pane: PaneId) -> usize {
        app.sent
            .borrow()
            .iter()
            .filter(|(id, c)| *id == pane && matches!(c, Cmd::Key(_)))
            .count()
    }

    /// Tres acciones, para una paleta de tres renglones.
    fn three() -> Vec<Entry> {
        [
            ("uno", Action::Zoom),
            ("dos", Action::Copy),
            ("tres", Action::Paste),
        ]
        .into_iter()
        .map(|(title, action)| Entry {
            group: Group::Actions,
            title: title.into(),
            detail: String::new(),
            note: "Alt+A Z".into(),
            does: Does::Act(action),
        })
        .collect()
    }

    /// Un portapapeles en memoria.
    struct Board(String);

    impl Clipboard for Board {
        fn read(&self, _: Kind) -> Option<String> {
            Some(self.0.clone())
        }

        fn write(&mut self, _: Kind, contents: String) {
            self.0 = contents;
        }
    }

    /// La interfaz de una app sin ventana, como la arma iced: su árbol de estado vive entre vistas (`Tree::diff`), y
    /// sobre él corren las operaciones y los eventos.
    pub(crate) struct Ui {
        ventana: window::Id,
        tree: Tree,
        renderer: Renderer,
        board: Board,
        /// Dónde está el ratón para los widgets: donde lo dejó el último `CursorMoved`.
        cursor: mouse::Cursor,
    }

    impl Ui {
        pub(crate) fn new(app: &App) -> Ui {
            Ui::de(app, app.window_id.expect("la principal"))
        }

        /// La de la ventana `ventana`.
        pub(crate) fn de(app: &App, ventana: window::Id) -> Ui {
            Ui {
                ventana,
                tree: Tree::new(app.ventana(ventana).as_widget()),
                renderer: headless(),
                board: Board(String::new()),
                cursor: mouse::Cursor::Unavailable,
            }
        }

        /// Lo que tendrá el portapapeles para el siguiente pegado.
        pub(crate) fn copiar(&mut self, texto: &str) {
            self.board.0 = texto.to_owned();
        }

        /// Lo que mide su ventana.
        fn tamano(&self, app: &App) -> Size {
            if app.ajustes.ventana == Some(self.ventana) {
                app.ajustes.tamano
            } else {
                app.window
            }
        }

        /// Un cuadro en `t`, como lo manda iced a cada widget (y sus mensajes a la app): lo que piden para el siguiente.
        pub(crate) fn cuadro(&mut self, app: &mut App, t: Instant) -> RedrawRequest {
            let event = iced::Event::Window(window::Event::RedrawRequested(t));
            let mut messages = Vec::new();
            let (size, cursor) = (self.tamano(app), self.cursor);
            let pide = self.with(app, |element, tree, layout, renderer, board| {
                let mut shell = Shell::new(&mut messages);
                element.as_widget_mut().update(
                    tree,
                    &event,
                    layout,
                    cursor,
                    renderer,
                    board,
                    &mut shell,
                    &Rectangle::with_size(size),
                );
                shell.redraw_request()
            });
            for message in messages {
                let _ = app.update(message);
            }
            pide
        }

        /// Lo que dibuja la vista de ahora con el estado de su árbol: lo encendido o elegido a medio camino.
        pub(crate) fn pixeles(&mut self, app: &App) -> Vec<u8> {
            let size = self.tamano(app);
            render_en(&mut self.tree, app.ventana(self.ventana), size)
        }

        /// La vista de ahora, dispuesta sobre el árbol.
        fn with<R>(
            &mut self,
            app: &App,
            f: impl FnOnce(&mut Element<'_, Message>, &mut Tree, Layout<'_>, &Renderer, &mut Board) -> R,
        ) -> R {
            let mut element = app.ventana(self.ventana);
            let size = self.tamano(app);
            self.tree.diff(element.as_widget());
            let node = element.as_widget_mut().layout(
                &mut self.tree,
                &self.renderer,
                &Limits::new(Size::ZERO, size),
            );
            f(
                &mut element,
                &mut self.tree,
                Layout::new(&node),
                &self.renderer,
                &mut self.board,
            )
        }

        pub(crate) fn run<T>(&mut self, app: &App, operation: &mut dyn Operation<T>) -> Outcome<T> {
            self.with(app, |element, tree, layout, renderer, _| {
                element
                    .as_widget_mut()
                    .operate(tree, layout, renderer, &mut black_box(operation));
            });
            operation.finish()
        }

        /// Corre sobre la interfaz las operaciones que pide `task`: un foco, un desplazamiento. Como iced, vuelve a
        /// correr lo que una operación encadena (`Outcome::Chain`: Tab cuenta y luego enfoca).
        pub(crate) fn hace(&mut self, app: &App, task: Task<Message>) {
            for hace in crate::ajustes::tests::acciones(task) {
                if let iced_runtime::Action::Widget(mut op) = hace {
                    while let Outcome::Chain(sigue) = self.run(app, op.as_mut()) {
                        op = sigue;
                    }
                }
            }
        }

        /// Cuántos campos de texto hay: lo que se queda con lo que se escribe. Los `Tocable` también se enfocan (con
        /// Tab), pero no se quedan con las letras.
        fn campos(&mut self, app: &App) -> usize {
            struct Campos(usize);
            impl Operation<usize> for Campos {
                fn text_input(&mut self, _: Option<&Id>, _: Rectangle, _: &mut dyn TextInput) {
                    self.0 += 1;
                }

                fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<usize>)) {
                    operate(self);
                }

                fn finish(&self) -> Outcome<usize> {
                    Outcome::Some(self.0)
                }
            }
            match self.run(app, &mut Campos(0)) {
                Outcome::Some(n) => n,
                _ => 0,
            }
        }

        /// Le da el foco al campo `field`, como la operación que pide la app; si su campo lo tiene.
        pub(crate) fn focus(&mut self, app: &App, field: &'static str) -> bool {
            self.run(app, &mut focusable::focus::<()>(Id::new(field)));
            self.focused(app, field)
        }

        /// Si el campo `field` tiene el foco.
        pub(crate) fn focused(&mut self, app: &App, field: &'static str) -> bool {
            matches!(
                self.run(app, &mut focusable::is_focused(Id::new(field))),
                Outcome::Some(true)
            )
        }

        /// Un evento del ratón como lo reparte iced: primero a los widgets bajo el cursor, y sus mensajes a la app; luego
        /// a `runtime_event`, con lo que dijeron los widgets.
        pub(crate) fn mouse(&mut self, app: &mut App, ev: mouse::Event) {
            if let mouse::Event::CursorMoved { position } = ev {
                self.cursor = mouse::Cursor::Available(position);
            }
            let event = iced::Event::Mouse(ev);
            let mut messages = Vec::new();
            let (window, cursor) = (app.window, self.cursor);
            let status = self.with(app, |element, tree, layout, renderer, board| {
                let mut shell = Shell::new(&mut messages);
                element.as_widget_mut().update(
                    tree,
                    &event,
                    layout,
                    cursor,
                    renderer,
                    board,
                    &mut shell,
                    &Rectangle::with_size(window),
                );
                shell.event_status()
            });
            for message in messages {
                let _ = app.update(message);
            }
            if let Some(message) = runtime_event(event, status, window::Id::unique()) {
                let _ = app.update(message);
            }
        }

        /// Un clic izquierdo en `at`: llega, aprieta y suelta.
        pub(crate) fn click(&mut self, app: &mut App, at: Point) {
            self.mouse(app, mouse::Event::CursorMoved { position: at });
            self.mouse(app, mouse::Event::ButtonPressed(mouse::Button::Left));
            self.mouse(app, mouse::Event::ButtonReleased(mouse::Button::Left));
        }

        /// Una tecla como la reparte iced: primero a los widgets, y sus mensajes a la app; luego a `por_ventana`, con lo
        /// que dijeron los widgets.
        pub(crate) fn send(&mut self, app: &mut App, ev: keyboard::Event) {
            let _ = self.pide(app, ev);
        }

        /// Como `send`, con lo que la app pide a cambio.
        fn pide(&mut self, app: &mut App, ev: keyboard::Event) -> Task<Message> {
            let event = iced::Event::Keyboard(ev);
            let mut messages = Vec::new();
            let window = app.window;
            let status = self.with(app, |element, tree, layout, renderer, board| {
                let mut shell = Shell::new(&mut messages);
                element.as_widget_mut().update(
                    tree,
                    &event,
                    layout,
                    mouse::Cursor::Unavailable,
                    renderer,
                    board,
                    &mut shell,
                    &Rectangle::with_size(window),
                );
                shell.event_status()
            });
            let messages = messages
                .into_iter()
                .chain(por_ventana(event, status, self.ventana));
            let pedidos: Vec<_> = messages.map(|m| app.update(m)).collect();
            Task::batch(pedidos)
        }

        /// `send`, y además corre en los widgets lo que la app pide, como dar el foco.
        pub(crate) fn teclea(&mut self, app: &mut App, ev: keyboard::Event) {
            for hace in crate::ajustes::tests::acciones(self.pide(app, ev)) {
                if let iced_runtime::Action::Widget(mut op) = hace {
                    self.run(app, op.as_mut());
                }
            }
        }
    }

    #[test]
    fn going_to_another_project_touches_it() {
        use crate::proyecto::ProyectoId;
        use crate::tab_life::tests::with_projects;

        let a = ProyectoId::Repo("/x/a".into());
        let b = ProyectoId::Repo("/x/b".into());
        let mut app = with_projects(&[("a1", &a), ("b1", &b)], 0);
        app.proyectos.tocar(&a, None, 10);
        app.proyectos.tocar(&b, None, 20);
        let usado = |app: &App, id: &ProyectoId| {
            app.proyectos
                .todos
                .iter()
                .find(|p| &p.id == id)
                .unwrap()
                .usado
        };
        // Un panel del mismo proyecto no cuenta como un cambio; uno de otro, sí: es un cambio pedido.
        app.go_to(100);
        assert_eq!(usado(&app, &a), 10);
        app.go_to(101);
        assert_eq!(app.proyecto_activo, b);
        assert!(usado(&app, &b) > 20);
    }

    #[test]
    fn find_opens_the_palette_and_focuses_it() {
        let mut app = with_tabs(&["a", "b"], 0);
        app.palette.asked = "lo de antes".into();
        let task = open(&mut app);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        assert_eq!(app.palette.asked, "");
        assert_eq!(app.palette.chosen, 0);
        // La lista, en el orden de `finder_entries`.
        let listed: Vec<_> = app.palette.found.iter().map(|f| f.entry.clone()).collect();
        assert_eq!(listed, app.finder_entries());
        // Pide el foco, y ese foco cae en el campo, el único campo que hay.
        assert!(task.units() > 0);
        let mut ui = Ui::new(&app);
        assert_eq!(ui.campos(&app), 1);
        assert!(ui.focus(&app, PALETTE));
        // Otra vez el atajo la cierra.
        let _ = open(&mut app);
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn arrows_wrap_and_typing_resets() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let _ = open(&mut app);
        app.palette = Palette::new(three());
        let _ = app.update(Message::PaletteMove(-1));
        assert_eq!(app.palette.chosen, 2);
        let _ = app.update(Message::PaletteMove(1));
        assert_eq!(app.palette.chosen, 0);
        // Con las flechas, igual; y no llegan al PTY.
        let _ = app.update(named(Named::ArrowDown, Code::ArrowDown));
        let _ = app.update(named(Named::ArrowDown, Code::ArrowDown));
        assert_eq!(app.palette.chosen, 2);
        let _ = app.update(named(Named::ArrowDown, Code::ArrowDown));
        assert_eq!(app.palette.chosen, 0);
        let _ = app.update(named(Named::ArrowUp, Code::ArrowUp));
        assert_eq!(app.palette.chosen, 2);
        assert_eq!(keys(&app, pane), 0);
        // Escribir filtra y vuelve al primero.
        let _ = app.update(Message::PaletteInput("s".into()));
        assert_eq!(app.palette.chosen, 0);
        let titles: Vec<_> = app
            .palette
            .found
            .iter()
            .map(|f| f.entry.title.as_str())
            .collect();
        assert_eq!(titles, ["dos", "tres"]);
        // Sin nada encontrado, moverse no hace nada.
        let _ = app.update(Message::PaletteInput("zz".into()));
        let _ = app.update(Message::PaletteMove(1));
        assert_eq!(app.palette.chosen, 0);
        // Y Enter sin renglón no hace nada: la paleta sigue arriba.
        let _ = app.update(Message::PaletteChoose);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
    }

    /// Elige en la paleta abierta la entrada que hace `does`.
    fn choose(app: &mut App, does: Does) -> Task<Message> {
        let i = app
            .palette
            .found
            .iter()
            .position(|f| f.entry.does == does)
            .expect("está en la paleta");
        app.palette.chosen = i;
        app.update(Message::PaletteChoose)
    }

    #[test]
    fn choosing_a_pane_goes_to_its_tab() {
        let mut app = with_tabs(&["a", "b", "c"], 0);
        // La tercera con dos paneles, el zoom en el de su foco.
        app.tabs[2].root.split(102, Dir::Right, 200);
        app.tabs[2].zoom = true;
        let _ = open(&mut app);
        // Por Enter, como llega del teclado si el campo no tiene el foco.
        let i = app
            .palette
            .found
            .iter()
            .position(|f| f.entry.does == Does::Pane(200))
            .expect("está en la paleta");
        app.palette.chosen = i;
        let _ = app.update(named(Named::Enter, Code::Enter));
        assert_eq!(app.active, 2);
        assert_eq!(app.tabs[2].focus, 200);
        assert!(!app.tabs[2].zoom, "el zoom era de otro panel");
        assert_eq!(app.focused, Some(200));
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn choosing_a_closed_pane_does_nothing() {
        let mut app = with_tabs(&["a", "b", "c"], 1);
        let _ = open(&mut app);
        // Con la paleta abierta, la tercera pestaña se cierra (su shell salió).
        app.close(102);
        assert_eq!(app.tabs.len(), 2);
        let _ = choose(&mut app, Does::Pane(102));
        assert_eq!(app.active, 1);
        assert_eq!(app.focused, Some(101));
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn choosing_an_action_runs_it() {
        let mut app = with_tabs(&["a", "b"], 0);
        let _ = open(&mut app);
        let _ = app.update(Message::PaletteInput("siguiente".into()));
        assert_eq!(
            app.palette.found[0].entry.title,
            name(Action::NextTab, "es")
        );
        let _ = app.update(Message::PaletteChoose);
        assert_eq!(app.active, 1);
        assert_eq!(app.layers.top(), None);

        // «Pestaña nueva» corre `new_tab`: en las pruebas no hay PTY, y lo dice.
        let _ = open(&mut app);
        let _ = app.update(Message::PaletteInput("nueva".into()));
        let _ = app.update(Message::PaletteChoose);
        assert!(
            app.info
                .as_ref()
                .is_some_and(|i| i.text.starts_with("no se pudo abrir la shell")),
            "{:?}",
            app.info.as_ref().map(|i| &i.text)
        );

        // Nombrar la pestaña: la paleta se cierra y el campo del nombre pide el foco.
        let _ = open(&mut app);
        let task = choose(&mut app, Does::Act(Action::RenameTab));
        assert_eq!(app.layers.top(), None);
        assert_eq!(app.renaming, Some((1, "b".to_owned())));
        assert!(task.units() > 0);
    }

    #[test]
    fn typing_searches_the_entries_from_opening() {
        let mut app = with_tabs(&["a"], 0);
        let _ = open(&mut app);
        let opened = app.palette.found.len();
        // Una pestaña que llega con la paleta abierta no entra: las entradas se armaron al abrir.
        let mut otra = Tab::new(300, crate::proyecto::ProyectoId::Sueltas);
        otra.name = Some("otra".into());
        app.tabs.push(otra);
        let _ = app.update(Message::PaletteInput(String::new()));
        assert_eq!(app.palette.found.len(), opened);
    }

    #[test]
    fn escape_right_after_closing_reaches_the_pty() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let _ = open(&mut app);
        assert_eq!(Ui::new(&app).campos(&app), 1);
        let _ = choose(&mut app, Does::Pane(pane));
        // Se sigue viendo mientras se funde, pero ya sin campo: nada se queda con el Esc.
        assert!(app.layers.visible(app.now).contains(&Layer::Palette));
        assert_eq!(Ui::new(&app).campos(&app), 0);
        let esc = press(Key::Named(Named::Escape), Code::Escape, Modifiers::empty());
        let _ = app.update(Message::Key(esc));
        assert_eq!(keys(&app, pane), 1);
    }

    #[test]
    fn reopening_a_leaving_palette_focuses_it() {
        let mut app = with_tabs(&["a"], 0);
        let _ = open(&mut app);
        let _ = app.update(Message::PaletteInput("x".into()));
        let _ = app.update(Message::CloseLayer);
        assert_eq!(Ui::new(&app).campos(&app), 0);
        // Antes de que termine de irse.
        let task = open(&mut app);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        assert_eq!(app.palette.asked, "");
        assert!(task.units() > 0);
        let mut ui = Ui::new(&app);
        assert_eq!(ui.campos(&app), 1);
        assert!(ui.focus(&app, PALETTE));
    }

    #[test]
    fn a_click_on_the_rows_gives_the_field_its_focus_back() {
        let mut app = with_tabs(&["a"], 0);
        let _ = open(&mut app);
        let at = app.palette_rect();
        let press_at = |app: &mut App, p: Point| {
            let _ = app.update(Message::Pointer(
                mouse::Event::CursorMoved { position: p },
                event::Status::Ignored,
            ));
            app.update(Message::Pointer(
                mouse::Event::ButtonPressed(mouse::Button::Left),
                event::Status::Captured,
            ))
        };
        let in_rows = press_at(&mut app, Point::new(at.x + 40.0, at.y + 2.0 * ROW_H));
        assert!(in_rows.units() > 0);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        // En el campo, el clic es suyo.
        let in_field = press_at(&mut app, Point::new(at.x + 40.0, at.y + ROW_H / 2.0));
        assert_eq!(in_field.units(), 0);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
    }

    /// Si algún px de `[x, x + w) × [y, y + h)` tiene un canal de más de `over`.
    fn above(pixels: &[u8], width: f32, (x, y, w, h): (f32, f32, f32, f32), over: u8) -> bool {
        let width = width as usize;
        (y as usize..(y + h) as usize).any(|row| {
            (x as usize..(x + w) as usize).any(|col| {
                let at = (row * width + col) * 4;
                pixels[at..at + 3].iter().any(|&c| c > over)
            })
        })
    }

    /// Space Mono en las fuentes de iced, como `main.rs` se la da a la app: así cada letra cae en su celda.
    pub(crate) fn space_mono() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            iced::advanced::graphics::text::font_system()
                .write()
                .expect("las fuentes de iced")
                .load_font(std::borrow::Cow::Borrowed(crate::look::SPACE_MONO));
        });
    }

    /// Space Grotesk, normal y negrita, en las fuentes de iced, como `main.rs` se las da a la app.
    pub(crate) fn space_grotesk() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let mut fonts = iced::advanced::graphics::text::font_system()
                .write()
                .expect("las fuentes de iced");
            for bytes in [crate::look::SPACE_GROTESK, crate::look::SPACE_GROTESK_BOLD] {
                fonts.load_font(std::borrow::Cow::Borrowed(bytes));
            }
        });
    }

    /// Fraunces, derecha y cursiva, en las fuentes de iced, como `main.rs` se las da a la app.
    pub(crate) fn fraunces() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            let mut fonts = iced::advanced::graphics::text::font_system()
                .write()
                .expect("las fuentes de iced");
            for bytes in [crate::look::FRAUNCES, crate::look::FRAUNCES_ITALIC] {
                fonts.load_font(std::borrow::Cow::Borrowed(bytes));
            }
        });
    }

    #[test]
    fn the_palette_draws_rows() {
        space_mono();
        // La ventana de `with_tabs`.
        let size = Size::new(1200.0, 800.0);
        let w = size.width;
        let mut app = with_tabs(&["uno"], 0);
        let _ = open(&mut app);
        app.palette = Palette::new(three());
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.palette_rect();
        assert_eq!(at.h, ROW_H * 4.0 + 2.0);
        // El renglón `i` (0 es el campo), por dentro del margen.
        let row = |i: usize| {
            (
                at.x + PAD,
                at.y + 1.0 + ROW_H * i as f32 + 4.0,
                at.w - 2.0 * PAD,
                ROW_H - 8.0,
            )
        };
        let pixels = render(app.view(), size);
        // Tinta (más de 60: ni la placa ni la línea suave) en el campo y en los tres renglones.
        for i in 0..=3 {
            assert!(above(&pixels, w, row(i), 60), "renglón {i} vacío");
        }
        // Y nada debajo de la hoja.
        assert!(!above(
            &pixels,
            w,
            (at.x, at.y + at.h + 2.0, at.w, ROW_H),
            60
        ));
        // El borde, a los lados.
        assert!(above(&pixels, w, (at.x, at.y + 10.0, 1.0, 20.0), 60));
        assert!(above(
            &pixels,
            w,
            (at.x + at.w - 1.0, at.y + 10.0, 1.0, 20.0),
            60
        ));
        // Sin nada pedido, los títulos van en tenue (nada más claro que él).
        assert!(!above(&pixels, w, row(1), 140));

        // Con «o», «dos» primero (su «o» va antes) y elegido, luego «uno»: solo la «o» de cada uno sale en tinta.
        let _ = app.update(Message::PaletteInput("o".into()));
        let titles: Vec<_> = app
            .palette
            .found
            .iter()
            .map(|f| f.entry.title.as_str())
            .collect();
        assert_eq!(titles, ["dos", "uno"]);
        let at = app.palette_rect();
        let pixels = render(app.view(), size);
        let advance = app.ui_advance;
        // La celda de la letra `c` del renglón `i`, un px adentro de cada lado.
        let cell = |i: usize, c: usize| {
            (
                at.x + 1.0 + PAD + advance * c as f32 + 1.0,
                at.y + 1.0 + ROW_H * i as f32 + 4.0,
                advance - 2.0,
                ROW_H - 8.0,
            )
        };
        assert!(above(&pixels, w, cell(1, 1), 140), "la «o» de «dos»");
        assert!(!above(&pixels, w, cell(1, 0), 140), "la «d»");
        assert!(!above(&pixels, w, cell(1, 2), 140), "la «s»");
        assert!(above(&pixels, w, cell(2, 2), 140), "la «o» de «uno»");
        assert!(!above(&pixels, w, cell(2, 0), 140), "la «u»");
        assert!(!above(&pixels, w, cell(2, 1), 140), "la «n»");
        // El elegido lleva su fondo: a media hoja, donde no hay letras, es más claro que el de abajo.
        let back = |i: usize| {
            let (x, y) = (
                at.x + at.w / 2.0,
                at.y + 1.0 + ROW_H * i as f32 + ROW_H / 2.0,
            );
            pixels[(y as usize * w as usize + x as usize) * 4]
        };
        assert!(back(1) > back(2) + 10, "{} contra {}", back(1), back(2));
    }

    /// Lo que da la Mac al teclear `c` con `modifiers`: el texto es la letra, también con ⌘ (winit 0.30.13,
    /// macos/event.rs:109-117, y iced_winit 0.14.1, conversion.rs:249-263).
    fn typed(c: &str, code: Code, modifiers: Modifiers) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: Key::Character(c.into()),
            modified_key: Key::Character(c.into()),
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: Some(c.into()),
            repeat: false,
        }
    }

    /// Una app con los atajos de la Mac.
    fn mac(names: &[&str]) -> App {
        let mut app = with_tabs(names, 0);
        app.os = Os::Mac;
        app.bindings = Bindings::new(Os::Mac);
        app
    }

    /// Una app con los atajos de la Mac y la paleta abierta, con el foco en su campo.
    fn mac_palette(names: &[&str]) -> (App, Ui) {
        let mut app = mac(names);
        let _ = open(&mut app);
        let mut ui = Ui::new(&app);
        assert!(ui.focus(&app, PALETTE));
        (app, ui)
    }

    /// Todo lo que recibieron los paneles, sin el foco.
    fn to_panes(app: &App) -> usize {
        app.sent
            .borrow()
            .iter()
            .filter(|(_, c)| !matches!(c, Cmd::Focus(_)))
            .count()
    }

    /// Si el último aviso dice que se intentó abrir una shell: en las pruebas no hay PTY.
    fn tried_a_shell(app: &App) -> bool {
        app.info
            .as_ref()
            .is_some_and(|i| i.text.starts_with("no se pudo abrir la shell"))
    }

    #[test]
    fn a_cmd_shortcut_in_the_field_runs_and_types_nothing() {
        let (mut app, mut ui) = mac_palette(&["a", "b"]);
        ui.send(&mut app, keyboard::Event::ModifiersChanged(Modifiers::LOGO));
        // ⌘2 lleva a la segunda pestaña, sin «2» en el campo; la paleta sigue (Ruling R6).
        ui.send(&mut app, typed("2", Code::Digit2, Modifiers::LOGO));
        assert_eq!(app.palette.asked, "");
        assert_eq!(app.active, 1);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        // ⌘T abre una pestaña.
        ui.send(&mut app, typed("t", Code::KeyT, Modifiers::LOGO));
        assert_eq!(app.palette.asked, "");
        assert!(tried_a_shell(&app));
        // ⌘K la cierra.
        ui.send(&mut app, typed("k", Code::KeyK, Modifiers::LOGO));
        assert_eq!(app.palette.asked, "");
        assert_eq!(app.layers.top(), None);
        assert_eq!(to_panes(&app), 0);
    }

    #[test]
    fn plugin_shortcuts_in_the_field_type_nothing() {
        use tsuba_plugin::{FromPlugin, ToPlugin, VERSION};

        let (mut app, mut ui) = mac_palette(&["a"]);
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Hello {
                version: VERSION,
                name: "agentes".into(),
                shortcuts: vec!["agent-panel".into(), "usage".into()],
            },
        ));
        // ⌘J y ⌘⇧U con el campo enfocado: el campo escribiría su letra; no queda nada y el atajo llega al plugin.
        ui.send(&mut app, keyboard::Event::ModifiersChanged(Modifiers::LOGO));
        ui.send(&mut app, typed("j", Code::KeyJ, Modifiers::LOGO));
        let cmd_shift = Modifiers::LOGO | Modifiers::SHIFT;
        ui.send(&mut app, keyboard::Event::ModifiersChanged(cmd_shift));
        ui.send(&mut app, typed("U", Code::KeyU, cmd_shift));
        assert_eq!(app.palette.asked, "");
        let names: Vec<String> = app
            .plugins
            .sent
            .borrow()
            .iter()
            .filter_map(|(_, m)| match m {
                ToPlugin::Shortcut { name } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["agent-panel", "usage"]);
        assert_eq!(to_panes(&app), 0);
    }

    #[test]
    fn choosing_settings_or_github_does_what_its_key_does() {
        use tsuba_plugin::{FromPlugin, ToPlugin, VERSION};

        let repo = crate::proyecto::ProyectoId::Repo("/x/tsuba".into());
        let mut app = crate::tab_life::tests::with_projects(&[("a", &repo)], 0);
        app.proyectos.conocer(&repo, Some("ana/tsuba".into()));
        let _ = app.update(Message::Plugin(
            "github".into(),
            FromPlugin::Hello {
                version: VERSION,
                name: "github".into(),
                shortcuts: vec!["github-prs".into(), "github-issues".into()],
            },
        ));
        // Las de GitHub: el mismo `shortcut` que su atajo, solo al plugin que lo atiende.
        for (action, atajo) in [
            (Action::GithubPrs, "github-prs"),
            (Action::GithubIssues, "github-issues"),
        ] {
            app.plugins.sent.borrow_mut().clear();
            let _ = open(&mut app);
            let _ = choose(&mut app, Does::Act(action));
            assert_eq!(
                *app.plugins.sent.borrow(),
                [(
                    Some("github".into()),
                    ToPlugin::Shortcut { name: atajo.into() }
                )]
            );
        }
        // Ajustes abre su ventana, como Cmd+,.
        assert_eq!(app.ajustes.ventana, None);
        let _ = open(&mut app);
        let task = choose(&mut app, Does::Act(Action::Ajustes));
        let _ = crate::ajustes::tests::hasta_abrir(&mut app, task);
        assert!(app.ajustes.ventana.is_some());
    }

    #[test]
    fn cmd_edits_stay_in_the_field() {
        let (mut app, mut ui) = mac_palette(&["a"]);
        ui.board = Board("pega".into());
        // `COMMAND`: ⌘ en la Mac, Ctrl en Linux; son las teclas del campo en cada una.
        ui.send(
            &mut app,
            keyboard::Event::ModifiersChanged(Modifiers::COMMAND),
        );
        ui.send(&mut app, typed("v", Code::KeyV, Modifiers::COMMAND));
        assert_eq!(app.palette.asked, "pega");
        // Seleccionar todo y cortar sí borran.
        ui.send(&mut app, typed("a", Code::KeyA, Modifiers::COMMAND));
        ui.send(&mut app, typed("x", Code::KeyX, Modifiers::COMMAND));
        assert_eq!(app.palette.asked, "");
        assert_eq!(ui.board.0, "pega");
        // Y nada de eso llegó al panel (Ruling R6): ni el pegado, ni seleccionar todo, ni copiar.
        assert_eq!(to_panes(&app), 0);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
    }

    #[test]
    fn alt_enter_in_the_field_splits_and_does_not_choose() {
        let (mut app, mut ui) = mac_palette(&["a", "b"]);
        let i = app
            .palette
            .found
            .iter()
            .position(|f| f.entry.does == Does::Pane(101))
            .expect("está en la paleta");
        app.palette.chosen = i;
        ui.send(&mut app, keyboard::Event::ModifiersChanged(Modifiers::ALT));
        let alt_enter = keyboard::Event::KeyPressed {
            key: Key::Named(Named::Enter),
            modified_key: Key::Named(Named::Enter),
            physical_key: Physical::Code(Code::Enter),
            location: Location::Standard,
            modifiers: Modifiers::ALT,
            text: Some("\r".into()),
            repeat: false,
        };
        ui.send(&mut app, alt_enter);
        // No eligió la segunda pestaña: dividió el panel (sin PTY, lo dice) y la paleta sigue arriba.
        assert_eq!(app.active, 0);
        assert!(tried_a_shell(&app));
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
    }

    #[test]
    fn the_rename_field_ignores_cmd_letters() {
        let mut app = mac(&["a"]);
        let _ = app.action(Action::RenameTab);
        let mut ui = Ui::new(&app);
        assert!(ui.focus(&app, RENAME));
        ui.send(&mut app, keyboard::Event::ModifiersChanged(Modifiers::LOGO));
        ui.send(&mut app, typed("k", Code::KeyK, Modifiers::LOGO));
        assert_eq!(app.renaming, Some((0, "a".to_owned())));
        assert_eq!(app.layers.top(), None);
        // Cortar sí borra.
        ui.send(
            &mut app,
            keyboard::Event::ModifiersChanged(Modifiers::COMMAND),
        );
        ui.send(&mut app, typed("a", Code::KeyA, Modifiers::COMMAND));
        ui.send(&mut app, typed("x", Code::KeyX, Modifiers::COMMAND));
        assert_eq!(app.renaming, Some((0, String::new())));
        assert_eq!(to_panes(&app), 0);
    }

    #[test]
    fn the_palette_keeps_its_focus_when_a_layer_below_leaves() {
        // La vista previa se va debajo de la paleta: la pila de iced reparte el estado por posición, y la paleta
        // baja un lugar y toma el de la vista previa (Ruling R17).
        use crate::preview::tests::{press as click, scratch, with_row};
        use tsuba_term::{Mods, MouseAction};
        let dir = scratch("below-palette");
        let mut app = with_row("a.rs", &dir);
        app.os = Os::Mac;
        app.bindings = Bindings::new(Os::Mac);
        let _ = app.update(click((0, 0), Mods(Mods::SUPER), MouseAction::Press));
        let _ = app.update(click((0, 0), Mods(Mods::SUPER), MouseAction::Release));
        assert!(matches!(app.layers.top(), Some(Layer::Preview(_))));
        let mut ui = Ui::new(&app);
        let _ = open(&mut app);
        assert_eq!(app.layers.top(), Some(&Layer::Palette));
        assert!(ui.focus(&app, PALETTE));
        let task = app.update(Message::Frame(
            app.now + LENTO + std::time::Duration::from_millis(1),
        ));
        assert_eq!(app.layers.visible(app.now), [Layer::Palette]);
        // Lo que hace iced con la tarea: si pide el foco, se lo da al campo.
        if task.units() > 0 {
            ui.focus(&app, PALETTE);
        }
        ui.send(&mut app, typed("x", Code::KeyX, Modifiers::empty()));
        assert_eq!(app.palette.asked, "x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn alt_enter_in_the_rename_field_only_saves() {
        // M1: como en el plan 2, Alt+Enter al renombrar guarda el nombre y no divide el panel.
        let mut app = mac(&["a"]);
        let _ = app.action(Action::RenameTab);
        let mut ui = Ui::new(&app);
        assert!(ui.focus(&app, RENAME));
        let _ = app.update(Message::RenameInput("api".into()));
        ui.send(&mut app, keyboard::Event::ModifiersChanged(Modifiers::ALT));
        ui.send(
            &mut app,
            keyboard::Event::KeyPressed {
                key: Key::Named(Named::Enter),
                modified_key: Key::Named(Named::Enter),
                physical_key: Physical::Code(Code::Enter),
                location: Location::Standard,
                modifiers: Modifiers::ALT,
                text: Some("\r".into()),
                repeat: false,
            },
        );
        assert_eq!(app.renaming, None);
        assert_eq!(app.tabs[0].name.as_deref(), Some("api"));
        assert!(!tried_a_shell(&app), "dividió el panel");
        assert_eq!(app.tabs[0].root.leaves().len(), 1);
        assert_eq!(to_panes(&app), 0);
    }

    #[test]
    fn choosing_paste_pastes_into_the_pane() {
        let mut app = with_tabs(&["a"], 0);
        let pane = app.focused.expect("panel con foco");
        let _ = open(&mut app);
        let task = choose(&mut app, Does::Act(Action::Paste));
        assert_eq!(app.layers.top(), None);
        assert!(task.units() > 0, "lee el portapapeles");
        // Lo leído llega ya sin la paleta: se pega.
        let _ = app.update(Message::Pasted(Some("ls".into())));
        let pasted = app
            .sent
            .borrow()
            .iter()
            .any(|(id, c)| *id == pane && matches!(c, Cmd::Paste { text, .. } if text == "ls"));
        assert!(pasted);
    }

    #[test]
    fn nothing_matches_says_so() {
        let size = Size::new(1200.0, 800.0);
        let mut app = with_tabs(&["uno"], 0);
        let _ = open(&mut app);
        let _ = app.update(Message::PaletteInput("qqqq".into()));
        assert!(app.palette.found.is_empty());
        let _ = app.update(Message::Frame(app.now + LENTO));
        let at = app.palette_rect();
        assert_eq!(at.h, ROW_H * 2.0 + 2.0);
        let pixels = render(app.view(), size);
        let second = (
            at.x + PAD,
            at.y + 1.0 + ROW_H + 4.0,
            at.w - 2.0 * PAD,
            ROW_H - 8.0,
        );
        assert!(above(&pixels, size.width, second, 60));
    }

    #[test]
    fn the_chosen_row_stays_in_sight() {
        assert_eq!(first(0, 9), 0);
        assert_eq!(first(8, 9), 0);
        assert_eq!(first(9, 9), 1);
        // Desde el primero, ↑ da la vuelta al último de 25: la lista corre hasta él.
        assert_eq!(first(24, 9), 16);
        assert_eq!(first(3, 0), 4);
    }

    #[test]
    fn the_palette_fits_in_the_body() {
        let body = |h: f32| Rect {
            x: 86.0,
            y: 59.0,
            w: 1000.0,
            h,
        };
        // Con lugar, nueve renglones, a un cuarto del alto y centrada.
        let roomy = body(700.0);
        assert_eq!(rows(25, roomy), PALETTE_ROWS);
        assert_eq!(rows(3, roomy), 3);
        assert_eq!(rows(0, roomy), 1);
        let at = palette_rect(roomy, rows(25, roomy));
        assert_eq!(at.y, (59.0f32 + 175.0).round());
        assert_eq!(at.x + at.w / 2.0, roomy.x + roomy.w / 2.0);
        // Con poco alto, menos renglones: nunca pasa del fondo del cuerpo, así que con lo que sube al entrar
        // (`LAYER_RISE`, menos que el pie) tampoco del fondo de la ventana, donde `pin` la encogería.
        for h in (0..700).step_by(7) {
            let b = body(h as f32);
            let at = palette_rect(b, rows(25, b));
            if rows(25, b) > 0 {
                assert!(at.y + at.h <= b.y + b.h, "alto {h}: {at:?}");
            }
        }
        const { assert!(crate::look::LAYER_RISE < crate::chrome::FOOT) };
        // Más angosto que la paleta: del ancho del cuerpo.
        let narrow = Rect { w: 300.0, ..roomy };
        assert_eq!(palette_rect(narrow, 1).w, 300.0);
    }

    #[test]
    fn a_combining_accent_goes_with_its_letter() {
        assert_eq!(
            runs("Porter", &[0, 2, 3]),
            [("P", true), ("o", false), ("rt", true), ("er", false)]
        );
        assert_eq!(runs("uno", &[]), [("uno", false)]);
        // «Pestaña» en NFD: la «n» y su tilde combinante son un solo tramo marcado.
        let nfd = "Pestan\u{303}a";
        let marks = letters(nfd, "pestana");
        assert_eq!(marks, [0, 1, 2, 3, 4, 5, 7]);
        assert_eq!(runs(nfd, &marks), [(nfd, true)]);
        // Solo la «n»: la tilde va con ella.
        assert_eq!(
            runs(nfd, &[5]),
            [("Pesta", false), ("n\u{303}", true), ("a", false)]
        );
    }

    fn letters(text: &str, asked: &str) -> Vec<usize> {
        crate::finder::letters_in_order(text, asked).expect("está")
    }
}
