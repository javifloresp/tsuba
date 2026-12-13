use iced::advanced::widget::Tree;
use iced::keyboard::{self, Key, Modifiers, key};
use iced::widget::canvas;
use iced::window;
use iced_runtime::{Action as Hace, task};
use tsuba_term::{Cmd, Mods, MouseAction};

use super::destino::{lectura, permite};
use super::nativa::FOCO;
use super::*;
use crate::bindings::Action;
use crate::chrome::Chrome;
use crate::frame::Plate;
use crate::header::tests::{px, render_en};
use crate::panel_proyecto::tests::textos;
use crate::preview::tests::{press, scratch, with_row};
use crate::tab_life::tests::with_tabs;

const VENTANA: Size = Size::new(1400.0, 900.0);

fn en_ventana(app: &mut App, size: Size) {
    let _ = app.update(Message::Window(window::Event::Resized(size)));
}

/// Dos pestañas en la Mac, la primera con una página.
fn con_una() -> App {
    let mut app = with_tabs(&["a", "b"], 0);
    app.os = Os::Mac;
    en_ventana(&mut app, VENTANA);
    let serie = app.tabs[0].serie;
    let _ = app.update(Message::Pagina(Aviso::Abrir(
        serie,
        Some(Destino::Web("https://x.dev/a".into())),
    )));
    app
}

fn tecla(app: &mut App, letra: &str, modifiers: Modifiers) -> Task<Message> {
    let key = Key::Character(letra.into());
    app.update(Message::Key(keyboard::Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: key::Physical::Code(key::Code::KeyB),
        location: keyboard::Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    }))
}

const CMD: Modifiers = Modifiers::LOGO;
const CMD_SHIFT: Modifiers = CMD.union(Modifiers::SHIFT);

/// Un clic en la página de la pestaña activa: el foco de la ventana es suyo, y lo avisa.
fn clic_en_la_pagina(app: &mut App) {
    let serie = app.tabs[app.active].serie;
    FOCO.set(Some(serie));
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, Suceso::Foco(true))));
}

/// Un clic en la terminal: AppKit le da el foco a la vista de Iced, y la dirección dice que no lo tiene.
fn clic_en_la_terminal(app: &mut App) {
    let serie = FOCO.take();
    if let Some(serie) = serie {
        let _ = app.update(Message::Pagina(Aviso::Suceso(serie, Suceso::Foco(false))));
    }
    let _ = app.update(press((0, 0), Mods::default(), MouseAction::Press));
    let _ = app.update(Message::Pagina(Aviso::CampoFoco(false)));
}

/// Los mensajes de `task`, corrida hasta el final.
fn corre(task: Task<Message>) -> Vec<Message> {
    use iced::futures::StreamExt;

    let Some(mut pasos) = task::into_stream(task) else {
        return Vec::new();
    };
    let tokio = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    tokio.block_on(async {
        let mut salen = Vec::new();
        while let Some(paso) = pasos.next().await {
            if let Hace::Output(msg) = paso {
                salen.push(msg);
            }
        }
        salen
    })
}

#[test]
fn a_page_only_goes_to_the_web_or_its_own_files() {
    for (url, archivo, principal, va) in [
        ("https://x.dev", false, true, true),
        ("HTTP://x.dev", true, true, true),
        ("file:///Users/ana/.ssh/id", false, true, false),
        ("FILE:///etc/hosts", false, false, false),
        ("file:///r/b.html", true, true, true),
        ("about:srcdoc", false, false, true),
        ("data:text/html,x", false, true, false),
        ("data:text/html,x", false, false, true),
        ("mailto:ana@x.dev", true, true, false),
        ("claude-cli://open", false, true, false),
        ("tsuba:x", true, true, false),
        ("javascript:alert(1)", true, true, false),
        ("", true, true, false),
    ] {
        assert_eq!(
            permite(url, archivo, principal),
            va,
            "{url} {archivo} {principal}"
        );
    }
}

