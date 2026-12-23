use std::io::{BufRead, BufReader};

use iced::window;

use super::super::destino::{Falla, Motivo, Permiso, Suceso};
use super::super::nativa::FOCO;
use super::super::tests::{clic_en_la_pagina, con_una, corre, llega_a, tecla, web};
use super::*;
use crate::preview::tests::scratch;
use crate::tab_life::tests::with_tabs;

/// Corre `tarea` y lo que mande, hasta que no quede nada.
fn todo(app: &mut App, tarea: Task<Message>) {
    let mut faltan = corre(tarea);
    while !faltan.is_empty() {
        let msg = faltan.remove(0);
        let tarea = app.update(msg);
        // La espera a que cargue no se espera: la prueba dice cuándo carga.
        if app.paginas.todas.values().all(|p| p.esperan.is_empty()) {
            faltan.extend(corre(tarea));
        }
    }
}

fn pide(app: &mut App, tab: usize, que: Que) -> mpsc::Receiver<Respuesta> {
    let pane = app.pane_ref(app.tabs[tab].focus);
    let (contesta, rx) = Contesta::nueva();
    let tarea = app.update(Message::Pagina(Aviso::Pedido(
        Pedido { pane, que },
        contesta,
    )));
    todo(app, tarea);
    rx
}

/// Un agente del panel de la pestaña `tab` abre `que`, y carga.
fn abre(app: &mut App, tab: usize, que: &str) -> Respuesta {
    let desde = PathBuf::from("/");
    let que = que.to_owned();
    let rx = pide(
        app,
        tab,
        Que::Abrir {
            que: que.clone(),
            desde,
        },
    );
    if let Ok(ya) = rx.try_recv() {
        return ya;
    }
    let serie = app.tabs[tab].serie;
    let url = app.paginas.todas[&serie].web.as_ref().unwrap().estado().url;
    llega(app, tab, &url);
    for s in [navega(true), Suceso::Llega, termina(true)] {
        let _ = app.update(Message::Pagina(Aviso::Suceso(serie, s)));
    }
    rx.try_recv().expect("contesta al cargar")
}

fn navega(pedida: bool) -> Suceso {
    Suceso::Navega { pedida }
}

fn termina(pedida: bool) -> Suceso {
    Suceso::Termina { pedida }
}

/// La página de la pestaña `tab` llega a `url`.
fn llega(app: &App, tab: usize, url: &str) {
    let web = app.paginas.todas[&app.tabs[tab].serie]
        .web
        .as_ref()
        .unwrap();
    web.va_a(url);
    web.permiso().llega(url);
}

fn mira(app: &mut App, tab: usize, que: Que) -> Respuesta {
    pide(app, tab, que).try_recv().expect("contesta")
}

fn no(clave: &'static str) -> Respuesta {
    let por = t("es", clave).to_owned();
    Respuesta::No { por }
}

fn listo(clave: &'static str) -> Respuesta {
    let dice = t("es", clave).to_owned();
    Respuesta::Listo { dice }
}

fn texto_de(url: &str) -> Respuesta {
    Respuesta::Texto {
        texto: format!("texto de {url}"),
        cortado: false,
    }
}

/// Dos pestañas en la Mac, sin páginas.
fn sin_paginas() -> App {
    let mut app = con_una();
    let _ = app.update(Message::Pagina(Aviso::Cerrar));
    app
}

#[test]
fn an_agent_opens_in_its_own_tab_without_taking_anything() {
    let mut app = sin_paginas();
    let (activa, terminal) = (app.active, app.tabs[0].focus);
    // En la otra pestaña: ni se cambia a ella ni se toca la que se ve.
    assert_eq!(
        abre(&mut app, 1, "https://x.dev/a"),
        listo("agente-abierta")
    );
    assert_eq!(app.active, activa);
    assert!(app.pagina_rect().is_none());
    // En la que se ve: sale al lado, y las teclas siguen en la terminal.
    assert_eq!(abre(&mut app, 0, "localhost:3000"), listo("agente-abierta"));
    assert!(app.pagina_rect().is_some());
    assert!(FOCO.get().is_none() && app.cursor_lleno(terminal));
    assert_eq!(web(&app).estado().url, "http://localhost:3000");
}

