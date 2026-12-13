//! ⌘V con los menús de Tsuba puestos: llega a la ventana y no a «Pegar». Lleva su propio `main` (`harness = false`) porque
//! AppKit pide el hilo principal, y `cargo test` corre cada prueba en otro. No muestra nada.

#[cfg(target_os = "macos")]
#[path = "../src/menu/callado.rs"]
mod callado;

#[cfg(target_os = "macos")]
fn main() {
    use objc2::rc::Retained;
    use objc2::{ClassType, msg_send_id, sel};
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_app_kit::{NSApplicationActivationPolicy, NSMenu, NSMenuItem};
    use objc2_foundation::{MainThreadMarker, NSPoint, ns_string};

    let mtm = MainThreadMarker::new().expect("el hilo principal");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    // SAFETY: menús y un evento propios, en el hilo principal. `hide:` lo atiende la app, así que AppKit prende el renglón.
    unsafe {
        let v = ns_string!("v");
        let cmd_v: Retained<NSEvent> = msg_send_id![NSEvent::class(),
            keyEventWithType: NSEventType::KeyDown,
            location: NSPoint::new(0.0, 0.0),
            modifierFlags: NSEventModifierFlags::NSEventModifierFlagCommand,
            timestamp: 0.0f64,
            windowNumber: 0isize,
            context: std::ptr::null::<objc2::runtime::AnyObject>(),
            characters: v,
            charactersIgnoringModifiers: v,
            isARepeat: false,
            keyCode: 9u16
        ];
        let pegar = || {
            let hace = Some(sel!(hide:));
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(mtm.alloc(), v, hace, v);
            item.setTarget(Some(&app));
            item
        };
        // Un menú cualquiera sí se la queda: la prueba mide lo que dice.
        let barra = NSMenu::new(mtm);
        let (menu, en_la_barra) = (NSMenu::new(mtm), NSMenuItem::new(mtm));
        menu.addItem(&pegar());
        en_la_barra.setSubmenu(Some(&menu));
        barra.addItem(&en_la_barra);
        assert!(barra.performKeyEquivalent(&cmd_v));

        let barra = NSMenu::new(mtm);
        let menu = callado::colgar(&barra, "Edición", mtm);
        menu.addItem(&pegar());
        assert_eq!(menu.title().to_string(), "Edición");
        assert!(!barra.performKeyEquivalent(&cmd_v));
    }
    println!("⌘V sigue a la ventana");
}

#[cfg(not(target_os = "macos"))]
fn main() {}