#[test]
fn a_file_reads_its_folder_unless_home_is_inside() {
    let home = Some(Path::new("/Users/ana"));
    let de = |a: &str| lectura(Path::new(a), home).map(Path::to_owned);
    assert_eq!(de("/Users/ana/b/a.html"), Some("/Users/ana/b".into()));
    assert_eq!(de("/tmp/b/a.html"), Some("/tmp/b".into()));
    for a in ["/Users/ana/a.html", "/Users/a.html", "/a.html"] {
        assert_eq!(de(a), None, "{a}");
    }
    assert_eq!(lectura(Path::new("/r/a.html"), None), None, "sin casa");

    // Con enlaces simbólicos manda a dónde llegan: la casa, por otro nombre, es la casa.
    let dir = scratch("casa");
    std::fs::write(dir.join("a.html"), "x").unwrap();
    std::fs::create_dir(dir.join("otra")).unwrap();
    std::os::unix::fs::symlink(&dir, dir.join("otra/casa")).unwrap();
    let dio = de_archivo(&dir.join("otra/casa/a.html"), Some(&dir));
    let a = dir.join("a.html").canonicalize().unwrap();
    let suelto = Destino::Suelto {
        archivo: a,
        dice: (*b"x").into(),
    };
    assert_eq!(dio, Some(suelto));
    assert_eq!(de_archivo(&dir.join("no.html"), Some(&dir)), None);
    assert_eq!(de_archivo(&dir, None), None, "una carpeta no es una página");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_address_reads_what_people_type() {
    let home = Some(Path::new("/Users/ana"));
    let web = |s: &str| Some(Escrito::Web(s.into()));
    for (escrito, va) in [
        ("https://x.dev/a?b#c", web("https://x.dev/a?b#c")),
        (" x.dev ", web("https://x.dev")),
        ("x.dev:8080/a", web("https://x.dev:8080/a")),
        ("localhost:3000", web("http://localhost:3000")),
        ("localhost", web("http://localhost")),
        ("127.0.0.1:5173/b", web("http://127.0.0.1:5173/b")),
        (
            "~/b/a.html",
            Some(Escrito::Archivo("/Users/ana/b/a.html".into())),
        ),
        (
            "/r/mi boceto.html",
            Some(Escrito::Archivo("/r/mi boceto.html".into())),
        ),
        ("", None),
        ("hola", None),
        ("hola que tal.com", None),
        ("javascript:alert(1)", None),
        ("mailto:ana@x.dev", None),
        ("x.dev:puerto", None),
        ("...", None),
    ] {
        assert_eq!(leer(escrito, home), va, "{escrito:?}");
    }
}

#[test]
fn any_change_in_the_folder_is_seen() {
    let dir = scratch("huella");
    let pon = |a: &str, texto: &str| {
        let a = dir.join(a);
        std::fs::create_dir_all(a.parent().unwrap()).unwrap();
        std::fs::write(a, texto).unwrap();
    };
    pon("a.html", "a");
    pon("css/b.css", "b");
    let mut antes = huella(&dir);
    assert_eq!(huella(&dir), antes, "quieta");
    for (que, hace) in [
        ("el css", &(|| pon("css/b.css", "bb")) as &dyn Fn()),
        ("uno nuevo", &|| pon("img/c.png", "c")),
        ("uno menos", &|| {
            std::fs::remove_file(dir.join("a.html")).unwrap()
        }),
    ] {
        hace();
        let ahora = huella(&dir);
        assert_ne!(ahora, antes, "{que}");
        antes = ahora;
    }
    // Lo que no es del boceto no la recarga.
    pon("node_modules/x/y.js", "x");
    pon(".git/index", "x");
    assert_eq!(huella(&dir), antes);
    // Solo un archivo, lo de al lado no cuenta.
    let uno = huella(&dir.join("css/b.css"));
    pon("css/otro.css", "x");
    assert_eq!(huella(&dir.join("css/b.css")), uno);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_page_takes_its_side_and_the_terminals_the_rest() {
    let mut app = con_una();
    let (b, t, p) = (app.body(), app.cuerpo(), app.pagina_rect().unwrap());
    assert!((t.x, t.y, t.h) == (b.x, b.y, b.h) && (p.y, p.h) == (b.y, b.h));
    assert!((p.x + p.w - (b.x + b.w)).abs() < 1.0, "pegada a la derecha");
    assert!((p.x - (t.x + t.w) - INSET).abs() < 0.01);
    assert!((app.visible()[0].1.w - t.w).abs() < 1.0);
    // Es de su pestaña: la otra queda entera.
    let _ = app.update(Message::SelectTab(1));
    assert_eq!((app.cuerpo(), app.pagina_rect()), (b, None));
    let _ = app.update(Message::SelectTab(0));
    assert_eq!(app.pagina_rect(), Some(p));
    // Una ventana donde no caben las dos es de las terminales.
    en_ventana(&mut app, Size::new(480.0, 600.0));
    assert_eq!((app.cuerpo(), app.pagina_rect()), (app.body(), None));
}

#[test]
fn its_divider_drags_and_stops_before_either_disappears() {
    let mut app = con_una();
    let d = app.divisor_de_la_pagina().unwrap().rect;
    let arrastra = |app: &mut App, x: f32| {
        let mueve = iced::mouse::Event::CursorMoved {
            position: Point::new(x, 400.0),
        };
        let _ = app.update(Message::Pointer(mueve, iced::event::Status::Ignored));
    };
    let boton = |app: &mut App, ev| {
        let _ = app.update(Message::Pointer(ev, iced::event::Status::Captured));
    };
    let izq = iced::mouse::Button::Left;
    arrastra(&mut app, d.x);
    boton(&mut app, iced::mouse::Event::ButtonPressed(izq));
    assert!(app.arrastra_la_pagina());
    arrastra(&mut app, d.x - 100.0);
    let movido = app.divisor_de_la_pagina().unwrap().rect.x;
    assert!((movido - (d.x - 100.0)).abs() <= 1.0, "{movido}");
    arrastra(&mut app, 0.0);
    assert!((app.cuerpo().w - MINIMO).abs() <= 1.0);
    arrastra(&mut app, 2_000.0);
    assert!((app.pagina_rect().unwrap().w - MINIMO).abs() <= 1.0);
    boton(&mut app, iced::mouse::Event::ButtonReleased(izq));
    arrastra(&mut app, 600.0);
    assert!(
        (app.pagina_rect().unwrap().w - MINIMO).abs() <= 1.0,
        "ya lo soltó"
    );
}

#[test]
fn cmd_click_opens_the_page_on_the_mac_and_the_preview_for_a_line() {
    let dir = scratch("pagina");
    std::fs::write(dir.join("a.html"), "<p>hola").unwrap();
    let mods = Mods(Mods::SUPER);
    // Una casa que existe, para ubicarla, y que no está en la carpeta del boceto.
    let casa = scratch("otra-casa");
    let clic = |texto: &str| {
        let mut app = with_row(texto, &dir);
        app.os = Os::Mac;
        app.home = Some(casa.clone());
        en_ventana(&mut app, VENTANA);
        let salen = corre(app.update(press((0, 0), mods, MouseAction::Press)));
        for m in salen {
            let _ = app.update(m);
        }
        app
    };
    let app = clic("a.html");
    let archivo = dir.canonicalize().unwrap();
    assert_eq!(
        app.pagina().unwrap().destino,
        Some(Destino::Archivo {
            archivo: archivo.join("a.html"),
            carpeta: archivo
        })
    );
    assert_eq!(app.layers.top(), None);
    // Con su línea, y la que no existe, la vista previa.
    for texto in ["a.html:3", "no.html", "a.rs"] {
        let app = clic(texto);
        assert!(!app.con_pagina(), "{texto}");
        assert!(
            matches!(app.layers.top(), Some(Layer::Preview(_))),
            "{texto}"
        );
    }
    let app = clic("https://x.dev/a");
    assert_eq!(
        app.pagina().unwrap().destino,
        Some(Destino::Web("https://x.dev/a".into()))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cmd_w_closes_the_page_only_when_it_has_the_focus() {
    let mut app = con_una();
    clic_en_la_pagina(&mut app);
    let _ = tecla(&mut app, "w", CMD);
    assert!(!app.con_pagina());
    assert_eq!(app.tabs.len(), 2, "la terminal sigue");
    assert_eq!(app.cuerpo(), app.body());

    let mut app = con_una();
    let _ = tecla(&mut app, "w", CMD);
    assert_eq!(app.tabs.len(), 1);
    assert!(app.paginas.todas.is_empty(), "se va con su pestaña");
}

#[test]
fn cmd_shift_b_hides_it_and_brings_it_back() {
    let mut app = con_una();
    let antes = app.pagina_rect();
    let _ = tecla(&mut app, "b", CMD_SHIFT);
    assert!(app.con_pagina() && app.pagina_rect().is_none());
    assert_eq!(app.cuerpo(), app.body());
    let _ = tecla(&mut app, "b", CMD_SHIFT);
    assert_eq!(app.pagina_rect(), antes);
    // Sin página, una vacía y la dirección lista.
    let _ = app.update(Message::SelectTab(1));
    let _ = tecla(&mut app, "b", CMD_SHIFT);
    assert!(app.escribe_la_direccion());
    assert!(textos(&app).iter().any(|(t, _)| t == "Elegir archivo…"));
    assert_eq!(app.hueco_de_la_pagina(), None, "nada que ver por el hueco");
    // En Linux no hace nada.
    let mut app = with_tabs(&["a"], 0);
    app.os = Os::Linux;
    en_ventana(&mut app, VENTANA);
    let _ = app.action(Action::Pagina);
    assert!(!app.con_pagina());
}

#[test]
fn what_is_typed_in_the_address_never_reaches_the_shell() {
    let mut app = con_una();
    let teclas = |app: &App| {
        let mandadas = app.sent.borrow();
        mandadas
            .iter()
            .filter(|(_, c)| matches!(c, Cmd::Key(_)))
            .count()
    };
    let _ = app.update(Message::Pagina(Aviso::CampoFoco(true)));
    // Una flecha no la toma el campo: llega a la app como cualquier tecla.
    let _ = tecla(&mut app, "x", Modifiers::empty());
    assert_eq!(teclas(&app), 0);
    let _ = app.update(Message::Pagina(Aviso::Campo("hola".into())));
    let dice = |app: &App| app.pagina().unwrap().direccion(None);
    assert_eq!(dice(&app), "hola");
    // Enter con algo que no es una dirección la deja como está, y lo dice.
    let _ = app.update(Message::Pagina(Aviso::Ir));
    assert!(app.info.is_some() && dice(&app) == "hola");
    // Esc la devuelve, y las teclas vuelven a la terminal.
    let _ = app.update(Message::Escape);
    assert_eq!(dice(&app), "https://x.dev/a");
    let _ = tecla(&mut app, "x", Modifiers::empty());
    assert_eq!(teclas(&app), 1);
    let _ = app.update(Message::Pagina(Aviso::Campo("y.dev/b".into())));
    let _ = app.update(Message::Pagina(Aviso::Ir));
    assert_eq!(dice(&app), "https://y.dev/b");
    assert!(!app.escribe_la_direccion());
}

#[test]
fn a_failure_is_read_in_its_place_and_reload_tries_again() {
    let mut app = con_una();
    let serie = app.tabs[0].serie;
    let falla = Suceso::Fallo(Some("no se encontró el servidor".into()));
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, falla)));
    let lee = |app: &App| {
        textos(app)
            .iter()
            .any(|(t, _)| t == "no se encontró el servidor")
    };
    assert!(lee(&app));
    assert_eq!(app.hueco_de_la_pagina(), None);
    let _ = app.update(Message::Pagina(Aviso::Recargar));
    assert!(!lee(&app));
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, Suceso::Cambio)));
    assert_eq!(app.pagina().unwrap().estado.url, "https://x.dev/a");
    // Lo que cuenta la página de una pestaña que ya no está no hace nada.
    let _ = app.update(Message::Pagina(Aviso::Suceso(9_999, Suceso::Foco(true))));
    assert!(!app.pagina_con_teclas());
}

