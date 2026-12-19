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
pub(super) fn con_una() -> App {
    let mut app = with_tabs(&["a", "b"], 0);
    app.en_os(Os::Mac);
    en_ventana(&mut app, VENTANA);
    let serie = app.tabs[0].serie;
    let _ = app.update(Message::Pagina(Aviso::Abrir(
        serie,
        Some(Destino::Web("https://x.dev/a".into())),
    )));
    app
}

pub(super) fn tecla(app: &mut App, letra: &str, modifiers: Modifiers) -> Task<Message> {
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

fn falla(motivo: Motivo, url: &str) -> Suceso {
    let falla = Falla {
        motivo,
        url: url.into(),
        archivo: url.strip_prefix("file://").map(Into::into),
    };
    Suceso::Fallo {
        falla,
        pedida: true,
    }
}

/// Lo que cuenta la página de la pestaña activa.
fn cuenta(app: &mut App, suceso: Suceso) {
    let serie = app.tabs[app.active].serie;
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, suceso)));
}

pub(super) fn web(app: &App) -> &Web {
    app.pagina().unwrap().web.as_ref().unwrap()
}

fn lee(app: &App, que: &str) -> bool {
    textos(app).iter().any(|(t, _)| t == que)
}

/// Un clic en la página de la pestaña activa: el foco de la ventana es suyo, y lo avisa.
pub(super) fn clic_en_la_pagina(app: &mut App) {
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
pub(super) fn corre(task: Task<Message>) -> Vec<Message> {
    use iced::futures::StreamExt;

    let Some(mut pasos) = task::into_stream(task) else {
        return Vec::new();
    };
    let tokio = tokio::runtime::Builder::new_current_thread()
        .enable_time()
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
    let mut antes = huella(&dir, None);
    assert_eq!(huella(&dir, None), antes, "quieta");
    for (que, hace) in [
        ("el css", &(|| pon("css/b.css", "bb")) as &dyn Fn()),
        ("uno nuevo", &|| pon("img/c.png", "c")),
        ("uno menos", &|| {
            std::fs::remove_file(dir.join("a.html")).unwrap()
        }),
    ] {
        hace();
        let ahora = huella(&dir, None);
        assert_ne!(ahora, antes, "{que}");
        antes = ahora;
    }
    // Lo que no es del boceto no la recarga.
    pon("node_modules/x/y.js", "x");
    pon(".git/index", "x");
    assert_eq!(huella(&dir, None), antes);
    // Solo un archivo, lo de al lado no cuenta.
    let uno = huella(&dir.join("css/b.css"), None);
    pon("css/otro.css", "x");
    assert_eq!(huella(&dir.join("css/b.css"), None), uno);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_page_is_its_own_panel_and_the_terminal_ends_where_the_gap_starts() {
    let mut app = con_una();
    let (b, t, p) = (app.body(), app.cuerpo(), app.pagina_rect().unwrap());
    let terminal = app.panel_de_la_terminal();
    // Del encabezado al marco de abajo los dos, con un solo marco entre ellos y otro a la derecha.
    for panel in [terminal, p] {
        assert_eq!(
            (panel.y, panel.y + panel.h),
            (BAR, VENTANA.height - PANEL_GAP)
        );
    }
    assert_eq!(terminal.x, RAIL);
    assert!((p.x - (terminal.x + terminal.w) - PANEL_GAP).abs() < 0.01);
    assert!((p.x + p.w - (VENTANA.width - PANEL_GAP)).abs() < 0.01);
    assert!(
        (p.x / VENTANA.width - 0.53).abs() < 0.01,
        "el boceto la pone al 53 %"
    );
    // La rejilla conserva su margen adentro de su panel.
    assert_eq!((t.x, t.y, t.h), (b.x, b.y, b.h));
    assert!((terminal.x + terminal.w - (t.x + t.w) - INSET).abs() < 0.01);
    assert!((app.visible()[0].1.w - t.w).abs() < 1.0);
    // El pie, solo bajo la terminal: su barra termina con el panel.
    let pie = app.chrome_del_pie().footer;
    assert!((pie.x + pie.w - PANEL_GAP - (terminal.x + terminal.w)).abs() < 0.01);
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
fn without_a_page_everything_is_where_it_was() {
    let mut nunca = with_tabs(&["a", "b"], 0);
    nunca.en_os(Os::Mac);
    en_ventana(&mut nunca, VENTANA);
    let mut escondida = con_una();
    let _ = tecla(&mut escondida, "b", CMD_SHIFT);
    let mut cerrada = con_una();
    let _ = cerrada.update(Message::Pagina(Aviso::Cerrar));
    for app in [&nunca, &escondida, &cerrada] {
        assert_eq!(app.cuerpo(), app.body());
        assert_eq!(app.chrome_del_pie(), app.chrome);
        assert_eq!(app.lado_de_la_pagina(), 0.0);
        assert_eq!(
            (app.pagina_en_la_placa(), app.divisor_de_la_pagina()),
            (None, None)
        );
        assert_eq!(
            app.panel_de_la_terminal(),
            Rect {
                x: RAIL,
                y: BAR,
                w: VENTANA.width - RAIL - PANEL_GAP,
                h: VENTANA.height - BAR - PANEL_GAP,
            }
        );
    }
}

#[test]
fn the_active_tab_is_drawn_over_either_panel_and_over_the_gap() {
    use crate::look::{marco, terminal};

    let _aztlan = crate::look::tests::poner(crate::tema::tests::tema("aztlan"));
    let ancho = 600.0;
    let (t, p) = paneles(VENTANA, Some(ancho));
    let p = p.unwrap();
    let hueco = t.x + t.w;
    let color = |c: Color| {
        let [r, g, b, _] = c.into_rgba8();
        [r, g, b]
    };
    let (panel, fondo) = (color(terminal(1.0)), color(marco(1.0)));
    assert_ne!(panel, fondo);
    for x in [
        t.x + 100.0,
        hueco - 100.0,
        hueco - 60.0,
        hueco - 57.0,
        hueco - 40.0,
        p.x - 2.0,
        p.x + 3.0,
        p.x + 100.0,
    ] {
        let plate = Plate {
            opacity: 1.0,
            tab: Some((x, 120.0)),
            pagina: Some(Lado {
                ancho,
                hueco: false,
            }),
            tinta: None,
            chrome: Chrome::new(Size::ZERO, Os::Mac),
            controls: Vec::new(),
            os: Os::Mac,
        };
        let pixels = render_en(
            &mut Tree::empty(),
            canvas(plate).width(Fill).height(Fill).into(),
            VENTANA,
        );
        let en = |x: f32, y: f32| px(&pixels, VENTANA.width, x, y);
        for dx in [12.0, 60.0, 108.0] {
            for y in [12.0, 30.0, BAR - 2.0] {
                assert_eq!(en(x + dx, y), panel, "la ficha en {x}: ({}, {y})", x + dx);
            }
        }
        // Se une al panel que más tiene debajo, sin una raya entre los dos.
        let (en_t, en_p) = (hueco.min(x + 120.0) - x, x + 120.0 - p.x.max(x));
        let centro = if en_t >= en_p {
            hueco.min(x + 60.0) - 4.0
        } else {
            p.x.max(x + 60.0) + 4.0
        };
        for y in [BAR - 1.0, BAR, BAR + 1.0] {
            assert_eq!(en(centro, y), panel, "la ficha en {x}: ({centro}, {y})");
        }
        // Y el marco entre los dos sigue ahí, más abajo.
        assert_eq!(en(hueco + PANEL_GAP / 2.0, 400.0), fondo);
        assert_eq!(en(hueco - 3.0, 400.0), panel);
        assert_eq!(en(p.x + 3.0, 400.0), panel);
    }
}

#[test]
fn its_divider_drags_and_stops_before_either_disappears() {
    let mut app = con_una();
    let centro = |app: &App| {
        let d = app.divisor_de_la_pagina().unwrap();
        d.x + d.w / 2.0
    };
    let d = centro(&app);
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
    // Se toma desde más allá de los 6 px que se ven.
    let toma = app.divisor_de_la_pagina().unwrap();
    assert!(toma.w >= 2.0 * PANEL_GAP);
    arrastra(&mut app, toma.x + 1.0);
    boton(&mut app, iced::mouse::Event::ButtonPressed(izq));
    assert!(app.arrastra_la_pagina());
    arrastra(&mut app, d - 100.0);
    let movido = centro(&app);
    assert!((movido - (d - 100.0)).abs() <= 1.0, "{movido}");
    arrastra(&mut app, 0.0);
    assert!((app.cuerpo().w - MINIMO_TERMINAL).abs() <= 1.0);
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
        app.en_os(Os::Mac);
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
    assert!(
        !app.pagina_en_la_placa().unwrap().hueco,
        "nada que ver por el hueco"
    );
    // En Linux no hace nada.
    let mut app = with_tabs(&["a"], 0);
    app.en_os(Os::Linux);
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
    let falla = falla(Motivo::NoExiste, "https://x.dev/a");
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, falla)));
    let lee = |app: &App| textos(app).iter().any(|(t, _)| t == "ese sitio no existe");
    assert!(lee(&app));
    assert!(!app.pagina_en_la_placa().unwrap().hueco);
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
    let _ = app.update(Message::Frame(app.now + RAPIDO));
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
        let ancho = 500.0;
        let plate = Plate {
            opacity: 1.0,
            tab: Some((200.0, 120.0)),
            pagina: Some(Lado { ancho, hueco }),
            tinta: None,
            chrome: Chrome::new(Size::ZERO, Os::Mac),
            controls: Vec::new(),
            os: Os::Mac,
        };
        // En rojo, lo que hay debajo de Iced.
        let todo = container(canvas(plate).width(Fill).height(Fill))
            .style(|_| container::Style::default().background(Color::from_rgb8(255, 0, 0)));
        render_en(&mut Tree::empty(), todo.into(), VENTANA)
    };
    let (con, sin) = (pinta(true), pinta(false));
    let (x0, x1) = (VENTANA.width - PANEL_GAP - 500.0, VENTANA.width - PANEL_GAP);
    let (y0, y1) = (BAR + BARRA, VENTANA.height - PANEL_GAP);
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

