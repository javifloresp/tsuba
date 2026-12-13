//! La página de WebKit en la Mac: una vista hija de la de winit, debajo de lo que dibuja Iced. La app la ve por un hueco
//! de la placa (`frame::Plate::hueco`), y lo que se dibuja encima la tapa solo: wgpu pinta en una subcapa de la vista de
//! winit, en el nivel 0, y la de la página va en el -1.
//!
//! AppKit reparte los clics por el orden de las vistas y no por el de las capas, así que donde algo de Iced la tapa, la
//! página suelta el clic (`Tapa`). Sus teclas pasan por `vigila_teclas`.

use std::cell::{Cell, RefCell, RefMut};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Mutex, Once, OnceLock, PoisonError};

use block2::{Block, RcBlock};
use iced::futures::channel::mpsc::UnboundedSender;
use iced::futures::channel::oneshot;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send, msg_send_id, sel};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSBitmapImageFileType, NSBitmapImageRep, NSEvent,
    NSEventMask, NSEventModifierFlags, NSEventType, NSImage, NSResponder, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSBundle, NSData, NSDictionary, NSError, NSKeyValueObservingOptions,
    NSObject, NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSPoint, NSProcessInfo,
    NSRect, NSSize, NSString, NSURL, NSURLErrorDomain, NSURLErrorFailingURLErrorKey, NSURLRequest,
    ns_string,
};
use objc2_web_kit::{
    WKContentWorld, WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType, WKPermissionDecision,
    WKScriptMessage, WKScriptMessageHandler, WKSecurityOrigin, WKUIDelegate,
    WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};

use super::destino::{
    Destino, Edicion, Enseña, Estado, Falla, Mira, Motivo, Permiso, Suceso, Visto, es_de_aqui,
    permite, tecla_escribe,
};
use crate::layout::Rect;

/// Por dónde cuenta cada página lo que le pasa fuera del ciclo de Iced: lo pone `pagina::sucesos` al arrancar.
static SUCESOS: Mutex<Option<UnboundedSender<(u64, Suceso)>>> = Mutex::new(None);

pub fn escucha(tx: UnboundedSender<(u64, Suceso)>) {
    *SUCESOS.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
}

fn cuenta(serie: u64, suceso: Suceso) {
    if let Some(tx) = SUCESOS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
    {
        let _ = tx.unbounded_send((serie, suceso));
    }
}

/// Dónde los clics no son de la página aunque caigan en ella: en todos lados, o en estos rects de la ventana.
#[derive(Default)]
pub struct Tapa {
    pub todo: bool,
    pub rects: Vec<Rect>,
}

impl Tapa {
    fn cubre(&self, p: NSPoint) -> bool {
        let p = iced::Point::new(p.x as f32, p.y as f32);
        self.todo || self.rects.iter().any(|r| crate::frame::contains(r, p))
    }
}

thread_local! {
    static TAPA: RefCell<Tapa> = RefCell::default();
    /// Mientras la app le da el foco a una página (`Web::enfoca`).
    static LO_DA_LA_APP: Cell<bool> = const { Cell::new(false) };
    /// La página que se ve y la vista de winit: de ellas son las teclas.
    static ACTIVA: RefCell<Option<(Retained<Vista>, Retained<NSView>)>> = const { RefCell::new(None) };
}

pub fn tapa(tapa: Tapa) {
    TAPA.set(tapa);
}

pub fn activa(web: Option<&Web>) {
    ACTIVA.set(web.map(|w| (w.vista.clone(), w.madre.clone())));
}

pub struct Ivars {
    serie: u64,
    /// El de su delegado: la vista también ve lo que la persona escribe.
    permiso: Rc<RefCell<Permiso>>,
}