#[test]
fn a_layer_takes_the_clicks_over_the_page() {
    let mut app = con_una();
    assert!(!app.tapa(None).todo);
    let _ = tecla(&mut app, "k", CMD);
    let arriba = app.layers.top().cloned();
    assert_eq!(arriba, Some(Layer::Palette));
    assert!(app.tapa(arriba.as_ref()).todo);
}

/// Si la señal está entera: encendida (`true`) o apagada.
fn encendida(app: &App) -> bool {
    let (luz, filo) = (
        app.paginas.luz.value(),
        app.con_luz(look::linea_suave(), look::acento()),
    );
    assert_eq!(luz, if app.pagina_encendida() { 1.0 } else { 0.0 });
    if !app.pagina_moviendo() {
        let quiere = if luz == 1.0 {
            look::acento()
        } else {
            look::linea_suave()
        };
        assert_eq!(filo.into_rgba8(), quiere.into_rgba8());
    }
    // Con la página encendida, la tecla no es de la terminal.
    if luz == 1.0 {
        assert!(app.pagina_con_teclas());
    }
    luz == 1.0
}

#[test]
fn the_signal_follows_a_click_in_the_page_and_one_in_the_terminal() {
    let mut app = con_una();
    assert!(
        !encendida(&app),
        "al abrirse, las teclas siguen en la terminal"
    );
    clic_en_la_pagina(&mut app);
    assert!(encendida(&app));
    clic_en_la_terminal(&mut app);
    assert!(!encendida(&app));
}