/// Los controles del encabezado que no son la marca, las fichas ni el `+`.
fn boton_en(app: &App) -> Option<Rect> {
    let r = app.boton_del_explorador_rect()?;
    app.controls().contains(&r).then_some(r)
}

#[test]
fn the_header_button_never_moves_and_the_tabs_leave_its_place() {
    let nombres: Vec<String> = (0..30).map(|n| format!("pestaña {n}")).collect();
    let nombres: Vec<&str> = nombres.iter().map(String::as_str).collect();
    for n in [1, 4, 30] {
        let mut app = with_tabs(&nombres[..n], 0);
        app.en_os(Os::Mac);
        en_ventana(&mut app, VENTANA);
        let r = boton_en(&app).expect("un clic en él no arrastra la ventana");
        assert_eq!((r.x + r.w, r.y), (VENTANA.width - ABRIR_RIGHT, ABRIR_TOP));
        // Ni las fichas ni el `+` llegan a él.
        let otros = app.controls().into_iter().filter(|c| *c != r);
        let fin = otros.map(|c| c.x + c.w).fold(0.0, f32::max);
        assert!(fin < r.x, "{n} pestañas: {fin} y {}", r.x);
        let _ = app.update(Message::Pagina(Aviso::Alternar));
        assert_eq!(boton_en(&app), Some(r), "abrir el explorador no lo mueve");
    }
    let mut app = with_tabs(&nombres[..2], 0);
    app.en_os(Os::Linux);
    en_ventana(&mut app, VENTANA);
    assert_eq!(boton_en(&app), None);
    assert_eq!(app.chrome_de_las_fichas(), app.chrome);
}