declare_class!(
    /// La vista de WebKit, que además avisa su foco y suelta los clics que no son suyos.
    pub struct Vista;

    // SAFETY: WKWebView se puede heredar; AppKit la llama en el hilo principal, y solo ahí se crea (`MainThreadOnly`);
    // no implementa `Drop`.
    unsafe impl ClassType for Vista {
        #[inherits(NSView, NSResponder, NSObject)]
        type Super = WKWebView;
        type Mutability = objc2::mutability::MainThreadOnly;
        const NAME: &'static str = "TsubaPagina";
    }

    impl DeclaredClass for Vista {
        type Ivars = Ivars;
    }

    unsafe impl Vista {
        // El punto viene en las coordenadas de la vista de winit, que van desde arriba (`isFlipped`), como los rects.
        #[method_id(hitTest:)]
        fn hit_test(&self, p: NSPoint) -> Option<Retained<NSView>> {
            if TAPA.with_borrow(|t| t.cubre(p)) {
                None
            } else {
                unsafe { msg_send_id![super(self), hitTest: p] }
            }
        }

        // AppKit les ofrece los atajos a todas las vistas de la ventana: sin el foco, ninguno es de la página.
        #[method(performKeyEquivalent:)]
        fn atajo(&self, event: &NSEvent) -> bool {
            enfocada(self) && unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        // Lo que la persona teclea, pega o suelta en la página lo ve aquí, en cualquier marco: también en uno sin guiones,
        // donde no corre `escribe.js`.
        #[method(keyDown:)]
        fn tecla_abajo(&self, event: &NSEvent) {
            // SAFETY: solo se leen la tecla y sus modificadores, de un evento vivo.
            let escribe = unsafe {
                let letra = event.charactersIgnoringModifiers().map(|s| s.to_string());
                let cmd = event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::NSEventModifierFlagCommand);
                tecla_escribe(&letra.unwrap_or_default(), cmd)
            };
            if escribe {
                self.escribio();
            }
            unsafe { msg_send![super(self), keyDown: event] }
        }

        #[method(paste:)]
        fn pega(&self, de: Option<&AnyObject>) {
            self.escribio();
            unsafe { msg_send![super(self), paste: de] }
        }

        #[method(cut:)]
        fn corta(&self, de: Option<&AnyObject>) {
            self.escribio();
            unsafe { msg_send![super(self), cut: de] }
        }

        #[method(performDragOperation:)]
        fn suelta(&self, que: &AnyObject) -> bool {
            self.escribio();
            unsafe { msg_send![super(self), performDragOperation: que] }
        }

        #[method(mouseDownCanMoveWindow)]
        fn mueve_la_ventana(&self) -> bool {
            false
        }

        // Solo con un clic de la persona o si la app se lo da (`Web::enfoca`): `autofocus` o `focus()` enfocan dentro de la
        // página, pero las teclas siguen donde estaban.
        #[method(becomeFirstResponder)]
        fn gana_foco(&self) -> bool {
            let deja = LO_DA_LA_APP.get() || un_clic_en(self);
            let si: bool = deja && unsafe { msg_send![super(self), becomeFirstResponder] };
            if si {
                cuenta(self.ivars().serie, Suceso::Foco(true));
            }
            si
        }

        #[method(resignFirstResponder)]
        fn pierde_foco(&self) -> bool {
            let si: bool = unsafe { msg_send![super(self), resignFirstResponder] };
            if si {
                cuenta(self.ivars().serie, Suceso::Foco(false));
            }
            si
        }
    }
);

/// Lo más que puede tener un clic para contar como el que AppKit reparte ahora: el último que salió de la cola lo sigue
/// siendo mientras la persona no suelte ni mueva el mouse.
const CLIC_RECIENTE: f64 = 1.0;

/// Si lo que AppKit está repartiendo es un clic de la persona que cae en `vista`: reciente, y donde nada de Iced la tapa
/// (`Tapa`), como dice el `hitTest` de la ventana.
fn un_clic_en(vista: &Vista) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    // SAFETY: en el hilo principal; solo se leen el evento, la hora y qué vista está en ese punto.
    unsafe {
        let Some(evento) = NSApplication::sharedApplication(mtm).currentEvent() else {
            return false;
        };
        let clic = matches!(
            evento.r#type(),
            NSEventType::LeftMouseDown | NSEventType::RightMouseDown | NSEventType::OtherMouseDown
        );
        let reciente =
            NSProcessInfo::processInfo().systemUptime() - evento.timestamp() < CLIC_RECIENTE;
        let ventana = evento
            .window(mtm)
            .filter(|v| Some(v) == vista.window().as_ref());
        // La vista de arriba de la ventana mide como ella: el punto va tal cual.
        let toca = ventana
            .and_then(|v| v.contentView())
            .and_then(|c| c.superview().or(Some(c)))
            .and_then(|raiz| raiz.hitTest(evento.locationInWindow()));
        clic && reciente && toca.is_some_and(|t| t.isDescendantOf(vista))
    }
}

/// Si el foco de una página está en un marco que la app no ve por dentro y donde no corre ningún guion: uno de otro origen
/// con `sandbox` sin `allow-scripts`. Ahí `escribe.js` no avisa.
const EN_MARCO_MUDO: &str = "(() => { let d = document; for (let i = 0; i < 32; i += 1) { const e = d.activeElement; \
    if (!e || e.localName !== 'iframe') return '0'; let dentro = null; try { dentro = e.contentDocument; } catch {} \
    if (!dentro) { const s = e.getAttribute('sandbox'); return s !== null && !/(^|\\s)allow-scripts(\\s|$)/i.test(s) ? '1' : '0'; } \
    d = dentro; } return '0'; })()";

impl Vista {
    /// La persona escribió en la página: en la que se ve, o en el marco donde tiene el foco. La dirección es la de la página
    /// entera; si es de esta Mac, se mira además si el foco está en un marco mudo (`EN_MARCO_MUDO`).
    fn escribio(&self) {
        // SAFETY: solo se lee su dirección, en el hilo principal.
        let (url, _) = unsafe { direccion(self.URL().as_deref()) };
        self.ivars().permiso.borrow_mut().escribio(&url);
        if !es_de_aqui(&url) {
            return;
        }
        let permiso = Rc::clone(&self.ivars().permiso);
        let bloque = RcBlock::new(move |valor: *mut AnyObject, _: *mut NSError| {
            // SAFETY: WebKit da un objeto vivo o nulo, y se ve que es un texto antes de tratarlo como tal.
            let mudo = unsafe {
                Retained::retain(valor)
                    .filter(|v| msg_send![&**v, isKindOfClass: NSString::class()])
                    .is_some_and(|v| Retained::cast::<NSString>(v).to_string() == "1")
            };
            if mudo {
                permiso.borrow_mut().escribio("about:marco-mudo");
            }
        });
        // SAFETY: en el hilo principal, sobre la vista viva.
        unsafe {
            self.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                &NSString::from_str(EN_MARCO_MUDO),
                None,
                &mundo(),
                Some(&bloque),
            );
        }
    }
}

