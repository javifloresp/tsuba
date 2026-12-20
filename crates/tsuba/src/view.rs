//! Lo que se dibuja: la placa debajo de todo, los paneles con los divisores encima, el riel, la barra de abajo
//! (`status.rs`), el encabezado con la marca y las fichas con el estado de sus agentes y la marca «NUEVO», el aviso al
//! volver y las capas.

use iced::widget::{canvas, container, pin, shader, space, stack};
use iced::{Element, Fill, Padding, Point};
use tsuba_plugin::RunState;

use crate::ajustes;
use crate::app::{App, Message};
use crate::bindings::Os;
use crate::brillo::Tinta;
use crate::cajon::carpeta;
use crate::chrome::{BAR, FOOT};
use crate::dividers::Dividers;
use crate::frame::{self, Plate};
use crate::grid::{GridView, PaneId};
use crate::header::{self, Gone, Growth, HeaderState, Layout};
use crate::idioma::t;
use crate::keys::mods;
use crate::layers::Layer;
use crate::layout::{Dir, Rect};
use crate::look;
use crate::paths::Direccion;
use crate::proyecto::ProyectoId;
use crate::rail;
use crate::status::{self, NoticeKind, Pie};
use crate::tabs::{Tab, folder_name, tab_label};
use crate::vistazo::Mira;

/// El título de la ventana principal.
pub const TITULO: &str = "Tsuba";