#[test]
fn the_header_button_does_what_the_shortcut_does() {
    let estado = |app: &App| {
        (
            app.con_pagina(),
            app.pagina_rect(),
            app.escribe_la_direccion(),
        )
    };
    let (mut tecleada, mut pulsada) = (con_una(), con_una());
    for _ in 0..2 {
        let _ = tecla(&mut tecleada, "b", CMD_SHIFT);
        let _ = pulsada.update(Message::Pagina(Aviso::Alternar));
        assert_eq!(estado(&tecleada), estado(&pulsada));
    }
    // En una pestaña sin página, la abre vacía.
    let _ = pulsada.update(Message::SelectTab(1));
    let _ = pulsada.update(Message::Pagina(Aviso::Alternar));
    assert!(pulsada.con_pagina() && pulsada.escribe_la_direccion());
    // El botón, con la mano: entrar lo dice (`Encima`) por fuera de lo que se toca, y el clic alterna al soltar.
    let app = con_una();
    let r = app.boton_del_explorador_rect().unwrap();
    let centro = Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0);
    let mut v = crate::tocable::tests::Viva::de(app.boton_del_explorador(), VENTANA);
    let _ = v.aprieta(centro, app.now);
    let sobre = iced::mouse::Cursor::Available(centro);
    v.raton(
        iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
        sobre,
    );
    assert_eq!(
        crate::tocable::tests::mano(&v, sobre),
        iced::mouse::Interaction::Pointer
    );
    let dice = |que: &dyn Fn(&Aviso) -> bool| {
        v.mensajes
            .iter()
            .any(|m| matches!(m, Message::Pagina(a) if que(a)))
    };
    assert!(
        dice(&|a| matches!(a, Aviso::Encima(true))),
        "{:?}",
        v.mensajes
    );
    assert!(dice(&|a| matches!(a, Aviso::Alternar)), "{:?}", v.mensajes);
}

#[test]
fn the_page_bar_buttons_answer_with_time() {
    use std::time::Instant;

    use crate::header::tests::is;
    use crate::look::sobre;
    use crate::tema::Tema;
    use crate::tocable::tests::{Viva, mano};
    use crate::tocable::{APAGADO, FONDO_ENCIMA};

    let _hueso = crate::look::tests::poner(Tema::hueso());
    let (tinta, negro) = (look::tinta(), Color::BLACK);
    let size = Size::new(BOTON, BOTON);
    let centro = Point::new(BOTON / 2.0, BOTON / 2.0);
    // Un px del fondo, a la izquierda del ícono y lejos de las esquinas redondas.
    let fondo = (2.0, BOTON / 2.0);
    let en = |p: &[u8], (x, y): (f32, f32)| px(p, size.width, x, y);
    // Lo más claro del ícono, sumando sus canales.
    let icono = |p: &[u8]| {
        p.chunks(4)
            .map(|c| c[..3].iter().map(|&x| u32::from(x)).sum::<u32>())
            .max()
            .unwrap_or(0)
    };
    let t0 = Instant::now();
    for (nombre, aviso) in [
        ("arrow-left", Aviso::Atras),
        ("arrow-right", Aviso::Adelante),
        ("arrow-clockwise", Aviso::Recargar),
        ("x", Aviso::Cerrar),
    ] {
        // Encima, la tinta al 6 % con tiempo, y la mano.
        let mut v = Viva::de(boton(nombre, true, tinta, aviso.clone(), false), size);
        let [reposo, medio, lit] = v.llega(centro, t0);
        assert_eq!(
            mano(&v, iced::mouse::Cursor::Available(centro)),
            iced::mouse::Interaction::Pointer
        );
        assert!(is(en(&reposo, fondo), negro), "{nombre}");
        assert!(
            !is(en(&medio, fondo), negro),
            "{nombre}: {:?}",
            en(&medio, fondo)
        );
        let seis = sobre(tinta, FONDO_ENCIMA, negro);
        assert!(is(en(&lit, fondo), seis), "{nombre}: {:?}", en(&lit, fondo));
        let entero = icono(&reposo);
        // Sin `vale`: sin mano ni fondo, y el ícono al 40 %, como lo apagado de `Tocable`.
        let mut v = Viva::de(boton(nombre, false, tinta, aviso, false), size);
        let [reposo, _, lit] = v.llega(centro, t0);
        assert_ne!(
            mano(&v, iced::mouse::Cursor::Available(centro)),
            iced::mouse::Interaction::Pointer
        );
        assert!(is(en(&lit, fondo), negro), "{nombre}");
        let k = icono(&reposo) as f32 / entero as f32;
        assert!((k - APAGADO).abs() < 0.05, "{nombre}: {k}");
    }
}

#[test]
fn the_header_button_lights_up_while_the_page_is_in_view() {
    let _aztlan = crate::look::tests::poner(crate::tema::tests::tema("aztlan"));
    let mut app = con_una();
    let r = app.boton_del_explorador_rect().unwrap();
    let fondo = |app: &App| {
        let pixels = render_en(&mut Tree::empty(), app.view(), VENTANA);
        px(&pixels, VENTANA.width, r.x + 3.0, r.y + r.h / 2.0)
    };
    let abierta = fondo(&app);
    let _ = app.update(Message::Pagina(Aviso::Alternar));
    let cerrada = fondo(&app);
    assert_ne!(abierta, cerrada);
    let _ = app.update(Message::Pagina(Aviso::Alternar));
    assert_eq!(fondo(&app), abierta);
}

#[test]
fn the_address_at_rest_tells_the_name_from_the_path() {
    let home = Some(Path::new("/Users/ana"));
    for (url, quiere) in [
        (
            "http://localhost:3000/caja",
            Some(("localhost:3000", "/caja")),
        ),
        ("https://x.dev", Some(("x.dev", ""))),
        ("https://x.dev/", Some(("x.dev", ""))),
        ("https://x.dev?a=/b", Some(("x.dev", "?a=/b"))),
        // Lo de antes de la arroba se hace pasar por el sitio.
        ("https://banco.mx@y.dev/a", Some(("y.dev", "/a"))),
        ("https://x.dev/a@b", Some(("x.dev", "/a@b"))),
        ("about:blank", None),
        ("", None),
    ] {
        let dio = sitio_y_ruta(url);
        let dio = dio.as_ref().map(|(s, r)| (s.as_str(), r.as_str()));
        assert_eq!(dio, quiere, "{url}");
    }
    let p = Pagina {
        destino: Some(Destino::Archivo {
            archivo: "/Users/ana/mocks/a.html".into(),
            carpeta: "/Users/ana/mocks".into(),
        }),
        ..Pagina::default()
    };
    let quiere = ("a.html".to_owned(), " · ~/mocks".to_owned());
    assert_eq!(p.partes(home), Some(quiere));
    assert_eq!(p.direccion(home), "~/mocks/a.html", "al escribir, entera");
    assert_eq!(Pagina::default().partes(home), None);
}