/// Si el foco de la ventana es de la página o de algo suyo.
fn enfocada(vista: &Vista) -> bool {
    let Some(r) = vista.window().and_then(|w| w.firstResponder()) else {
        return false;
    };
    // SAFETY: se ve que es una vista antes de tratarla como tal, en el hilo principal.
    unsafe {
        r.isKindOfClass(NSView::class()) && {
            let r: Retained<NSView> = Retained::cast(r);
            r.isDescendantOf(vista)
        }
    }
}

pub struct Delega {
    serie: u64,
    /// El archivo que la app acaba de pedir: el único `file:` al que se puede llegar desde la web.
    pedido: RefCell<Option<String>>,
    /// Lo último que abrió la app, para saber cuándo termina eso y no otra cosa.
    pedida: RefCell<Option<Retained<WKNavigation>>>,
    /// Lo que escribió la página en su consola desde que llegó.
    consola: RefCell<Consola>,
    permiso: Rc<RefCell<Permiso>>,
}

#[derive(Default)]
struct Consola {
    /// Dónde está la página que la escribió.
    url: String,
    lineas: Vec<String>,
    cortada: bool,
}

/// El mundo de JavaScript de la app: ve la página, y ella no lo ve a él ni a lo que manda.
const MUNDO: &str = "tsuba";
/// Por dónde le hablan a la app los guiones de su mundo.
const CANAL: &str = "tsuba";
/// El guion del mundo de la app en el marco principal: la consola, los errores y lo que no cargó.
const CONSOLA: &str = include_str!("consola.js");
/// El del mundo de la página: pasa lo que escribe en su consola, y lo escribe igual.
const CONSOLA_PAGINA: &str = include_str!("consola_pagina.js");
/// El que avisa, en cualquier marco, que la persona escribió algo.
const ESCRIBE: &str = include_str!("escribe.js");
/// Lo más que se lee de una página.
const MAX_TEXTO: usize = 100_000;

/// Lo que se le pide a WebKit que avise si cambia: pasa sin navegar, y su delegado no se entera.
const CAMBIAN: [&str; 3] = ["URL", "canGoBack", "canGoForward"];

