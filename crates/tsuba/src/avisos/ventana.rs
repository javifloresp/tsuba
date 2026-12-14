//! La ventana de la pila (`iced::window`): se abre con la primera fila, cuelga arriba a la derecha de la pantalla del
//! puntero bajo la barra de Kandy, cambia de tamaño con la pila y se cierra cuando la pila queda vacía. En la Mac flota
//! sobre cualquier app sin activar Tsuba ni recibir el teclado (`nativa.rs`); en Linux no se abre.

use iced::{Point, Size, Task, window};

use super::{Fila, Mirando, sonido, vista};
use crate::app::{App, Message};
use crate::layout::Rect;

/// El ancho de la pila.
pub const ANCHO: f32 = 360.0;
/// Lo que la separa de la orilla derecha y de la barra de Kandy.
const ORILLA: f32 = 14.0;
/// El alto de la barra de Kandy, la de fábrica (`StageTests.swift:9` del repo de Kandy).
const KANDY: f32 = 40.0;
/// Entre una fila y la siguiente.
pub const SEPARACION: f32 = 10.0;
/// El título de la ventana: no es el de la principal (`view::TITULO`), que decide en la Mac qué clics arrastran.
pub const TITULO: &str = "tsuba-avisos";

/// La esquina superior izquierda de la pila de `alto` en `pantalla`: a `ORILLA` de la orilla derecha y bajo la barra de
/// Kandy (`kandy`). Una pila que no cabe sube hasta que su pie quede en la pantalla, sin pasar de su borde de arriba.
pub fn sitio(pantalla: Rect, kandy: f32, alto: f32) -> Point {
    let arriba = pantalla.y + kandy + ORILLA;
    let tope = pantalla.y + pantalla.h - alto;
    Point::new(
        pantalla.x + pantalla.w - ORILLA - ANCHO,
        arriba.min(tope).max(pantalla.y),
    )
}

/// El alto de la pila de `filas`, con `SEPARACION` entre una y otra: lo que mide su dibujo (`vista::alto`), con celdas
/// de la letra de la terminal de `celda` px.
pub fn alto_de_la_pila(filas: &[Fila], celda: f32) -> f32 {
    let alto = filas.iter().map(|fila| vista::alto(fila, celda));
    alto.sum::<f32>() + filas.len().saturating_sub(1) as f32 * SEPARACION
}

/// La ventana, invisible al abrirse: iced la mostraría con `makeKeyAndOrderFront`, que le da el teclado. Se muestra
/// cuando ya flota (`App::avisos_lista`).
fn nueva(alto: f32) -> window::Settings {
    window::Settings {
        size: Size::new(ANCHO, alto),
        visible: false,
        decorations: false,
        resizable: false,
        // Entre una fila y otra se ve lo de atrás.
        transparent: true,
        level: window::Level::AlwaysOnTop,
        exit_on_close_request: false,
        ..window::Settings::default()
    }
}