#[test]
fn a_click_on_the_address_turns_it_into_a_field_and_esc_gives_it_back() {
    let mut app = con_una();
    assert!(lee(&app, "窓") && lee(&app, "x.dev") && lee(&app, "/a"));
    let antes = app.pagina().unwrap().destino.clone();
    let _ = app.update(Message::Pagina(Aviso::Escribir));
    assert!(app.escribe_la_direccion() && encendida(&app));
    assert!(lee(&app, "窓") && !lee(&app, "x.dev"), "ya es un campo");
    let _ = app.update(Message::Pagina(Aviso::Campo("y.dev/otra".into())));
    let _ = app.update(Message::Escape);
    assert!(lee(&app, "x.dev") && lee(&app, "/a"));
    assert!(!app.escribe_la_direccion() && !encendida(&app));
    assert_eq!(app.pagina().unwrap().destino, antes, "sin navegar");
}

#[test]
fn a_long_address_stays_inside_the_bar() {
    let mut app = con_una();
    let serie = app.tabs[0].serie;
    let larga = format!("https://{}.dev/{}", "sitio".repeat(30), "ruta/".repeat(30));
    let _ = app.update(Message::Pagina(Aviso::Abrir(
        serie,
        Some(Destino::Web(larga)),
    )));
    let p = app.pagina_rect().unwrap();
    let fin = p.x + p.w - BARRA_X - BOTON;
    let barra = textos(&app)
        .into_iter()
        .filter(|(t, r)| t != "窓" && r.x > p.x && r.y > BAR && r.y < BAR + BARRA);
    let mut hay = 0;
    for (t, r) in barra {
        hay += 1;
        assert!(t.is_empty() || t.ends_with('…'), "{t}");
        assert!(r.x + r.width <= fin, "{t}: {r:?} pasa de {fin}");
    }
    assert!(hay > 0);
}

#[test]
fn every_reason_is_in_plain_words() {
    for (codigo, quiere) in [
        (-1004, "nadie escucha ahí"),
        (-1003, "ese sitio no existe"),
        (-1009, "no hay internet"),
        (-1001, "tardó demasiado"),
        (-1005, "se cortó la conexión"),
        (-1202, "su conexión no es segura"),
        (-1022, "su conexión no es segura"),
        (-1100, "el archivo ya no está"),
        (-999_999, "no se pudo abrir"),
    ] {
        assert_eq!(
            t("es", Motivo::de_codigo(codigo).clave()),
            quiere,
            "{codigo}"
        );
    }
    assert_eq!(t("es", Motivo::SeCerro.clave()), "la página se cerró sola");
}

#[test]
fn the_sheets_say_what_the_mock_says() {
    let dicen = |app: &App, todos: &[&str]| {
        let hay = textos(app);
        for que in todos {
            assert!(hay.iter().any(|(t, _)| t == que), "falta «{que}»");
        }
    };
    let mut app = con_una();
    let _ = app.update(Message::SelectTab(1));
    let _ = app.update(Message::Pagina(Aviso::Alternar));
    dicen(
        &app,
        &[
            "窓 · EXPLORADOR",
            "Nada abierto.",
            "Desde la terminal",
            "⌘ + clic",
            "Una dirección",
            "arriba, y Enter",
            "Elegir archivo…",
        ],
    );
    let _ = app.update(Message::SelectTab(0));
    let serie = app.tabs[0].serie;
    clic_en_la_pagina(&mut app);
    let falla = falla(Motivo::NadieEscucha, "https://x.dev/a");
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, falla)));
    dicen(
        &app,
        &[
            "窓 · EXPLORADOR",
            "No contesta.",
            "Sitio",
            "x.dev",
            "Motivo",
            "nadie escucha ahí",
            "Reintentar",
        ],
    );
    assert!(
        !encendida(&app),
        "sin página que ver, las teclas vuelven a la terminal"
    );
    app.lang = "en";
    dicen(&app, &["窓 · BROWSER", "No answer.", "Try again"]);
}

#[test]
fn the_terminal_cursor_is_full_only_with_its_keys() {
    let mut app = con_una();
    let id = app.tabs[0].focus;
    assert!(app.cursor_lleno(id));
    clic_en_la_pagina(&mut app);
    assert!(!app.cursor_lleno(id));
    clic_en_la_terminal(&mut app);
    assert!(app.cursor_lleno(id));
    let _ = app.update(Message::Pagina(Aviso::Escribir));
    assert!(!app.cursor_lleno(id), "al escribir la dirección");
}

/// Un clic en la terminal con lo que haya abierto: el mismo camino que el de la persona.
fn oprime_la_terminal(app: &mut App) {
    let _ = app.update(press((0, 0), Mods::default(), MouseAction::Press));
}

#[test]
fn closing_a_fixed_panel_leaves_the_keys_where_they_were_last_used() {
    let panel = || Layer::Proyecto(crate::proyecto::ProyectoId::Repo("/r/kiosko".into()));
    let abre = |app: &mut App| {
        clic_en_la_pagina(app);
        app.layers.open(panel(), app.now);
        let _ = app.update(Message::BlinkTick);
        assert!(FOCO.get().is_none());
    };
    // Sin tocar la terminal, el foco vuelve.
    let mut app = con_una();
    abre(&mut app);
    let _ = app.update(Message::CloseLayer);
    assert!(FOCO.get().is_some());
    // Con un clic en ella, o una tecla, se queda.
    for con_el_mouse in [true, false] {
        let mut app = con_una();
        abre(&mut app);
        if con_el_mouse {
            oprime_la_terminal(&mut app);
        } else {
            let _ = tecla(&mut app, "x", Modifiers::empty());
        }
        let _ = app.update(Message::CloseLayer);
        assert!(FOCO.get().is_none() && !encendida(&app), "{con_el_mouse}");
    }
}

#[test]
fn the_terminal_cursor_is_hollow_under_a_layer_with_the_keys() {
    let mut app = con_una();
    let id = app.tabs[0].focus;
    for en_la_pagina in [true, false] {
        if en_la_pagina {
            clic_en_la_pagina(&mut app);
        } else {
            clic_en_la_terminal(&mut app);
        }
        let _ = tecla(&mut app, "k", CMD);
        assert!(!app.cursor_lleno(id), "las teclas son del buscador");
        let _ = app.update(Message::CloseLayer);
        assert_eq!(app.cursor_lleno(id), !en_la_pagina);
    }
}

