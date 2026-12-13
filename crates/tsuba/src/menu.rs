//! El menú de la Mac, para quien no se sabe los atajos: Archivo, Edición, Ver, Ventana y Ayuda, junto al de la app que
//! pone winit, traducido. Cada renglón hace lo mismo que su atajo (`App::del_menu`).
//!
//! Los atajos se ven en el menú pero no los atiende él: AppKit se los daría antes que a la ventana, y ⌘V o ⌘A no
//! llegarían al campo que tiene el foco. El menú dice que no tiene ninguno (`menuHasKeyEquivalent:…`), y la tecla sigue
//! su camino de siempre.

use iced::Task;

use crate::app::{App, Message};
use crate::bindings::{Action, Lado};
use crate::layout::Dir;

/// Lo que hace un renglón.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DelMenu {
    Accion(Action),
    AbrirCarpeta,
    AbrirPagina,
}

/// Un renglón: la clave de su texto (`idioma.rs`) y lo que hace; `None` es una raya.
type Renglon = Option<(&'static str, DelMenu)>;

const fn hace(clave: &'static str, action: Action) -> Renglon {
    Some((clave, DelMenu::Accion(action)))
}

/// Los menús de Tsuba, con la clave de su título.
pub const MENUS: [(&str, &[Renglon]); 5] = [
    (
        "menu-archivo",
        &[
            hace("menu-pestana", Action::NewTab),
            Some(("menu-carpeta", DelMenu::AbrirCarpeta)),
            Some(("menu-pagina", DelMenu::AbrirPagina)),
            None,
            hace("dividir-a-la-derecha", Action::Split(Dir::Right)),
            hace("dividir-abajo", Action::Split(Dir::Down)),
            None,
            hace("cerrar-el-panel", Action::ClosePane),
        ],
    ),
    (
        "menu-edicion",
        &[
            hace("copiar", Action::Copy),
            hace("pegar", Action::Paste),
            hace("seleccionar-el-panel", Action::SelectAll),
            None,
            hace("buscar-cualquier-cosa", Action::Find),
            hace("limpiar-lo-que-paso", Action::ClearHistory),
        ],
    ),
    (
        "menu-ver",
        &[
            hace("menu-proyectos", Action::Cajon),
            hace("panel-del-proyecto", Action::Proyecto),
            hace("worktrees", Action::Worktrees),
            None,
            hace("panel-del-agente", Action::AgentPanel),
            hace("plan-del-agente", Action::Plan),
            hace("uso-de-los-agentes", Action::Usage),
            None,
            hace("pagina", Action::Pagina),
            None,
            hace("pr-del-proyecto", Action::GithubPrs),
            hace("issues-del-proyecto", Action::GithubIssues),
        ],
    ),
    (
        "menu-ventana",
        &[
            hace("menu-siguiente", Action::NextTab),
            hace("menu-anterior", Action::PrevTab),
            hace("menu-mover-antes", Action::MoverPestana(Lado::Antes)),
            hace("menu-mover-despues", Action::MoverPestana(Lado::Despues)),
            hace("nombrar-la-pestana", Action::RenameTab),
            None,
            hace("menu-zoom", Action::Zoom),
        ],
    ),
    ("menu-ayuda", &[hace("menu-atajos", Action::Atajos)]),
];

impl App {
    /// Un renglón del menú: lo que haría su atajo. Con un campo o una capa con las teclas, los que obran sobre el panel
    /// no corren, como en `App::key`.
    pub(crate) fn del_menu(&mut self, de: DelMenu) -> Task<Message> {
        match de {
            DelMenu::Accion(action) if action.on_pane() && self.capa_con_teclas() => Task::none(),
            DelMenu::Accion(action) => self.action(action),
            DelMenu::AbrirCarpeta => crate::cajon::elegir_carpeta(),
            DelMenu::AbrirPagina => self.pagina_vacia(),
        }
    }
}

/// La tecla de un atajo como la escribe `input::shortcut` («Cmd+Shift+K»), para AppKit: su letra, y si lleva Control,
/// Option y Shift. `None` para los de dos teclas («Alt+A Z») y los que no llevan ⌘ ni ⌥.
fn tecla(atajo: &str) -> Option<(&str, bool, bool, bool, bool)> {
    if atajo.contains(' ') {
        return None;
    }
    let (mods, letra) = atajo.rsplit_once('+')?;
    let con = |m: &str| mods.split('+').any(|x| x == m);
    let letra = match letra {
        "Enter" => "\r",
        "Tab" => "\t",
        // `NSLeftArrowFunctionKey` y `NSRightArrowFunctionKey`.
        "←" => "\u{f702}",
        "→" => "\u{f703}",
        l => l,
    };
    Some((letra, con("Cmd"), con("Ctrl"), con("Alt"), con("Shift")))
}

pub use mac::poner;

mod mac {
    use std::cell::OnceCell;
    use std::ffi::c_void;

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, sel};
    use objc2_app_kit::{
        NSApplication, NSEvent, NSEventModifierFlags, NSMenu, NSMenuDelegate, NSMenuItem,
    };
    use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol, NSString, ns_string};

    use super::{DelMenu, MENUS, tecla};
    use crate::bindings::{Action, Os};
    use crate::idioma::t;
    use crate::input::{del_menu, shortcut};

    /// Cada renglón lleva en su `tag` el lugar de su menú por cien más el suyo.
    const CIEN: usize = 100;
    /// El de «Ajustes…», que va en el menú de la app.
    const AJUSTES: usize = CIEN * CIEN;

    declare_class!(
        /// El blanco de los renglones y el delegado de los menús.
        struct Blanco;

        // SAFETY: NSObject no pide nada a sus subclases; AppKit la llama en el hilo principal, y solo ahí se crea
        // (`MainThreadOnly`); no implementa `Drop`.
        unsafe impl ClassType for Blanco {
            type Super = NSObject;
            type Mutability = objc2::mutability::MainThreadOnly;
            const NAME: &'static str = "TsubaMenu";
        }

        impl DeclaredClass for Blanco {}

        unsafe impl NSObjectProtocol for Blanco {}

        unsafe impl NSMenuDelegate for Blanco {}

        unsafe impl Blanco {
            // De `NSMenuDelegate`: los dos punteros son de salida, y con `false` no se tocan.
            #[method(menuHasKeyEquivalent:forEvent:target:action:)]
            fn atiende(
                &self,
                _menu: &NSMenu,
                _event: &NSEvent,
                _target: *mut c_void,
                _action: *mut c_void,
            ) -> bool {
                false
            }

            #[method(tsubaMenu:)]
            fn elegido(&self, item: &NSMenuItem) {
                // SAFETY: solo se lee el `tag` del renglón que AppKit acaba de elegir.
                let tag = usize::try_from(unsafe { item.tag() }).unwrap_or(usize::MAX);
                let de = if tag == AJUSTES {
                    Some(DelMenu::Accion(Action::Ajustes))
                } else {
                    let renglones = MENUS.get(tag / CIEN).map_or(&[][..], |(_, r)| r);
                    renglones.get(tag % CIEN).and_then(|r| r.map(|(_, de)| de))
                };
                if de.is_some() {
                    del_menu(de);
                }
            }
        }
    );

    impl Blanco {
        fn new(mtm: MainThreadMarker) -> Retained<Blanco> {
            let this = mtm.alloc::<Blanco>().set_ivars(());
            // SAFETY: `init` de NSObject, con los ivars (ninguno) ya puestos.
            unsafe { msg_send_id![super(this), init] }
        }
    }

    thread_local! {
        /// Los menús no retienen a su blanco ni a su delegado: vive aquí lo que la app.
        static BLANCO: OnceCell<Retained<Blanco>> = const { OnceCell::new() };
    }

    /// Agrega los menús de Tsuba a la barra y traduce el de la app. Solo corre en el hilo principal; repetirlo no hace
    /// nada, y si winit vuelve a poner su menú, se agregan otra vez.
    pub fn poner(lang: &'static str) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: se lee y se cambia el menú principal desde el hilo principal (`mtm`).
        let Some(bar) = (unsafe { NSApplication::sharedApplication(mtm).mainMenu() }) else {
            return;
        };
        poner_en(&bar, lang, mtm);
    }

    pub(super) fn poner_en(bar: &NSMenu, lang: &'static str, mtm: MainThreadMarker) {
        // SAFETY: todo en el hilo principal, sobre menús vivos; ningún índice sale de `numberOfItems`. El blanco responde
        // a `tsubaMenu:` y vive lo que el hilo principal.
        unsafe {
            if bar.numberOfItems() > 1 {
                return;
            }
            if let Some(app) = bar.itemAtIndex(0).and_then(|item| item.submenu()) {
                traducir(&app, lang);
                ajustes(&app, lang, mtm);
            }
            for (m, (titulo, renglones)) in MENUS.iter().enumerate() {
                let menu = NSMenu::initWithTitle(mtm.alloc(), &NSString::from_str(t(lang, titulo)));
                for (r, renglon) in renglones.iter().enumerate() {
                    let Some((clave, de)) = renglon else {
                        menu.addItem(&NSMenuItem::separatorItem(mtm));
                        continue;
                    };
                    let item = renglon_de(t(lang, clave), m * CIEN + r, mtm);
                    if let DelMenu::Accion(action) = de {
                        con_atajo(&item, shortcut(Os::Mac, *action));
                    }
                    menu.addItem(&item);
                }
                colgar(bar, &menu, mtm);
            }
        }
    }

    unsafe fn colgar(bar: &NSMenu, menu: &NSMenu, mtm: MainThreadMarker) {
        unsafe {
            BLANCO.with(|b| {
                let blanco = b.get_or_init(|| Blanco::new(mtm));
                menu.setDelegate(Some(ProtocolObject::from_ref(&**blanco)));
            });
            let en_la_barra = NSMenuItem::new(mtm);
            en_la_barra.setSubmenu(Some(menu));
            bar.addItem(&en_la_barra);
        }
    }

    unsafe fn renglon_de(titulo: &str, tag: usize, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &NSString::from_str(titulo),
                Some(sel!(tsubaMenu:)),
                ns_string!(""),
            );
            BLANCO.with(|b| item.setTarget(Some(b.get_or_init(|| Blanco::new(mtm)))));
            item.setTag(tag as isize);
            item
        }
    }

    /// Pone en `item` el atajo `atajo`, si AppKit lo sabe dibujar.
    unsafe fn con_atajo(item: &NSMenuItem, atajo: &str) {
        let Some((letra, cmd, ctrl, alt, shift)) = tecla(atajo) else {
            return;
        };
        let mut mods = NSEventModifierFlags::empty();
        for (va, flag) in [
            (cmd, NSEventModifierFlags::NSEventModifierFlagCommand),
            (ctrl, NSEventModifierFlags::NSEventModifierFlagControl),
            (alt, NSEventModifierFlags::NSEventModifierFlagOption),
            (shift, NSEventModifierFlags::NSEventModifierFlagShift),
        ] {
            if va {
                mods |= flag;
            }
        }
        unsafe { item.setKeyEquivalent(&NSString::from_str(&letra.to_lowercase())) };
        item.setKeyEquivalentModifierMask(mods);
    }

    /// «Ajustes…» en el menú de la app, bajo «Acerca de». Sin atajo a la vista: el delegado de ese menú no es de Tsuba, y
    /// AppKit se quedaría con ⌘,.
    unsafe fn ajustes(app: &NSMenu, lang: &'static str, mtm: MainThreadMarker) {
        unsafe {
            let item = renglon_de(t(lang, "menu-ajustes"), AJUSTES, mtm);
            app.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), 1);
            app.insertItem_atIndex(&item, 2);
        }
    }

    /// El menú que pone winit, en `lang` y con «Tsuba» en vez del nombre del proceso.
    unsafe fn traducir(app: &NSMenu, lang: &'static str) {
        unsafe {
            for i in 0..app.numberOfItems() {
                let Some(item) = app.itemAtIndex(i) else {
                    continue;
                };
                let clave = match item.action() {
                    Some(a) if a == sel!(orderFrontStandardAboutPanel:) => "menu-acerca",
                    Some(a) if a == sel!(hide:) => "menu-ocultar",
                    Some(a) if a == sel!(hideOtherApplications:) => "menu-ocultar-otros",
                    Some(a) if a == sel!(unhideAllApplications:) => "menu-mostrar-todo",
                    Some(a) if a == sel!(terminate:) || a == sel!(tsubaQuit:) => "menu-salir",
                    _ if item.hasSubmenu() => "menu-servicios",
                    _ => continue,
                };
                item.setTitle(&NSString::from_str(t(lang, clave)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::Os;
    use crate::idioma::t;
    use crate::input::shortcut;

    #[test]
    fn every_line_has_its_text_in_both_languages() {
        for (titulo, renglones) in MENUS {
            let claves = renglones.iter().flatten().map(|(clave, _)| *clave);
            for clave in std::iter::once(titulo).chain(claves) {
                assert_ne!(t("es", clave), clave, "{clave}");
                assert_ne!(t("en", clave), clave, "{clave}");
            }
        }
    }

    #[test]
    fn shortcuts_are_the_ones_of_the_app() {
        let de = |a| tecla(shortcut(Os::Mac, a));
        assert_eq!(de(Action::NewTab), Some(("T", true, false, false, false)));
        assert_eq!(de(Action::Proyecto), Some(("G", true, false, false, true)));
        assert_eq!(de(Action::Worktrees), Some(("W", true, true, false, false)));
        assert_eq!(
            de(Action::Split(Dir::Right)),
            Some(("\r", false, false, true, false))
        );
        assert_eq!(de(Action::RenameTab), None, "la de dos teclas no se dibuja");
    }

    /// Solo corre en el hilo principal, donde vive AppKit: `cargo test -p tsuba menu -- --test-threads=1`.
    #[test]
    fn the_menu_shows_the_keys_without_taking_them() {
        use objc2::rc::Retained;
        use objc2::{ClassType, msg_send_id, sel};
        use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem};
        use objc2_foundation::{MainThreadMarker, NSPoint, ns_string};

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: menús y un evento propios, en el hilo principal.
        unsafe {
            let bar = NSMenu::new(mtm);
            let (app, en_la_barra) = (NSMenu::new(mtm), NSMenuItem::new(mtm));
            let salir = NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                ns_string!("Quit tsuba"),
                Some(sel!(terminate:)),
                ns_string!(""),
            );
            app.addItem(&NSMenuItem::separatorItem(mtm));
            app.addItem(&salir);
            en_la_barra.setSubmenu(Some(&app));
            bar.addItem(&en_la_barra);
            for _ in 0..2 {
                super::mac::poner_en(&bar, "es", mtm);
                assert_eq!(bar.numberOfItems(), 6, "una sola vez");
            }
            assert_eq!(salir.title().to_string(), "Salir de Tsuba");
            let edicion = bar
                .itemAtIndex(2)
                .and_then(|i| i.submenu())
                .expect("Edición");
            let pegar = edicion.itemAtIndex(1).expect("Pegar");
            assert_eq!(edicion.title().to_string(), "Edición");
            assert_eq!(pegar.keyEquivalent().to_string(), "v");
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
            assert!(!bar.performKeyEquivalent(&cmd_v), "⌘V sigue a la ventana");
            // Sin el delegado, el menú sí se la queda: la prueba mide lo que dice.
            edicion.setDelegate(None);
            assert!(bar.performKeyEquivalent(&cmd_v));
        }
    }
}