#[test]
fn a_page_in_another_tab_is_laid_out_as_it_will_be_seen() {
    let mut app = sin_paginas();
    let _ = abre(&mut app, 1, "https://x.dev/a");
    let nacio = app.paginas.todas[&app.tabs[1].serie]
        .web
        .as_ref()
        .unwrap()
        .rect;
    let _ = app.update(Message::SelectTab(1));
    assert_eq!(nacio, super::super::contenido(app.pagina_rect().unwrap()));
}

#[test]
fn a_page_the_person_is_using_is_left_alone() {
    let ocupada = no("agente-ocupada");
    // Lo abrió un agente, y ella le dio clic.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "localhost:3000");
    clic_en_la_pagina(&mut app);
    assert_eq!(abre(&mut app, 0, "localhost:4000"), ocupada);
    assert_eq!(web(&app).estado().url, "http://localhost:3000");
    // Escribe en la dirección.
    let mut app = sin_paginas();
    let _ = app.update(Message::Pagina(Aviso::Alternar));
    assert_eq!(abre(&mut app, 0, "localhost:4000"), ocupada);
    // Lee un sitio suyo con el foco en la terminal, también si todavía no llega.
    let mut app = con_una();
    assert_eq!(abre(&mut app, 0, "localhost:4000"), ocupada);
    llega_a(&mut app, "https://x.dev/a");
    assert_eq!(abre(&mut app, 0, "localhost:4000"), ocupada);
    // Algo suyo de esta Mac sí se cambia: es su boceto, o el de antes del agente.
    let mut app = sin_paginas();
    let serie = app.tabs[0].serie;
    let local = Destino::Web("http://localhost:3000/".into());
    let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(local))));
    llega_a(&mut app, "http://localhost:3000/");
    assert_eq!(abre(&mut app, 0, "localhost:4000"), listo("agente-abierta"));
}

#[test]
fn an_agent_sees_what_it_opened_and_only_in_its_tab() {
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    assert_eq!(mira(&mut app, 0, Que::Texto), texto_de("https://x.dev/a"));
    assert_eq!(mira(&mut app, 1, Que::Texto), no("agente-nada-abierto"));
    // Un panel de la misma pestaña también es suyo; uno que no existe, no.
    let (contesta, rx) = Contesta::nueva();
    let pedido = Pedido {
        pane: "1-9999".into(),
        que: Que::Texto,
    };
    let _ = app.update(Message::Pagina(Aviso::Pedido(pedido, contesta)));
    assert_eq!(rx.try_recv().unwrap(), no("agente-sin-panel"));
}

#[test]
fn the_desktops_bar_goes_to_a_pane_in_another_tab() {
    let mut app = with_tabs(&["a", "b"], 0);
    assert_eq!(mira(&mut app, 1, Que::Ir), listo("agente-fue"));
    assert_eq!(app.active, 1);
}

/// Las tres maneras de ver una página contestan que es de la persona.
fn no_ve_nada(app: &mut App, tab: usize, cuando: &str) {
    for que in [Que::Captura, Que::Texto, Que::Consola] {
        let dio = mira(app, tab, que.clone());
        assert_eq!(dio, no("agente-de-la-persona"), "{cuando}: {que:?}");
    }
}

#[test]
fn an_agent_never_sees_where_the_person_signed_in() {
    let mut app = con_una();
    llega_a(&mut app, "https://x.dev/a");
    no_ve_nada(&mut app, 0, "lo abrió la persona");

    // Lo abrió el agente, y ella entró con su cuenta.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/entrar");
    web(&app).permiso().escribio("https://x.dev/entrar");
    no_ve_nada(&mut app, 0, "escribió ahí");
    llega(&app, 0, "http://localhost:3000/");
    no_ve_nada(
        &mut app,
        0,
        "ni lo de esta Mac: un marco enseñaría su cuenta",
    );

    // Escribió en un marco de otro sitio, dentro de una página de esta Mac.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "localhost:3000");
    web(&app).permiso().escribio("http://localhost:3000/");
    assert!(matches!(
        mira(&mut app, 0, Que::Texto),
        Respuesta::Texto { .. }
    ));
    web(&app).permiso().escribio("https://cuentas.dev/entrar");
    no_ve_nada(&mut app, 0, "entró en un marco");

    // Siguió un enlace a otro sitio, y volvió.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    llega(&app, 0, "https://banco.dev/");
    no_ve_nada(&mut app, 0, "navegó a otro sitio");
    llega(&app, 0, "https://x.dev/a");
    no_ve_nada(&mut app, 0, "y volvió");
}