declare_class!(
    /// Decide a dónde va la página y cuenta en qué va.
    struct Delegado;

    // SAFETY: NSObject no pide nada a sus subclases; WebKit la llama en el hilo principal, y solo ahí se crea
    // (`MainThreadOnly`); no implementa `Drop`.
    unsafe impl ClassType for Delegado {
        type Super = NSObject;
        type Mutability = objc2::mutability::MainThreadOnly;
        const NAME: &'static str = "TsubaPaginaDelegado";
    }

    impl DeclaredClass for Delegado {
        type Ivars = Delega;
    }

    unsafe impl NSObjectProtocol for Delegado {}

    unsafe impl WKNavigationDelegate for Delegado {
        #[method(webView:decidePolicyForNavigationAction:decisionHandler:)]
        fn decide(
            &self,
            web: &WKWebView,
            accion: &WKNavigationAction,
            decision: &Block<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let si = unsafe { self.deja(web, accion) };
            decision.call((if si {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[method(webView:didStartProvisionalNavigation:)]
        fn empieza(&self, _web: &WKWebView, n: Option<&WKNavigation>) {
            let pedida = self.es_la_pedida(n);
            cuenta(self.ivars().serie, Suceso::Navega { pedida });
        }

        #[method(webView:didCommitNavigation:)]
        fn llega(&self, web: &WKWebView, n: Option<&WKNavigation>) {
            // SAFETY: solo se lee su dirección, que aquí es la de la página que llegó.
            let (url, _) = unsafe { direccion(web.URL().as_deref()) };
            let mut permiso = self.ivars().permiso.borrow_mut();
            // A donde lleva un enlace, o la página por su cuenta, no lo abrió el agente.
            if !self.es_la_pedida(n) {
                permiso.desarma();
            }
            permiso.llega(&url);
            drop(permiso);
            cuenta(self.ivars().serie, Suceso::Llega);
        }

        #[method(webView:didFinishNavigation:)]
        fn termina(&self, _web: &WKWebView, n: Option<&WKNavigation>) {
            let pedida = self.es_la_pedida(n);
            cuenta(self.ivars().serie, Suceso::Termina { pedida });
        }

        #[method(webView:didFailNavigation:withError:)]
        fn falla(&self, web: &WKWebView, n: Option<&WKNavigation>, e: &NSError) {
            self.fallo(web, e, self.es_la_pedida(n));
        }

        #[method(webView:didFailProvisionalNavigation:withError:)]
        fn no_llega(&self, web: &WKWebView, n: Option<&WKNavigation>, e: &NSError) {
            self.fallo(web, e, self.es_la_pedida(n));
        }

        // Lo que cargaba, fuera de quien fuera, ya no va a cargar.
        #[method(webViewWebContentProcessDidTerminate:)]
        fn muere(&self, web: &WKWebView) {
            self.no_cargo(Motivo::SeCerro, unsafe { web.URL() }, true);
        }
    }

    unsafe impl Delegado {
        // De `NSKeyValueObserving`: cambió algo de `CAMBIAN`.
        #[method(observeValueForKeyPath:ofObject:change:context:)]
        fn cambia(
            &self,
            _que: Option<&NSString>,
            _de: Option<&AnyObject>,
            _cambio: Option<&AnyObject>,
            _contexto: *mut c_void,
        ) {
            self.cambio();
        }
    }

    unsafe impl WKScriptMessageHandler for Delegado {
        #[method(userContentController:didReceiveScriptMessage:)]
        fn dice(&self, _de: &WKUserContentController, mensaje: &WKScriptMessage) {
            // SAFETY: solo se lee el mensaje, y se ve que es un texto antes de tratarlo como tal.
            let dice = unsafe {
                let cuerpo = mensaje.body();
                let es_texto: bool = msg_send![&cuerpo, isKindOfClass: NSString::class()];
                es_texto.then(|| Retained::cast::<NSString>(cuerpo).to_string())
            };
            if let Some(dice) = dice {
                // SAFETY: es el marco que mandó el mensaje, en el hilo principal.
                let marco = unsafe { mensaje.frameInfo() };
                self.del_guion(&dice, &marco);
            }
        }
    }

    unsafe impl WKUIDelegate for Delegado {
        // Un enlace que pide ventana nueva se abre en la misma página.
        #[method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:)]
        fn ventana_nueva(
            &self,
            web: &WKWebView,
            _cfg: &WKWebViewConfiguration,
            accion: &WKNavigationAction,
            _ventana: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SAFETY: en el hilo principal, sobre la página que hizo la petición.
            unsafe {
                let pide = accion.request();
                let vacia = pide
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .is_none_or(|u| u.to_string().starts_with("about:"));
                if !vacia && self.deja(web, accion) {
                    web.loadRequest(&pide);
                }
            }
            None
        }

        #[method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:)]
        fn camara(
            &self,
            _web: &WKWebView,
            _origen: &WKSecurityOrigin,
            _marco: &WKFrameInfo,
            _tipo: WKMediaCaptureType,
            decision: &Block<dyn Fn(WKPermissionDecision)>,
        ) {
            decision.call((WKPermissionDecision::Deny,));
        }
    }
);

impl Delegado {
    /// Lo que mandan los guiones de la app desde `marco`: una letra y lo demás.
    fn del_guion(&self, dice: &str, marco: &WKFrameInfo) {
        let mut consola = self.ivars().consola.borrow_mut();
        match dice.split_at_checked(1) {
            // Llegó otra página: la consola es suya desde su primera línea.
            Some(("d", url)) => {
                *consola = Consola {
                    url: url.to_owned(),
                    ..Consola::default()
                };
            }
            Some(("c", linea)) => consola.lineas.push(linea.to_owned()),
            Some(("x", _)) => consola.cortada = true,
            Some(("e", url)) => {
                // SAFETY: solo se lee de dónde es el marco.
                let donde = unsafe { donde_escribio(marco, url) };
                self.ivars().permiso.borrow_mut().escribio(&donde);
            }
            _ => {}
        }
    }

    fn cambio(&self) {
        cuenta(self.ivars().serie, Suceso::Cambio);
    }

    /// Si `n` es lo último que abrió la app (`Web::abre`).
    fn es_la_pedida(&self, n: Option<&WKNavigation>) -> bool {
        let pedida = self.ivars().pedida.borrow();
        n.zip(pedida.as_deref())
            .is_some_and(|(n, pedida)| std::ptr::eq(n, pedida))
    }

    /// Lo cancelado (otra navegación ganó, o `decide` dijo que no) no es una falla. Lo que sí, ya no lleva al agente a
    /// ningún lado.
    fn fallo(&self, web: &WKWebView, e: &NSError, pedida: bool) {
        const CANCELADA: isize = -999;
        const INTERRUMPIDA: isize = 102;
        if matches!(e.code(), CANCELADA | INTERRUMPIDA) {
            self.cambio();
            return;
        }
        let url = la_que_fallo(e);
        // SAFETY: es una constante de Foundation, y de la página solo se lee dónde está, en el hilo principal.
        let (de_red, en_archivo) = unsafe {
            (
                **e.domain() == **NSURLErrorDomain,
                web.URL().is_some_and(|u| u.isFileURL()),
            )
        };
        let motivo = if de_red {
            Motivo::de_codigo(e.code())
        } else if url.is_none() && en_archivo {
            // Un enlace a un archivo fuera de su carpeta: WebKit no pregunta (`decide`) ni dice cuál era.
            Motivo::Fuera
        } else {
            Motivo::Otro
        };
        self.no_cargo(motivo, url, pedida);
    }

    fn no_cargo(&self, motivo: Motivo, url: Option<Retained<NSURL>>, pedida: bool) {
        self.ivars().permiso.borrow_mut().desarma();
        // SAFETY: solo se leen propiedades de una dirección.
        let (url, archivo) = unsafe { direccion(url.as_deref()) };
        let falla = Falla {
            motivo,
            url,
            archivo,
        };
        cuenta(self.ivars().serie, Suceso::Fallo { falla, pedida });
    }

    /// Si la página puede ir a donde pide `accion` (`pagina::permite`).
    unsafe fn deja(&self, web: &WKWebView, accion: &WKNavigationAction) -> bool {
        let texto = |url: Option<Retained<NSURL>>| {
            url.and_then(|u| unsafe { u.absoluteString() })
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        unsafe {
            let a = texto(accion.request().URL());
            let de_la_app = self.ivars().pedido.borrow().as_deref() == Some(a.as_str());
            if de_la_app {
                self.ivars().pedido.take();
                return true;
            }
            // Atrás y adelante solo llevan a donde la persona ya estuvo.
            let historial = accion.navigationType() == WKNavigationType::BackForward;
            let en_archivo = historial || texto(web.URL()).starts_with("file:");
            let principal = accion.targetFrame().is_none_or(|m| m.isMainFrame());
            permite(&a, en_archivo, principal)
        }
    }
}

/// Dónde escribió la persona, según WebKit: el origen del marco, que uno `about:blank` hereda del sitio que lo creó (así lo
/// hacen los editores de texto). Uno opaco es de esta Mac solo en el marco principal de un boceto suelto (`url`, que es
/// `about:blank`); en cualquier otro marco, no.
unsafe fn donde_escribio(marco: &WKFrameInfo, url: &str) -> String {
    unsafe {
        let origen = marco.securityOrigin();
        let esquema = origen.protocol().to_string();
        if esquema.is_empty() {
            return if marco.isMainFrame() {
                url.to_owned()
            } else {
                "about:opaco".to_owned()
            };
        }
        let host = origen.host().to_string();
        // Una dirección IPv6 va entre corchetes, como en `destino::sitio`.
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };
        format!("{esquema}://{host}/")
    }
}

/// La dirección que falló, si el error la trae.
fn la_que_fallo(e: &NSError) -> Option<Retained<NSURL>> {
    // SAFETY: la llave es una constante de Foundation, y se ve que el valor es una dirección antes de tratarlo como tal.
    unsafe {
        let info = e.userInfo();
        let valor: Option<Retained<NSObject>> =
            msg_send_id![&info, objectForKey: NSURLErrorFailingURLErrorKey];
        valor
            .filter(|v| v.isKindOfClass(NSURL::class()))
            .map(|v| Retained::cast(v))
    }
}

unsafe fn png(imagen: &NSImage) -> Option<Vec<u8>> {
    unsafe {
        let mapa = NSBitmapImageRep::imageRepWithData(&*imagen.TIFFRepresentation()?)?;
        let png = mapa
            .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())?;
        Some(png.bytes().to_vec())
    }
}

/// `ruta` con los acentos de una sola manera, para comparar: la Mac los escribe juntos o aparte («ñ», o «n» y su tilde), y
/// WebKit devuelve los segundos aunque la carpeta tenga los primeros.
pub fn una_forma(ruta: &Path) -> PathBuf {
    let ruta = NSString::from_str(&ruta.to_string_lossy());
    // SAFETY: solo arma otro texto.
    let junta = unsafe { ruta.precomposedStringWithCanonicalMapping() };
    junta.to_string().into()
}

/// Una dirección como texto y, si es un archivo, su ruta.
unsafe fn direccion(url: Option<&NSURL>) -> (String, Option<PathBuf>) {
    let Some(url) = url else {
        return Default::default();
    };
    unsafe {
        let texto = url.absoluteString().map(|s| s.to_string());
        let ruta = url.isFileURL().then(|| url.path()).flatten();
        (
            texto.unwrap_or_default(),
            ruta.map(|r| r.to_string().into()),
        )
    }
}

pub struct Web {
    pub(crate) vista: Retained<Vista>,
    /// La vista de winit.
    madre: Retained<NSView>,
    /// WebKit no retiene a su delegado.
    delegado: Retained<Delegado>,
}

impl Web {
    /// Una página vacía en la ventana principal, en `rect`. `None` si todavía no hay ventana.
    pub fn nueva(serie: u64, rect: Rect) -> Option<Web> {
        let mtm = MainThreadMarker::new()?;
        let madre = NSApplication::sharedApplication(mtm)
            .windows()
            .iter()
            .find(|w| w.title().to_string() == crate::view::TITULO)?
            .contentView()?;
        Some(Web::en(madre, serie, rect, mtm))
    }

    pub(crate) fn en(
        madre: Retained<NSView>,
        serie: u64,
        rect: Rect,
        mtm: MainThreadMarker,
    ) -> Web {
        // SAFETY: todo en el hilo principal (`mtm`), sobre vistas vivas; `Web` retiene al delegado lo que la vista.
        unsafe {
            let permiso = Rc::<RefCell<Permiso>>::default();
            let cfg = WKWebViewConfiguration::new();
            // Cookies, sesiones y caché solo en memoria.
            cfg.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore());
            cfg.setApplicationNameForUserAgent(Some(&NSString::from_str(firma())));
            // Una ventana nueva, que se abre en la misma página, solo con un clic de la persona.
            cfg.preferences()
                .setJavaScriptCanOpenWindowsAutomatically(false);
            let this = mtm.alloc::<Delegado>().set_ivars(Delega {
                serie,
                pedido: RefCell::default(),
                pedida: RefCell::default(),
                consola: RefCell::default(),
                permiso: Rc::clone(&permiso),
            });
            let delegado: Retained<Delegado> = msg_send_id![super(this), init];
            guiones(&cfg, &delegado, mtm);
            let this = mtm.alloc::<Vista>().set_ivars(Ivars { serie, permiso });
            let vista: Retained<Vista> =
                msg_send_id![super(this), initWithFrame: ns(rect), configuration: &*cfg];
            vista.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegado)));
            vista.setUIDelegate(Some(ProtocolObject::from_ref(&*delegado)));
            // Pegada a la derecha y con el alto de la ventana: al redimensionar la mueve AppKit, sin esperar a Iced.
            vista.setAutoresizingMask(
                NSAutoresizingMaskOptions::NSViewMinXMargin
                    | NSAutoresizingMaskOptions::NSViewHeightSizable,
            );
            for que in CAMBIAN {
                vista.addObserver_forKeyPath_options_context(
                    &delegado,
                    &NSString::from_str(que),
                    NSKeyValueObservingOptions::empty(),
                    std::ptr::null_mut(),
                );
            }
            madre.addSubview(&vista);
            vigila_teclas(mtm);
            Web {
                vista,
                madre,
                delegado,
            }
        }
    }

    pub fn abre(&self, destino: &Destino) {
        // SAFETY: en el hilo principal, donde vive la vista.
        let pedida = unsafe {
            match destino {
                Destino::Web(url) => NSURL::URLWithString(&NSString::from_str(url))
                    .and_then(|url| self.vista.loadRequest(&NSURLRequest::requestWithURL(&url))),
                Destino::Archivo { archivo, carpeta } => {
                    let url = |p: &PathBuf| {
                        NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))
                    };
                    let a = url(archivo);
                    *self.delegado.ivars().pedido.borrow_mut() =
                        a.absoluteString().map(|s| s.to_string());
                    self.vista
                        .loadFileURL_allowingReadAccessToURL(&a, &url(carpeta))
                }
                Destino::Suelto { dice, .. } => NSURL::URLWithString(ns_string!("about:blank"))
                    .and_then(|nada| {
                        self.vista.loadData_MIMEType_characterEncodingName_baseURL(
                            &NSData::with_bytes(dice),
                            ns_string!("text/html"),
                            ns_string!("utf-8"),
                            &nada,
                        )
                    }),
            }
        };
        *self.delegado.ivars().pedida.borrow_mut() = pedida;
    }

    pub fn estado(&self) -> Estado {
        // SAFETY: solo se leen propiedades, en el hilo principal.
        unsafe {
            let (url, archivo) = direccion(self.vista.URL().as_deref());
            Estado {
                url,
                archivo,
                atras: self.vista.canGoBack(),
                adelante: self.vista.canGoForward(),
            }
        }
    }

    pub fn permiso(&self) -> RefMut<'_, Permiso> {
        self.delegado.ivars().permiso.borrow_mut()
    }

    /// Lo que un agente pide ver, y dónde está la página que lo enseñó: lo dice ella misma, porque `URL` ya trae a dónde va
    /// cuando todavía se ve la de antes. Una que no contesta deja esperando: el límite lo pone quien llama.
    pub fn mira(&self, que: Mira) -> Enseña {
        match que {
            Mira::Consola => {
                let consola = self.delegado.ivars().consola.borrow();
                let mut texto = consola.lineas.join("\n");
                let cabe = texto.floor_char_boundary(MAX_TEXTO);
                let cortada = consola.cortada || cabe < texto.len();
                texto.truncate(cabe);
                let visto = (consola.url.clone(), Visto::Texto(texto, cortada));
                Box::pin(std::future::ready(Some(visto)))
            }
            Mira::Texto => {
                // Uno más que el tope, para saber si había más.
                let lee = format!(
                    "JSON.stringify([location.href, (document.body?.innerText ?? '').slice(0, {})])",
                    MAX_TEXTO + 1
                );
                let leido = self.pregunta(&lee);
                Box::pin(async move {
                    let (url, mut texto): (String, String) =
                        serde_json::from_str(&leido.await?).ok()?;
                    let cabe = texto.char_indices().nth(MAX_TEXTO).map(|(i, _)| i);
                    if let Some(cabe) = cabe {
                        texto.truncate(cabe);
                    }
                    Some((url, Visto::Texto(texto, cabe.is_some())))
                })
            }
            // Las tres cosas van en orden a la misma página: si entre la primera y la última se fue a otro lado, no se sabe
            // de cuál es la imagen, y no hay captura.
            Mira::Captura => {
                let antes = self.pregunta("location.href");
                let imagen = self.imagen();
                let despues = self.pregunta("location.href");
                Box::pin(async move {
                    let (antes, imagen, despues) = (antes.await?, imagen.await?, despues.await?);
                    (antes == despues).then_some((antes, Visto::Captura(imagen.into())))
                })
            }
        }
    }

    /// Lo que da `codigo`, un texto, en el mundo de la app.
    fn pregunta(&self, codigo: &str) -> impl Future<Output = Option<String>> + Send + use<> {
        let (tx, rx) = oneshot::channel();
        let tx = Cell::new(Some(tx));
        let bloque = RcBlock::new(move |valor: *mut AnyObject, _: *mut NSError| {
            // SAFETY: WebKit da un objeto vivo o nulo, y se ve que es un texto antes de tratarlo como tal.
            let dio = unsafe {
                Retained::retain(valor)
                    .filter(|v| msg_send![&**v, isKindOfClass: NSString::class()])
            };
            if let (Some(tx), Some(dio)) = (tx.take(), dio) {
                let dio: Retained<NSString> = unsafe { Retained::cast(dio) };
                let _ = tx.send(dio.to_string());
            }
        });
        // SAFETY: en el hilo principal, donde vive la vista.
        unsafe {
            self.vista
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(codigo),
                    None,
                    &mundo(),
                    Some(&bloque),
                );
        }
        async move { rx.await.ok() }
    }

    /// Un PNG de lo que se ve de la página, también si está escondida.
    fn imagen(&self) -> impl Future<Output = Option<Vec<u8>>> + Send + use<> {
        let (tx, rx) = oneshot::channel();
        let tx = Cell::new(Some(tx));
        let bloque = RcBlock::new(move |imagen: *mut NSImage, _: *mut NSError| {
            // SAFETY: WebKit da una imagen viva o nula, en el hilo principal.
            let png = unsafe { imagen.as_ref().and_then(|i| png(i)) };
            if let (Some(tx), Some(png)) = (tx.take(), png) {
                let _ = tx.send(png);
            }
        });
        // SAFETY: en el hilo principal, donde vive la vista.
        unsafe {
            self.vista
                .takeSnapshotWithConfiguration_completionHandler(None, &bloque);
        }
        async move { rx.await.ok() }
    }

    pub fn atras(&self) {
        unsafe { self.vista.goBack() };
    }

    pub fn adelante(&self) {
        unsafe { self.vista.goForward() };
    }

    /// Desde el origen: si no, WebKit puede quedarse con el CSS y las imágenes de antes.
    pub fn recarga(&self) {
        unsafe { self.vista.reloadFromOrigin() };
    }

    pub fn marco(&self, rect: Rect) {
        let r = ns(rect);
        if self.vista.frame() != r {
            unsafe { self.vista.setFrame(r) };
        }
        // Debajo de la subcapa de Metal. Se repite porque AppKit puede volver a armar las capas.
        if let Some(capa) = unsafe { self.vista.layer() } {
            capa.setZPosition(-1.0);
        }
    }

    pub fn oculta(&self, si: bool) {
        if unsafe { self.vista.isHidden() } != si {
            self.vista.setHidden(si);
        }
    }

    pub fn enfocada(&self) -> bool {
        enfocada(&self.vista)
    }

    /// El foco de la ventana a la página o, si no, a lo de Iced.
    pub fn enfoca(&self, pagina: bool) {
        if let Some(w) = self.vista.window() {
            let r: &NSResponder = if pagina { &self.vista } else { &self.madre };
            LO_DA_LA_APP.set(pagina);
            w.makeFirstResponder(Some(r));
            LO_DA_LA_APP.set(false);
        }
    }

    /// Copiar, pegar o seleccionar, desde el menú.
    pub fn edita(&self, edicion: Edicion) {
        edita(match edicion {
            Edicion::Copiar => sel!(copy:),
            Edicion::Pegar => sel!(paste:),
            Edicion::Seleccionar => sel!(selectAll:),
        });
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        if self.enfocada() {
            self.enfoca(false);
        }
        ACTIVA.with_borrow_mut(|a| {
            if a.as_ref()
                .is_some_and(|(v, _)| std::ptr::addr_eq(&**v, &*self.vista))
            {
                *a = None;
            }
        });
        // SAFETY: en el hilo principal, donde vive la app.
        unsafe {
            for que in CAMBIAN {
                self.vista
                    .removeObserver_forKeyPath(&self.delegado, &NSString::from_str(que));
            }
            self.vista
                .configuration()
                .userContentController()
                .removeAllScriptMessageHandlers();
            self.vista.stopLoading();
            self.vista.removeFromSuperview();
        }
    }
}