/// La vuelve flotante y dice en qué pantalla está el puntero. `None` si no se pudo.
fn preparar(id: window::Id) -> Task<Option<Rect>> {
    #[cfg(target_os = "macos")]
    {
        window::run(id, |w| {
            let w = super::nativa::de(w)?;
            super::nativa::flotante(&w);
            super::nativa::pantalla_del_puntero()
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = id;
        Task::done(None)
    }
}

/// La pone al frente, sin activar la app, y luego avisa con `Message::AvisosVista`: el candado de los clics cuenta desde
/// ahí, no desde que se calcularon las filas.
fn mostrar(id: window::Id) -> Task<Message> {
    #[cfg(target_os = "macos")]
    {
        window::run(id, |w| {
            if let Some(w) = super::nativa::de(w) {
                super::nativa::mostrar(&w);
            }
        })
        .map(move |()| Message::AvisosVista(id))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Task::done(Message::AvisosVista(id))
    }
}

/// Cambia el tamaño y luego la mueve: en la Mac el tamaño nuevo crece desde la esquina de abajo, y la de arriba es la
/// que debe quedarse bajo Kandy.
fn acomodar<T: Send + 'static>(id: window::Id, pantalla: Rect, alto: f32) -> Task<T> {
    window::resize(id, Size::new(ANCHO, alto))
        .chain(window::move_to(id, sitio(pantalla, KANDY, alto)))
}

impl App {
    /// Los avisos se pueden mostrar: en la Mac, con `[avisos] mostrar` y si la ventana se pudo hacer flotante.
    pub(crate) fn avisos_activos(&self) -> bool {
        cfg!(target_os = "macos") && self.avisos_cfg.mostrar && !self.avisos_rota
    }

    /// Lo que Javier ve: la ventana principal con el foco y el panel enfocado. Con Ajustes al frente, nada.
    fn mirando(&self) -> Mirando {
        Mirando {
            ventana: self.window_focused,
            panel: self.focused.map(|id| self.pane_ref(id)),
        }
    }

    /// Cada vuelta (`App::update`): suelta a la terminal las preguntas que ya no van en un aviso, toma las filas de la
    /// pila, hace sonar las que salieron por primera vez y acomoda la ventana a ellas.
    pub(crate) fn mover_avisos(&mut self) -> Task<Message> {
        let mirando = self.mirando();
        let activos = self.avisos_activos();
        for button in self
            .avisos
            .a_soltar(&mirando, activos, self.avisos_cfg.espera(), self.now)
        {
            self.al_plugin_de_avisos(button);
        }
        // Las filas salen de la misma llamada que apunta dónde quedó cada aviso: lo que se dibuja es lo que el candado
        // de los clics cree que se ve.
        self.avisos_filas = if activos {
            let (celda, advance) = (self.celda_de_avisos(), self.ui_advance);
            self.avisos.filas(
                &mirando,
                |aviso| vista::cabe_en_la_fila(aviso, celda, advance),
                self.now,
            )
        } else {
            Vec::new()
        };
        // Se piden en cada vuelta, suenen o no: apagar el sonido no los deja para cuando se prenda.
        let nuevos: Vec<_> = self
            .avisos
            .recien_vistos()
            .into_iter()
            .map(|(_, c)| c)
            .collect();
        if activos
            && self.avisos_cfg.sonido
            && let Some(clase) = sonido::cual(&nuevos)
        {
            sonido::tocar(clase);
        }
        self.avisos_grabados.repartir(&self.avisos_filas, self.hora);
        self.acomodar_avisos()
    }

    /// Abre la ventana con la primera fila, la cierra con la pila vacía y, entre tanto, la acomoda a su alto.
    fn acomodar_avisos(&mut self) -> Task<Message> {
        let alto = alto_de_la_pila(&self.avisos_filas, self.celda_de_avisos());
        match self.avisos_ventana {
            None if self.avisos_filas.is_empty() => Task::none(),
            None => {
                let (id, abierta) = window::open(nueva(alto));
                self.avisos_ventana = Some(id);
                self.avisos_lugar = None;
                abierta
                    .then(preparar)
                    .map(move |pantalla| Message::AvisosLista(id, pantalla))
            }
            Some(id) if self.avisos_filas.is_empty() => {
                self.avisos_ventana = None;
                self.avisos_lugar = None;
                window::close(id)
            }
            Some(id) => match self.avisos_lugar {
                Some((pantalla, antes)) if antes != alto => {
                    self.avisos_lugar = Some((pantalla, alto));
                    acomodar(id, pantalla, alto)
                }
                // Igual, o todavía preparándose: al estar lista toma el alto de ese momento.
                _ => Task::none(),
            },
        }
    }

    /// La ventana `id` ya flota, con el puntero en `pantalla`: se acomoda ahí y se muestra. Se queda en esa pantalla
    /// mientras se vea. Si no se pudo hacer flotante, los avisos se apagan y sus preguntas vuelven a la terminal.
    pub(crate) fn avisos_lista(&mut self, id: window::Id, pantalla: Option<Rect>) -> Task<Message> {
        if self.avisos_ventana != Some(id) {
            return Task::none();
        }
        // La vuelta que sigue a este mensaje la cierra.
        let Some(pantalla) = pantalla else {
            eprintln!(
                "tsuba: la ventana de los avisos no pudo flotar; en esta corrida no hay avisos y las preguntas vuelven a la terminal"
            );
            self.avisos_rota = true;
            return Task::none();
        };
        let alto = alto_de_la_pila(&self.avisos_filas, self.celda_de_avisos());
        self.avisos_lugar = Some((pantalla, alto));
        acomodar(id, pantalla, alto).chain(mostrar(id))
    }

    /// La ventana `id` ya se ve: lo que tiene cuenta su candado desde ahora (`Pila::a_la_vista`).
    pub(crate) fn avisos_vista(&mut self, id: window::Id) {
        if self.avisos_ventana == Some(id) {
            self.avisos.a_la_vista(self.now);
        }
    }

    /// Un evento de la ventana de la pila (`Message::Ventana`). Nunca tiene el foco, y cerrarla no cierra la app: la
    /// cierra la pila.
    pub(crate) fn en_avisos(&mut self, _: Message) -> Task<Message> {
        Task::none()
    }

    /// Se cerró la ventana `id`: si era la de la pila, la próxima fila abre otra.
    pub(crate) fn avisos_cerrada(&mut self, id: window::Id) {
        if self.avisos_ventana == Some(id) {
            self.avisos_ventana = None;
            self.avisos_lugar = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use iced_runtime::Action as Hace;
    #[cfg(target_os = "macos")]
    use iced_runtime::window::Action as Accion;
    use tsuba_plugin::{AVISOS, Aviso, BotonAviso, Clase, FromPlugin, ToPlugin};

    use super::*;
    use crate::ajustes::tests::{acciones, mandado};
    use crate::tab_life::tests::with_tabs;

    #[test]
    fn the_stack_hangs_under_kandy_at_the_right() {
        let pantalla = Rect {
            x: 0.0,
            y: 0.0,
            w: 1512.0,
            h: 982.0,
        };
        assert_eq!(
            sitio(pantalla, 40.0, 200.0),
            Point::new(1512.0 - 14.0 - 360.0, 40.0 + 14.0)
        );
        // En una pantalla a la derecha y más arriba que la principal, contra sus propias orillas.
        let otra = Rect {
            x: 1512.0,
            y: -200.0,
            w: 1920.0,
            h: 1080.0,
        };
        assert_eq!(
            sitio(otra, 40.0, 200.0),
            Point::new(1512.0 + 1920.0 - 14.0 - 360.0, -200.0 + 40.0 + 14.0)
        );
        // Una pila más alta que lo que queda bajo Kandy sube, pero no pasa del borde de arriba.
        assert_eq!(sitio(pantalla, 40.0, 950.0).y, 982.0 - 950.0);
        assert_eq!(sitio(pantalla, 40.0, 2000.0).y, 0.0);
    }

    fn aviso(app: &App, clase: Clase, detalle: usize, soltar: Option<&str>) -> Aviso {
        let pane = app.pane_ref(100);
        Aviso {
            id: format!("{pane}:{clase:?}:1797001380"),
            pane,
            clase,
            titulo: "Editar un archivo".into(),
            detalle: vec!["/Users/ana/Sites/kiosko-api/src/caja.rs".into(); detalle],
            cambio: None,
            nota: None,
            agente: "claude".into(),
            desde: 1797001380,
            botones: vec![BotonAviso {
                texto: "No".into(),
                id: "permiso:no:1797001380".into(),
                aprueba: false,
                relleno: false,
            }],
            soltar: soltar.map(str::to_owned),
            vence: None,
        }
    }

    /// Los `Clicked` de los avisos que recibió cada plugin.
    fn soltadas(app: &App) -> Vec<(Option<String>, String)> {
        mandado(app)
            .into_iter()
            .filter_map(|(a, m)| match m {
                ToPlugin::Clicked { layer, button } if layer == AVISOS => Some((a, button)),
                _ => None,
            })
            .collect()
    }

    fn poner(app: &mut App, avisos: Vec<Aviso>) -> Vec<Hace<Message>> {
        acciones(app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Avisos { avisos },
        )))
    }

    #[test]
    fn a_permission_with_detail_is_taller_than_a_finished() {
        let app = with_tabs(&["a"], 0);
        let termino = Fila::Aviso {
            aviso: Box::new(aviso(&app, Clase::Termino, 0, None)),
            botones: Vec::new(),
            queda: Some(1.0),
        };
        let permiso = Fila::Aviso {
            aviso: Box::new(aviso(&app, Clase::Permiso, 2, None)),
            botones: Vec::new(),
            queda: None,
        };
        let mas = Fila::Mas {
            n: 2,
            clase: Clase::Permiso,
        };
        let uno = |fila: &Fila| alto_de_la_pila(std::slice::from_ref(fila), 7.5);
        assert!(uno(&permiso) > uno(&termino));
        assert_eq!(alto_de_la_pila(&[], 7.5), 0.0);
        let suma = uno(&permiso) + uno(&termino) + uno(&mas);
        assert_eq!(
            alto_de_la_pila(&[permiso, termino, mas], 7.5),
            suma + 2.0 * 10.0
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_first_row_opens_the_window_and_an_empty_stack_closes_it() {
        let mut app = with_tabs(&["a"], 0);
        // Javier no está viendo ese panel: el aviso sale.
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let permiso = aviso(&app, Clase::Permiso, 1, None);
        let hechas = poner(&mut app, vec![permiso.clone()]);
        let id = app.avisos_ventana.expect("se abrió");
        let abre: Vec<_> = hechas
            .iter()
            .filter_map(|a| match a {
                Hace::Window(Accion::Open(i, s, _)) => Some((*i, s.size, s.visible)),
                _ => None,
            })
            .collect();
        assert_eq!(
            abre,
            [(
                id,
                Size::new(
                    ANCHO,
                    alto_de_la_pila(&app.avisos_filas, app.celda_de_avisos())
                ),
                false
            )]
        );
        // Otra lista con la misma fila no abre otra ventana.
        assert!(poner(&mut app, vec![permiso]).is_empty());
        assert_eq!(app.avisos_ventana, Some(id));
        // Sin filas, se cierra.
        let hechas = poner(&mut app, Vec::new());
        assert!(
            matches!(hechas.as_slice(), [Hace::Window(Accion::Close(i))] if *i == id),
            "{hechas:?}"
        );
        assert_eq!(app.avisos_ventana, None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn closing_the_floating_window_does_not_close_the_app() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let permiso = aviso(&app, Clase::Permiso, 0, None);
        let _ = poner(&mut app, vec![permiso]);
        let id = app.avisos_ventana.expect("se abrió");
        let hechas = acciones(app.update(Message::Ventana(id, Box::new(Message::CloseRequested))));
        assert!(hechas.is_empty(), "{hechas:?}");
        // Si se cerró por su cuenta, la siguiente vuelta abre otra.
        let _ = app.update(Message::VentanaCerrada(id));
        let otra = app.avisos_ventana.expect("se abrió otra");
        assert_ne!(otra, id);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_window_that_cannot_float_gives_questions_back_to_the_terminal() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let pregunta = aviso(&app, Clase::Pregunta, 0, Some("pregunta:soltar:1797001380"));
        let _ = poner(&mut app, vec![pregunta]);
        let id = app.avisos_ventana.expect("se abrió");
        assert!(soltadas(&app).is_empty());
        let hechas = acciones(app.update(Message::AvisosLista(id, None)));
        assert!(
            matches!(hechas.as_slice(), [Hace::Window(Accion::Close(i))] if *i == id),
            "{hechas:?}"
        );
        assert!(!app.avisos_activos());
        let soltada = (
            Some("agentes".to_owned()),
            "pregunta:soltar:1797001380".to_owned(),
        );
        assert_eq!(soltadas(&app), [soltada]);
        // Una vez.
        let _ = app.update(Message::Expire);
        assert_eq!(soltadas(&app).len(), 1);
    }

    #[test]
    fn without_avisos_nothing_opens_and_questions_go_back() {
        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.mostrar = false;
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let pregunta = aviso(&app, Clase::Pregunta, 0, Some("pregunta:soltar:1797001380"));
        assert!(poner(&mut app, vec![pregunta]).is_empty());
        assert_eq!(app.avisos_ventana, None);
        assert_eq!(
            soltadas(&app),
            [(
                Some("agentes".to_owned()),
                "pregunta:soltar:1797001380".to_owned()
            )]
        );
    }

    #[test]
    fn the_wait_comes_from_the_config() {
        use std::time::{Duration, Instant};

        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.esperar = 10.0;
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let mut permiso = aviso(&app, Clase::Permiso, 0, None);
        permiso.vence = Some("permiso:soltar:7".into());
        let antes = Instant::now();
        let _ = poner(&mut app, vec![permiso]);
        let despues = Instant::now();
        app.now = antes + Duration::from_millis(9_900);
        let _ = app.mover_avisos();
        assert!(soltadas(&app).is_empty());
        app.now = despues + Duration::from_secs(10);
        let _ = app.mover_avisos();
        assert_eq!(
            soltadas(&app),
            [(Some("agentes".to_owned()), "permiso:soltar:7".to_owned())]
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_guard_counts_from_when_the_window_shows() {
        use std::time::{Duration, Instant};

        use crate::avisos::vista::Toque;

        let ms = Duration::from_millis;
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let permiso = aviso(&app, Clase::Permiso, 0, None);
        let (aviso, boton) = (permiso.id.clone(), permiso.botones[0].id.clone());
        let _ = poner(&mut app, vec![permiso]);
        // Las filas ya están; la ventana tarda en abrirse, acomodarse y ponerse al frente.
        let t0 = Instant::now();
        let ventana = app.avisos_ventana.expect("se abrió");
        app.now = t0 + ms(300);
        app.avisos_vista(ventana);
        let tocar = |app: &mut App, at| {
            app.now = at;
            let _ = app.en_aviso(Toque::Boton(aviso.clone(), boton.clone()));
        };
        // A 150 ms de verse no cuenta, aunque las filas lleven 450.
        tocar(&mut app, t0 + ms(450));
        assert!(soltadas(&app).is_empty());
        tocar(&mut app, t0 + ms(700));
        assert_eq!(soltadas(&app), [(Some("agentes".to_owned()), boton)]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_new_aviso_rings_once_and_never_without_sound() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let termino = aviso(&app, Clase::Termino, 0, None);
        let permiso = aviso(&app, Clase::Permiso, 0, None);
        let _ = poner(&mut app, vec![termino.clone(), permiso.clone()]);
        // Los dos salen en la misma vuelta: suena uno, el más urgente.
        assert_eq!(sonido::tocados(), [Clase::Permiso]);
        let _ = app.update(Message::Expire);
        let _ = poner(&mut app, vec![termino, permiso]);
        assert_eq!(sonido::tocados(), [Clase::Permiso]);

        let mut callado = with_tabs(&["a"], 0);
        callado.avisos_cfg.sonido = false;
        let _ = callado.update(Message::Window(window::Event::Unfocused));
        let pregunta = aviso(&callado, Clase::Pregunta, 0, None);
        let _ = poner(&mut callado, vec![pregunta]);
        assert!(callado.avisos_ventana.is_some());
        assert_eq!(sonido::tocados(), [Clase::Permiso]);
    }
}
