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

#[cfg(not(target_os = "macos"))]
fn main() {}