#[test]
fn an_agent_opens_outside_sites_in_a_page_without_anyones_cookies() {
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    let primera = web(&app).cual;
    let _ = abre(&mut app, 0, "https://x.dev/b");
    let segunda = web(&app).cual;
    assert_ne!(segunda, primera, "de fuera, siempre nueva");
    let _ = abre(&mut app, 0, "localhost:3000");
    assert_eq!(
        web(&app).cual,
        segunda,
        "de esta Mac, la misma si nadie entró a nada"
    );
    // Después de que la persona entró a algo en ella, un boceto tampoco la aprovecha.
    web(&app).permiso().llega("https://banco.dev/");
    web(&app).permiso().llega("http://localhost:3000/");
    let _ = abre(&mut app, 0, "localhost:4000");
    assert_ne!(web(&app).cual, segunda);
    assert_eq!(
        mira(&mut app, 0, Que::Texto),
        texto_de("http://localhost:4000")
    );
}

#[test]
fn what_happens_while_the_page_answers_counts() {
    let pregunta = |app: &mut App| {
        let pane = app.pane_ref(app.tabs[0].focus);
        let (contesta, rx) = Contesta::nueva();
        let pedido = Pedido {
            pane,
            que: Que::Texto,
        };
        (
            app.update(Message::Pagina(Aviso::Pedido(pedido, contesta))),
            rx,
        )
    };
    // La persona escribió.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    let (tarea, rx) = pregunta(&mut app);
    web(&app).permiso().escribio("https://x.dev/a");
    todo(&mut app, tarea);
    assert_eq!(rx.try_recv().unwrap(), no("agente-de-la-persona"));
    // Se cambió por otra.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    let (tarea, rx) = pregunta(&mut app);
    let _ = abre(&mut app, 0, "https://y.dev/b");
    todo(&mut app, tarea);
    assert_eq!(rx.try_recv().unwrap(), no("agente-cambio"));
}

/// La persona escribe `url` en la dirección de la página que se ve, la abre, y llega.
fn la_abre_la_persona(app: &mut App, url: &str) {
    let _ = app.update(Message::Pagina(Aviso::Escribir));
    let _ = app.update(Message::Pagina(Aviso::CampoPegado(url.into())));
    let tarea = app.update(Message::Pagina(Aviso::Ir));
    todo(app, tarea);
    llega(app, 0, url);
}

#[test]
fn what_the_person_opens_outside_this_mac_is_hers() {
    // Lo que abrió el agente no cargó, y ella pega en la dirección una suya.
    let mut app = sin_paginas();
    let abrir = Que::Abrir {
        que: "https://caido.dev/".into(),
        desde: "/".into(),
    };
    let rx = pide(&mut app, 0, abrir);
    let fallo = Suceso::Fallo {
        falla: Falla {
            motivo: Motivo::SinInternet,
            url: "https://caido.dev/".into(),
            archivo: None,
        },
        pedida: true,
    };
    let _ = app.update(Message::Pagina(Aviso::Suceso(app.tabs[0].serie, fallo)));
    assert!(matches!(rx.try_recv(), Ok(Respuesta::No { .. })));
    la_abre_la_persona(&mut app, "https://banco.dev/cuenta?token=magico");
    no_ve_nada(&mut app, 0, "pegó la suya tras una que no cargó");

    // El agente abrió ese sitio, y después algo de esta Mac; ella va a otra página del sitio.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    let _ = abre(&mut app, 0, "localhost:3000");
    la_abre_la_persona(&mut app, "https://x.dev/login?magic=1");
    no_ve_nada(&mut app, 0, "fue a un sitio del agente desde la dirección");

    // Con ⌘+clic, igual.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    app.abrir_direccion("https://x.dev/login?magic=1".into());
    llega(&app, 0, "https://x.dev/login?magic=1");
    no_ve_nada(&mut app, 0, "⌘+clic");

    // Lo de esta Mac que abre ella, no: es su boceto, y el agente lo puede ver.
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    la_abre_la_persona(&mut app, "http://localhost:4000/");
    assert_eq!(
        mira(&mut app, 0, Que::Texto),
        texto_de("http://localhost:4000/")
    );
}