#[test]
fn the_signal_follows_the_keyboard_in_and_out() {
    let mut app = con_una();
    let _ = tecla(&mut app, "l", Modifiers::ALT);
    assert!(encendida(&app));
    let _ = tecla(&mut app, "h", Modifiers::ALT);
    assert!(!encendida(&app));
}

#[test]
fn the_signal_is_off_after_hiding_the_page_and_bringing_it_back() {
    let mut app = con_una();
    clic_en_la_pagina(&mut app);
    for _ in 0..2 {
        let _ = tecla(&mut app, "b", CMD_SHIFT);
        assert!(!encendida(&app) && FOCO.get().is_none());
    }
    // Igual si se escondió con la dirección a medias.
    let _ = app.update(Message::Pagina(Aviso::CampoFoco(true)));
    let _ = app.update(Message::Pagina(Aviso::Campo("y.dev".into())));
    assert!(encendida(&app));
    for _ in 0..2 {
        let _ = tecla(&mut app, "b", CMD_SHIFT);
        assert!(!encendida(&app) && !app.escribe_la_direccion());
    }
    assert_eq!(app.pagina().unwrap().direccion(None), "https://x.dev/a");
}

#[test]
fn a_layer_turns_the_signal_off_and_gives_it_back() {
    let mut app = con_una();
    clic_en_la_pagina(&mut app);
    let _ = tecla(&mut app, "k", CMD);
    assert!(!encendida(&app) && FOCO.get().is_none());
    let _ = app.update(Message::CloseLayer);
    assert!(encendida(&app) && FOCO.get().is_some());
    // Si las teclas eran de la terminal, siguen siéndolo.
    clic_en_la_terminal(&mut app);
    let _ = tecla(&mut app, "k", CMD);
    let _ = app.update(Message::CloseLayer);
    assert!(!encendida(&app));
    // La dirección a medias se deja: la capa se queda las teclas.
    let _ = app.update(Message::Pagina(Aviso::CampoFoco(true)));
    let _ = tecla(&mut app, "k", CMD);
    let _ = app.update(Message::CloseLayer);
    assert!(!encendida(&app) && !app.escribe_la_direccion());
    // Renombrar la pestaña también se queda con las teclas.
    clic_en_la_pagina(&mut app);
    let _ = app.action(Action::RenameTab);
    let _ = app.update(Message::BlinkTick);
    assert!(app.renaming.is_some() && !encendida(&app));
    let _ = app.update(Message::RenameCancel);
    assert!(encendida(&app));
}