#[test]
fn a_file_that_arrives_under_a_layer_does_not_take_its_keys() {
    let dir = scratch("tarde");
    std::fs::write(dir.join("a.html"), "x").unwrap();
    let mut app = con_una();
    let _ = app.update(Message::Pagina(Aviso::Escribir));
    let ruta = dir.join("a.html").display().to_string();
    let _ = app.update(Message::Pagina(Aviso::Campo(ruta.clone())));
    let busca = app.update(Message::Pagina(Aviso::Ir));
    let _ = tecla(&mut app, "k", CMD);
    for m in corre(busca) {
        let _ = app.update(m);
    }
    assert!(FOCO.get().is_none(), "las teclas siguen en el buscador");
    let _ = app.update(Message::CloseLayer);
    assert!(
        FOCO.get().is_some(),
        "y al cerrarlo van a la página que se pidió"
    );
    // Si mientras se buscaba la persona volvió a la terminal, se queda ahí.
    FOCO.take();
    let mut app = con_una();
    let _ = app.update(Message::Pagina(Aviso::Escribir));
    let _ = app.update(Message::Pagina(Aviso::Campo(ruta)));
    let busca = app.update(Message::Pagina(Aviso::Ir));
    oprime_la_terminal(&mut app);
    for m in corre(busca) {
        let _ = app.update(m);
    }
    assert!(FOCO.get().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn leaving_the_tab_from_a_layer_forgets_the_focus() {
    let mut app = con_una();
    clic_en_la_pagina(&mut app);
    let _ = tecla(&mut app, "k", CMD);
    // Elegir otra pestaña en el buscador: la capa se cierra y la pestaña cambia en el mismo mensaje.
    app.layers.close(app.now);
    let _ = app.update(Message::SelectTab(1));
    // Y de regreso, también desde el buscador.
    let _ = tecla(&mut app, "k", CMD);
    app.layers.close(app.now);
    let _ = app.update(Message::SelectTab(0));
    assert!(FOCO.get().is_none() && !encendida(&app));
}

#[test]
fn typing_in_one_address_does_not_follow_to_another_tab() {
    let mut app = con_una();
    let b = app.tabs[1].serie;
    let _ = app.update(Message::Pagina(Aviso::Abrir(
        b,
        Some(Destino::Web("https://y.dev/b".into())),
    )));
    let _ = app.update(Message::Pagina(Aviso::Escribir));
    let _ = app.update(Message::Pagina(Aviso::Campo("a medias".into())));
    let _ = app.update(Message::SelectTab(1));
    assert!(!app.escribe_la_direccion() && !encendida(&app));
    let _ = app.update(Message::SelectTab(0));
    assert!(!app.escribe_la_direccion());
    assert_eq!(app.pagina().unwrap().direccion(None), "https://x.dev/a");
}

#[test]
fn the_header_button_is_off_when_the_page_does_not_fit() {
    let _aztlan = crate::look::tests::poner(crate::tema::tests::tema("aztlan"));
    let angosta = Size::new(480.0, 600.0);
    let fondo = |app: &App| {
        let r = app.boton_del_explorador_rect().unwrap();
        let pixels = render_en(&mut Tree::empty(), app.view(), angosta);
        px(&pixels, angosta.width, r.x + 3.0, r.y + r.h / 2.0)
    };
    let mut app = con_una();
    en_ventana(&mut app, angosta);
    assert_eq!(app.pagina_rect(), None);
    let sin_lugar = fondo(&app);
    let _ = app.update(Message::Pagina(Aviso::Cerrar));
    assert_eq!(sin_lugar, fondo(&app));
}

#[test]
fn the_finder_offers_the_page_before_there_is_one() {
    let mut app = with_tabs(&["a"], 0);
    for (os, sale) in [(Os::Mac, true), (Os::Linux, false)] {
        app.en_os(os);
        let hay = app
            .finder_entries()
            .iter()
            .any(|e| e.does == crate::finder::Does::Act(Action::Pagina));
        assert_eq!(hay, sale, "{os:?}");
    }
}

#[test]
fn the_open_file_is_watched_whatever_else_is_in_the_folder() {
    let dir = scratch("muchos");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    for n in 0..ARCHIVOS + 100 {
        std::fs::write(dir.join(format!("assets/{n:05}.png")), "x").unwrap();
    }
    let a = dir.join("z.html");
    std::fs::write(&a, "uno").unwrap();
    std::fs::write(dir.join("z.css"), "uno").unwrap();
    let antes = huella(&dir, Some(&a));
    std::fs::write(&a, "otro texto").unwrap();
    let con_el_html = huella(&dir, Some(&a));
    assert_ne!(con_el_html, antes);
    std::fs::write(dir.join("z.css"), "otro estilo").unwrap();
    assert_ne!(
        huella(&dir, Some(&a)),
        con_el_html,
        "lo de al lado, antes que las carpetas"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reloading_by_itself_keeps_what_was_being_typed() {
    let dir = scratch("suelto");
    let a = dir.join("a.html");
    std::fs::write(&a, "x").unwrap();
    for suelto in [true, false] {
        let mut app = con_una();
        // Con la casa adentro de su carpeta, va suelto.
        app.home = Some(if suelto { dir.clone() } else { scratch("otra") });
        let serie = app.tabs[0].serie;
        let destino = de_archivo(&a, app.home.as_deref());
        assert_eq!(matches!(destino, Some(Destino::Suelto { .. })), suelto);
        let _ = app.update(Message::Pagina(Aviso::Abrir(serie, destino)));
        let _ = app.update(Message::Pagina(Aviso::Escribir));
        let _ = app.update(Message::Pagina(Aviso::Campo("y.dev/a-medias".into())));
        let _ = app.update(Message::Pagina(Aviso::Huella(serie, 1)));
        for m in corre(app.update(Message::Pagina(Aviso::Huella(serie, 2)))) {
            let _ = app.update(m);
        }
        assert!(app.escribe_la_direccion());
        assert_eq!(app.pagina().unwrap().direccion(None), "y.dev/a-medias");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_link_names_what_broke_and_retries_it() {
    let mut app = con_una();
    web(&app).va_a("http://localhost:3000/");
    cuenta(&mut app, Suceso::Navega { pedida: true });
    // Un enlace a otro sitio, caído: la página de antes sigue debajo.
    cuenta(
        &mut app,
        falla(Motivo::NadieEscucha, "http://localhost:9999/x"),
    );
    assert!(lee(&app, "localhost:9999") && !lee(&app, "localhost:3000") && !lee(&app, "x.dev"));
    assert_eq!(
        app.pagina().unwrap().direccion(None),
        "http://localhost:9999/x"
    );
    let _ = app.update(Message::Pagina(Aviso::Recargar));
    assert_eq!(web(&app).estado().url, "http://localhost:9999/x");
    assert!(app.pagina().unwrap().fallo.is_none());

    // Se cayó la página: es ella, y no lo último que abrió la app.
    web(&app).va_a("https://y.dev/b");
    cuenta(&mut app, Suceso::Navega { pedida: true });
    cuenta(&mut app, falla(Motivo::SeCerro, ""));
    assert!(lee(&app, "y.dev") && lee(&app, "la página se cerró sola"));
    let _ = app.update(Message::Pagina(Aviso::Recargar));
    assert_eq!(web(&app).estado().url, "https://y.dev/b");
}

#[test]
fn a_link_out_of_the_sketch_folder_blames_nobody() {
    let mut app = con_una();
    let serie = app.tabs[0].serie;
    let boceto = Destino::Archivo {
        archivo: "/r/b/a.html".into(),
        carpeta: "/r/b".into(),
    };
    let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(boceto))));
    cuenta(&mut app, Suceso::Navega { pedida: true });
    cuenta(&mut app, falla(Motivo::Fuera, ""));
    for que in [
        "otro archivo",
        "está fuera de su carpeta",
        "Volver",
        "a.html",
    ] {
        assert!(lee(&app, que), "falta «{que}»");
    }
    assert!(!lee(&app, "Reintentar"));
    let _ = app.update(Message::Pagina(Aviso::Atras));
    assert!(app.pagina().unwrap().fallo.is_none());
    assert_eq!(web(&app).estado().url, "file:///r/b/a.html");
}

#[test]
fn a_file_that_failed_is_looked_for_again() {
    let dir = scratch("volvio");
    let mut app = con_una();
    app.home = Some(scratch("volvio-casa"));
    let a = dir.canonicalize().unwrap().join("a.html");
    let no_esta = falla(Motivo::SinArchivo, &format!("file://{}", a.display()));
    cuenta(&mut app, no_esta);
    assert!(lee(&app, "a.html") && lee(&app, "el archivo ya no está"));
    // Mientras no esté, la hoja sigue.
    for m in corre(app.update(Message::Pagina(Aviso::Recargar))) {
        let _ = app.update(m);
    }
    assert!(lee(&app, "el archivo ya no está"));
    std::fs::write(&a, "x").unwrap();
    for m in corre(app.update(Message::Pagina(Aviso::Recargar))) {
        let _ = app.update(m);
    }
    assert!(app.pagina().unwrap().fallo.is_none());
    assert_eq!(web(&app).estado().archivo, Some(a));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failure_goes_away_as_soon_as_the_page_goes_somewhere() {
    let mut app = con_una();
    cuenta(
        &mut app,
        falla(Motivo::NadieEscucha, "http://localhost:9999/x"),
    );
    // Terminar, o cambiar su dirección, no la borra: no dice que haya ido a otro lado.
    cuenta(&mut app, Suceso::Cambio);
    assert!(lee(&app, "No contesta."));
    cuenta(&mut app, Suceso::Navega { pedida: true });
    assert!(!lee(&app, "No contesta."));
    assert!(app.pagina_en_la_placa().unwrap().hueco, "se ve la página");
}

#[test]
fn back_from_a_failure_is_the_page_that_is_still_there() {
    let mut app = con_una();
    web(&app).va_a("https://x.dev/dos");
    cuenta(&mut app, Suceso::Navega { pedida: true });
    cuenta(
        &mut app,
        falla(Motivo::NadieEscucha, "http://localhost:9999/x"),
    );
    let _ = app.update(Message::Pagina(Aviso::Atras));
    assert!(app.pagina().unwrap().fallo.is_none());
    assert_eq!(
        web(&app).estado().url,
        "https://x.dev/dos",
        "no se la salta"
    );
    // Sin falla, atrás es el de siempre.
    let _ = app.update(Message::Pagina(Aviso::Atras));
    assert_ne!(web(&app).estado().url, "https://x.dev/dos");
    // Si se cerró sola, debajo no hay nada.
    cuenta(&mut app, falla(Motivo::SeCerro, ""));
    assert!(!app.pagina().unwrap().hay_debajo());
}

#[test]
fn only_a_file_wakes_the_app_every_second() {
    let mut app = con_una();
    assert!(!app.vigila_la_carpeta(), "la web no se mira");
    let serie = app.tabs[0].serie;
    let archivo = Destino::Archivo {
        archivo: "/r/b/a.html".into(),
        carpeta: "/r/b".into(),
    };
    let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(archivo))));
    cuenta(&mut app, Suceso::Navega { pedida: true });
    assert!(app.vigila_la_carpeta());
    // Al seguir un enlace a otro archivo, ese cuenta primero; al irse a la web, ya no se mira.
    web(&app).va_a("file:///r/b/c.html");
    cuenta(&mut app, Suceso::Navega { pedida: true });
    let abierto = app.pagina().unwrap().vigilada().unwrap();
    assert_eq!(abierto, ("/r/b".into(), "/r/b/c.html".into()));
    web(&app).va_a("https://y.dev");
    cuenta(&mut app, Suceso::Navega { pedida: true });
    assert!(!app.vigila_la_carpeta());
}

/// El panel fijo de un proyecto abierto, y después un clic en la página: ahí las teclas son de ella.
fn con_panel_y_la_pagina(app: &mut App) {
    let kiosko = crate::proyecto::ProyectoId::Repo("/r/kiosko".into());
    app.layers.open(Layer::Proyecto(kiosko), app.now);
    let _ = app.update(Message::BlinkTick);
    clic_en_la_pagina(app);
    assert!(encendida(app));
}

#[test]
fn the_finder_takes_the_keys_from_the_page_even_over_a_fixed_panel() {
    let mut app = con_una();
    con_panel_y_la_pagina(&mut app);
    let _ = tecla(&mut app, "k", CMD);
    assert_eq!(app.layers.top(), Some(&Layer::Palette));
    assert!(FOCO.get().is_none() && !encendida(&app));
    let _ = app.update(Message::CloseLayer);
    assert!(FOCO.get().is_some() && encendida(&app));
}

#[test]
fn renaming_takes_the_keys_from_the_page_even_over_a_fixed_panel() {
    let mut app = con_una();
    con_panel_y_la_pagina(&mut app);
    let _ = app.action(Action::RenameTab);
    let _ = app.update(Message::BlinkTick);
    assert!(app.renaming.is_some() && FOCO.get().is_none() && !encendida(&app));
    // Al terminar vuelve, aunque el panel siga.
    let _ = app.update(Message::RenameCancel);
    assert!(FOCO.get().is_some() && encendida(&app));

    // Si con el panel abierto las teclas eran de la terminal, al terminar siguen siéndolo.
    let mut app = con_una();
    con_panel_y_la_pagina(&mut app);
    clic_en_la_terminal(&mut app);
    let _ = app.action(Action::RenameTab);
    let _ = app.update(Message::BlinkTick);
    let _ = app.update(Message::RenameCancel);
    assert!(FOCO.get().is_none());
}

#[test]
fn a_rename_under_a_panel_opened_from_the_page_does_not_light_it_early() {
    let mut app = con_una();
    clic_en_la_pagina(&mut app);
    let kiosko = crate::proyecto::ProyectoId::Repo("/r/kiosko".into());
    app.layers.open(Layer::Proyecto(kiosko), app.now);
    let _ = app.update(Message::BlinkTick);
    let _ = app.action(Action::RenameTab);
    let _ = app.update(Message::BlinkTick);
    let _ = app.update(Message::RenameCancel);
    assert!(
        FOCO.get().is_none(),
        "con el panel recién abierto, las teclas eran de la terminal"
    );
    let _ = app.update(Message::CloseLayer);
    assert!(FOCO.get().is_some(), "y al cerrarlo, de la página");
}

#[test]
fn the_terminal_cursor_is_hollow_while_a_tab_is_renamed() {
    let mut app = con_una();
    let id = app.tabs[0].focus;
    assert!(app.cursor_lleno(id));
    let _ = app.action(Action::RenameTab);
    assert!(app.renaming.is_some() && !app.cursor_lleno(id));
    let _ = app.update(Message::RenameCancel);
    assert!(app.cursor_lleno(id));
}

/// Un boceto abierto en la pestaña activa, con su carpeta ya vista una vez.
fn con_un_boceto() -> App {
    let mut app = con_una();
    let serie = app.tabs[0].serie;
    let boceto = Destino::Archivo {
        archivo: "/r/b/a.html".into(),
        carpeta: "/r/b".into(),
    };
    let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(boceto))));
    cuenta(&mut app, Suceso::Navega { pedida: true });
    let _ = app.update(Message::Pagina(Aviso::Huella(serie, 1)));
    app
}

