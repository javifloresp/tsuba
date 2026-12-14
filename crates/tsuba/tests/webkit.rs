//! La página de una pestaña con el WebKit de verdad: `src/pagina/nativa.rs` en una ventana que nunca se muestra, y un
//! servidor en esta Mac. Lleva su propio `main` (`harness = false`) porque AppKit pide el hilo principal, y `cargo test`
//! corre cada prueba en otro, también con `--test-threads=1`.

#[cfg(target_os = "macos")]
mod frame {
    use crate::layout::Rect;

    pub fn contains(r: &Rect, p: iced::Point) -> bool {
        p.x >= r.x && p.x <= r.x + r.w && p.y >= r.y && p.y <= r.y + r.h
    }
}

#[cfg(target_os = "macos")]
mod layout {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Rect {
        pub x: f32,
        pub y: f32,
        pub w: f32,
        pub h: f32,
    }
}

#[cfg(target_os = "macos")]
mod view {
    pub const TITULO: &str = "Tsuba";
}

#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/pagina"]
mod pagina {
    pub mod destino;
    pub mod nativa;
}

#[cfg(target_os = "macos")]
mod prueba {
    use std::cell::RefCell;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{ClassType, DeclaredClass, declare_class, msg_send, msg_send_id};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSEvent, NSEventMask,
        NSEventModifierFlags, NSEventType, NSResponder, NSView, NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{
        MainThreadMarker, NSDate, NSDefaultRunLoopMode, NSError, NSObject, NSPoint, NSProcessInfo,
        NSRect, NSRunLoop, NSSize, NSString, NSURL, NSURLRequest,
    };
    use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

    use crate::layout::Rect;
    use crate::pagina::destino::{Destino, Falla, Mira, Motivo, Suceso, Visto, de_archivo};
    use crate::pagina::nativa::{Tapa, Web, activa, escucha, tapa};

    thread_local! {
        /// Las teclas que le llegaron a la vista de abajo.
        static TECLAS: RefCell<String> = const { RefCell::new(String::new()) };
    }

    declare_class!(
        /// La de winit, en chico.
        struct Madre;

        unsafe impl ClassType for Madre {
            #[inherits(NSResponder, NSObject)]
            type Super = NSView;
            type Mutability = objc2::mutability::MainThreadOnly;
            const NAME: &'static str = "TsubaPaginaMadre";
        }

        impl DeclaredClass for Madre {}

        unsafe impl Madre {
            #[method(isFlipped)]
            fn desde_arriba(&self) -> bool {
                true
            }

            #[method(acceptsFirstResponder)]
            fn acepta(&self) -> bool {
                true
            }

            #[method(keyDown:)]
            fn tecla(&self, event: &NSEvent) {
                let letra = unsafe { event.charactersIgnoringModifiers() };
                TECLAS.with_borrow_mut(|t| t.push_str(&letra.map(|l| l.to_string()).unwrap_or_default()));
            }
        }
    );

    fn gira(por: Duration) {
        let fin = Instant::now() + por;
        while Instant::now() < fin {
            unsafe {
                NSRunLoop::currentRunLoop().runMode_beforeDate(
                    NSDefaultRunLoopMode,
                    &NSDate::dateWithTimeIntervalSinceNow(0.01),
                );
            }
        }
    }

    /// Espera a que se cumpla, hasta 10 s.
    fn espera(que: &str, si: impl Fn() -> bool) {
        let fin = Instant::now() + Duration::from_secs(10);
        while !si() {
            assert!(Instant::now() < fin, "no pasó: {que}");
            gira(Duration::from_millis(20));
        }
    }

    /// Lo que da `codigo` en la página.
    fn js(web: &Web, codigo: &str) -> String {
        js_en(&web.vista, codigo)
    }

    fn js_en(web: &WKWebView, codigo: &str) -> String {
        let dio = Rc::new(RefCell::new(None));
        let fin = dio.clone();
        let bloque = RcBlock::new(move |valor: *mut AnyObject, _: *mut NSError| {
            let texto: Option<Retained<NSString>> = if valor.is_null() {
                None
            } else {
                unsafe { msg_send_id![valor, description] }
            };
            *fin.borrow_mut() = Some(texto.map(|t| t.to_string()).unwrap_or_default());
        });
        unsafe {
            web.evaluateJavaScript_completionHandler(&NSString::from_str(codigo), Some(&bloque));
        }
        espera(codigo, || dio.borrow().is_some());
        dio.take().unwrap()
    }

    /// Cómo se presentó la última página que pidió algo.
    static FIRMA: Mutex<String> = Mutex::new(String::new());

    /// Una página con la ruta que se pidió de título y un enlace de ventana nueva.
    fn contesta(c: &mut impl Write, pide: &str) {
        let ruta = pide.split(' ').nth(1).unwrap_or("/");
        let firma = pide.lines().find_map(|l| l.strip_prefix("User-Agent: "));
        *FIRMA.lock().unwrap() = firma.unwrap_or_default().to_owned();
        let cuerpo =
            format!("<title>{ruta}</title><a id=n target=_blank href=/nueva>n</a><p>{ruta}");
        let _ = write!(
            c,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
            cuerpo.len()
        );
    }