/// El mundo de JavaScript de la app (`MUNDO`).
fn mundo() -> Retained<WKContentWorld> {
    // SAFETY: solo lo busca o lo crea, en el hilo principal.
    unsafe { WKContentWorld::worldWithName(&NSString::from_str(MUNDO)) }
}

/// Pone los guiones de la app, que corren antes que los de la página. Entre los dos mundos pasa un evento del documento con
/// un nombre al azar, que el de la app no deja seguir.
unsafe fn guiones(cfg: &WKWebViewConfiguration, delegado: &Delegado, mtm: MainThreadMarker) {
    use std::hash::{BuildHasher, RandomState};

    let nombre = format!("e{:016x}", RandomState::new().hash_one(std::process::id()));
    unsafe {
        let de = cfg.userContentController();
        let (app, pagina) = (mundo(), WKContentWorld::pageWorld());
        de.addScriptMessageHandler_contentWorld_name(
            ProtocolObject::from_ref(delegado),
            &app,
            &NSString::from_str(CANAL),
        );
        for (guion, donde, solo_el_principal) in [
            (ESCRIBE, &app, false),
            (CONSOLA, &app, true),
            (CONSOLA_PAGINA, &pagina, true),
        ] {
            let guion = NSString::from_str(&guion.replace("NOMBRE", &nombre));
            let guion = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                mtm.alloc(),
                &guion,
                WKUserScriptInjectionTime::AtDocumentStart,
                solo_el_principal,
                donde,
            );
            de.addUserScript(&guion);
        }
    }
}