#[test]
fn the_landing_site_is_only_for_the_load_the_agent_asked_for() {
    // No cargó, o la página fue a otro lado por su cuenta: a donde llegue ya no es del agente.
    let mut p = Permiso::default();
    p.la_abre_un_agente("https://caido.dev/");
    p.desarma();
    p.llega("https://banco.dev/");
    assert!(!p.deja_ver("https://banco.dev/"));
    // La persona tecleó mientras cargaba, en lo que se veía.
    let mut p = Permiso::default();
    p.la_abre_un_agente("https://x.dev/");
    p.escribio("http://localhost:3000/");
    p.llega("https://otro.dev/");
    assert!(p.es_de_la_persona());
    // Lo que ella abre fuera de esta Mac es suyo; lo de aquí, no.
    let mut p = Permiso::default();
    p.la_abre_un_agente("https://x.dev/");
    p.llega("https://x.dev/");
    p.la_abre_la_persona(&Destino::Web("http://localhost:3000/".into()));
    assert!(!p.es_de_la_persona());
    p.la_abre_la_persona(&Destino::Web("https://x.dev/login".into()));
    assert!(p.es_de_la_persona());
}

#[test]
fn retrying_a_link_the_person_followed_does_not_make_it_the_agents() {
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "https://x.dev/a");
    let serie = app.tabs[0].serie;
    let falla = Falla {
        motivo: Motivo::Tardo,
        url: "https://banco.dev/".into(),
        archivo: None,
    };
    let fallo = Suceso::Fallo {
        falla,
        pedida: false,
    };
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, fallo)));
    assert!(matches!(
        mira(&mut app, 0, Que::Texto),
        Respuesta::No { .. }
    ));
    let _ = app.update(Message::Pagina(Aviso::Recargar));
    llega_a(&mut app, "https://banco.dev/");
    no_ve_nada(&mut app, 0, "reintentó su enlace");
}

#[test]
fn a_hidden_page_comes_back_for_something_new_and_not_for_the_same() {
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "localhost:3000/a");
    let _ = app.update(Message::Pagina(Aviso::Alternar));
    assert!(app.pagina_rect().is_none());
    assert_eq!(
        abre(&mut app, 0, "localhost:3000/a"),
        listo("agente-escondida")
    );
    assert!(app.pagina_rect().is_none());
    assert_eq!(
        abre(&mut app, 0, "localhost:3000/b"),
        listo("agente-abierta")
    );
    assert!(app.pagina_rect().is_some());
}

#[test]
fn what_does_not_load_says_why_and_what_is_slow_is_said_in_time() {
    let mut app = sin_paginas();
    let abrir = || Que::Abrir {
        que: "localhost:9999".into(),
        desde: "/".into(),
    };
    let rx = pide(&mut app, 0, abrir());
    assert!(rx.try_recv().is_err(), "espera a que cargue");
    let serie = app.tabs[0].serie;
    let falla = Suceso::Fallo {
        falla: Falla {
            motivo: Motivo::NadieEscucha,
            url: "http://localhost:9999/".into(),
            archivo: None,
        },
        pedida: true,
    };
    let _ = app.update(Message::Pagina(Aviso::Suceso(serie, falla)));
    let Ok(Respuesta::No { por }) = rx.try_recv() else {
        panic!("no cargó");
    };
    assert!(por.contains("nadie escucha ahí"), "{por}");
    // Una que tarda.
    let mut app = sin_paginas();
    let rx = pide(&mut app, 0, abrir());
    let contesta = app.paginas.todas[&app.tabs[0].serie].esperan[0].clone();
    let serie = app.tabs[0].serie;
    let _ = app.update(Message::Pagina(Aviso::AgenteVence(serie, contesta)));
    assert_eq!(rx.try_recv().unwrap(), listo("agente-sigue-cargando"));
}