#[test]
fn a_sketch_is_watched_again_after_going_back_from_a_bad_address() {
    let mut app = con_un_boceto();
    let serie = app.tabs[0].serie;
    let antes = app.pagina().unwrap().vigilada();
    assert!(antes.is_some());
    // Dos direcciones que fallan, una tras otra: lo de abajo sigue siendo el boceto.
    for url in ["http://localhost:9999/", "http://localhost:9998/"] {
        let _ = app.update(Message::Pagina(Aviso::Abrir(
            serie,
            Some(Destino::Web(url.into())),
        )));
        web(&app).va_a("file:///r/b/a.html");
        cuenta(&mut app, falla(Motivo::NadieEscucha, url));
    }
    let _ = app.update(Message::Pagina(Aviso::Atras));
    assert!(lee(&app, "a.html"));
    assert_eq!(app.pagina().unwrap().vigilada(), antes);
    assert!(app.vigila_la_carpeta());
}

/// La página va a `url` y llega.
pub(super) fn llega_a(app: &mut App, url: &str) {
    web(app).va_a(url);
    web(app).permiso().llega(url);
    cuenta(app, Suceso::Navega { pedida: true });
    cuenta(app, Suceso::Llega);
}

#[test]
fn a_sketch_is_watched_again_after_going_back_from_a_good_address() {
    let mut app = con_un_boceto();
    let serie = app.tabs[0].serie;
    let antes = app.pagina().unwrap().vigilada();
    let bien = Destino::Web("https://y.dev/b".into());
    let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(bien.clone()))));
    llega_a(&mut app, "https://y.dev/b");
    assert_eq!(app.pagina().unwrap().vigilada(), None);
    llega_a(&mut app, "file:///r/b/a.html");
    assert_eq!(app.pagina().unwrap().vigilada(), antes, "con Atrás");
    llega_a(&mut app, "https://y.dev/b");
    assert_eq!(app.pagina().unwrap().destino, Some(bien), "y con Adelante");
    // Un enlace caído del boceto empieza a ir a la web, y no llega: se sigue mirando el boceto.
    llega_a(&mut app, "file:///r/b/a.html");
    web(&app).va_a("http://localhost:9999/x");
    cuenta(&mut app, Suceso::Navega { pedida: true });
    web(&app).va_a("file:///r/b/a.html");
    cuenta(
        &mut app,
        falla(Motivo::NadieEscucha, "http://localhost:9999/x"),
    );
    assert_eq!(app.pagina().unwrap().vigilada(), antes);
}