    /// Un servidor que contesta siempre (`contesta`); da su dirección.
    fn servidor() -> String {
        let oye = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", oye.local_addr().unwrap());
        // Un hilo por conexión: WebKit abre alguna por adelantado y no pide nada en ella. Atendidas de una en una, esa
        // dejaba esperando a la que sí pide, y la prueba fallaba a ratos.
        std::thread::spawn(move || {
            for mut c in oye.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut pide = [0; 2048];
                    let n = c.read(&mut pide).unwrap_or(0);
                    if n > 0 {
                        contesta(&mut c, &String::from_utf8_lossy(&pide[..n]));
                    }
                });
            }
        });
        url
    }

    fn lista(web: &Web, url: &str) {
        espera(url, || {
            let e = web.estado();
            e.url.starts_with(url) && !unsafe { web.vista.isLoading() }
        });
    }

    /// Un sitio con cuentas: `/entrar` da una cookie, y las demás páginas dicen si la traen. Todas escriben en la consola
    /// desde su primera línea.
    fn con_cuentas() -> String {
        // Con `TSUBA_PRUEBA_RED`, en todas las interfaces, para llegar también por la de la red (`por_la_red`). Si no,
        // solo en esta Mac: escuchar en la red hace que el firewall de macOS pregunte por cada binario nuevo.
        let oye = TcpListener::bind(if red() { "0.0.0.0:0" } else { "127.0.0.1:0" }).unwrap();
        let puerto = oye.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut c in oye.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut pide = [0; 4096];
                    let n = c.read(&mut pide).unwrap_or(0);
                    let pide = String::from_utf8_lossy(&pide[..n]).into_owned();
                    if n == 0 {
                        return;
                    }
                    let entra = pide.starts_with("GET /entrar");
                    let quien = if pide.contains("cuenta=ana") {
                        "ana"
                    } else {
                        "nadie"
                    };
                    let cuerpo = if pide.starts_with("GET /caja") {
                        // Un marco sin guiones: ahí no corre ninguno de la app.
                        "<title>caja</title><iframe id=m sandbox='allow-forms allow-same-origin' \
                         srcdoc='<textarea id=t></textarea>'></iframe>"
                            .to_owned()
                    } else if pide.starts_with("GET /editor") {
                        // Como los editores de texto: un marco `about:blank` con un campo, que llena la página.
                        "<title>editor</title><iframe id=m></iframe>\
                         <script>m.contentDocument.body.innerHTML = '<input id=c>'</script>"
                            .to_owned()
                    } else {
                        format!(
                            "<title>sitio</title><script>console.log('primera', {{a: 1}}); console.error('quien', '{quien}')</script>\
                             <body><p id=p>Hola, {quien}<p style='display:none'>oculto</p><input id=i autofocus>\
                             <script>noExiste()</script><script>Promise.reject('sola')</script><img src=/no-hay.png>"
                        )
                    };
                    let estado = if pide.starts_with("GET /no-hay") {
                        "404 No"
                    } else {
                        "200 OK"
                    };
                    let galleta = if entra {
                        "Set-Cookie: cuenta=ana; Path=/\r\n"
                    } else {
                        ""
                    };
                    let _ = write!(
                        c,
                        "HTTP/1.1 {estado}\r\nContent-Type: text/html; charset=utf-8\r\n{galleta}Content-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
                        cuerpo.len()
                    );
                });
            }
        });
        puerto.to_string()
    }

    /// Lo que enseña la página, con el mismo límite que en la app.
    fn enseña(web: &Web, que: Mira) -> (String, Visto) {
        use iced::futures::FutureExt;

        let visto = RefCell::new(web.mira(que));
        let dio = RefCell::new(None);
        espera("que la página conteste", || {
            if dio.borrow().is_none()
                && let Some(v) = (&mut *visto.borrow_mut()).now_or_never()
            {
                *dio.borrow_mut() = Some(v);
            }
            dio.borrow().is_some()
        });
        dio.into_inner().flatten().expect("enseña algo")
    }

    /// La persona teclea `letra` en lo que tiene el foco de la página.
    fn teclea_en(web: &Web, letra: &str, codigo: u16) {
        let letra = NSString::from_str(letra);
        let evento = unsafe {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::new(0.0, 0.0), NSEventModifierFlags::empty(), 0.0,
                web.vista.window().unwrap().windowNumber(), None, &letra, &letra, false, codigo,
            )
        };
        unsafe { web.vista.keyDown(&evento.unwrap()) };
        gira(Duration::from_millis(400));
    }

    /// Lo que un agente ve de una página, y lo que no (`destino::Permiso`).
    fn ve_un_agente(madre: &Retained<NSView>, rect: Rect, mtm: MainThreadMarker, dir: &Path) {
        let texto = |web: &Web, que| match enseña(web, que) {
            (url, Visto::Texto(texto, _)) => (url, texto),
            (_, Visto::Captura(_)) => panic!("no es un texto"),
        };
        let puerto = con_cuentas();
        let sitio = format!("http://127.0.0.1:{puerto}");

        // La consola, desde la primera línea, con los errores; y se vacía al navegar.
        let web = Web::en(madre.clone(), 21, rect, mtm);
        web.oculta(true);
        web.abre(&Destino::Web(format!("{sitio}/a")));
        lista(&web, &format!("{sitio}/a"));
        gira(Duration::from_millis(300));
        let (url, consola) = texto(&web, Mira::Consola);
        assert_eq!(url, format!("{sitio}/a"));
        let lineas: Vec<&str> = consola.lines().collect();
        assert_eq!(lineas[0], "log: primera {\"a\":1}", "{consola}");
        assert_eq!(lineas[1], "error: quien nadie");
        for que in ["noExiste", "promesa sin atender: sola", "no cargó"] {
            assert!(consola.contains(que), "falta «{que}» en {consola}");
        }
        web.abre(&Destino::Web(format!("{sitio}/b")));
        lista(&web, &format!("{sitio}/b"));
        gira(Duration::from_millis(300));
        let (url, consola) = texto(&web, Mira::Consola);
        assert_eq!(url, format!("{sitio}/b"));
        assert_eq!(consola.matches("primera").count(), 1, "{consola}");

        // La página no lo nota, y escribe en su consola como siempre.
        assert_eq!(js(&web, "typeof window.webkit"), "undefined");
        assert_eq!(js(&web, "console.log.name + console.log.length"), "log0");
        // Lo que hay en `window` es lo mismo que sin los guiones de la app.
        let todo = "Object.getOwnPropertyNames(window).sort().join()";
        let sin = {
            let cfg = unsafe { WKWebViewConfiguration::new() };
            let de = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(380.0, 600.0));
            let pelona = unsafe { WKWebView::initWithFrame_configuration(mtm.alloc(), de, &cfg) };
            let url = NSString::from_str(&format!("{sitio}/b"));
            unsafe {
                let url = NSURL::URLWithString(&url).unwrap();
                pelona.loadRequest(&NSURLRequest::requestWithURL(&url));
            }
            espera("la pelona", || js_en(&pelona, "document.title") == "sitio");
            js_en(&pelona, todo)
        };
        assert_eq!(js(&web, todo), sin);

        // El texto y la imagen, con la página escondida. Lo que no se ve no se lee.
        let (url, leido) = texto(&web, Mira::Texto);
        assert_eq!(url, format!("{sitio}/b"));
        assert_eq!(leido.trim(), "Hola, nadie");
        let (_, Visto::Captura(png)) = enseña(&web, Mira::Captura) else {
            panic!("no es una imagen");
        };
        assert!(png.starts_with(b"\x89PNG") && png.len() > 1_000);

        // Lo que escribe en su consola se lee sin que lo note: ni su `toJSON` ni sus getters.
        let notado = |web: &Web| js(web, "String(window.notado)");
        js(
            &web,
            "window.notado = 0; const o = {a: 1, b: 'dos', toJSON() { notado++; return 'x'; }, \
             get g() { notado++; return 1; }}; console.log(o, [o, 3]); 1",
        );
        gira(Duration::from_millis(200));
        assert_eq!(notado(&web), "0");
        let (_, consola) = texto(&web, Mira::Consola);
        let linea = consola.lines().last().unwrap();
        assert!(linea.starts_with("log: {\"a\":1,\"b\":\"dos\""), "{linea}");
        // Ni un getter que la página ponga en `Object.prototype`.
        js(
            &web,
            "Object.defineProperty(Object.prototype, 'value', {get() { notado++; }, configurable: true}); \
             console.log({get g() { return 1; }}, function f() {}, new Error('e')); delete Object.prototype.value; 1",
        );
        gira(Duration::from_millis(200));
        assert_eq!(notado(&web), "0", "corrió un getter de Object.prototype");
        // Pasado el tope de líneas, ya no se lee nada de lo que escribe.
        js(
            &web,
            "const p = new Proxy({}, {ownKeys(t) { notado++; return Reflect.ownKeys(t); }, \
             getOwnPropertyDescriptor(t, k) { notado++; return Reflect.getOwnPropertyDescriptor(t, k); }}); \
             for (let i = 0; i < 1100; i += 1) console.log('linea', i); console.log(p); 1",
        );
        gira(Duration::from_millis(300));
        assert_eq!(notado(&web), "0", "convirtió lo que ya no cabía");
        // Un `pageshow` de la página no es volver de la caché: ni borra la consola ni le quita los topes.
        js(
            &web,
            "dispatchEvent(new PageTransitionEvent('pageshow', {persisted: true})); console.log(p); 1",
        );
        gira(Duration::from_millis(300));
        assert_eq!(notado(&web), "0", "un pageshow falso le quitó el tope");
        let (_, consola) = texto(&web, Mira::Consola);
        assert!(
            consola.contains("linea 0"),
            "un pageshow falso borró la consola"
        );

        // Al volver con Atrás desde la caché, la consola no es la de la página de la que se salió.
        js(&web, "window.marca = 1; 1");
        web.abre(&Destino::Web(format!("{sitio}/c")));
        lista(&web, &format!("{sitio}/c"));
        gira(Duration::from_millis(300));
        web.atras();
        lista(&web, &format!("{sitio}/b"));
        gira(Duration::from_millis(300));
        if js(&web, "String(window.marca)") == "1" {
            let (url, _) = texto(&web, Mira::Consola);
            assert_eq!(
                url,
                format!("{sitio}/b"),
                "la consola es la de la página que se ve"
            );
        } else {
            println!("sin caché de páginas: no se probó volver a una");
        }

        // Entrar en una página no deja nada en la siguiente: cada una nace sin cookies.
        web.abre(&Destino::Web(format!("{sitio}/entrar")));
        lista(&web, &format!("{sitio}/entrar"));
        web.abre(&Destino::Web(format!("{sitio}/cuenta")));
        lista(&web, &format!("{sitio}/cuenta"));
        assert!(
            texto(&web, Mira::Texto).1.contains("Hola, ana"),
            "la cookie sirve"
        );
        let nueva = Web::en(madre.clone(), 22, rect, mtm);
        nueva.abre(&Destino::Web(format!("{sitio}/cuenta")));
        lista(&nueva, &format!("{sitio}/cuenta"));
        assert!(texto(&nueva, Mira::Texto).1.contains("Hola, nadie"));

        // Llegar a un sitio que no abrió el agente la vuelve de la persona, también para lo de esta Mac.
        if let Some(fuera) = por_la_red(&puerto) {
            let web = Web::en(madre.clone(), 23, rect, mtm);
            web.abre(&Destino::Web(format!("{fuera}/a")));
            web.permiso().la_abre_un_agente(&fuera);
            lista(&web, &format!("{fuera}/a"));
            let (url, _) = texto(&web, Mira::Texto);
            assert!(web.permiso().deja_ver(&url));
            // La persona teclea en ella.
            web.enfoca(true);
            js(&web, "document.getElementById('i').focus(); 1");
            // Lo que escribe la propia página no es de la persona.
            js(
                &web,
                "document.dispatchEvent(new KeyboardEvent('keydown', {key: 'a'})); 1",
            );
            gira(Duration::from_millis(200));
            assert!(web.permiso().deja_ver(&url));
            let teclea = |letra: &str, codigo| {
                let letra = NSString::from_str(letra);
                let evento = unsafe {
                    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                        NSEventType::KeyDown, NSPoint::new(0.0, 0.0), NSEventModifierFlags::empty(), 0.0,
                        web.vista.window().unwrap().windowNumber(), None, &letra, &letra, false, codigo,
                    )
                };
                unsafe { web.vista.keyDown(&evento.unwrap()) };
                gira(Duration::from_millis(300));
            };
            teclea("\u{f701}", 125);
            assert!(
                web.permiso().deja_ver(&url),
                "recorrerla con las flechas no es escribir"
            );
            teclea("a", 0);
            assert!(!web.permiso().deja_ver(&url), "escribió en ella");
            web.abre(&Destino::Web(format!("{sitio}/a")));
            lista(&web, &format!("{sitio}/a"));
            assert!(!web.permiso().deja_ver(&format!("{sitio}/a")));

            // Lo que abrió un agente y no cargó no le da el sitio al que llegue después la página. `localhost.` es otro
            // sitio, que para la app no es de esta Mac (`es_de_aqui`).
            let otro = format!("http://localhost.:{puerto}/a");
            let caido = {
                let cerrado = TcpListener::bind("0.0.0.0:0")
                    .unwrap()
                    .local_addr()
                    .unwrap();
                format!("{}/a", fuera.replace(&puerto, &cerrado.port().to_string()))
            };
            let tras_la_falla = Web::en(madre.clone(), 26, rect, mtm);
            tras_la_falla.abre(&Destino::Web(caido.clone()));
            tras_la_falla.permiso().la_abre_un_agente(&caido);
            espera("que no cargue", || !unsafe {
                tras_la_falla.vista.isLoading()
            });
            gira(Duration::from_millis(200));
            tras_la_falla.abre(&Destino::Web(otro.clone()));
            lista(&tras_la_falla, &otro);
            assert!(
                !tras_la_falla.permiso().deja_ver(&otro),
                "llegó a otro sitio tras una falla"
            );
            // Ni el sitio al que va la página por su cuenta mientras el agente espera la suya.
            let por_su_cuenta = Web::en(madre.clone(), 27, rect, mtm);
            por_su_cuenta.abre(&Destino::Web(format!("{sitio}/a")));
            lista(&por_su_cuenta, &format!("{sitio}/a"));
            por_su_cuenta.permiso().la_abre_un_agente(&caido);
            js(&por_su_cuenta, &format!("location.href = '{otro}'; 1"));
            lista(&por_su_cuenta, &otro);
            assert!(
                !por_su_cuenta.permiso().deja_ver(&otro),
                "la página fue sola a otro sitio"
            );

            // Un marco `about:blank` de un sitio de fuera es de ese sitio: escribir ahí cuenta.
            let editor = Web::en(madre.clone(), 28, rect, mtm);
            let url = format!("{fuera}/editor");
            editor.abre(&Destino::Web(url.clone()));
            editor.permiso().la_abre_un_agente(&url);
            lista(&editor, &url);
            espera("el campo del marco", || {
                js(&editor, "String(!!m.contentDocument.getElementById('c'))") == "true"
            });
            assert!(editor.permiso().deja_ver(&url));
            editor.enfoca(true);
            js(&editor, "m.contentDocument.getElementById('c').focus(); 1");
            teclea_en(&editor, "a", 0);
            assert_eq!(
                js(&editor, "m.contentDocument.getElementById('c').value"),
                "a",
                "la tecla llegó al marco"
            );
            assert!(
                !editor.permiso().deja_ver(&url),
                "escribió en un marco about:blank del sitio"
            );

            // Un marco sin guiones, donde no corre `escribe.js`: la tecla la ve la vista.
            let caja = Web::en(madre.clone(), 29, rect, mtm);
            let url = format!("{fuera}/caja");
            caja.abre(&Destino::Web(url.clone()));
            caja.permiso().la_abre_un_agente(&url);
            lista(&caja, &url);
            espera("el campo de la caja", || {
                js(&caja, "String(!!m.contentDocument?.getElementById('t'))") == "true"
            });
            caja.enfoca(true);
            js(&caja, "m.contentDocument.getElementById('t').focus(); 1");
            teclea_en(&caja, "a", 0);
            assert_eq!(
                js(&caja, "m.contentDocument.getElementById('t').value"),
                "a",
                "la tecla llegó a la caja"
            );
            assert!(
                !caja.permiso().deja_ver(&url),
                "escribió en un marco sin guiones"
            );

            // Un sitio que abrió la persona, sin escribir nada, y después algo de esta Mac: la página sigue siendo suya.
            let suya = Web::en(madre.clone(), 25, rect, mtm);
            suya.abre(&Destino::Web(format!("{fuera}/a")));
            lista(&suya, &format!("{fuera}/a"));
            suya.abre(&Destino::Web(format!("{sitio}/a")));
            lista(&suya, &format!("{sitio}/a"));
            assert!(!suya.permiso().deja_ver(&format!("{sitio}/a")));

            // Un marco de otro sitio dentro de un boceto: escribir ahí también cuenta.
            let boceto = dir.join("marco");
            std::fs::create_dir_all(&boceto).unwrap();
            std::fs::write(
                boceto.join("a.html"),
                format!("<title>marco</title><iframe id=m src='{fuera}/a'></iframe>"),
            )
            .unwrap();
            let destino = de_archivo(&boceto.join("a.html"), Some(&dir.join("casa"))).unwrap();
            let web = Web::en(madre.clone(), 24, rect, mtm);
            web.abre(&destino);
            espera("el marco", || js(&web, "document.title") == "marco");
            gira(Duration::from_millis(500));
            let aqui = web.estado().url;
            assert!(web.permiso().deja_ver(&aqui));
            web.enfoca(true);
            js(&web, "document.getElementById('m').focus(); 1");
            let letra = NSString::from_str("a");
            let evento = unsafe {
                NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    NSEventType::KeyDown, NSPoint::new(0.0, 0.0), NSEventModifierFlags::empty(), 0.0,
                    web.vista.window().unwrap().windowNumber(), None, &letra, &letra, false, 0,
                )
            };
            unsafe { web.vista.keyDown(&evento.unwrap()) };
            gira(Duration::from_millis(400));
            assert!(
                !web.permiso().deja_ver(&aqui),
                "escribió en un marco de otro sitio"
            );
        } else {
            println!("sin red: no se probó un sitio de fuera");
        }
    }

    /// La página no le gana el foco a la terminal: ni con `autofocus` ni con `focus()`. Solo con un clic de la persona, o si
    /// la app se lo da.
    fn el_foco(app: &NSApplication, madre: &Retained<NSView>, rect: Rect, mtm: MainThreadMarker) {
        let win = madre.window().unwrap();
        let puerto = con_cuentas();
        let web = Web::en(madre.clone(), 31, rect, mtm);
        win.makeFirstResponder(Some(madre));
        let url = format!("http://127.0.0.1:{puerto}/a");
        web.abre(&Destino::Web(url.clone()));
        lista(&web, &url);
        gira(Duration::from_millis(300));
        assert!(!web.enfocada(), "autofocus le ganó el foco a la terminal");
        js(&web, "document.getElementById('i').focus(); 1");
        gira(Duration::from_millis(300));
        assert!(!web.enfocada(), "focus() le ganó el foco a la terminal");
        // Lo que viene de la app, sí.
        web.enfoca(true);
        assert!(web.enfocada());
        web.enfoca(false);
        assert!(!web.enfocada());
        // Un clic de la persona: AppKit lo saca de la cola y, mientras lo reparte, le da el foco a la vista donde cayó. Con
        // la ventana sin mostrarse no lo reparte, así que la prueba hace eso último.
        // `hace`: cuántos segundos hace que se dio.
        let clic = |x: f64, y: f64, hace: f64| {
            let cuando = unsafe { NSProcessInfo::processInfo().systemUptime() } - hace;
            let sale = unsafe {
                let evento = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    NSEventType::LeftMouseDown, NSPoint::new(x, y), NSEventModifierFlags::empty(), cuando, win.windowNumber(),
                    None, 0, 1, 1.0,
                )
                .unwrap();
                app.postEvent_atStart(&evento, false);
                app.nextEventMatchingMask_untilDate_inMode_dequeue(
                    NSEventMask::LeftMouseDown,
                    Some(&NSDate::dateWithTimeIntervalSinceNow(1.0)),
                    NSDefaultRunLoopMode,
                    true,
                )
            };
            assert!(sale.is_some_and(|e| app.currentEvent() == Some(e)));
            win.makeFirstResponder(Some(&web.vista));
            gira(Duration::from_millis(100));
        };
        // La ventana mide desde abajo.
        let alto = win.contentView().unwrap().frame().size.height;
        let (x, y) = (f64::from(rect.x) + 50.0, alto - f64::from(rect.y) - 50.0);
        clic(300.0, alto - 300.0, 0.0);
        assert!(!web.enfocada(), "un clic en la terminal");
        // Algo de Iced tapa la página justo ahí.
        tapa(Tapa {
            todo: false,
            rects: vec![Rect {
                x: rect.x + 30.0,
                y: rect.y + 30.0,
                w: 40.0,
                h: 40.0,
            }],
        });
        clic(x, y, 0.0);
        assert!(!web.enfocada(), "un clic en lo que tapa la página");
        tapa(Tapa::default());
        // Un clic de hace rato que sigue siendo el último evento.
        clic(x, y, 30.0);
        assert!(!web.enfocada(), "un clic viejo");
        clic(x, y, 0.0);
        assert!(web.enfocada(), "un clic en la página");
        web.enfoca(false);
    }

    /// Si se prueba también por la red (`TSUBA_PRUEBA_RED=1`): pide abrir un puerto en la red, y el firewall de macOS lo
    /// pregunta para cada binario de prueba nuevo.
    fn red() -> bool {
        std::env::var_os("TSUBA_PRUEBA_RED").is_some_and(|v| !v.is_empty())
    }

    /// El servidor de `puerto` por la dirección de esta Mac en su red, que no es local para la app. Sin `red()`, nada.
    fn por_la_red(puerto: &str) -> Option<String> {
        if !red() {
            return None;
        }
        // Conectar un socket UDP no manda nada: solo elige por cuál dirección saldría.
        let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("192.0.2.1:9").ok()?;
        let ip = s.local_addr().ok()?.ip();
        (!ip.is_loopback()).then(|| format!("http://{ip}:{puerto}"))
    }

    pub fn todo() {
        let mtm = MainThreadMarker::new().expect("el hilo principal");
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        unsafe { app.finishLaunching() };
        let win = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1000.0, 700.0)),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Resizable,
                NSBackingStoreType::NSBackingStoreBuffered,
                false,
            )
        };
        unsafe { win.setReleasedWhenClosed(false) };
        let madre: Retained<Madre> = {
            let m = mtm.alloc::<Madre>().set_ivars(());
            unsafe { msg_send_id![super(m), init] }
        };
        let madre: Retained<NSView> = Retained::into_super(madre);
        madre.setWantsLayer(true);
        win.setContentView(Some(&madre));

        let dir = std::env::temp_dir().join(format!("tsuba-pagina-{}", std::process::id()));
        let carpeta = dir.join("boceto");
        std::fs::create_dir_all(&carpeta).unwrap();
        std::fs::write(dir.join("fuera.js"), "window.fuera = 1").unwrap();
        std::fs::write(carpeta.join("dentro.js"), "window.dentro = 1").unwrap();
        std::fs::write(
            carpeta.join("a.html"),
            "<title>a</title><script src=dentro.js></script><script src=../fuera.js></script>",
        )
        .unwrap();
        let a = carpeta.join("a.html");
        let casa = dir.join("casa");
        std::fs::create_dir_all(&casa).unwrap();
        let archivo = de_archivo(&a, Some(&casa)).unwrap();
        let file = |p: &Path| format!("file://{}", p.canonicalize().unwrap().display());

        let rect = Rect {
            x: 600.0,
            y: 50.0,
            w: 380.0,
            h: 600.0,
        };
        // La vista cuenta lo que se pega o se corta y se lo pasa a WebKit: que WebKit lo haga.
        for accion in [
            objc2::sel!(paste:),
            objc2::sel!(cut:),
            objc2::sel!(performDragOperation:),
        ] {
            assert!(
                WKWebView::class().instance_method(accion).is_some(),
                "{accion:?}"
            );
        }
        let web = Web::en(madre.clone(), 7, rect, mtm);
        let sitio = servidor();

        web.abre(&Destino::Web(format!("{sitio}/uno")));
        lista(&web, &format!("{sitio}/uno"));
        // Se presenta como Safari: su motor, su versión y al final su nombre.
        let firma = FIRMA.lock().unwrap().clone();
        let (motor, safari) = firma
            .split_once(" Version/")
            .unwrap_or_else(|| panic!("{firma}"));
        assert!(motor.ends_with("(KHTML, like Gecko)"), "{firma}");
        let (version, nombre) = safari.split_once(' ').unwrap_or_else(|| panic!("{firma}"));
        assert_eq!(nombre, "Safari/605.1.15");
        assert!(
            version.contains('.') && version.split('.').all(|n| n.parse::<u32>().is_ok()),
            "{firma}"
        );
        assert_eq!(js(&web, "navigator.userAgent"), firma);

        // De la web no se llega a un archivo de la Mac, ni a otro programa.
        for a in [
            file(&a),
            "mailto:ana@x.dev".into(),
            "tsuba://x".into(),
            "data:text/html,x".into(),
        ] {
            js(&web, &format!("location.href = '{a}'; 1"));
            gira(Duration::from_millis(400));
            assert_eq!(web.estado().url, format!("{sitio}/uno"), "{a}");
        }
        let lee = format!(
            "window.r = ''; fetch('{}').then(() => r = 'leyó', () => r = 'no'); 1",
            file(&a)
        );
        js(&web, &lee);
        espera("fetch de un archivo", || !js(&web, "window.r").is_empty());
        assert_eq!(js(&web, "window.r"), "no");
        // La página no tiene cómo hablarle a la app.
        assert_eq!(
            js(
                &web,
                "Object.keys((window.webkit || {}).messageHandlers || {}).length"
            ),
            "0"
        );

        // Un enlace de ventana nueva se abre en la misma, y se puede volver.
        js(&web, "document.getElementById('n').click(); 1");
        lista(&web, &format!("{sitio}/nueva"));
        assert!(web.estado().atras && !web.estado().adelante);
        web.atras();
        lista(&web, &format!("{sitio}/uno"));
        assert!(web.estado().adelante);

        // Un archivo que pide la app sí abre, y lee su carpeta y nada más.
        web.abre(&archivo);
        lista(&web, &file(&a));
        assert_eq!(web.estado().archivo, Some(a.canonicalize().unwrap()));
        assert_eq!(js(&web, "String(window.dentro)"), "1");
        assert_eq!(js(&web, "String(window.fuera)"), "undefined");
        js(
            &web,
            "window.r = ''; fetch('dentro.js').then(() => r = 'leyó', () => r = 'no'); 1",
        );
        espera("fetch de otro archivo", || !js(&web, "window.r").is_empty());
        assert_eq!(js(&web, "window.r"), "no");
        // De la web se regresa a él con adelante.
        web.atras();
        lista(&web, &format!("{sitio}/uno"));
        web.adelante();
        lista(&web, &file(&a));
        // Recargar trae lo nuevo de su carpeta.
        std::fs::write(carpeta.join("dentro.js"), "window.dentro = 2").unwrap();
        web.recarga();
        espera("el archivo nuevo", || {
            js(&web, "String(window.dentro)") == "2"
        });

        // En la carpeta de la casa, solo el archivo: ni lo de al lado, ni ir a otro.
        let solo = de_archivo(&a, Some(&carpeta)).unwrap();
        assert!(matches!(solo, Destino::Suelto { .. }));
        let otra = Web::en(madre.clone(), 8, rect, mtm);
        otra.abre(&solo);
        espera("el suelto", || js(&otra, "document.title") == "a");
        gira(Duration::from_millis(300));
        // Es de esta Mac: escribir en él no lo vuelve de la persona. Pero el aviso llega: la carga que esperaba un agente ya
        // no le da el sitio al que llegue.
        otra.permiso().la_abre_un_agente("https://x.dev/");
        otra.enfoca(true);
        teclea_en(&otra, "a", 0);
        otra.enfoca(false);
        assert!(
            !otra.permiso().es_de_la_persona(),
            "escribió en un boceto suelto"
        );
        otra.permiso().llega("https://otro.dev/");
        assert!(
            otra.permiso().es_de_la_persona(),
            "no llegó el aviso de que escribió"
        );

        assert_eq!(js(&otra, "String(window.dentro)"), "undefined");
        let con_ruta = format!(
            "window.r = ''; const s = document.createElement('script'); s.src = '{}'; \
         s.onload = () => r = 'leyó'; s.onerror = () => r = 'no'; document.head.append(s); 1",
            file(&carpeta.join("dentro.js"))
        );
        js(&otra, &con_ruta);
        gira(Duration::from_millis(500));
        assert_ne!(js(&otra, "window.r"), "leyó");
        assert_eq!(js(&otra, "String(window.dentro)"), "undefined");
        js(&otra, &format!("location.href = '{}'; 1", file(&a)));
        gira(Duration::from_millis(400));
        assert_eq!(otra.estado().archivo, None);
        drop(otra);

        // Un marco sin guiones dentro de un boceto: la app no ve qué hay ahí, y escribir en él cuenta.
        std::fs::write(
            carpeta.join("caja.html"),
            "<title>caja</title><input id=a><iframe sandbox='allow-forms' srcdoc='<textarea></textarea>'></iframe>",
        )
        .unwrap();
        let caja = de_archivo(&carpeta.join("caja.html"), Some(&casa)).unwrap();
        let boceto = Web::en(madre.clone(), 9, rect, mtm);
        boceto.abre(&caja);
        lista(&boceto, &file(&carpeta.join("caja.html")));
        boceto.enfoca(true);
        js(&boceto, "document.getElementById('a').focus(); 1");
        teclea_en(&boceto, "a", 0);
        assert!(
            !boceto.permiso().es_de_la_persona(),
            "escribió en el boceto"
        );
        teclea_en(&boceto, "\t", 48);
        assert_eq!(js(&boceto, "document.activeElement.localName"), "iframe");
        teclea_en(&boceto, "a", 0);
        boceto.enfoca(false);
        assert!(
            boceto.permiso().es_de_la_persona(),
            "escribió en un marco sin guiones de un boceto"
        );
        drop(boceto);

        // Lo que no carga lo dice, con la dirección que falló y no la que abrió la app.
        let (tx, rx) = iced::futures::channel::mpsc::unbounded();
        escucha(tx);
        let rx = RefCell::new(rx);
        let sucesos = || -> Vec<Suceso> {
            let mut rx = rx.borrow_mut();
            let salen = std::iter::from_fn(|| rx.try_recv().ok());
            salen
                .map(|(serie, s)| {
                    assert_eq!(serie, 7);
                    s
                })
                .collect()
        };
        let falla = || -> Falla {
            let dio = RefCell::new(None);
            espera("una falla", || {
                for s in sucesos() {
                    if let Suceso::Fallo { falla: f, .. } = s {
                        *dio.borrow_mut() = Some(f);
                    }
                }
                dio.borrow().is_some()
            });
            dio.take().unwrap()
        };
        let cerrado = TcpListener::bind("127.0.0.1:0").unwrap().local_addr();
        let caida = format!("http://{}/x", cerrado.unwrap());
        let dos = format!("{sitio}/dos");
        web.abre(&Destino::Web(dos.clone()));
        lista(&web, &dos);
        sucesos();
        js(&web, &format!("location.href = '{caida}'; 1"));
        let f = falla();
        assert_eq!(f.motivo, Motivo::NadieEscucha);
        assert_eq!((f.url, f.archivo), (caida.clone(), None));
        // La página desde donde se salió sigue ahí, y Atrás se la saltaría.
        assert_eq!(web.estado().url, dos);
        assert_eq!(js(&web, "document.title"), "/dos");
        web.atras();
        espera("que se sepa que navega", || {
            sucesos().iter().any(|s| matches!(s, Suceso::Navega { .. }))
        });
        gira(Duration::from_millis(300));
        assert_ne!(web.estado().url, dos);

        // Un enlace de un boceto a un archivo fuera de su carpeta: WebKit no dice cuál, y no se culpa a otro.
        std::fs::write(dir.join("afuera.html"), "<title>afuera</title>").unwrap();
        web.abre(&archivo);
        lista(&web, &file(&a));
        sucesos();
        js(&web, "location.href = '../afuera.html'; 1");
        let f = falla();
        assert_eq!(f.motivo, Motivo::Fuera);
        assert_eq!((f.url.as_str(), f.archivo), ("", None));
        assert_eq!(web.estado().url, file(&a), "sigue donde estaba");

        // Una dirección que abre la app y no carga: el boceto sigue debajo, y se sabe que es él.
        web.abre(&Destino::Web(caida.clone()));
        assert_eq!(falla().url, caida);
        assert!(web.estado().es_de(&archivo), "{:?}", web.estado());
        assert_eq!(js(&web, "document.title"), "a");

        // Una carpeta con acentos: macOS los puede escribir de dos maneras, y la página tiene que reconocerse en su destino.
        for nombre in ["dise\u{f1}o \u{e9}", "disen\u{303}o e\u{301}"] {
            let acentos = dir.join(format!("{nombre} x"));
            std::fs::create_dir_all(&acentos).unwrap();
            let a = acentos.join("p\u{e1}gina.html");
            std::fs::write(&a, "<title>con acentos</title>").unwrap();
            let destino = de_archivo(&a, Some(&casa)).unwrap();
            web.abre(&destino);
            espera("la de los acentos", || {
                js(&web, "document.title") == "con acentos"
            });
            assert!(
                web.estado().es_de(&destino),
                "{:?} y {destino:?}",
                web.estado()
            );
            web.abre(&Destino::Web(dos.clone()));
            lista(&web, &dos);
            assert!(!web.estado().es_de(&destino));
        }

        // Se sabe si lo que terminó es lo que abrió la app, o una navegación de la página.
        let termina = |pedida: bool| {
            espera("que termine", || {
                sucesos()
                    .iter()
                    .any(|s| matches!(s, Suceso::Termina { pedida: p } if *p == pedida))
            });
        };
        sucesos();
        web.abre(&Destino::Web(dos.clone()));
        termina(true);
        js(&web, &format!("location.href = '{sitio}/tres'; 1"));
        termina(false);

        // Cambiar la dirección sin navegar también se sabe.
        web.abre(&Destino::Web(dos.clone()));
        lista(&web, &dos);
        gira(Duration::from_millis(300));
        sucesos();
        js(&web, "history.pushState(1, '', '/empujada'); 1");
        espera("que se sepa del pushState", || !sucesos().is_empty());
        assert_eq!(web.estado().url, format!("{sitio}/empujada"));

        ve_un_agente(&madre, rect, mtm, &dir);
        el_foco(&app, &madre, rect, mtm);

        // Sigue a la ventana sin que nadie la mueva.
        win.setContentSize(NSSize::new(1200.0, 800.0));
        let r = web.vista.frame();
        assert_eq!(
            (r.origin.x, r.size.width, r.size.height),
            (800.0, 380.0, 700.0)
        );
        win.setContentSize(NSSize::new(1000.0, 700.0));
        web.marco(rect);
        assert_eq!(unsafe { web.vista.layer() }.unwrap().zPosition(), -1.0);

        // Los clics: de la página, salvo donde algo la tapa.
        let es_suyo = |x: f64, y: f64| {
            let padre = unsafe { madre.superview() }.unwrap();
            // El padre mide desde abajo.
            let toca = unsafe { padre.hitTest(NSPoint::new(x, 700.0 - y)) };
            toca.is_some_and(|v| unsafe { v.isDescendantOf(&web.vista) })
        };
        assert!(es_suyo(700.0, 300.0) && !es_suyo(300.0, 300.0));
        tapa(Tapa {
            todo: false,
            rects: vec![Rect {
                x: 650.0,
                y: 250.0,
                w: 100.0,
                h: 100.0,
            }],
        });
        assert!(!es_suyo(700.0, 300.0) && es_suyo(900.0, 300.0));
        tapa(Tapa {
            todo: true,
            rects: vec![],
        });
        assert!(!es_suyo(900.0, 300.0));
        tapa(Tapa::default());

        // Las teclas: con la página enfocada, las de Tsuba le llegan a Tsuba y las letras no. Con la terminal enfocada, la
        // página no se queda con ninguna.
        activa(Some(&web));
        let teclea = |letra: &str, mods| {
            let letra = NSString::from_str(letra);
            let evento = unsafe {
            NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::new(0.0, 0.0), mods, 0.0, win.windowNumber(), None, &letra, &letra, false, 0,
            )
        }
        .unwrap();
            unsafe { app.sendEvent(&evento) };
            if !web.enfocada() {
                let se_la_queda: bool =
                    unsafe { msg_send![&web.vista, performKeyEquivalent: &*evento] };
                assert!(!se_la_queda, "sin el foco, ningún atajo es de la página");
            }
            TECLAS.take()
        };
        let cmd = NSEventModifierFlags::NSEventModifierFlagCommand;
        web.enfoca(true);
        assert!(web.enfocada());
        for l in ["w", "t", "k", "1", "9", "b"] {
            assert_eq!(teclea(l, cmd), l);
        }
        assert_eq!(
            teclea("h", NSEventModifierFlags::NSEventModifierFlagOption),
            "h"
        );
        for (l, mods) in [
            ("c", cmd),
            // ⌘←: en la página elige texto, no mueve la pestaña.
            ("\u{f702}", cmd),
            ("z", cmd),
            ("a", NSEventModifierFlags::empty()),
        ] {
            assert_eq!(teclea(l, mods), "", "{l}");
        }
        web.enfoca(false);
        assert!(!web.enfocada());
        teclea("k", cmd);

        // Al irse, se va de la ventana y suelta el foco.
        web.enfoca(true);
        drop(web);
        assert!(unsafe { madre.subviews() }.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    {
        prueba::todo();
        println!("la página con WebKit: bien");
    }
}