/// Solo la carga que pidió el agente le contesta: no la de un enlace o la de la persona mientras tanto. Lo que ya se le
/// contestó por tardar no se queda esperando.
#[test]
fn only_the_load_the_agent_asked_for_answers_it() {
    let abrir = || Que::Abrir {
        que: "localhost:9999".into(),
        desde: "/".into(),
    };
    let mut app = sin_paginas();
    let serie = app.tabs[0].serie;
    let suceso = |app: &mut App, s| {
        let _ = app.update(Message::Pagina(Aviso::Suceso(serie, s)));
    };
    let rx = pide(&mut app, 0, abrir());
    suceso(&mut app, termina(false));
    let fallo = Suceso::Fallo {
        falla: Falla {
            motivo: Motivo::NadieEscucha,
            url: "https://y.dev/".into(),
            archivo: None,
        },
        pedida: false,
    };
    suceso(&mut app, fallo);
    assert!(rx.try_recv().is_err(), "no era la suya");
    suceso(&mut app, Suceso::Llega);
    suceso(&mut app, termina(true));
    assert_eq!(rx.try_recv().unwrap(), listo("agente-abierta"));

    // Otro pedido mientras espera: al primero se le dice que cambió, y la carga es del segundo.
    let primero = pide(&mut app, 0, abrir());
    let segundo = pide(&mut app, 0, abrir());
    assert_eq!(primero.try_recv().unwrap(), no("agente-cambio"));
    suceso(&mut app, Suceso::Llega);
    suceso(&mut app, termina(true));
    assert_eq!(segundo.try_recv().unwrap(), listo("agente-abierta"));

    // La persona sigue un enlace mientras espera: se le dice enseguida, no a los 7 s.
    let rx = pide(&mut app, 0, abrir());
    suceso(&mut app, navega(false));
    assert_eq!(rx.try_recv().unwrap(), no("agente-cambio"));
    assert!(app.paginas.todas[&serie].esperan.is_empty());

    // Ya se le dijo que sigue cargando: no se queda en la lista.
    let rx = pide(&mut app, 0, abrir());
    let contesta = app.paginas.todas[&serie].esperan[0].clone();
    let _ = app.update(Message::Pagina(Aviso::AgenteVence(serie, contesta)));
    assert_eq!(rx.try_recv().unwrap(), listo("agente-sigue-cargando"));
    assert!(app.paginas.todas[&serie].esperan.is_empty());

    // La persona abre otra cosa mientras el agente espera: se le dice que cambió.
    let rx = pide(&mut app, 0, abrir());
    let otra = Destino::Web("http://localhost:4000/".into());
    let _ = app.update(Message::Pagina(Aviso::Abrir(serie, Some(otra))));
    assert_eq!(rx.try_recv().unwrap(), no("agente-cambio"));
    assert!(app.paginas.todas[&serie].esperan.is_empty());
}