#[test]
fn saving_the_sketch_brings_it_back_from_a_broken_link() {
    let mut app = con_un_boceto();
    let serie = app.tabs[0].serie;
    cuenta(
        &mut app,
        falla(Motivo::NadieEscucha, "http://localhost:9999/x"),
    );
    let _ = app.update(Message::Pagina(Aviso::Huella(serie, 2)));
    assert!(app.pagina().unwrap().fallo.is_none());
    assert_eq!(web(&app).estado().url, "file:///r/b/a.html", "no el enlace");
    // Si lo que falló es el archivo que se pidió, guardarlo lo vuelve a intentar.
    let _ = app.update(Message::Pagina(Aviso::Huella(serie, 2)));
    cuenta(&mut app, falla(Motivo::SinArchivo, "file:///r/b/a.html"));
    let busca = app.update(Message::Pagina(Aviso::Huella(serie, 3)));
    assert!(app.pagina().unwrap().fallo.is_some(), "hasta encontrarlo");
    assert!(busca.units() > 0);
}

/// Por eso `tapa` y `tomar_la_pagina` no la toman en cuenta.
#[test]
fn the_plan_card_never_reaches_the_page_nor_its_divider() {
    use crate::plan_vista::tests::{llega, plan_7};

    let mut vistas = 0;
    for ancho in (500..2_000).step_by(50) {
        let mut app = con_una();
        llega(&mut app, 100, Some(plan_7()));
        en_ventana(&mut app, Size::new(ancho as f32, 900.0));
        for pide in [None, Some(0.0), Some(5_000.0)] {
            app.pagina_mut().unwrap().ancho = pide;
            let (Some(divisor), Some(tarjeta)) = (app.divisor_de_la_pagina(), app.tarjeta_rect())
            else {
                continue;
            };
            vistas += 1;
            assert!(
                tarjeta.x + tarjeta.w < divisor.x,
                "{ancho} px, {pide:?}: {tarjeta:?} y {divisor:?}"
            );
        }
    }
    assert!(vistas > 20, "{vistas}");
}

