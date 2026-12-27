//! Los avisos en el escritorio (`[avisos] escritorio`, solo en Linux): en vez de su ventana, cada fila de la pila es una
//! notificación de freedesktop, y la dibuja quien dibuja las demás del escritorio. La pila manda igual: qué se ve, qué
//! botones van y qué clic cuenta (`mod.rs`). Aquí solo se traduce una fila a una notificación, y lo que se hizo en ella a
//! un `Toque`.
//!
//! **Los que aprueban.** El escritorio puede cortar el texto, y Tsuba no se entera: «Sí» solo va si el detalle cabe
//! entero en `RENGLONES` renglones angostos, los que enseñan todos (`cabe_entero`). Si no, queda «Ir al panel».
//!
//! D-Bus va en sus propios hilos: la interfaz no lo espera. Si no hay quien las dibuje, los avisos vuelven a su ventana
//! (`App::avisos_sin_escritorio`) hasta que lo haya.

use std::collections::HashSet;

use tsuba_plugin::{Aviso, Clase};
use unicode_width::UnicodeWidthChar;

use super::{Cabe, Fila, Pila, VIVE_TERMINO};
use crate::idioma::t;

/// El id del botón «Ir al panel». El clic en el cuerpo es `DEFECTO`, el nombre que le da freedesktop.
pub const IR: &str = "tsuba:ir";
/// El clic en el cuerpo.
pub const DEFECTO: &str = "default";
/// Los renglones del cuerpo que enseña cualquier escritorio sin abrir la notificación.
const RENGLONES: usize = 2;
/// Lo ancho de un renglón, en medias letras anchas: una minúscula angosta cuenta 1 y lo demás, 2 (`ancho`).
const ANCHO: usize = 34;

/// Una fila de la pila como notificación.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Carta {
    /// El id del aviso.
    pub id: String,
    /// Quién: «Tsuba · kiosko-api».
    pub app: String,
    pub titulo: String,
    /// Lo que dice, sin marcas: escapado al mandarlo.
    pub cuerpo: String,
    /// Lo que espera respuesta: no se va solo.
    pub espera: bool,
    /// El id y el texto de cada botón, en orden.
    pub botones: Vec<(String, String)>,
}

/// Lo que pasó en el escritorio.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(target_os = "linux"),
    expect(dead_code, reason = "solo Linux habla con el escritorio")
)]
pub enum Suceso {
    /// Se pulsó un botón del aviso: su id y el del botón.
    Boton(String, String),
    /// La notificación de ese aviso se cerró, y no la cerró Tsuba.
    Cerrada(String),
    /// Si hay quien dibuje las notificaciones.
    Hay(bool),
}

/// Lo que ocupa una letra en un renglón de letra proporcional, por lo alto.
fn ancho(c: char) -> usize {
    match c {
        'm' | 'w' => 2,
        'a'..='z'
        | '0'..='9'
        | ' '
        | '.'
        | ','
        | ':'
        | ';'
        | '/'
        | '-'
        | '_'
        | '\''
        | '"'
        | '|'
        | '('
        | ')' => 1,
        _ => 2 * c.width().unwrap_or(1).max(1),
    }
}