#[test]
fn an_agent_can_only_open_files_and_addresses() {
    let dir = scratch("que-abrir");
    std::fs::write(dir.join("a.html"), "x").unwrap();
    std::fs::create_dir(dir.join("b")).unwrap();
    let casa = scratch("que-abrir-casa");
    let abre = |que: &str| que_abrir(que, &dir, Some(&casa));
    let web = |url: &str| Ok(Destino::Web(url.into()));
    assert_eq!(abre("https://x.dev/a"), web("https://x.dev/a"));
    assert_eq!(abre("localhost:3000/x"), web("http://localhost:3000/x"));
    assert!(matches!(abre("a.html"), Ok(Destino::Archivo { .. })));
    assert_eq!(abre("b"), Err("agente-carpeta"));
    // Solo páginas: con `texto`, cualquier otro archivo se podría leer con los permisos de la app.
    std::fs::write(dir.join(".git-credentials"), "https://ana:token@x.dev").unwrap();
    std::fs::write(dir.join("C.HTM"), "x").unwrap();
    std::os::unix::fs::symlink(dir.join(".git-credentials"), dir.join("llave.html")).unwrap();
    assert!(matches!(abre("C.HTM"), Ok(Destino::Archivo { .. })));
    for mal in [".git-credentials", "llave.html"] {
        assert_eq!(abre(mal), Err("agente-solo-paginas"), "{mal}");
    }
    // Un enlace duro se llama como quiera y es el mismo archivo.
    std::fs::write(dir.join("secreto"), "la llave").unwrap();
    std::fs::hard_link(dir.join("secreto"), dir.join("duro.html")).unwrap();
    assert_eq!(abre("duro.html"), Err("agente-enlace-duro"));
    assert_eq!(
        abre("no.html"),
        Err("agente-no-existe"),
        "no es el sitio «no.html»"
    );
    assert_eq!(
        abre("x.dev"),
        Err("agente-no-existe"),
        "una dirección va entera"
    );
    for mal in [
        "javascript:alert(1)",
        "data:text/html,x",
        "mailto:ana@x.dev",
        "file:///etc/hosts",
        "claude-cli://x",
        "about:blank",
    ] {
        assert_eq!(abre(mal), Err("agente-esquema"), "{mal}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Lo que se lee es lo que se revisó: cambiar el enlace mientras tanto no deja leer otro archivo.
#[test]
fn a_page_is_checked_and_read_once() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let dir = scratch("una-vez");
    std::fs::write(dir.join("bueno.html"), "<p>bueno").unwrap();
    std::fs::write(dir.join("secreto"), "la llave").unwrap();
    std::os::unix::fs::symlink(dir.join("bueno.html"), dir.join("x.html")).unwrap();
    // La casa es su carpeta: sale suelto, y lo lee la app.
    let casa = dir.clone();
    let para = Arc::new(AtomicBool::new(false));
    let cambia = {
        let (dir, para) = (dir.clone(), Arc::clone(&para));
        std::thread::spawn(move || {
            let mut a = true;
            while !para.load(Ordering::Relaxed) {
                let destino = if a { "secreto" } else { "bueno.html" };
                let _ = std::os::unix::fs::symlink(dir.join(destino), dir.join("y.html"));
                let _ = std::fs::rename(dir.join("y.html"), dir.join("x.html"));
                a = !a;
            }
        })
    };
    let fin = Instant::now() + Duration::from_secs(4);
    let mut leyo = 0;
    while Instant::now() < fin {
        if let Ok(Destino::Suelto { dice, .. }) = que_abrir("x.html", &dir, Some(&casa)) {
            assert_ne!(&*dice, b"la llave", "leyó el secreto");
            leyo += 1;
        }
    }
    para.store(true, Ordering::Relaxed);
    cambia.join().unwrap();
    assert!(leyo > 0, "nunca abrió la buena");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn on_linux_it_only_opens_the_system_browser() {
    static ABIERTAS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut app = with_tabs(&["a"], 0);
    app.en_os(Os::Linux);
    app.opener = |que| ABIERTAS.lock().unwrap().push(que.to_owned());
    let dio = abre(&mut app, 0, "https://x.dev/a");
    assert_eq!(dio, listo("agente-en-el-navegador"));
    assert_eq!(*ABIERTAS.lock().unwrap(), ["https://x.dev/a"]);
    assert!(!app.con_pagina());
    for que in [Que::Captura, Que::Texto, Que::Consola] {
        assert_eq!(mira(&mut app, 0, que), no("agente-en-linux"));
    }
}

#[test]
fn captures_are_private_and_only_the_last_ones_stay() {
    use std::os::unix::fs::PermissionsExt;

    let dir = scratch("capturas").join("paginas");
    let mut app = sin_paginas();
    app.capturas_dir = Some(dir.clone());
    let _ = abre(&mut app, 0, "https://x.dev/a");
    let mut rutas = Vec::new();
    for _ in 0..CUANTAS + 3 {
        let Respuesta::Captura { ruta } = mira(&mut app, 0, Que::Captura) else {
            panic!("sin captura");
        };
        rutas.push(ruta);
    }
    let modo = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
    let ultima = rutas.last().unwrap();
    assert_eq!((modo(&dir), modo(ultima)), (0o700, 0o600));
    assert_eq!(std::fs::read(ultima).unwrap(), b"https://x.dev/a");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), CUANTAS);
    assert!(!rutas[0].exists());
    let _ = std::fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn the_socket_always_answers() {
    let pregunta = |linea: &str, app_contesta: bool| -> Respuesta {
        let (mut yo, conexion) = UnixStream::pair().unwrap();
        let (tx, mut rx) = unbounded();
        let hilo = std::thread::spawn(move || {
            atender(conexion, &tx, Duration::from_millis(200), AGENTES);
        });
        writeln!(yo, "{linea}").unwrap();
        if app_contesta {
            let (_, contesta) = loop {
                if let Ok(pedido) = rx.try_recv() {
                    break pedido;
                }
            };
            contesta.di(Respuesta::Listo { dice: "sí".into() });
            contesta.di(Respuesta::Listo {
                dice: "otra".into(),
            });
        }
        let mut dio = String::new();
        BufReader::new(yo).read_line(&mut dio).unwrap();
        hilo.join().unwrap();
        serde_json::from_str(&dio).unwrap()
    };
    let bien = r#"{"pane":"1-1","que":"texto"}"#;
    assert_eq!(pregunta(bien, true), Respuesta::Listo { dice: "sí".into() });
    assert!(
        matches!(pregunta(bien, false), Respuesta::No { .. }),
        "la app no contestó"
    );
    // Uno de otra versión: se le dice cuál es el de la app.
    let otra = pregunta("{}", false);
    assert!(
        matches!(&otra, Respuesta::No { por } if por.contains(AGENTES)),
        "no se entiende: {otra:?}"
    );
}

/// El `tsuba-agentes` de la app, en las pruebas del socket.
const AGENTES: &str = "/Applications/Tsuba.app/Contents/MacOS/tsuba-agentes";

/// A un comando de otra versión se le dice cuál es el de la app y que puede quitar lo de antes, en los dos idiomas.
#[test]
fn another_version_is_told_the_app_s_command() {
    let es = otra_version("es", AGENTES);
    assert!(es.contains(&format!("«{AGENTES}»")), "{es}");
    assert!(
        es.contains("Ajustes → Agentes") && !es.contains("~/.local/bin"),
        "{es}"
    );
    let en = otra_version("en", AGENTES);
    assert!(en.contains(&format!("“{AGENTES}”")), "{en}");
    assert!(
        en.contains("Settings → Agents") && !en.contains("~/.local/bin"),
        "{en}"
    );
}

/// Un pedido que no cabe o que llega a medias también se contesta, y sin hacer esperar al comando, que primero escribe todo
/// y después lee (`tsuba-agentes pagina`).
#[test]
fn the_socket_answers_a_broken_request_at_once() {
    use std::net::Shutdown;

    let pregunta = |manda: &[u8], cierra: bool| -> (Respuesta, Duration) {
        // Por un socket con su nombre, como el de la app: un par no cierra igual.
        let sock = std::env::temp_dir().join(format!("tsuba-roto-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);
        let oye = UnixListener::bind(&sock).unwrap();
        let mut yo = UnixStream::connect(&sock).unwrap();
        let (conexion, _) = oye.accept().unwrap();
        let _ = std::fs::remove_file(&sock);
        let (tx, _rx) = unbounded();
        let empieza = Instant::now();
        let hilo =
            std::thread::spawn(move || atender(conexion, &tx, Duration::from_secs(5), AGENTES));
        let _ = yo.write_all(manda);
        if cierra {
            let _ = yo.shutdown(Shutdown::Write);
        }
        // Con lo mismo que lee el comando.
        let dio = read_line(&mut yo, usize::MAX, Instant::now() + Duration::from_secs(5));
        let dio = String::from_utf8(dio.unwrap_or_default()).unwrap();
        let tardo = empieza.elapsed();
        drop(yo);
        hilo.join().unwrap();
        let dio = serde_json::from_str(&dio).unwrap_or_else(|_| panic!("no contestó: {dio:?}"));
        (dio, tardo)
    };
    let (dio, tardo) = pregunta(&vec![b'a'; MAX_PEDIDO * 4], false);
    assert!(matches!(dio, Respuesta::No { .. }), "no cabe");
    assert!(tardo < Duration::from_secs(1), "no cabe: {tardo:?}");
    let medio = br#"{"pane":"1-1","#;
    let (dio, tardo) = pregunta(medio, true);
    assert!(matches!(dio, Respuesta::No { .. }), "se cortó");
    assert!(tardo < Duration::from_secs(1), "se cortó: {tardo:?}");
    // Sin cerrar, a lo más lo que se espera un pedido.
    let (dio, tardo) = pregunta(medio, false);
    assert!(matches!(dio, Respuesta::No { .. }), "a medias");
    assert!(tardo < PIDE + Duration::from_secs(1), "a medias: {tardo:?}");
}

#[test]
fn keys_that_move_around_or_are_shortcuts_do_not_write() {
    use super::super::destino::tecla_escribe;

    for escribe in ["a", "ñ", " ", "\r", "\u{7f}", "\u{f728}"] {
        assert!(tecla_escribe(escribe, false), "{escribe:?}");
    }
    // Flechas, avance de página, inicio, fin, Tab, ⇧Tab, Esc y F1.
    for recorre in [
        "\u{f700}", "\u{f703}", "\u{f72c}", "\u{f729}", "\u{f72b}", "\t", "\u{19}", "\u{1b}",
        "\u{f704}", "",
    ] {
        assert!(!tecla_escribe(recorre, false), "{recorre:?}");
    }
    assert!(
        !tecla_escribe("v", true),
        "⌘V pega por `paste:`, que cuenta aparte"
    );
}

#[test]
fn the_permission_knows_whose_page_it_is() {
    let mut p = Permiso::default();
    p.la_abre_un_agente("https://x.dev/a");
    // El servidor lo manda a otro sitio en la primera carga: es el que abrió.
    p.llega("https://entrada.x.dev/");
    assert!(p.deja_ver("https://entrada.x.dev/b") && p.deja_ver("https://www.x.dev/"));
    assert!(!p.deja_ver("https://x.dev.malo.dev/") && !p.deja_ver("https://x.dev@malo.dev/"));
    assert!(p.deja_ver("file:///r/a.html") && p.deja_ver("http://LOCALHOST:3000/"));
    assert!(!p.deja_ver("http://localhost.malo.dev/") && !p.deja_ver("about:srcdoc"));
    // Solo en la primera.
    p.llega("https://otro.dev/");
    assert!(p.es_de_la_persona() && p.la_lee_la_persona());
    assert!(!p.deja_ver("https://x.dev/") && !p.deja_ver("file:///r/a.html"));
    p.llega("file:///r/a.html");
    assert!(
        p.es_de_la_persona() && !p.la_lee_la_persona(),
        "se la puede cambiar"
    );
}

#[test]
fn where_the_person_goes_after_a_local_page_is_hers() {
    for local in ["http://localhost:3000/", "file:///r/a.html"] {
        let mut p = Permiso::default();
        p.la_abre_un_agente(local);
        p.llega(local);
        p.llega("https://banco.dev/");
        assert!(!p.deja_ver("https://banco.dev/"), "{local}");
        // También si lo de antes nunca llegó.
        let mut p = Permiso::default();
        p.la_abre_un_agente("https://x.dev/");
        p.llega(local);
        p.llega("https://banco.dev/");
        assert!(!p.deja_ver("https://banco.dev/"), "{local}");
    }
}

#[test]
fn a_window_without_the_keyboard_still_leaves_the_page_to_the_person() {
    let mut app = sin_paginas();
    let _ = abre(&mut app, 0, "localhost:3000");
    clic_en_la_pagina(&mut app);
    let _ = app.update(Message::Window(window::Event::Unfocused));
    assert_eq!(abre(&mut app, 0, "localhost:4000"), no("agente-ocupada"));
    let _ = app.update(Message::Window(window::Event::Focused));
    // De vuelta en la terminal, ya no.
    let _ = tecla(&mut app, "h", iced::keyboard::Modifiers::ALT);
    assert_eq!(abre(&mut app, 0, "localhost:4000"), listo("agente-abierta"));
}
