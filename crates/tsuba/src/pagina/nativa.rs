//! La página de WebKit en la Mac: una vista hija de la de winit, debajo de lo que dibuja Iced. La app la ve por un hueco
//! de la placa (`frame::Plate::hueco`), y lo que se dibuja encima la tapa solo: wgpu pinta en una subcapa de la vista de
//! winit, en el nivel 0, y la de la página va en el -1.
//!
//! AppKit reparte los clics por el orden de las vistas y no por el de las capas, así que donde algo de Iced la tapa, la
//! página suelta el clic (`Tapa`). Sus teclas pasan por `vigila_teclas`.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Mutex, Once, OnceLock, PoisonError};

use block2::{Block, RcBlock};
use iced::futures::channel::mpsc::UnboundedSender;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{ClassType, DeclaredClass, declare_class, msg_send, msg_send_id, sel};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSResponder, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSBundle, NSData, NSError, NSKeyValueObservingOptions, NSObject,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect,
    NSSize, NSString, NSURL, NSURLErrorDomain, NSURLErrorFailingURLErrorKey, NSURLRequest,
    ns_string,
};
use objc2_web_kit::{
    WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationType, WKPermissionDecision, WKSecurityOrigin, WKUIDelegate,
    WKWebView, WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};

use super::destino::{Destino, Edicion, Estado, Falla, Motivo, Suceso, permite};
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

        #[method(mouseDownCanMoveWindow)]
        fn mueve_la_ventana(&self) -> bool {
            false
        }

        #[method(becomeFirstResponder)]
        fn gana_foco(&self) -> bool {
            let si: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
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
}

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
        fn empieza(&self, _web: &WKWebView, _n: Option<&WKNavigation>) {
            cuenta(self.ivars().serie, Suceso::Navega);
        }

        #[method(webView:didCommitNavigation:)]
        fn llega(&self, _web: &WKWebView, _n: Option<&WKNavigation>) {
            cuenta(self.ivars().serie, Suceso::Navega);
        }

        #[method(webView:didFinishNavigation:)]
        fn termina(&self, _web: &WKWebView, _n: Option<&WKNavigation>) {
            self.cambio();
        }

        #[method(webView:didFailNavigation:withError:)]
        fn falla(&self, web: &WKWebView, _n: Option<&WKNavigation>, e: &NSError) {
            self.fallo(web, e);
        }

        #[method(webView:didFailProvisionalNavigation:withError:)]
        fn no_llega(&self, web: &WKWebView, _n: Option<&WKNavigation>, e: &NSError) {
            self.fallo(web, e);
        }

        #[method(webViewWebContentProcessDidTerminate:)]
        fn muere(&self, web: &WKWebView) {
            self.no_cargo(Motivo::SeCerro, unsafe { web.URL() });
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
    fn cambio(&self) {
        cuenta(self.ivars().serie, Suceso::Cambio);
    }

    /// Lo cancelado (otra navegación ganó, o `decide` dijo que no) no es una falla.
    fn fallo(&self, web: &WKWebView, e: &NSError) {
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
        self.no_cargo(motivo, url);
    }

    fn no_cargo(&self, motivo: Motivo, url: Option<Retained<NSURL>>) {
        // SAFETY: solo se leen propiedades de una dirección.
        let (url, archivo) = unsafe { direccion(url.as_deref()) };
        let falla = Falla {
            motivo,
            url,
            archivo,
        };
        cuenta(self.ivars().serie, Suceso::Fallo(falla));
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
            let cfg = WKWebViewConfiguration::new();
            // Cookies, sesiones y caché solo en memoria.
            cfg.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore());
            cfg.setApplicationNameForUserAgent(Some(&NSString::from_str(firma())));
            // Una ventana nueva, que se abre en la misma página, solo con un clic de la persona.
            cfg.preferences()
                .setJavaScriptCanOpenWindowsAutomatically(false);
            let this = mtm.alloc::<Vista>().set_ivars(Ivars { serie });
            let vista: Retained<Vista> =
                msg_send_id![super(this), initWithFrame: ns(rect), configuration: &*cfg];
            let this = mtm.alloc::<Delegado>().set_ivars(Delega {
                serie,
                pedido: RefCell::default(),
            });
            let delegado: Retained<Delegado> = msg_send_id![super(this), init];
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
        unsafe {
            match destino {
                Destino::Web(url) => {
                    if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
                        self.vista.loadRequest(&NSURLRequest::requestWithURL(&url));
                    }
                }
                Destino::Archivo { archivo, carpeta } => {
                    let url = |p: &PathBuf| {
                        NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))
                    };
                    let a = url(archivo);
                    *self.delegado.ivars().pedido.borrow_mut() =
                        a.absoluteString().map(|s| s.to_string());
                    self.vista
                        .loadFileURL_allowingReadAccessToURL(&a, &url(carpeta));
                }
                Destino::Suelto { dice, .. } => {
                    if let Some(nada) = NSURL::URLWithString(ns_string!("about:blank")) {
                        self.vista.loadData_MIMEType_characterEncodingName_baseURL(
                            &NSData::with_bytes(dice),
                            ns_string!("text/html"),
                            ns_string!("utf-8"),
                            &nada,
                        );
                    }
                }
            }
        }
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
            w.makeFirstResponder(Some(r));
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
            self.vista.stopLoading();
            self.vista.removeFromSuperview();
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
