//! Un menú que enseña sus atajos y no se queda con ninguno.

use objc2::rc::Retained;
use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id};
use objc2_app_kit::{NSEvent, NSMenu, NSMenuItem};
use objc2_foundation::{MainThreadMarker, NSObject, NSString};

declare_class!(
    struct Callado;

    // SAFETY: NSMenu se puede heredar y solo pide el hilo principal (`MainThreadOnly`); no implementa `Drop`.
    unsafe impl ClassType for Callado {
        #[inherits(NSObject)]
        type Super = NSMenu;
        type Mutability = objc2::mutability::MainThreadOnly;
        const NAME: &'static str = "TsubaMenuCallado";
    }

    impl DeclaredClass for Callado {}

    unsafe impl Callado {
        // AppKit le pregunta a cada menú por una tecla con ⌘ antes de darla a la ventana.
        #[method(performKeyEquivalent:)]
        fn tecla(&self, _event: &NSEvent) -> bool {
            false
        }
    }
);

/// Un menú con este título, colgado de `barra`.
pub fn colgar(barra: &NSMenu, titulo: &str, mtm: MainThreadMarker) -> Retained<NSMenu> {
    let this = mtm.alloc::<Callado>().set_ivars(());
    let titulo = NSString::from_str(titulo);
    // SAFETY: `initWithTitle:` de NSMenu, con los ivars (ninguno) ya puestos; todo en el hilo principal (`mtm`).
    unsafe {
        let menu: Retained<Callado> = msg_send_id![super(this), initWithTitle: &*titulo];
        let menu = Retained::into_super(menu);
        let en_la_barra = NSMenuItem::new(mtm);
        en_la_barra.setSubmenu(Some(&menu));
        barra.addItem(&en_la_barra);
        menu
    }
}
