//! La ventana de los avisos con AppKit de verdad: `src/avisos/nativa.rs` sobre una ventana que nunca se muestra. Lleva su
//! propio `main` (`harness = false`) porque AppKit pide el hilo principal, y `cargo test` corre cada prueba en otro.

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
#[allow(dead_code)]
#[path = "../src/avisos/nativa.rs"]
mod nativa;

#[cfg(target_os = "macos")]
fn main() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    use objc2_foundation::MainThreadMarker;

    let mtm = MainThreadMarker::new().expect("el hilo principal");
    NSApplication::sharedApplication(mtm)
        .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    the_floating_window_never_becomes_key(mtm);
    println!("la ventana de los avisos nunca recibe el teclado");
    the_floating_window_closes_like_winit_without_aborting(mtm);
    println!("la ventana de los avisos se cierra como la cierra winit sin tumbar la app");
}

#[cfg(target_os = "macos")]
fn the_floating_window_never_becomes_key(mtm: objc2_foundation::MainThreadMarker) {
    use objc2::ClassType;
    use objc2::runtime::NSObjectProtocol;
    use objc2_app_kit::{
        NSBackingStoreType, NSPanel, NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior,
        NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    // Con barra de título, como las de winit: una ventana así sí puede recibir el teclado.
    // SAFETY: una ventana propia, en el hilo principal; nunca se ordena al frente, así que no se ve.
    let w = unsafe {
        let w = NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(360.0, 200.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::NSBackingStoreBuffered,
            true,
        );
        w.setReleasedWhenClosed(false);
        w
    };
    // SAFETY: solo lee, en el hilo principal.
    assert!(unsafe { w.canBecomeKeyWindow() });

    nativa::flotante(&w);

    // SAFETY: solo leen, en el hilo principal.
    unsafe {
        assert!(!w.canBecomeKeyWindow());
        assert!(!w.canBecomeMainWindow());
        assert!(w.isKindOfClass(NSPanel::class()));
        assert!(
            w.styleMask()
                .contains(NSWindowStyleMask::NonactivatingPanel)
        );
        let tiene = w.collectionBehavior();
        assert!(tiene.contains(NSWindowCollectionBehavior::CanJoinAllSpaces));
        assert!(tiene.contains(NSWindowCollectionBehavior::FullScreenAuxiliary));
        assert_eq!(w.level(), NSStatusWindowLevel);
        assert!(!w.hidesOnDeactivate());
        assert!(!w.isVisible());
    }

    // La pantalla del puntero, en las coordenadas de iced: una de verdad, con tamaño.
    let pantalla = nativa::pantalla_del_puntero().expect("hay una pantalla");
    assert!(pantalla.w > 0.0 && pantalla.h > 0.0, "{pantalla:?}");
}

/// Lo que hace winit 0.30 con cada ventana (`window_delegate.rs`): su delegado observa `effectiveAppearance` con KVO
/// desde que nace, y al soltarla la cierra (`window.rs`, `Drop`) y le quita al delegado de observador. Con la clase
/// cambiada a la mala, quitarlo lanzaba una excepción y la app abortaba (14-dic, `tsuba-2026-12-14-055023.ips`).
#[cfg(target_os = "macos")]
fn the_floating_window_closes_like_winit_without_aborting(mtm: objc2_foundation::MainThreadMarker) {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, NSObject, Sel};
    use objc2::{ClassType, msg_send, msg_send_id, sel};
    use objc2_app_kit::{NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_foundation::{
        NSKeyValueObservingOptions, NSObjectNSKeyValueObserverRegistration, NSPoint, NSRect,
        NSSize, NSString,
    };

    static AVISADO: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn observa(
        _: &AnyObject,
        _: Sel,
        _: *mut AnyObject,
        _: *mut AnyObject,
        _: *mut AnyObject,
        _: *mut c_void,
    ) {
        AVISADO.fetch_add(1, Ordering::SeqCst);
    }

    let mut b = ClassBuilder::new("PruebaDelegadoDeWinit", NSObject::class())
        .expect("el nombre de la clase está libre");
    // SAFETY: `- (void)observeValueForKeyPath:(id)ofObject:(id)change:(id)context:(void *)`.
    unsafe {
        b.add_method(
            sel!(observeValueForKeyPath:ofObject:change:context:),
            observa as extern "C" fn(_, _, _, _, _, _),
        );
    }
    let clase: &AnyClass = b.register();
    // SAFETY: `new` de una subclase de NSObject sin variables propias.
    let delegado: Retained<NSObject> = unsafe { msg_send_id![clase, new] };

    // SAFETY: una ventana propia, en el hilo principal; nunca se ordena al frente, así que no se ve.
    let w = unsafe {
        let w = NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(360.0, 200.0)),
            NSWindowStyleMask::Titled,
            NSBackingStoreType::NSBackingStoreBuffered,
            true,
        );
        w.setReleasedWhenClosed(false);
        w
    };
    let llave = NSString::from_str("effectiveAppearance");
    // SAFETY: como en `WindowDelegate::new` de winit; el delegado vive más que la ventana.
    unsafe {
        let _: () = msg_send![&w, setDelegate: &*delegado];
        w.addObserver_forKeyPath_options_context(
            &delegado,
            &llave,
            NSKeyValueObservingOptions::NSKeyValueObservingOptionNew
                | NSKeyValueObservingOptions::NSKeyValueObservingOptionOld,
            std::ptr::null_mut(),
        );
    }

    nativa::flotante(&w);

    // El delegado sigue enterándose de los cambios de tema: de claro a oscuro, sea cual sea el de la Mac.
    let apariencia = AnyClass::get("NSAppearance").expect("AppKit está cargado");
    for nombre in ["NSAppearanceNameAqua", "NSAppearanceNameDarkAqua"] {
        // SAFETY: `+appearanceNamed:` y `-setAppearance:`, en el hilo principal.
        unsafe {
            let a: *mut AnyObject =
                msg_send![apariencia, appearanceNamed: &*NSString::from_str(nombre)];
            let _: () = msg_send![&w, setAppearance: a];
        }
    }
    assert!(
        AVISADO.load(Ordering::SeqCst) > 0,
        "el delegado no se enteró del tema"
    );

    // SAFETY: como en los `Drop` de winit, en el hilo principal. Con la observación rota, `removeObserver` lanza una
    // excepción que Rust no puede atrapar y la prueba aborta.
    unsafe {
        w.close();
        w.removeObserver_forKeyPath(&delegado, &llave);
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