impl App {
    /// Lo que se dibuja en la ventana `id`: la de ajustes, la de la pila de avisos o la principal.
    pub fn ventana(&self, id: iced::window::Id) -> Element<'_, Message> {
        if self.avisos_ventana == Some(id) {
            return self.vista_de_avisos();
        }
        if self.ajustes.ventana == Some(id) {
            return ajustes::vista(
                &self.ajustes,
                self.now,
                self.ui_advance,
                self.lang,
                self.reducir,
                ajustes::Propio {
                    opacidad: self.opacity,
                    desenfoque: (self.os == Os::Mac).then_some(self.blur),
                    rejilla: crate::preview::grid_font(&self.family),
                    rejilla_avance: crate::font::advance(&self.family, 1.0),
                    tamano: self.font_size,
                    renglon: self.min_cell().1,
                    os: self.os,
                    github: self.plugins.atiende("github-prs"),
                },
            );
        }
        self.view()
    }

    /// El título de la ventana `id`. El de la principal decide en la Mac qué clics arrastran (`input::watch_presses`).
    /// El de ajustes, «Ajustes» o «Settings», es lo que hace flotar esa ventana en Hyprland (`scripts/linux/tsuba.conf`).
    pub fn titulo(&self, id: iced::window::Id) -> String {
        if self.ajustes.ventana == Some(id) {
            return crate::idioma::t(self.lang, "ajustes").to_owned();
        }
        if self.avisos_ventana == Some(id) {
            return crate::avisos::ventana::TITULO.to_owned();
        }
        TITULO.to_owned()
    }

    /// Todo en el instante del último cuadro (`App::now`): las fichas que nacen o se van y la pastilla.
    pub fn view(&self) -> Element<'_, Message> {
        // La fila es la del proyecto activo: sus índices son los de `visibles`.
        let fila = self.visibles();
        let renaming = self
            .renaming
            .as_ref()
            .and_then(|(t, v)| Some((self.en_fila(*t)?, v.as_str())));
        // Una sola vez por vista: la usan el dibujo y los controles de la placa.
        let mut geometry = self.header_layout(&self.growth());
        let levantada = self.mover_fichas(&mut geometry);
        // Con la ventana de ajustes al frente, ninguna ficha va resaltada (spec 6.9).
        let slide = (!self.ajustes.enfocada)
            .then(|| self.slide.as_ref().map(|s| s.at(self.now)))
            .flatten();
        let panes: Vec<_> = fila.iter().map(|&t| self.tabs[t].focus).collect();
        let badges: Vec<_> = fila
            .iter()
            .map(|&t| self.tab_badge(&self.tabs[t]))
            .collect();
        let agentes: Vec<_> = fila
            .iter()
            .map(|&t| self.agente_de(&self.tabs[t]))
            .collect();
        // La tinta de la activa va en la placa, a la mitad, si la placa dibuja su ficha; si no, en la fila y entera,
        // como las demás.
        let pagina = self.pagina_en_la_placa();
        let tinta = self
            .tabs
            .get(self.active)
            .and_then(|tab| self.tinta_de(tab));
        let en_la_placa =
            tinta.is_some() && frame::camino_de_la_ficha(self.window, slide, pagina).is_some();
        let tinta = tinta.filter(|_| en_la_placa).map(Tinta::mitad);
        let brillos: Vec<_> = fila
            .iter()
            .map(|&t| {
                let en_la_placa = t == self.active && en_la_placa;
                (!en_la_placa)
                    .then(|| self.tinta_de(&self.tabs[t]))
                    .flatten()
            })
            .collect();
        let controls = self.controles(&geometry);
        // En la Mac, el monitor que arrastra la ventana decide con lo que se dibuja (`input::watch_presses`).
        #[cfg(target_os = "macos")]
        {
            *self
                .hits
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(crate::input::Hits {
                size: self.window,
                chrome: self.chrome,
                controls: controls.clone(),
            });
        }
        let plate = Plate {
            opacity: self.opacidad(),
            tab: slide,
            pagina,
            tinta,
            chrome: self.chrome,
            controls,
            os: self.os,
        };
        let header = self.chrome.header;
        // El tablero del taisho o la tarjeta del plan del agente, bajo todo lo que se abra y bajo el pie, que su sombra
        // oscurecería. Su lugar es uno y fijo, con un hueco si no se ve ninguno, por lo mismo que el del aviso.
        let tarjeta = self.taisho_view().or_else(|| self.plan_view());
        let frame = stack![
            canvas(plate).width(Fill).height(Fill),
            self.panes_view(),
            // Bajo las tarjetas y las capas. Su lugar es fijo, con un hueco si la pestaña no tiene.
            self.pagina_view(),
            tarjeta.unwrap_or_else(|| space().into()),
            // El riel y el pie van pegados a las orillas de la ventana, no en el lugar que dice `chrome`: al arrastrar
            // el borde, iced dibuja esta vista en el tamaño nuevo antes de que llegue `Resized`, y con un lugar fijo
            // irían siempre un cuadro atrás.
            container(rail::rail(
                &self.chrome,
                rail::caras_del_riel(self),
                &self.proyecto_activo,
                self.avisos.esperan().0,
                self.avisos_activos() && self.avisos.hay_escondidos(),
                self.lang,
                self.reducir,
            ))
            .padding(Padding::ZERO.top(BAR).bottom(FOOT))
            .height(Fill),
            container(status::footer(&self.chrome_del_pie(), self.pie()))
                .padding(Padding::ZERO.right(self.lado_de_la_pagina()))
                .width(Fill)
                .align_bottom(Fill),
            pin(header::header(HeaderState {
                layout: &geometry,
                panes: &panes,
                badges: &badges,
                agentes: &agentes,
                brillos: &brillos,
                levantada,
                renaming,
                chrome: &self.chrome,
                slide,
                marco: self.marco.at(self.now),
                advance: self.ui_advance,
                reducir: self.reducir,
            }))
            .position(Point::new(header.x, header.y)),
            self.boton_del_explorador(),
        ];
        // El aviso al volver, bajo las capas: una hoja que se abra queda encima de él. Si no hay, un hueco en su lugar:
        // se va solo, y sin él las capas cambiarían de lugar y su campo perdería el foco (iced lo guarda por posición).
        let frame = frame.push(self.aviso_view().unwrap_or_else(|| space().into()));
        // El resumen del proyecto que se asoma, junto a su cara: también bajo las capas.
        let frame = match self.resumen_view() {
            Some(resumen) => frame.push(resumen),
            None => frame,
        };
        // Las capas, encima del encabezado: las que se van abajo y la abierta arriba.
        self.layers
            .visible(self.now)
            .iter()
            .fold(frame, |frame, layer| frame.push(self.layer_view(layer)))
            .width(Fill)
            .height(Fill)
            .into()
    }

    /// Los rects de los controles del encabezado, en px lógicos de la ventana: ahí un clic no arrastra la ventana
    /// (`frame::zone_at`).
    pub fn controls(&self) -> Vec<Rect> {
        self.controles(&self.header_layout(&self.growth()))
    }

    /// Los de la fila `geometry` y el botón del explorador.
    fn controles(&self, geometry: &Layout) -> Vec<Rect> {
        let mut controles = header::controls(geometry, &self.chrome);
        controles.extend(self.boton_del_explorador_rect());
        controles
    }

    /// La fila de fichas, la del proyecto activo, con `growth`: `Growth::default()` da la fila ya quieta, adonde va
    /// la pastilla. Sus índices son los de `visibles`.
    pub fn header_layout(&self, growth: &Growth) -> Layout {
        let renaming = self.renaming.as_ref().and_then(|(t, _)| self.en_fila(*t));
        header::layout(
            &self.tab_labels(),
            &self.tab_marks(),
            renaming,
            &self.chrome_de_las_fichas(),
            self.ui_advance,
            growth,
        )
    }

    /// Las fichas de la fila que nacen o se van, en el instante del último cuadro.
    pub fn growth(&self) -> Growth<'_> {
        let now = self.now;
        Growth {
            born: self
                .visibles()
                .into_iter()
                .map(|t| self.tabs[t].grow.as_ref().map_or(1.0, |g| g.share(now)))
                .collect(),
            leaving: self
                .leaving
                .iter()
                .map(|l| Gone {
                    slot: l.slot,
                    text: &l.text,
                    width: l.grow.at(now),
                    share: l.grow.share(now),
                })
                .collect(),
        }
    }

    fn tab_labels(&self) -> Vec<String> {
        self.visibles()
            .into_iter()
            .map(|t| self.label_of(&self.tabs[t]))
            .collect()
    }

    /// Si cada pestaña de la fila lleva la marca «NUEVO»: alguno de sus paneles escribió mientras no había ventana y
    /// todavía no se ve (`App::nuevos`).
    pub(crate) fn tab_marks(&self) -> Vec<bool> {
        self.visibles()
            .into_iter()
            .map(|t| {
                let leaves = self.tabs[t].root.leaves();
                leaves.iter().any(|id| self.nuevos.contains(id))
            })
            .collect()
    }

    /// Lo que se ve en la barra de abajo: lo del panel con foco.
    pub(crate) fn pie(&self) -> Pie<'_> {
        let fields = self.footer_fields();
        Pie {
            carpeta: self
                .tabs
                .get(self.active)
                .and_then(|tab| folder_name(carpeta(self, tab)?, self.home.as_deref())),
            rama: self.branch.name(),
            rama_abre: self
                .tabs
                .get(self.active)
                .is_some_and(|tab| tab.proyecto != ProyectoId::Sueltas),
            fields,
            miras: (0..fields.len())
                .map(|i| {
                    let (plugin, v) = self.vistazo_del_campo(i)?;
                    Some(Mira::Plugin {
                        plugin: plugin.to_owned(),
                        id: v.id.clone(),
                    })
                })
                .collect(),
            abierta: match self.layers.top() {
                Some(Layer::Vistazo(m)) => Some(m),
                _ => None,
            },
            plan: self.plan_en_la_barra(),
            taisho: self
                .taisho_en_la_barra()
                .map(|(panel, card)| (card, self.ultima(panel, card, true))),
            notice: self.notice_text(),
            clock: &self.clock,
            hora: self.hora,
            al_volver: self.focused.and_then(|id| self.al_volver.get(&id)),
            // Un lado que ya no está en la lista se anuncia igual: el panel sigue con las cuentas de su carpeta.
            lado: self
                .focused
                .and_then(|id| self.panes.get(&id)?.lado.as_ref())
                .map(|id| match self.lados.buscar(id) {
                    Some(l) => (Some(l.kanji), l.nombre.as_str()),
                    None => (None, t(self.lang, "lado-quitado")),
                }),
            lang: self.lang,
            advance: self.ui_advance,
            reducir: self.reducir,
        }
    }

    /// La etiqueta de una pestaña, con lo que sabe el panel con foco. La de un worktree sin nombre puesto es su rama.
    pub fn label_of(&self, tab: &Tab) -> String {
        let slot = self.panes.get(&tab.focus);
        tab_label(
            tab.name
                .as_deref()
                .filter(|n| !n.trim().is_empty())
                .or(tab.rama.as_deref()),
            slot.and_then(|s| s.title.as_ref()),
            slot.and_then(|s| s.pwd.as_deref().or(s.proc_cwd.as_deref())),
            self.home.as_deref(),
        )
    }

    /// El estado de la ficha de una pestaña: el más urgente entre los de sus paneles (`header::urgent`).
    pub(crate) fn tab_badge(&self, tab: &Tab) -> Option<RunState> {
        header::urgent(
            tab.root
                .leaves()
                .iter()
                .filter_map(|id| self.badges.get(id).map(|(_, state)| *state)),
        )
    }

    /// El aviso del pie: el que espera confirmación antes que el informativo.
    fn notice_text(&self) -> Option<(&str, NoticeKind)> {
        self.notice
            .as_ref()
            .map(|n| (n.text.as_str(), NoticeKind::Confirm))
            .or(self
                .info
                .as_ref()
                .map(|i| (i.text.as_str(), NoticeKind::Info)))
    }

    /// Si el cursor de `id` va lleno: las teclas son suyas. Si no, hueco, también bajo una capa que se las queda o al
    /// renombrar una pestaña.
    pub(crate) fn cursor_lleno(&self, id: PaneId) -> bool {
        self.window_focused
            && self.focused == Some(id)
            && !self.pagina_con_teclas()
            && !self.capa_con_teclas()
            && self.renaming.is_none()
    }

    /// Los paneles visibles en sus rects, sobre la placa, y los divisores encima. La capa cubre toda la ventana:
    /// los rects ya vienen en px lógicos de la ventana y el encajado al px físico no queda corrido por el origen
    /// de la capa.
    fn panes_view(&self) -> Element<'_, Message> {
        let mods = mods(self.modifiers);
        // Sin parpadeo el cursor se ve siempre, aunque el último tick lo haya dejado apagado.
        let cursor_on = self.cursor_on || !self.blinks();
        let direccion = self.direccion_a_la_vista();
        let mut layers: Vec<Element<'_, Message>> = Vec::new();
        for (id, r) in self.visible() {
            let Some(slot) = self.panes.get(&id) else {
                continue;
            };
            let grid = GridView {
                pane: id,
                screen: &slot.screen,
                metrics: self.metrics,
                palette: look::tema().rejilla,
                bg_alpha: self.opacidad(),
                focused: self.cursor_lleno(id),
                cursor_on,
                family: self.family.clone(),
                mods,
                enlace: direccion.as_ref().is_some_and(|d| d.0 == id),
            };
            layers.push(
                pin(shader(grid).width(r.w).height(r.h))
                    .position(Point::new(r.x, r.y))
                    .into(),
            );
        }
        layers.push(
            canvas(Dividers {
                dividers: self.dividers(),
                pagina: self.divisor_de_la_pagina(),
                dragging: match &self.drag {
                    Some(d) => Some(d.dir),
                    None => self.arrastra_la_pagina().then_some(Dir::Right),
                },
                scale: self.metrics.scale,
            })
            .width(Fill)
            .height(Fill)
            .into(),
        );
        // El subrayado de la dirección que un clic abriría. Va al final, para que nada de lo de antes cambie de lugar.
        if let Some((_, r, Direccion { tramos, .. })) = direccion {
            let (w, h) = self.min_cell();
            for (line, first, last) in tramos {
                let raya = container(space())
                    .width(f32::from(last - first + 1) * w)
                    .height(1)
                    .style(|_| container::Style::default().background(look::acento()));
                let y = r.y + (line as f32 + 1.0) * h - 2.0;
                layers.push(
                    pin(raya)
                        .position(Point::new(r.x + f32::from(first) * w, y))
                        .into(),
                );
            }
        }
        stack(layers).width(Fill).height(Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use iced::advanced::widget::Tree;
    use iced::{Color, Size};

    use super::*;
    use crate::bindings::Os;
    use crate::chrome::{Chrome, PANEL_GAP, RAIL};
    use crate::header::tests::{is, px, render, render_en};
    use crate::look::tests::poner;
    use crate::look::{ALZADO, INK, NEGRO, PLACA, poner_tema, sobre};
    use crate::panel_proyecto::tests::textos;
    use crate::proyectos::Proyecto;
    use crate::tab_life::tests::{ready, with_tabs};
    use crate::tema::Tema;
    use crate::tema::tests::tema;

    /// La placa sola en una ventana de Linux de `size`, antes de que la app sepa de ese tamaño.
    fn plate(size: Size, tab: Option<(f32, f32)>) -> Vec<u8> {
        plate_en(&mut Tree::empty(), PLACA.a, size, tab)
    }

    /// `plate` a `opacity`, con su árbol de widgets.
    fn plate_en(tree: &mut Tree, opacity: f32, size: Size, tab: Option<(f32, f32)>) -> Vec<u8> {
        let plate = Plate {
            opacity,
            tab,
            pagina: None,
            tinta: None,
            chrome: Chrome::new(Size::ZERO, Os::Linux),
            controls: Vec::new(),
            os: Os::Linux,
        };
        render_en(tree, canvas(plate).width(Fill).height(Fill).into(), size)
    }

    #[test]
    fn the_terminal_is_a_panel_darker_than_the_chrome() {
        // Javier, 11-dic, con Raccoon de referencia: dos tonos, sin líneas entre ellos, y marco a los cuatro lados.
        for (w, h) in [(800.0, 600.0), (1201.0, 700.0), (640.0, 480.0)] {
            let pixels = plate(Size::new(w, h), None);
            let at = |x: f32, y: f32| px(&pixels, w, x, y);
            let (marco, terminal) = (at(RAIL / 2.0, h / 2.0), at(w / 2.0, h / 2.0));
            assert!(
                marco.iter().zip(terminal).all(|(m, t)| *m > t + 15),
                "{w} × {h}: {marco:?} y {terminal:?}"
            );
            let (right, bottom) = (w - PANEL_GAP, h - PANEL_GAP);
            for (x, y, c) in [
                // Cada orilla por sus dos lados, lejos de las esquinas: sin ningún px entre los dos tonos.
                (RAIL - 1.0, h / 2.0, marco),
                (RAIL, h / 2.0, terminal),
                (w / 2.0, BAR - 1.0, marco),
                (w / 2.0, BAR, terminal),
                (right - 1.0, h / 2.0, terminal),
                (right, h / 2.0, marco),
                (w / 2.0, bottom - 1.0, terminal),
                (w / 2.0, bottom, marco),
                // Las cuatro esquinas, redondas.
                (RAIL, BAR, marco),
                (right - 1.0, BAR, marco),
                (RAIL, bottom - 1.0, marco),
                (right - 1.0, bottom - 1.0, marco),
            ] {
                assert_eq!(at(x, y), c, "{w} × {h} en ({x}, {y})");
            }
            // El borde de la ventana se queda, en sus cuatro lados.
            for (x, y) in [
                (0.0, h / 2.0),
                (w - 1.0, h / 2.0),
                (w / 2.0, 0.0),
                (w / 2.0, h - 1.0),
            ] {
                assert!(
                    ![marco, terminal].contains(&at(x, y)),
                    "{w} × {h}: sin borde en ({x}, {y})"
                );
            }
        }
        // Una ventana más chica que las franjas no tiene terminal, y no entra en pánico.
        for (w, h) in [(40.0, 60.0), (70.0, 54.0), (72.0, 56.0)] {
            plate(Size::new(w, h), Some((10.0, 30.0)));
        }
    }

    #[test]
    fn the_active_tab_joins_the_terminal() {
        let (w, h) = (800.0, 600.0);
        let (x, tw) = (200.0, 120.0);
        let pixels = plate(Size::new(w, h), Some((x, tw)));
        let at = |x: f32, y: f32| px(&pixels, w, x, y);
        let (marco, terminal) = (at(RAIL / 2.0, h / 2.0), at(w / 2.0, h / 2.0));
        // Del mismo tono que la terminal y sin ninguna línea entre las dos, de arriba abajo.
        for y in 9..120 {
            assert_eq!(at(x + tw / 2.0, y as f32), terminal, "y = {y}");
        }
        // Arriba y a los lados, el marco; las esquinas de arriba van redondas.
        for (x, y) in [
            (x + tw / 2.0, 6.0),
            (x - 1.0, BAR / 2.0),
            (x + tw, BAR / 2.0),
            (x, 8.0),
            (x + tw - 1.0, 8.0),
        ] {
            assert_eq!(at(x, y), marco, "({x}, {y})");
        }
        // Abajo se abre hacia la terminal, igual a cada lado.
        assert_ne!(at(x - 2.0, BAR - 1.0), marco);
        assert_ne!(at(x + tw + 1.0, BAR - 1.0), marco);
        // Una ficha que no cabe entre las esquinas del panel no lo deforma.
        assert_eq!(
            plate(Size::new(w, h), Some((RAIL, tw))),
            plate(Size::new(w, h), None)
        );
    }

    #[test]
    fn the_frame_follows_the_window_before_the_app_knows() {
        // Al arrastrar el borde, iced acomoda y dibuja la vista que ya tenía en el tamaño nuevo, y `Resized` le llega a
        // la app después (iced_winit 0.14.1, `RedrawRequested`). Lo que va pegado abajo o a la derecha no puede salir de
        // `chrome`: iría siempre un cuadro atrás (Javier, 11-dic: «el statusline se redimensiona»).
        crate::palette::tests::space_mono();
        let mut app = with_tabs(&["a"], 0);
        ready(&mut app);
        app.clock = "21:34".into();
        for (w, h) in [(1000.0, 640.0), (1400.0, 900.0), (1199.0, 801.0)] {
            let size = Size::new(w, h);
            let antes = render(app.view(), size);
            let _ = app.update(Message::Window(iced::window::Event::Resized(size)));
            let despues = render(app.view(), size);
            // El riel entero, con avisos y el engrane abajo, y el pie entero, con el reloj a la derecha.
            for (que, x, y, ancho, alto) in [
                ("el riel", 0.0, BAR, RAIL, h - BAR),
                ("el pie", RAIL, h - FOOT, w - RAIL, FOOT),
            ] {
                for fila in y as usize..(y + alto) as usize {
                    for col in x as usize..(x + ancho) as usize {
                        let (col, fila) = (col as f32, fila as f32);
                        assert_eq!(
                            px(&antes, w, col, fila),
                            px(&despues, w, col, fila),
                            "{w} × {h}: {que}, en ({col}, {fila})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_plate_redraws_with_the_theme() {
        let size = Size::new(800.0, 600.0);
        // En el mismo árbol de widgets, como la app.
        let mut tree = Tree::empty();
        let mut placa = |opacity| {
            let pixels = plate_en(&mut tree, opacity, size, None);
            // El borde, el marco y la terminal.
            [(0.0, 300.0), (30.0, 300.0), (400.0, 300.0)]
                .map(|(x, y)| px(&pixels, size.width, x, y))
        };
        let [_, marco, terminal] = placa(1.0);
        assert!(is(marco, sobre(INK, 0.07, ALZADO)), "{marco:?}");
        assert!(is(terminal, NEGRO), "{terminal:?}");

        // Con otro tema y luego con otra opacidad.
        let t = tema("aztlan");
        let _hueso = poner(t);
        let [_, marco, terminal] = placa(1.0);
        let claro = sobre(t.tinta, 0.07, t.superficie);
        assert!(is(marco, claro), "{marco:?}");
        assert!(is(terminal, t.fondo), "{terminal:?}");
        let [_, marco, terminal] = placa(0.5);
        assert!(is(marco, sobre(claro, 0.5, Color::BLACK)), "{marco:?}");
        assert!(
            is(terminal, sobre(t.fondo, 0.5, Color::BLACK)),
            "{terminal:?}"
        );

        // Solo el borde: con la misma superficie, también se vuelve a dibujar.
        poner_tema(Tema {
            borde: t.acento,
            ..t
        });
        let [borde, ..] = placa(0.5);
        assert!(is(borde, t.acento), "{borde:?}");
    }

    #[test]
    fn a_light_theme_keeps_the_plate_opaque() {
        let mut app = crate::app::tests::app();
        let size = app.window;
        app.opacity = 0.6;
        // Un px del marco, en el riel, entre las caras y el borde de la izquierda.
        let placa = |app: &App| px(&render(app.view(), size), size.width, 3.0, 400.0);
        let a = |tinta: Color, superficie: Color, opacity: f32| {
            sobre(sobre(tinta, 0.07, superficie), opacity, Color::BLACK)
        };

        assert_eq!(app.opacidad(), 0.6);
        assert!(is(placa(&app), a(INK, ALZADO, 0.6)), "{:?}", placa(&app));

        let t = tema("apple-light");
        let _hueso = crate::look::tests::Hueso;
        app.cambiar_tema(t);
        assert_eq!(app.opacidad(), 0.94);
        assert_eq!(app.opacity, 0.6, "la guardada no cambia");
        assert!(
            is(placa(&app), a(t.tinta, t.superficie, 0.94)),
            "{:?}",
            placa(&app)
        );
    }

    #[test]
    fn nothing_is_drawn_behind_the_terminal() {
        // Sin el 鍔 fantasma (Javier, 11-dic): le costaba seguir el tamaño de la ventana.
        let mut app = with_tabs(&["a"], 0);
        ready(&mut app);
        assert!(textos(&app).iter().all(|(t, _)| t != "鍔"));
    }

    #[test]
    fn the_plate_draws_no_corner_marks() {
        let size = Size::new(800.0, 600.0);
        let pixels = plate(size, None);
        // Donde empezaba el brazo de abajo de la escuadra del corte de la izquierda (el corte medía 32 px) y a lo
        // largo de él: ya no hay tinta, solo el borde de la placa.
        for x in 32..50 {
            let p = px(&pixels, size.width, x as f32, size.height - 1.0);
            assert!(!is(p, INK), "tinta en ({x}, {}): {p:?}", size.height - 1.0);
        }
    }

    /// `TSUBA_TEMA=aztlan TSUBA_VENTANA_PNG=ventana.png cargo test -p tsuba paints_the_window -- --ignored`: la ventana
    /// entera con ese tema, sin el texto de la terminal, que sale de un shader.
    #[test]
    #[ignore = "escribe un PNG para verlo a ojo"]
    fn paints_the_window() {
        use crate::proyecto::ProyectoId;
        use crate::tab_life::tests::with_projects;
        use tsuba_plugin::{Field, FromPlugin, Tone};

        let _hueso = crate::look::tests::Hueso;
        let out = std::env::var("TSUBA_VENTANA_PNG").expect("falta TSUBA_VENTANA_PNG");
        crate::palette::tests::space_mono();
        crate::caras::tests::ghost_font_installed();
        let [tsuba, kiosko, dotfiles] =
            ["tsuba", "kiosko", "dotfiles"].map(|n| ProyectoId::Repo(format!("/x/{n}").into()));
        let mut app = with_projects(
            &[
                ("plan-8-temas", &tsuba),
                ("cargo test", &tsuba),
                ("notas", &tsuba),
                ("api", &kiosko),
                ("nvim", &dotfiles),
                ("x", &ProyectoId::Sueltas),
            ],
            0,
        );
        if let Ok(nombre) = std::env::var("TSUBA_TEMA") {
            let todos = crate::tema::tests::los_14();
            let (_, t) = todos
                .into_iter()
                .find(|(n, _)| *n == nombre)
                .expect("no hay tal tema");
            app.cambiar_tema(t);
        }
        // O el de un archivo, como el que Ryoku reescribe con cada fondo: `TSUBA_TEMA_ARCHIVO=…/colors.toml`.
        if let Ok(path) = std::env::var("TSUBA_TEMA_ARCHIVO") {
            let texto = std::fs::read_to_string(path).expect("se lee");
            app.cambiar_tema(crate::tema::Tema::de(
                &crate::tema::leer(&texto).expect("es un tema"),
            ));
        }
        let estados = [
            (100, RunState::Working),
            (101, RunState::Done),
            (102, RunState::Error),
            (103, RunState::Blocked),
            (104, RunState::Done),
        ];
        for (pane, state) in estados {
            app.badges.insert(pane, ("agentes".into(), state));
        }
        app.nuevos.insert(101);
        let caras = [tsuba, kiosko, dotfiles, ProyectoId::Sueltas].map(|id| {
            let cara = crate::caras::tramar(&Proyecto {
                id: id.clone(),
                nombre: None,
                origin: None,
                lema: None,
                cara: None,
                usado: 0,
                mesa: None,
                grabado: None,
                lado: None,
            });
            (id, cara)
        });
        let _ = app.update(Message::CarasListas(0, caras.into()));
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Status {
                pane: app.pane_ref(100),
                fields: vec![
                    Field::Text {
                        text: "Opus".into(),
                        tone: Tone::Dim,
                        pill: false,
                        icon: None,
                        keep: 0,
                    },
                    Field::Ring {
                        ratio: 0.3,
                        before: "contexto".into(),
                        after: "30 %".into(),
                        tip: String::new(),
                        keep: 0,
                    },
                    Field::Event {
                        state: Some(RunState::Blocked),
                        text: "Pide permiso".into(),
                        time: "14:02".into(),
                        button: "ev-1".into(),
                        agent: "claude".into(),
                        since: None,
                        kind: tsuba_plugin::BlockedKind::Permission,
                    },
                ],
            },
        ));
        app.inform(
            "aviso de prueba".into(),
            std::time::Duration::from_secs(600),
        );
        let size = app.window;
        ::image::save_buffer(
            out,
            &render(app.view(), size),
            size.width as u32,
            size.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
