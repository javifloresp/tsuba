//! La ventana de la pila (`iced::window`): se abre con la primera fila, cuelga arriba a la derecha de la pantalla del
//! puntero bajo la barra de Kandy, cambia de tamaño con la pila y se cierra cuando la pila queda vacía. En la Mac flota
//! sobre cualquier app sin activar Tsuba ni recibir el teclado (`nativa.rs`). En Linux, Wayland no deja que una ventana
//! se ponga sola en un lugar ni encima de las demás: las reglas de Hyprland que buscan su título
//! (`scripts/linux/tsuba.lua`) la hacen flotante, fija en todos los escritorios y sin tomar el foco al abrirse, y
//! Tsuba le pide a Hyprland por su socket que la cuelgue arriba a la derecha con el alto de la pila (`hyprland.rs`).

use iced::{Point, Size, Task, window};

use super::escritorio::{self, Suceso};
use super::vista::Toque;
use super::{Fila, Mirando, sonido, vista};
use crate::app::{App, Message};
use crate::layout::Rect;

/// El ancho de la pila.
pub const ANCHO: f32 = 360.0;
/// Lo que la separa de la orilla derecha y de la barra de Kandy.
pub const ORILLA: f32 = 14.0;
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

/// La ventana. En la Mac, invisible al abrirse: iced la mostraría con `makeKeyAndOrderFront`, que le da el teclado; se
/// muestra cuando ya flota (`App::avisos_lista`). En Linux se ve desde que abre: las reglas de Hyprland la ponen en su
/// lugar al mostrarse, y una ventana de Wayland que no se muestra no tiene dónde ponerse.
fn nueva(alto: f32) -> window::Settings {
    window::Settings {
        size: Size::new(ANCHO, alto),
        visible: !cfg!(target_os = "macos"),
        decorations: false,
        resizable: false,
        // Entre una fila y otra se ve lo de atrás.
        transparent: true,
        level: window::Level::AlwaysOnTop,
        exit_on_close_request: false,
        // En Linux la clase es la que buscan las reglas de Hyprland (`scripts/linux/tsuba.lua`): sin ella la pila no
        // flota ni se fija, y Hyprland la pone en medio de la pantalla.
        #[cfg(target_os = "linux")]
        platform_specific: window::settings::PlatformSpecific {
            application_id: "tsuba".into(),
            ..Default::default()
        },
        ..window::Settings::default()
    }
}

/// La vuelve flotante y dice en qué pantalla está el puntero. `None` si no se pudo. En Linux flota por las reglas de
/// Hyprland, que también la ponen en su lugar: la pantalla no se usa (`acomodar`).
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
        Task::done(Some(Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        }))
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
/// que debe quedarse bajo Kandy. En Linux Wayland no deja que la ventana se mueva sola, y Hyprland no deja que una
/// ventana flotante cambie de tamaño por su cuenta: se lo pide a Hyprland (`hyprland::colocar`).
fn acomodar<T: Send + 'static>(id: window::Id, pantalla: Rect, alto: f32) -> Task<T> {
    let tamano = window::resize(id, Size::new(ANCHO, alto));
    if cfg!(target_os = "macos") {
        tamano.chain(window::move_to(id, sitio(pantalla, KANDY, alto)))
    } else {
        #[cfg(target_os = "linux")]
        let tamano = tamano.chain(Task::perform(super::hyprland::colocar(alto), |()| ()).discard());
        tamano
    }
}

impl App {
    /// Los avisos se pueden mostrar: en la Mac y en Linux, con `[avisos] mostrar` y si la ventana se pudo hacer
    /// flotante.
    pub(crate) fn avisos_activos(&self) -> bool {
        cfg!(any(target_os = "macos", target_os = "linux"))
            && self.avisos_cfg.mostrar
            && !self.avisos_rota
    }