/// Cómo se presenta la página, al final de lo que ya dice WebKit: como Safari, que es el mismo motor. Sin eso, sitios como
/// Google la toman por un navegador desconocido y le mandan su versión vieja. La versión es la de Safari en esta Mac o, si
/// no está, la de macOS, que desde la 26 es la misma.
fn firma() -> &'static str {
    static FIRMA: OnceLock<String> = OnceLock::new();
    FIRMA.get_or_init(|| {
        // SAFETY: solo se leen el `Info.plist` de Safari y la versión del sistema.
        let version = unsafe {
            NSBundle::bundleWithPath(ns_string!("/Applications/Safari.app"))
                .and_then(|safari| {
                    safari.objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))
                })
                .filter(|v| msg_send![&**v, isKindOfClass: NSString::class()])
                .map(|v| Retained::cast::<NSString>(v).to_string())
        };
        let version = version.unwrap_or_else(|| {
            let v = NSProcessInfo::processInfo().operatingSystemVersion();
            format!("{}.{}", v.majorVersion, v.minorVersion)
        });
        format!("Version/{version} Safari/605.1.15")
    })
}

fn ns(r: Rect) -> NSRect {
    NSRect::new(
        NSPoint::new(r.x.into(), r.y.into()),
        NSSize::new(r.w.into(), r.h.into()),
    )
}