#[test]
fn the_signal_is_off_in_another_tab_and_on_the_way_back() {
    let mut app = con_una();
    clic_en_la_pagina(&mut app);
    let _ = tecla(&mut app, "2", CMD);
    assert!(!encendida(&app) && FOCO.get().is_none());
    let _ = tecla(&mut app, "1", CMD);
    assert!(app.pagina_rect().is_some() && !encendida(&app));
}

#[test]
fn closing_the_page_with_cmd_w_leaves_the_keys_in_the_terminal() {
    // Desde la página, desde su dirección, y con el renglón del menú, que no pasa por las teclas.
    for (en_la_direccion, menu) in [(false, false), (true, false), (true, true)] {
        let mut app = con_una();
        if en_la_direccion {
            let _ = app.update(Message::Pagina(Aviso::CampoFoco(true)));
        } else {
            clic_en_la_pagina(&mut app);
        }
        assert!(encendida(&app));
        let _ = if menu {
            let task = app.action(Action::ClosePane);
            let _ = app.update(Message::BlinkTick);
            task
        } else {
            tecla(&mut app, "w", CMD)
        };
        assert!(!app.con_pagina() && !encendida(&app) && FOCO.get().is_none());
        assert_eq!(app.tabs.len(), 2);
    }
}

#[test]
fn the_signal_is_off_without_the_window() {
    let mut app = con_una();
    clic_en_la_pagina(&mut app);
    let _ = app.update(Message::Window(window::Event::Unfocused));
    assert!(!encendida(&app));
    let _ = app.update(Message::Window(window::Event::Focused));
    assert!(encendida(&app), "el foco no se fue de la página");
}