    /// Los avisos van como notificaciones del escritorio, y no en su ventana.
    pub(crate) fn avisos_al_escritorio(&self) -> bool {
        cfg!(target_os = "linux") && self.avisos_cfg.escritorio && !self.avisos_sin_escritorio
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
        self.avisos_filas = if activos && self.avisos_al_escritorio() {
            // El escritorio acomoda las suyas: van todas, sin «+N».
            self.avisos.desplegar();
            self.avisos.filas(&mirando, escritorio::cabe, self.now)
        } else if activos {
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
        self.sacar_al_escritorio();
        Task::batch([self.despertar_avisos(), self.acomodar_avisos()])
    }

    /// Manda al escritorio las filas, si van ahí y cambiaron; si no van, quita las que haya.
    fn sacar_al_escritorio(&mut self) {
        let cartas = if self.avisos_al_escritorio() {
            escritorio::cartas(
                &self.avisos_filas,
                |aviso| self.proyecto_de(aviso),
                self.lang,
            )
        } else {
            Vec::new()
        };
        if self.avisos_escritorio.poner(cartas) {
            escritorio::dibujar(&self.avisos_escritorio.cartas);
        }
    }

    /// Lo que pasó en el escritorio (`Message::Escritorio`). Un clic pasa por el mismo candado que en la ventana.
    pub(crate) fn en_escritorio(&mut self, suceso: Suceso) -> Task<Message> {
        match suceso {
            Suceso::Boton(id, boton) => {
                let ir = [escritorio::IR, escritorio::DEFECTO].contains(&boton.as_str());
                let cuenta = if ir {
                    self.avisos.quieto(&id, self.now)
                } else {
                    self.avisos.clic(&id, &boton, self.now).is_some()
                };
                if !cuenta {
                    return Task::none();
                }
                self.avisos_escritorio.contestado(&id);
                self.en_aviso(if ir {
                    Toque::Ir(id)
                } else {
                    Toque::Boton(id, boton)
                })
            }
            Suceso::Cerrada(id) => {
                self.avisos_escritorio.cerrada(&mut self.avisos, &id);
                Task::none()
            }
            Suceso::Hay(hay) => {
                self.avisos_sin_escritorio = !hay;
                Task::none()
            }
        }
    }

    /// Pide despertar cuando vence el primero que espera, se vea o no: un solo temporizador, otro si cambia la hora.
    fn despertar_avisos(&mut self) -> Task<Message> {
        let vence = self.avisos.vence_primero(self.avisos_cfg.espera());
        if vence == self.avisos_despierta {
            return Task::none();
        }
        self.avisos_despierta = vence;
        let Some(at) = vence else {
            return Task::none();
        };
        let falta = at.saturating_duration_since(self.now);
        Task::perform(async move { tokio::time::sleep(falta).await }, |()| {
            Message::Expire
        })
    }

    /// Abre la ventana con la primera fila, la cierra con la pila vacía y, entre tanto, la acomoda a su alto.
    fn acomodar_avisos(&mut self) -> Task<Message> {
        let alto = alto_de_la_pila(&self.avisos_filas, self.celda_de_avisos());
        let vacia = self.avisos_filas.is_empty() || self.avisos_al_escritorio();
        match self.avisos_ventana {
            None if vacia => Task::none(),
            None => {
                let (id, abierta) = window::open(nueva(alto));
                self.avisos_ventana = Some(id);
                self.avisos_lugar = None;
                abierta
                    .then(preparar)
                    .map(move |pantalla| Message::AvisosLista(id, pantalla))
            }
            Some(id) if vacia => {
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
    /// mientras se vea. Si no se pudo hacer flotante, los avisos se apagan y sus preguntas vuelven a la terminal. Si ya
    /// no es la de la pila, se cierra.
    pub(crate) fn avisos_lista(&mut self, id: window::Id, pantalla: Option<Rect>) -> Task<Message> {
        // La pila se vació mientras esta se abría. Aquel cierre se perdió, porque iced no cierra una ventana que todavía
        // no existe: sin este se quedaría suelta, dibujando la vista principal en chico.
        if self.avisos_ventana != Some(id) {
            return window::close(id);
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
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    use iced_runtime::window::Action as Accion;
    use tsuba_plugin::{AVISOS, Aviso, BotonAviso, Clase, FromPlugin, ToPlugin};

    use std::time::{Duration, Instant};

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
            lista: false,
        };
        let permiso = Fila::Aviso {
            aviso: Box::new(aviso(&app, Clase::Permiso, 2, None)),
            botones: Vec::new(),
            queda: None,
            lista: false,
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

    #[cfg(any(target_os = "macos", target_os = "linux"))]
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
                // En la Mac se muestra cuando ya flota; en Linux, desde que abre.
                !cfg!(target_os = "macos")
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

    #[cfg(any(target_os = "macos", target_os = "linux"))]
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

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_window_that_opens_after_the_stack_emptied_is_closed() {
        let mut app = with_tabs(&["a"], 0);
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let permiso = aviso(&app, Clase::Permiso, 0, None);
        let _ = poner(&mut app, vec![permiso.clone()]);
        let tarde = app.avisos_ventana.expect("se abrió");
        // La pila se vacía antes de que la ventana exista: ese cierre iced lo pierde.
        let _ = poner(&mut app, Vec::new());
        assert_eq!(app.avisos_ventana, None);
        // Y un aviso nuevo abre otra mientras tanto.
        let _ = poner(&mut app, vec![permiso]);
        let otra = app.avisos_ventana.expect("se abrió otra");
        assert_ne!(otra, tarde);
        // La primera termina de abrirse: se cierra esa, y la de ahora sigue.
        let pantalla = Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        };
        let hechas = acciones(app.update(Message::AvisosLista(tarde, Some(pantalla))));
        assert!(
            matches!(hechas.as_slice(), [Hace::Window(Accion::Close(i))] if *i == tarde),
            "{hechas:?}"
        );
        assert_eq!(app.avisos_ventana, Some(otra));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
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

    /// Pone `avisos` como los manda el plugin, sin correr lo que pide: el temporizador de los que vencen espera a
    /// tokio. Devuelve el instante de antes y el de después, entre los que apareció cada uno.
    fn llegan(app: &mut App, avisos: Vec<Aviso>) -> (Instant, Instant) {
        let antes = Instant::now();
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Avisos { avisos },
        ));
        (antes, Instant::now())
    }

    /// Un permiso de `app` que vence con `permiso:soltar:7`.
    fn que_vence(app: &App) -> Aviso {
        let mut permiso = aviso(app, Clase::Permiso, 0, None);
        permiso.vence = Some("permiso:soltar:7".into());
        permiso
    }

    #[test]
    fn the_wait_comes_from_the_config() {
        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.esperar = 10.0;
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let permiso = que_vence(&app);
        let (antes, despues) = llegan(&mut app, vec![permiso]);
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

    #[test]
    fn one_timer_wakes_the_app_for_what_is_not_seen() {
        // Sin avisos a la vista no hay filas ni su tic: un temporizador despierta la app cuando vence el primero.
        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.mostrar = false;
        app.avisos_cfg.esperar = 10.0;
        let permiso = que_vence(&app);
        let (antes, despues) = llegan(&mut app, vec![permiso]);
        assert!(app.avisos_filas.is_empty());
        let vence = app.avisos_despierta.expect("pidió despertar");
        let diez = Duration::from_secs(10);
        assert!(antes + diez <= vence && vence <= despues + diez);
        // Las vueltas de antes no piden otro.
        let _ = app.update(Message::Expire);
        assert_eq!(app.avisos_despierta, Some(vence));
        assert!(soltadas(&app).is_empty());
        // Al despertar, se suelta y ya no hay nada que esperar.
        app.now = vence;
        let _ = app.mover_avisos();
        assert_eq!(
            soltadas(&app),
            [(Some("agentes".to_owned()), "permiso:soltar:7".to_owned())]
        );
        assert_eq!(app.avisos_despierta, None);
    }

    #[test]
    fn the_timer_moves_to_the_next_that_waits() {
        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.mostrar = false;
        app.avisos_cfg.esperar = 10.0;
        let primero = que_vence(&app);
        let mut segundo = aviso(&app, Clase::Pregunta, 0, None);
        segundo.vence = Some("pregunta:soltar:8".into());
        llegan(&mut app, vec![primero.clone()]);
        let uno = app.avisos_despierta.expect("pidió despertar");
        std::thread::sleep(Duration::from_millis(5));
        llegan(&mut app, vec![primero, segundo.clone()]);
        // El que llega después vence después: sigue el del primero.
        assert_eq!(app.avisos_despierta, Some(uno));
        // El primero vence y se suelta: el temporizador pasa al segundo.
        app.now = uno;
        let _ = app.mover_avisos();
        let dos = app.avisos_despierta.expect("pidió despertar otra vez");
        assert!(dos > uno, "{dos:?} {uno:?}");
        assert_eq!(soltadas(&app).len(), 1);
        // Se contesta el segundo y el plugin ya no lo manda: nada que esperar.
        llegan(&mut app, Vec::new());
        assert_eq!(app.avisos_despierta, None);
        // Y si el primero se contesta antes de vencer, también pasa al segundo.
        let primero = que_vence(&app);
        llegan(&mut app, vec![primero.clone()]);
        let uno = app.avisos_despierta.expect("pidió despertar");
        std::thread::sleep(Duration::from_millis(5));
        llegan(&mut app, vec![primero, segundo.clone()]);
        llegan(&mut app, vec![segundo]);
        assert!(app.avisos_despierta.is_some_and(|dos| dos > uno));
    }

    /// Lo que mandan los widgets de la pila con un clic en `p`.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn clic_en_la_pila(app: &App, p: Point) -> Vec<Message> {
        use iced::advanced::layout::{Layout, Limits};
        use iced::advanced::widget::Tree;
        use iced::advanced::{Shell, clipboard};
        use iced::{Rectangle, mouse};

        let size = Size::new(
            ANCHO,
            alto_de_la_pila(&app.avisos_filas, app.celda_de_avisos()),
        );
        let renderer = crate::header::tests::headless();
        let mut e = app.vista_de_avisos();
        let mut tree = Tree::new(e.as_widget());
        let node = e
            .as_widget_mut()
            .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        let mut mandan = Vec::new();
        for ev in [
            mouse::Event::ButtonPressed(mouse::Button::Left),
            mouse::Event::ButtonReleased(mouse::Button::Left),
        ] {
            e.as_widget_mut().update(
                &mut tree,
                &iced::Event::Mouse(ev),
                Layout::new(&node),
                mouse::Cursor::Available(p),
                &renderer,
                &mut clipboard::Null,
                &mut Shell::new(&mut mandan),
                &Rectangle::with_size(size),
            );
        }
        mandan
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_let_go_aviso_closes_with_x() {
        use crate::avisos::vista::Toque;
        use crate::panel_proyecto::tests::{donde, hay, textos_de};

        crate::palette::tests::space_mono();
        crate::palette::tests::fraunces();
        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.esperar = 10.0;
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let permiso = que_vence(&app);
        let id = permiso.id.clone();
        let (_, despues) = llegan(&mut app, vec![permiso]);
        let textos = |app: &App| {
            let alto = alto_de_la_pila(&app.avisos_filas, app.celda_de_avisos());
            textos_de(app.vista_de_avisos(), Size::new(ANCHO, alto))
        };
        // Mientras espera en el aviso, «–».
        let antes = textos(&app);
        assert!(hay(&antes, "–") && !hay(&antes, "×"));
        // Soltado, se queda con «×», y el clic en él lo cierra.
        app.now = despues + Duration::from_secs(10);
        let _ = app.mover_avisos();
        assert_eq!(soltadas(&app).len(), 1);
        let ya = textos(&app);
        assert!(hay(&ya, "×") && !hay(&ya, "–"));
        let mandan = clic_en_la_pila(&app, donde(&ya, "×").center());
        let cierra = |m: &Message| matches!(m, Message::EnAviso(Toque::Cerrar(c)) if *c == id);
        assert!(mandan.iter().any(cierra), "{mandan:?}");
        let _ = app.en_aviso(Toque::Cerrar(id.clone()));
        let _ = app.mover_avisos();
        assert!(app.avisos_filas.is_empty());
        assert_eq!(app.avisos.esperan(), (0, None));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn the_guard_counts_from_when_the_window_shows() {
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

    #[cfg(any(target_os = "macos", target_os = "linux"))]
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