/// Le manda `accion` a quien tiene el foco, como haría el menú Edición de cualquier app.
fn edita(accion: Sel) {
    if let Some(mtm) = MainThreadMarker::new() {
        // SAFETY: en el hilo principal; las acciones de edición no piden remitente.
        unsafe {
            NSApplication::sharedApplication(mtm).sendAction_to_from(accion, None, None);
        }
    }
}

/// Las teclas con la página enfocada. A Tsuba van las de ⌘, Ctrl+Tab, y ⌥ con H, J, K, L o Enter. Las demás de ⌥ no (⌥A, el
/// prefijo; ⌥T, ⌥N, ⌥P y ⌥1–9): con ⌥ se escriben letras, y en la página son suyas; las pestañas tienen también sus
/// teclas de ⌘. Las de editar van a la página, porque el menú de Tsuba no las atiende (`menu.rs`), y lo demás sigue su
/// camino. Con el foco en otro lado no toca nada. Se instala una vez.
fn vigila_teclas(mtm: MainThreadMarker) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let activa = ACTIVA.with_borrow(Clone::clone);
            // SAFETY: AppKit llama al monitor en el hilo principal con un evento vivo mientras dura la llamada.
            let llega = match activa.filter(|(vista, _)| enfocada(vista)) {
                Some((_, madre)) => unsafe { tecla(event.as_ref(), &madre) },
                None => true,
            };
            if llega {
                event.as_ptr()
            } else {
                std::ptr::null_mut()
            }
        });
        let _ = mtm;
        // SAFETY: se instala desde el hilo principal con un bloque que devuelve el evento que recibe, o ninguno para que
        // no siga (NSEvent.h).
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown | NSEventMask::FlagsChanged | NSEventMask::MouseMoved,
                &handler,
            )
        };
        // Vive lo que la app: no se quita nunca.
        std::mem::forget(monitor);
    });
}

