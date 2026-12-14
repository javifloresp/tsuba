//! Lo de AppKit de la ventana de la pila: que flote sobre cualquier app sin activar Tsuba ni recibir el teclado, en qué
//! pantalla está el puntero y traer la app al frente. Todo corre en el hilo principal.
//!
//! La receta es la que pasó la prueba corta de los avisos en la Mac (13-dic): la ventana nace invisible, porque iced la
//! abriría con `makeKeyAndOrderFront`; su clase pasa a una subclase de `NSPanel` que nunca es la ventana llave ni la
//! principal; y se muestra con `orderFrontRegardless`.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, NSObject, Sel};
use objc2::{ClassType, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSPanel, NSScreen, NSStatusWindowLevel, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_foundation::{
    MainThreadMarker, NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration,
    NSObjectNSKeyValueObservingCustomization, NSPoint, NSRect, ns_string,
};

use crate::layout::Rect;

/// El nombre de la subclase de `NSPanel`: se registra una vez por proceso.
const CLASE: &str = "TsubaAvisosPanel";

/// La `NSWindow` de una ventana de iced, por la vista que le dio winit.
pub(crate) fn de(ventana: &dyn iced::window::Window) -> Option<Retained<NSWindow>> {
    use iced::window::raw_window_handle::RawWindowHandle;

    let RawWindowHandle::AppKit(h) = ventana.window_handle().ok()?.as_raw() else {
        return None;
    };
    MainThreadMarker::new()?;
    // SAFETY: en la Mac winit da un `NSView` vivo mientras dure la ventana, y aquí se está en el hilo principal.
    let vista: &NSView = unsafe { h.ns_view.cast().as_ref() };
    vista.window()
}

extern "C" fn no(_: &AnyObject, _: Sel) -> Bool {
    Bool::NO
}

/// La subclase de `NSPanel` que nunca es la ventana llave ni la principal.
fn sin_llave() -> &'static AnyClass {
    if let Some(ya) = AnyClass::get(CLASE) {
        return ya;
    }
    let mut b =
        ClassBuilder::new(CLASE, NSPanel::class()).expect("el nombre de la clase está libre");
    // SAFETY: las dos firmas son `- (BOOL)método`, sin argumentos, como las de NSWindow.
    unsafe {
        b.add_method(sel!(canBecomeKeyWindow), no as extern "C" fn(_, _) -> _);
        b.add_method(sel!(canBecomeMainWindow), no as extern "C" fn(_, _) -> _);
    }
    b.register()
}

/// Vuelve `w` un panel flotante que no activa la app ni recibe el teclado, en todos los escritorios y sobre las apps a
/// pantalla completa, fuera de ⌘` y de Mission Control. No la muestra.
pub(crate) fn flotante(w: &NSWindow) {
    // El delegado que winit 0.30 le pone a su ventana la observa con KVO (`effectiveAppearance`, en
    // `WindowDelegate::new`), y KVO ata la observación a la clase de la ventana: si la clase cambia por debajo, quitarla
    // al soltar la ventana (el `Drop` del delegado) lanza una excepción y la app aborta. Se quita antes del cambio y se
    // vuelve a poner después, ya sobre la clase nueva. Sin observadores no hay nada que mover.
    let llave = ns_string!("effectiveAppearance");
    // SAFETY: solo leen, en el hilo principal.
    let delegado = unsafe {
        if w.observationInfo().is_null() {
            None
        } else {
            w.delegate()
        }
    };
    // SAFETY: el delegado es un NSObject vivo (la ventana lo tiene) y, con observadores, es el que winit registró con
    // esta llave.
    let delegado: Option<&NSObject> = delegado
        .as_deref()
        .map(|d| unsafe { &*std::ptr::from_ref(d).cast::<NSObject>() });
    if let Some(d) = delegado {
        // SAFETY: quita la observación que puso winit, en el hilo principal.
        unsafe { w.removeObserver_forKeyPath(d, llave) };
    }
    // SAFETY: la ventana de winit es una NSWindow sin variables propias, y NSPanel no agrega las suyas en público: el
    // objeto mide lo mismo con cualquiera de las dos clases.
    unsafe {
        objc2::ffi::object_setClass(
            std::ptr::from_ref(w).cast_mut().cast(),
            std::ptr::from_ref(sin_llave()).cast(),
        );
    }
    if let Some(d) = delegado {
        // SAFETY: la misma que puso winit (las mismas opciones y sin contexto), y el `Drop` de su delegado la quita.
        unsafe {
            w.addObserver_forKeyPath_options_context(
                d,
                llave,
                NSKeyValueObservingOptions::NSKeyValueObservingOptionNew
                    | NSKeyValueObservingOptions::NSKeyValueObservingOptionOld,
                std::ptr::null_mut(),
            );
        }
    }
    w.setStyleMask(w.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    // SAFETY: la ventana ya es un NSPanel.
    let panel: &NSPanel = unsafe { &*std::ptr::from_ref(w).cast::<NSPanel>() };
    // SAFETY: setters simples de NSPanel y NSWindow, en el hilo principal.
    unsafe {
        panel.setFloatingPanel(true);
        panel.setBecomesKeyOnlyIfNeeded(true);
        w.setHidesOnDeactivate(false);
        w.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        w.setLevel(NSStatusWindowLevel);
    }
}

/// La pone al frente sin activar la app ni darle el teclado.
pub(crate) fn mostrar(w: &NSWindow) {
    // SAFETY: en el hilo principal, sobre una ventana viva.
    unsafe { w.orderFrontRegardless() };
}

/// La pantalla donde está el puntero, con el origen arriba a la izquierda de la pantalla principal y `y` hacia abajo,
/// como las posiciones de iced (las de winit, `monitor.rs`). Con el puntero fuera de todas, la principal.
pub(crate) fn pantalla_del_puntero() -> Option<Rect> {
    let mtm = MainThreadMarker::new()?;
    let pantallas = NSScreen::screens(mtm);
    // La primera es la de la barra de menús: la del origen de las coordenadas de AppKit, con `y` hacia arriba.
    let principal = pantallas.iter().next()?.frame();
    // SAFETY: solo lee dónde está el puntero, en el hilo principal.
    let p = unsafe { NSEvent::mouseLocation() };
    let f = pantallas
        .iter()
        .map(|s| s.frame())
        .find(|f| contiene(f, p))
        .unwrap_or(principal);
    Some(Rect {
        x: f.origin.x as f32,
        y: (principal.size.height - f.origin.y - f.size.height) as f32,
        w: f.size.width as f32,
        h: f.size.height as f32,
    })
}

/// Con las orillas: arriba del todo el puntero está justo en el borde de su pantalla.
fn contiene(f: &NSRect, p: NSPoint) -> bool {
    p.x >= f.origin.x
        && p.x <= f.origin.x + f.size.width
        && p.y >= f.origin.y
        && p.y <= f.origin.y + f.size.height
}

/// Trae Tsuba al frente, aunque otra app esté activa.
pub(crate) fn traer_al_frente() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // Anticuado desde macOS 14; `activate` a secas deja que la app activa decida si cede el frente, y aquí lo pidió
    // Javier con un clic.
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}