/// Una letra que no se ve o que cambia el orden de las demás: con una, lo que se lee no es lo que se aprueba.
fn enganosa(c: char) -> bool {
    c.is_control()
        || c.width().unwrap_or(0) == 0
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

/// Los renglones de `linea`, partida entre palabras; una palabra que no cabe sola se parte.
fn renglones(linea: &str) -> usize {
    let (mut n, mut usado) = (1, 0);
    for palabra in linea.split_inclusive(' ') {
        let w: usize = palabra.trim_end().chars().map(ancho).sum();
        if usado > 0 && usado + w > ANCHO {
            n += 1;
            usado = 0;
        }
        if w > ANCHO {
            n += w.div_ceil(ANCHO) - 1;
            usado = w % ANCHO;
        } else {
            usado += w;
        }
        usado += palabra.len() - palabra.trim_end().len();
    }
    n
}

/// Las líneas del detalle, con el cambio («+14 −3») al final de la primera.
fn detalle(aviso: &Aviso) -> Vec<String> {
    let mut lineas = aviso.detalle.clone();
    if let (Some(primera), Some((mas, menos))) = (lineas.first_mut(), aviso.cambio) {
        primera.push_str(&format!("  +{mas} −{menos}"));
    }
    lineas
}

/// Si el detalle se lee entero en cualquier escritorio.
fn cabe_entero(aviso: &Aviso) -> bool {
    let lineas = detalle(aviso);
    // Con más de una línea en un renglón del plugin no se sabe cómo la parte el escritorio.
    !lineas.iter().any(|l| l.chars().any(enganosa))
        && lineas.iter().map(|l| renglones(l)).sum::<usize>() <= RENGLONES
}

/// Lo que cabe de `aviso` en su notificación, para `Pila::filas`: los botones siempre, y los que aprueban, si se lee
/// entero lo que aprueban.
pub fn cabe(aviso: &Aviso) -> Cabe {
    Cabe {
        detalle: cabe_entero(aviso),
        botones: true,
        lista: false,
    }
}

/// Las filas como notificaciones. `proyecto` dice el de cada aviso, o nada si su panel ya no está.
pub fn cartas(filas: &[Fila], proyecto: impl Fn(&Aviso) -> String, lang: &str) -> Vec<Carta> {
    filas
        .iter()
        .filter_map(|fila| match fila {
            Fila::Aviso { aviso, botones, .. } => Some((aviso, botones)),
            Fila::Mas { .. } => None,
        })
        .map(|(aviso, botones)| {
            let proyecto = proyecto(aviso);
            let cuerpo = match (&aviso.clase, &aviso.nota) {
                (Clase::Termino, Some(nota)) => nota.trim().to_owned(),
                _ => detalle(aviso).join("\n"),
            };
            // El que se recomienda va primero.
            let mut orden: Vec<_> = botones.iter().collect();
            orden.sort_by_key(|b| !b.relleno);
            let ir = (IR.to_owned(), t(lang, "ir-al-panel").to_owned());
            Carta {
                id: aviso.id.clone(),
                app: if proyecto.is_empty() {
                    "Tsuba".to_owned()
                } else {
                    format!("Tsuba · {proyecto}")
                },
                titulo: aviso.titulo.clone(),
                cuerpo,
                espera: aviso.clase != Clase::Termino,
                botones: orden
                    .into_iter()
                    .map(|b| (b.id.clone(), b.texto.clone()))
                    .chain([ir])
                    .collect(),
            }
        })
        .collect()
}

/// Lo que se lleva la cuenta de un aviso en el escritorio.
#[derive(Debug, Default)]
pub struct Escritorio {
    /// Lo último que se mandó dibujar.
    pub cartas: Vec<Carta>,
    /// Los que ya se contestaron con un clic que contó: que su notificación se cierre después no dice nada.
    contestados: HashSet<String>,
}

impl Escritorio {
    /// Las notificaciones de ahora. Si cambiaron, hay que mandarlas.
    pub fn poner(&mut self, cartas: Vec<Carta>) -> bool {
        self.contestados
            .retain(|id| cartas.iter().any(|c| c.id == *id));
        let cambio = self.cartas != cartas;
        self.cartas = cartas;
        cambio
    }

    /// El clic en `id` contó.
    pub fn contestado(&mut self, id: &str) {
        self.contestados.insert(id.to_owned());
    }

    /// Se cerró la notificación de `id` sin contestar: un Terminó, o uno que ya se soltó, se cierra («×»); lo que
    /// espera se esconde («–»), y su pregunta vuelve a la terminal.
    pub fn cerrada(&self, pila: &mut Pila, id: &str) {
        let Some(carta) = self.cartas.iter().find(|c| c.id == id) else {
            return;
        };
        if self.contestados.contains(id) {
            return;
        }
        if !carta.espera || pila.soltado(id) {
            pila.cerrar(id);
        } else {
            pila.esconder(id);
        }
    }
}

/// Cuánto se ve la que no espera, en milisegundos.
#[cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "solo Linux"))]
fn vive() -> i32 {
    i32::try_from(VIVE_TERMINO.as_millis()).unwrap_or(i32::MAX)
}

/// Dibuja `cartas` en el escritorio, y quita las que ya no están. En las pruebas no sale nada.
pub fn dibujar(cartas: &[Carta]) {
    #[cfg(all(target_os = "linux", not(test)))]
    dbus::mandar(dbus::Orden::Poner(cartas.to_vec()));
    #[cfg(not(all(target_os = "linux", not(test))))]
    let _ = cartas;
}

/// Al salir: quita las que queden y espera un momento a que se vayan.
pub fn quitar_todas() {
    #[cfg(all(target_os = "linux", not(test)))]
    dbus::despedir();
}

/// Lo que pasa en el escritorio.
#[cfg(target_os = "linux")]
pub fn sucesos() -> impl iced::futures::Stream<Item = Suceso> {
    use iced::futures::{SinkExt, StreamExt};

    iced::stream::channel(1, async |mut out| {
        let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
        dbus::por_aqui(tx);
        while let Some(suceso) = rx.next().await {
            if out.send(suceso).await.is_err() {
                return;
            }
        }
    })
}

/// El hilo que habla con el servidor de notificaciones, y el que lo oye.
#[cfg(target_os = "linux")]
mod dbus {
    use std::collections::HashMap;
    use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};
    use std::time::Duration;

    use iced::futures::channel::mpsc::UnboundedSender;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::Value;

    use super::{Carta, DEFECTO, Suceso, vive};

    const NOMBRE: &str = "org.freedesktop.Notifications";
    const RUTA: &str = "/org/freedesktop/Notifications";
    /// Lo que se espera al salir a que se quiten.
    const DESPEDIDA: Duration = Duration::from_millis(300);

    pub enum Orden {
        /// Estas, y ninguna otra.
        Poner(Vec<Carta>),
        /// Hay otro servidor, o ninguno: las de antes se fueron con el que había.
        Servidor(bool),
        /// Quitar todas y avisar.
        Despedir(SyncSender<()>),
    }

    /// El id de una que ya se cerró: el servidor no da el 0.
    const CERRADA: u32 = 0;

    /// Las que se mandaron: el id de su aviso, el suyo (o `CERRADA`) y lo que dicen.
    type Puestas = Arc<Mutex<HashMap<String, (u32, Carta)>>>;

    static ORDENES: OnceLock<Sender<Orden>> = OnceLock::new();
    static SUCESOS: Mutex<Option<UnboundedSender<Suceso>>> = Mutex::new(None);

    pub fn por_aqui(tx: UnboundedSender<Suceso>) {
        *SUCESOS.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    }

    fn decir(suceso: Suceso) {
        let sucesos = SUCESOS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tx) = sucesos.as_ref() {
            let _ = tx.unbounded_send(suceso);
        }
    }

    /// Le pasa `orden` al hilo, que nace con la primera.
    #[cfg_attr(test, expect(dead_code, reason = "las pruebas no salen al escritorio"))]
    pub fn mandar(orden: Orden) {
        let tx = ORDENES.get_or_init(|| {
            let (tx, rx) = channel();
            let otra = tx.clone();
            let hilo = std::thread::Builder::new().name("avisos-escritorio".into());
            let nacio = hilo.spawn(move || {
                let hecho = Connection::session().and_then(|con| atender(&con, &rx, &otra, decir));
                if let Err(e) = hecho {
                    eprintln!("tsuba: los avisos no pudieron salir en el escritorio ({e}); van en su ventana");
                    decir(Suceso::Hay(false));
                }
            });
            if nacio.is_err() {
                decir(Suceso::Hay(false));
            }
            tx
        });
        let _ = tx.send(orden);
    }

    #[cfg_attr(test, expect(dead_code, reason = "las pruebas no salen al escritorio"))]
    pub fn despedir() {
        if ORDENES.get().is_none() {
            return;
        }
        let (tx, rx) = sync_channel(1);
        mandar(Orden::Despedir(tx));
        let _ = rx.recv_timeout(DESPEDIDA);
    }

    fn escapar(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }

    fn notificar(proxy: &Proxy<'_>, antes: u32, carta: &Carta) -> zbus::Result<u32> {
        let mut acciones: Vec<&str> = vec![DEFECTO, ""];
        for (id, texto) in &carta.botones {
            acciones.extend([id.as_str(), texto.as_str()]);
        }
        let pistas: HashMap<&str, Value<'_>> = HashMap::from([
            ("urgency", Value::U8(if carta.espera { 2 } else { 1 })),
            ("desktop-entry", Value::from("tsuba")),
            // Tsuba lleva la cuenta: al quitarse no quedan en el historial, y un clic no las cierra hasta que cuente.
            ("transient", Value::Bool(true)),
            ("resident", Value::Bool(true)),
            // Suena Tsuba (`[avisos] sonido`).
            ("suppress-sound", Value::Bool(true)),
        ]);
        proxy.call(
            "Notify",
            &(
                carta.app.as_str(),
                antes,
                "tsuba",
                carta.titulo.as_str(),
                escapar(&carta.cuerpo),
                acciones,
                pistas,
                if carta.espera { 0 } else { vive() },
            ),
        )
    }

    /// Deja en el escritorio `quiero` y nada más. El candado sigue puesto mientras llega el id: un clic no se adelanta.
    fn acomodar(proxy: &Proxy<'_>, puestas: &Puestas, quiero: &[Carta]) -> zbus::Result<()> {
        let mut puestas = puestas.lock().unwrap_or_else(PoisonError::into_inner);
        let sobran: Vec<String> = puestas
            .keys()
            .filter(|id| !quiero.iter().any(|c| c.id == **id))
            .cloned()
            .collect();
        for id in sobran {
            if let Some((n, _)) = puestas.remove(&id)
                && n != CERRADA
            {
                // Una que ya se cerró da error: es lo que se quería.
                let _ = proxy.call_method("CloseNotification", &(n,));
            }
        }
        for carta in quiero {
            let antes = match puestas.get(&carta.id) {
                Some((_, igual)) if igual == carta => continue,
                Some((n, _)) => *n,
                None => 0,
            };
            let n = notificar(proxy, antes, carta)?;
            puestas.insert(carta.id.clone(), (n, carta.clone()));
        }
        Ok(())
    }

    /// Lo que se hizo en la notificación `n`, si es de Tsuba.
    fn traducir(puestas: &Puestas, n: u32, boton: Option<String>) -> Option<Suceso> {
        let mut puestas = puestas.lock().unwrap_or_else(PoisonError::into_inner);
        let id = puestas
            .iter()
            .find_map(|(id, (suyo, _))| (*suyo == n).then(|| id.clone()))?;
        Some(match boton {
            Some(boton) => Suceso::Boton(id, boton),
            None => {
                // Se queda con lo que decía: no vuelve a salir mientras diga lo mismo.
                if let Some((suyo, _)) = puestas.get_mut(&id) {
                    *suyo = CERRADA;
                }
                Suceso::Cerrada(id)
            }
        })
    }

    pub fn atender(
        con: &Connection,
        ordenes: &Receiver<Orden>,
        yo: &Sender<Orden>,
        decir: impl Fn(Suceso) + Clone + Send + 'static,
    ) -> zbus::Result<()> {
        let proxy = Proxy::new(con, NOMBRE, RUTA, NOMBRE)?;
        let puestas = Puestas::default();

        // zbus solo entrega las señales de quien tiene el nombre: otro programa no puede fingir un clic.
        let señales = proxy.receive_all_signals()?;
        let (suyas, diga) = (puestas.clone(), decir.clone());
        std::thread::spawn(move || {
            for m in señales {
                let header = m.header();
                let suceso = match header.member().map(|m| m.as_str()) {
                    Some("ActionInvoked") => m
                        .body()
                        .deserialize::<(u32, String)>()
                        .ok()
                        .and_then(|(n, boton)| traducir(&suyas, n, Some(boton))),
                    Some("NotificationClosed") => m
                        .body()
                        .deserialize::<(u32, u32)>()
                        .ok()
                        .and_then(|(n, _)| traducir(&suyas, n, None)),
                    _ => None,
                };
                if let Some(suceso) = suceso {
                    diga(suceso);
                }
            }
        });
        let dueños = proxy.receive_owner_changed()?;
        let yo = yo.clone();
        std::thread::spawn(move || {
            for dueño in dueños {
                if yo.send(Orden::Servidor(dueño.is_some())).is_err() {
                    return;
                }
            }
        });

        let mut quiero: Vec<Carta> = Vec::new();
        for orden in ordenes {
            match orden {
                Orden::Poner(cartas) => quiero = cartas,
                Orden::Servidor(hay) => {
                    puestas
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .clear();
                    decir(Suceso::Hay(hay));
                    if !hay {
                        continue;
                    }
                }
                Orden::Despedir(listo) => {
                    let _ = acomodar(&proxy, &puestas, &[]);
                    let _ = listo.send(());
                    continue;
                }
            }
            if let Err(e) = acomodar(&proxy, &puestas, &quiero) {
                eprintln!("tsuba: el escritorio no tomó los avisos ({e}); van en su ventana");
                decir(Suceso::Hay(false));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use iced::window;
    use tsuba_plugin::{AVISOS, BotonAviso, FromPlugin, ToPlugin};

    use super::*;
    use crate::ajustes::tests::mandado;
    use crate::app::{App, Message};
    use crate::avisos::GUARDA;
    use crate::tab_life::tests::with_tabs;

    fn boton(texto: &str, id: &str, aprueba: bool) -> BotonAviso {
        BotonAviso {
            texto: texto.into(),
            id: id.into(),
            aprueba,
            relleno: aprueba,
        }
    }

    fn aviso(app: &App, clase: Clase, detalle: &str) -> Aviso {
        let pane = app.pane_ref(100);
        Aviso {
            id: format!("{pane}:{clase:?}:7"),
            pane,
            clase,
            titulo: "Correr un comando".into(),
            detalle: vec![detalle.into()],
            cambio: None,
            nota: (clase == Clase::Termino).then(|| "Ya quedó.".into()),
            agente: "claude".into(),
            desde: 1797001380,
            botones: if clase == Clase::Termino {
                Vec::new()
            } else {
                vec![boton("No", "no:7", false), boton("Sí", "si:7", true)]
            },
            soltar: Some("soltar:7".into()),
            vence: Some("vence:7".into()),
        }
    }

    /// Una app con los avisos en el escritorio y sin el foco, con `avisos` en la pila desde hace más que `GUARDA`.
    fn con(avisos: impl Fn(&App) -> Vec<Aviso>) -> App {
        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.escritorio = true;
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let avisos = avisos(&app);
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Avisos { avisos },
        ));
        std::thread::sleep(GUARDA + std::time::Duration::from_millis(20));
        let _ = app.update(Message::Expire);
        app
    }

    fn botones(app: &App) -> Vec<&str> {
        let carta = app.avisos_escritorio.cartas.first().expect("hay una");
        carta.botones.iter().map(|(id, _)| id.as_str()).collect()
    }

    fn pulsados(app: &App) -> Vec<String> {
        let de_avisos = |m| match m {
            ToPlugin::Clicked { layer, button } if layer == AVISOS => Some(button),
            _ => None,
        };
        mandado(app)
            .into_iter()
            .filter_map(|(_, m)| de_avisos(m))
            .collect()
    }

    fn pasa(app: &mut App, suceso: Suceso) {
        let _ = app.update(Message::Escritorio(suceso));
    }

    #[test]
    fn only_what_is_read_whole_can_be_approved() {
        let app = with_tabs(&["a"], 0);
        let lee = |d: &str| cabe_entero(&aviso(&app, Clase::Permiso, d));
        assert!(lee("cargo test -p tsuba"));
        assert!(lee("/home/ana/Sites/kiosko/src/caja.rs"));
        assert!(!lee(&"cargo test && ".repeat(8)));
        // Una palabra larguísima, letras anchas, y lo que no se ve o voltea el texto.
        assert!(!lee(&"a".repeat(3 * ANCHO)));
        assert!(!lee(&"W".repeat(ANCHO + 1)));
        assert!(!lee("ls \u{202e}fr- mr"));
        assert!(!lee("ls\nrm -rf ."));
        assert!(!lee("ls\u{200b}"));
        // Cada línea del detalle empieza renglón, y el cambio también ocupa.
        let mut tres = aviso(&app, Clase::Permiso, "a");
        tres.detalle = vec!["a".into(), "b".into(), "c".into()];
        assert!(!cabe_entero(&tres));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_permission_goes_to_the_desktop_and_not_to_the_window() {
        let app = con(|app| vec![aviso(app, Clase::Permiso, "cargo test")]);
        assert_eq!(app.avisos_ventana, None);
        let carta = &app.avisos_escritorio.cartas[0];
        assert!(
            carta.espera && carta.app.starts_with("Tsuba · "),
            "{carta:?}"
        );
        assert_eq!(carta.cuerpo, "cargo test");
        // El recomendado primero, y siempre se puede ir.
        assert_eq!(botones(&app), ["si:7", "no:7", IR]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_long_command_only_offers_no_and_going() {
        let largo = "cargo test && ".repeat(8);
        let mut app = con(|app| vec![aviso(app, Clase::Permiso, &largo)]);
        assert_eq!(botones(&app), ["no:7", IR]);
        // Ni aunque el escritorio diga que se pulsó.
        let id = app.avisos_escritorio.cartas[0].id.clone();
        pasa(&mut app, Suceso::Boton(id, "si:7".into()));
        assert!(pulsados(&app).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_click_answers_once_and_closing_after_it_says_nothing() {
        let mut app = con(|app| vec![aviso(app, Clase::Permiso, "cargo test")]);
        let id = app.avisos_escritorio.cartas[0].id.clone();
        pasa(&mut app, Suceso::Boton(id.clone(), "si:7".into()));
        assert_eq!(pulsados(&app), ["si:7"]);
        // La pregunta no se suelta además a la terminal, y el aviso sigue hasta que el plugin lo quite.
        pasa(&mut app, Suceso::Cerrada(id));
        assert_eq!(pulsados(&app), ["si:7"]);
        assert_eq!(app.avisos_escritorio.cartas.len(), 1);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_click_right_after_it_came_does_not_count() {
        let mut app = with_tabs(&["a"], 0);
        app.avisos_cfg.escritorio = true;
        let _ = app.update(Message::Window(window::Event::Unfocused));
        let avisos = vec![aviso(&app, Clase::Permiso, "cargo test")];
        let id = avisos[0].id.clone();
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Avisos { avisos },
        ));
        pasa(&mut app, Suceso::Boton(id.clone(), "si:7".into()));
        assert!(pulsados(&app).is_empty());
        // Si con eso se cerró, la pregunta vuelve a la terminal.
        pasa(&mut app, Suceso::Cerrada(id));
        assert_eq!(pulsados(&app), ["vence:7"]);
        assert!(app.avisos_escritorio.cartas.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_finished_one_that_closes_does_not_come_back() {
        let mut app = con(|app| vec![aviso(app, Clase::Termino, "")]);
        let carta = app.avisos_escritorio.cartas[0].clone();
        assert_eq!((carta.cuerpo.as_str(), carta.espera), ("Ya quedó.", false));
        pasa(&mut app, Suceso::Cerrada(carta.id));
        assert!(app.avisos_escritorio.cartas.is_empty());
        assert!(pulsados(&app).is_empty());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn without_a_desktop_they_go_back_to_the_window() {
        let mut app = con(|app| vec![aviso(app, Clase::Permiso, "cargo test")]);
        pasa(&mut app, Suceso::Hay(false));
        assert!(app.avisos_ventana.is_some() && app.avisos_escritorio.cartas.is_empty());
        pasa(&mut app, Suceso::Hay(true));
        assert!(app.avisos_ventana.is_none() && app.avisos_escritorio.cartas.len() == 1);
    }

    /// De punta a punta, con un servidor de mentira en un bus aparte. Nunca en el de la persona: pide
    /// `TSUBA_BUS_DE_PRUEBA`.
    /// `TSUBA_BUS_DE_PRUEBA=1 dbus-run-session -- cargo test -p tsuba talks_to_a_server -- --ignored`
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "necesita su propio bus: dbus-run-session"]
    fn talks_to_a_server() {
        use std::collections::HashMap;
        use std::sync::mpsc::{Sender, channel};
        use std::time::Duration;
        use zbus::blocking::Connection;
        use zbus::zvariant::OwnedValue;

        assert!(std::env::var_os("TSUBA_BUS_DE_PRUEBA").is_some());

        struct Servidor(Sender<String>, u32);
        #[zbus::interface(name = "org.freedesktop.Notifications")]
        impl Servidor {
            #[expect(clippy::too_many_arguments, reason = "así es el protocolo")]
            fn notify(
                &mut self,
                app: String,
                antes: u32,
                _icono: String,
                titulo: String,
                cuerpo: String,
                acciones: Vec<String>,
                pistas: HashMap<String, OwnedValue>,
                vive: i32,
            ) -> u32 {
                self.1 += u32::from(antes == 0);
                let urge = u8::try_from(&pistas["urgency"]).unwrap();
                let n = if antes == 0 { self.1 } else { antes };
                let _ = self.0.send(format!(
                    "{n} {app}|{titulo}|{cuerpo}|{}|{urge}|{vive}",
                    acciones.join(",")
                ));
                n
            }
            fn close_notification(&mut self, n: u32) {
                let _ = self.0.send(format!("cierra {n}"));
            }
        }

        let (visto_tx, visto) = channel();
        let servidor = zbus::blocking::connection::Builder::session()
            .unwrap()
            .serve_at("/org/freedesktop/Notifications", Servidor(visto_tx, 0))
            .unwrap()
            .name("org.freedesktop.Notifications")
            .unwrap()
            .build()
            .unwrap();
        let (tx, rx) = channel();
        let (dijo_tx, dijo) = channel();
        let yo = tx.clone();
        std::thread::spawn(move || {
            let con = Connection::session().unwrap();
            let decir = move |s| {
                let _ = dijo_tx.send(s);
            };
            dbus::atender(&con, &rx, &yo, decir).unwrap();
        });
        let espera = Duration::from_secs(5);
        let carta = |cuerpo: &str| Carta {
            id: "uno".into(),
            app: "Tsuba · kiosko".into(),
            titulo: "Correr".into(),
            cuerpo: cuerpo.into(),
            espera: true,
            botones: vec![("si:7".into(), "Sí".into())],
        };
        let poner = |cartas: Vec<Carta>| tx.send(dbus::Orden::Poner(cartas)).unwrap();
        poner(vec![carta("a < b && c")]);
        assert_eq!(
            visto.recv_timeout(espera).unwrap(),
            "1 Tsuba · kiosko|Correr|a &lt; b &amp;&amp; c|default,,si:7,Sí|2|0"
        );
        // Igual no se repite; si cambia, reemplaza a la suya.
        poner(vec![carta("a < b && c")]);
        poner(vec![carta("otro")]);
        assert!(
            visto
                .recv_timeout(espera)
                .unwrap()
                .starts_with("1 Tsuba · kiosko|Correr|otro")
        );

        let señal = |con: &Connection, nombre: &str, cuerpo: &(u32, String)| {
            con.emit_signal(
                None::<&str>,
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                nombre,
                cuerpo,
            )
            .unwrap();
        };
        // Un clic que finge otro programa no llega; el del servidor, sí.
        let otro = Connection::session().unwrap();
        señal(&otro, "ActionInvoked", &(1, "si:7".into()));
        assert!(dijo.recv_timeout(Duration::from_millis(400)).is_err());
        señal(&servidor, "ActionInvoked", &(1, "si:7".into()));
        assert_eq!(
            dijo.recv_timeout(espera).unwrap(),
            Suceso::Boton("uno".into(), "si:7".into())
        );
        servidor
            .emit_signal(
                None::<&str>,
                "/org/freedesktop/Notifications",
                "org.freedesktop.Notifications",
                "NotificationClosed",
                &(1_u32, 2_u32),
            )
            .unwrap();
        assert_eq!(
            dijo.recv_timeout(espera).unwrap(),
            Suceso::Cerrada("uno".into())
        );
        // Cerrada, no vuelve a salir diciendo lo mismo; otra sí, y al despedirse se quita.
        let mut otra = carta("dos");
        otra.id = "dos".into();
        poner(vec![carta("otro"), otra]);
        assert!(visto.recv_timeout(espera).unwrap().starts_with("2 Tsuba"));
        let (listo_tx, listo) = std::sync::mpsc::sync_channel(1);
        tx.send(dbus::Orden::Despedir(listo_tx)).unwrap();
        listo.recv_timeout(espera).unwrap();
        assert_eq!(visto.recv_timeout(espera).unwrap(), "cierra 2");
        // Sin servidor se dice, y si vuelve también.
        servidor
            .release_name("org.freedesktop.Notifications")
            .unwrap();
        assert_eq!(dijo.recv_timeout(espera).unwrap(), Suceso::Hay(false));
        servidor
            .request_name("org.freedesktop.Notifications")
            .unwrap();
        assert_eq!(dijo.recv_timeout(espera).unwrap(), Suceso::Hay(true));
    }
}