#[test]
fn opening_from_the_address_takes_the_focus_to_the_page() {
    let dir = scratch("foco");
    std::fs::write(dir.join("a.html"), "x").unwrap();
    for escrito in ["y.dev".to_owned(), dir.join("a.html").display().to_string()] {
        let mut app = con_una();
        // Vacía: todavía no hay página que enfocar.
        let _ = app.update(Message::SelectTab(1));
        let _ = tecla(&mut app, "b", CMD_SHIFT);
        assert!(encendida(&app), "se escribe en la dirección");
        let _ = app.update(Message::Key(keyboard::Event::ModifiersChanged(
            Modifiers::empty(),
        )));
        let _ = app.update(Message::Pagina(Aviso::Campo(escrito.clone())));
        for m in corre(app.update(Message::Pagina(Aviso::Ir))) {
            let _ = app.update(m);
        }
        assert!(encendida(&app) && FOCO.get().is_some(), "{escrito}");
        FOCO.take();
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_signal_fades_in_snap_and_jumps_with_reduced_motion() {
    let mut app = con_una();
    let luz = |app: &App| app.paginas.luz.interpolate_with(|v| v, app.now);
    clic_en_la_pagina(&mut app);
    assert!(app.pagina_moviendo() && luz(&app) < 1.0);
    let antes = app.pagina_rect();
    let _ = app.update(Message::Frame(app.now + SNAP));
    assert!(!app.pagina_moviendo());
    assert_eq!(luz(&app), 1.0);
    assert_eq!(app.pagina_rect(), antes, "la página no se mueve");
    app.reducir = true;
    clic_en_la_terminal(&mut app);
    assert!(!app.pagina_moviendo());
    assert_eq!(luz(&app), 0.0);
}

#[test]
fn the_plate_paints_nothing_over_the_page() {
    let pinta = |hueco| {
        let plate = Plate {
            opacity: 1.0,
            tab: Some((200.0, 120.0)),
            hueco,
            chrome: Chrome::new(Size::ZERO, Os::Mac),
            controls: Vec::new(),
            os: Os::Mac,
        };
        // En rojo, lo que hay debajo de Iced.
        let todo = container(canvas(plate).width(Fill).height(Fill))
            .style(|_| container::Style::default().background(Color::from_rgb8(255, 0, 0)));
        render_en(&mut Tree::empty(), todo.into(), VENTANA)
    };
    let (con, sin) = (pinta(Some(500.0)), pinta(None));
    let (x0, x1) = (VENTANA.width - INSET - 500.0, VENTANA.width - INSET);
    let (y0, y1) = (
        BAR + INSET / 2.0 + BARRA,
        VENTANA.height - FOOT - INSET / 2.0,
    );
    let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let en = |pixels: &[u8], x, y| px(pixels, VENTANA.width, x, y);
    for (x, y) in [
        (xm, ym),
        (x0 + 1.0, ym),
        (x1 - 2.0, ym),
        (xm, y0 + 1.0),
        (xm, y1 - 2.0),
    ] {
        assert_eq!(en(&con, x, y), [255, 0, 0], "dentro ({x}, {y})");
        assert_ne!(en(&sin, x, y), [255, 0, 0]);
    }
    for (x, y) in [
        (x0 - 2.0, ym),
        (x1 + 1.0, ym),
        (xm, y0 - 2.0),
        (xm, y1 + 1.0),
        (x0, y1 - 1.0),
    ] {
        assert_eq!(en(&con, x, y), en(&sin, x, y), "fuera ({x}, {y})");
    }
}

/// `TSUBA_PAGINA_PNG=pagina.png cargo test -p tsuba paints_the_page -- --ignored`: la ventana con una página, a 2x. Con
/// `TSUBA_PAGINA_CASO=vacia` o `fallo`, sin nada abierto o sin poder cargar.
#[test]
#[ignore = "escribe un PNG para verlo a ojo"]
fn paints_the_page() {
    let _hueso = crate::look::tests::Hueso;
    let out = std::env::var("TSUBA_PAGINA_PNG").expect("falta TSUBA_PAGINA_PNG");
    crate::palette::tests::space_mono();
    let mut app = con_una();
    let serie = app.tabs[0].serie;
    match std::env::var("TSUBA_PAGINA_CASO").as_deref() {
        Ok("vacia") => {
            app.paginas.todas.clear();
            let _ = app.pagina_vacia();
        }
        Ok("fallo") => {
            let por = "No se puede conectar al servidor.".to_owned();
            let _ = app.suceso(serie, Suceso::Fallo(Some(por)));
        }
        _ => {
            let p = app.pagina_mut().unwrap();
            p.estado.atras = true;
            p.estado.url = "https://x.dev/a".into();
        }
    }
    let pixeles = crate::header::tests::render_a(
        2,
        &iced::Theme::Dark,
        &mut Tree::empty(),
        app.view(),
        VENTANA,
    );
    let (w, h) = (2 * VENTANA.width as u32, 2 * VENTANA.height as u32);
    ::image::save_buffer(out, &pixeles, w, h, ::image::ExtendedColorType::Rgba8).unwrap();
}