#[test]
fn the_bust_changes_each_time_it_shows() {
    let mut app = con_una();
    let _ = app.update(Message::Pagina(Aviso::Cerrar));
    let mut bustos = Vec::new();
    for _ in 0..TODOS.len() {
        let _ = app.update(Message::Pagina(Aviso::Alternar));
        let busto = app.paginas.busto.expect("ya salió");
        // Mientras se ve, es el mismo.
        let _ = app.update(Message::Frame(app.now));
        assert_eq!(app.paginas.busto, Some(busto));
        bustos.push(busto);
        let _ = app.update(Message::Pagina(Aviso::Alternar));
    }
    // Da la vuelta a toda la colección sin repetir.
    bustos.sort();
    assert_eq!(bustos, Vec::from_iter(0..TODOS.len()));
}

#[test]
fn the_engraving_grows_with_its_panel() {
    let en = |w, h| {
        let at = Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        };
        [Grabado::Estoico, Grabado::Casco].map(|g| arte_de_hoja(g, at))
    };
    // En un panel alto ocupa dos tercios; en uno angosto no pasa de su ancho; y en uno bajo, lo de siempre.
    for s in en(1200.0, 1300.0) {
        assert!((s.height - 858.0).abs() < 1.0, "{s:?}");
    }
    for s in en(400.0, 1300.0) {
        assert!(s.width <= 321.0 && s.height > ARTE_H, "{s:?}");
    }
    for s in en(600.0, 400.0) {
        assert_eq!(s.height, ARTE_H);
    }
}

/// `TSUBA_PAGINA_PNG=p.png cargo test -p tsuba paints_the_page -- --ignored`: la ventana con el explorador, a 2x. Con
/// `TSUBA_PAGINA_CASO=terminal`, `vacia` (y `TSUBA_PAGINA_BUSTO=3`, ese) o `fallo`, los otros estados del boceto; con `TSUBA_TEMA`, otro tema; y con
/// `TSUBA_PAGINA_FOTO`, esa imagen donde iría la página, que es de WebKit y aquí no sale.
#[test]
#[ignore = "escribe un PNG para verlo a ojo"]
fn paints_the_page() {
    use iced::widget::{image, pin};

    let _hueso = crate::look::tests::Hueso;
    let out = std::env::var("TSUBA_PAGINA_PNG").expect("falta TSUBA_PAGINA_PNG");
    crate::palette::tests::space_mono();
    crate::palette::tests::fraunces();
    crate::caras::tests::ghost_font_installed();
    let size = Size::new(1200.0, 700.0);
    let mut app = con_una();
    en_ventana(&mut app, size);
    if let Ok(nombre) = std::env::var("TSUBA_TEMA") {
        app.cambiar_tema(crate::tema::tests::tema(&nombre));
    }
    app.reducir = true;
    let serie = app.tabs[0].serie;
    let abre = |app: &mut App, url: &str| {
        let destino = Destino::Web(url.into());
        let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(destino))));
    };
    match std::env::var("TSUBA_PAGINA_CASO").as_deref() {
        Ok("vacia") => {
            app.paginas.todas.clear();
            let _ = app.update(Message::Pagina(Aviso::Alternar));
            if let Ok(busto) = std::env::var("TSUBA_PAGINA_BUSTO") {
                app.paginas.busto = busto.parse().ok();
            }
        }
        Ok("fallo") => {
            abre(&mut app, "http://localhost:3000/caja");
            let falla = falla(Motivo::NadieEscucha, "http://localhost:3000/caja");
            let _ = app.update(Message::Pagina(Aviso::Suceso(serie, falla)));
        }
        caso => {
            let archivo = Destino::Archivo {
                archivo: "/Users/ana/Sites/mocks/plan-lo-que-falta.html".into(),
                carpeta: "/Users/ana/Sites/mocks".into(),
            };
            app.home = Some("/Users/ana".into());
            let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(archivo))));
            if caso != Ok("terminal") {
                clic_en_la_pagina(&mut app);
            }
        }
    }
    app.pagina_mut().unwrap().estado.atras = app.pagina().unwrap().web.is_some();
    let at = contenido(app.pagina_rect().unwrap());
    let debajo: Element<'_, Message> = match std::env::var("TSUBA_PAGINA_FOTO") {
        Ok(foto) => pin(image(foto)
            .width(at.w)
            .height(at.h)
            .content_fit(iced::ContentFit::Fill))
        .position(Point::new(at.x, at.y))
        .into(),
        Err(_) => space().into(),
    };
    let todo = stack![space().width(Fill).height(Fill), debajo, app.view()];
    let pixeles = crate::header::tests::render_a(
        2,
        &iced::Theme::Dark,
        &mut Tree::empty(),
        todo.into(),
        size,
    );
    let (w, h) = (2 * size.width as u32, 2 * size.height as u32);
    ::image::save_buffer(out, &pixeles, w, h, ::image::ExtendedColorType::Rgba8).unwrap();
}