/// Un evento con la página enfocada. Si devuelve `false`, no le llega.
unsafe fn tecla(event: &NSEvent, madre: &NSView) -> bool {
    unsafe {
        match event.r#type() {
            // Sin esto, winit creería que ⌘ sigue apretada.
            NSEventType::FlagsChanged => madre.flagsChanged(event),
            // AppKit se lo da a quien tiene el foco: sin esto, el marco no vería pasar el mouse.
            NSEventType::MouseMoved => madre.mouseMoved(event),
            NSEventType::KeyDown => {
                let mods = event.modifierFlags();
                let hay = |m| mods.contains(m);
                let cmd = hay(NSEventModifierFlags::NSEventModifierFlagCommand);
                let ctrl = hay(NSEventModifierFlags::NSEventModifierFlagControl);
                let alt = hay(NSEventModifierFlags::NSEventModifierFlagOption);
                let shift = hay(NSEventModifierFlags::NSEventModifierFlagShift);
                let letra = event
                    .charactersIgnoringModifiers()
                    .map(|s| s.to_string().to_lowercase())
                    .unwrap_or_default();
                let edicion = match (letra.as_str(), shift) {
                    _ if !cmd || ctrl || alt => None,
                    ("c", false) => Some(sel!(copy:)),
                    ("v", false) => Some(sel!(paste:)),
                    ("x", false) => Some(sel!(cut:)),
                    ("a", false) => Some(sel!(selectAll:)),
                    ("z", false) => Some(sel!(undo:)),
                    ("z", true) => Some(sel!(redo:)),
                    _ => None,
                };
                if let Some(accion) = edicion {
                    edita(accion);
                    return false;
                }
                // ⌘ con una flecha o con borrar mueve el cursor, elige texto o va al principio de la página.
                let mueve = matches!(
                    letra.as_str(),
                    "\u{f700}" | "\u{f701}" | "\u{f702}" | "\u{f703}" | "\u{7f}"
                );
                if cmd && mueve {
                    return true;
                }
                let de_tsuba = cmd
                    || (ctrl && matches!(letra.as_str(), "\t" | "\u{19}"))
                    || (alt && matches!(letra.as_str(), "h" | "j" | "k" | "l" | "\r"));
                if de_tsuba {
                    madre.keyDown(event);
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}
