//! Lo que Tsuba le dice a Kandy, con avisos distribuidos de verdad: `src/avisos/kandy.rs` pregunta y contesta dentro de
//! este mismo proceso. Lleva su propio `main` (`harness = false`) porque los avisos llegan por el bucle del hilo
//! principal, y `cargo test` corre cada prueba en otro.
//!
//! Los nombres llevan el número del proceso: una Tsuba abierta en la misma Mac no los oye, ni esta prueba la oye a ella.

#[cfg(target_os = "macos")]
#[allow(dead_code, unused_imports)]
#[path = "../src/avisos/kandy.rs"]
mod kandy;

#[cfg(target_os = "macos")]
fn main() {
    use objc2_foundation::MainThreadMarker;

    MainThreadMarker::new().expect("el hilo principal");
    let base = format!("mx.tsuba.tsuba.prueba{}.avisos", std::process::id());
    let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
    kandy::mac::por_aqui(tx);
    kandy::mac::escuchar(&base);
    let oido = prueba::oir(&format!("{base}{}", kandy::ESTADO));

    asking_gets_an_answer(&base, &mut rx, &oido);
    asking_gets_an_answer_while_suspended(&base, &mut rx, &oido);
    go_is_heard(&base, &mut rx);
    println!("Kandy pregunta y Tsuba contesta");
}

#[cfg(target_os = "macos")]
type Pedidos = iced::futures::channel::mpsc::UnboundedReceiver<kandy::Pide>;

/// Kandy pregunta y, en menos de un segundo, oye cuántos esperan y el tono.
#[cfg(target_os = "macos")]
fn asking_gets_an_answer(base: &str, rx: &mut Pedidos, oido: &prueba::Oido) {
    oido.borrow_mut().clear();
    prueba::mandar(&format!("{base}{}", kandy::PIDE), true);
    let pidio = prueba::hasta(|| rx.try_recv().ok());
    assert_eq!(pidio, Some(kandy::Pide::Estado));
    // Lo que haría la app con ese pedido (`App::en_kandy`).
    kandy::mac::anunciar(base, (2, "permiso"));
    let oyo = prueba::hasta(|| oido.borrow().first().cloned());
    assert_eq!(oyo, Some((2, "permiso".to_owned())));
}

/// Con Tsuba atrás, AppKit suspende los avisos distribuidos: los de Kandy le llegan igual, aunque no los mande con
/// `deliverImmediately`.
#[cfg(target_os = "macos")]
fn asking_gets_an_answer_while_suspended(base: &str, rx: &mut Pedidos, oido: &prueba::Oido) {
    use objc2_foundation::NSDistributedNotificationCenter;

    // SAFETY: suspende y reanuda la entrega a este proceso, en el hilo principal.
    let centro = unsafe { NSDistributedNotificationCenter::defaultCenter() };
    unsafe { centro.setSuspended(true) };
    oido.borrow_mut().clear();
    prueba::mandar(&format!("{base}{}", kandy::PIDE), false);
    let pidio = prueba::hasta(|| rx.try_recv().ok());
    assert_eq!(pidio, Some(kandy::Pide::Estado));
    // Y la respuesta le llega a Kandy aunque él esté suspendido: va con `deliverImmediately`.
    kandy::mac::anunciar(base, (0, "nada"));
    let oyo = prueba::hasta(|| oido.borrow().first().cloned());
    unsafe { centro.setSuspended(false) };
    assert_eq!(oyo, Some((0, "nada".to_owned())));
}

/// Kandy pide ir al primero que espera.
#[cfg(target_os = "macos")]
fn go_is_heard(base: &str, rx: &mut Pedidos) {
    prueba::mandar(&format!("{base}{}", kandy::IR), true);
    let pidio = prueba::hasta(|| rx.try_recv().ok());
    assert_eq!(pidio, Some(kandy::Pide::Ir));
}

/// Lo que hace Kandy en la prueba: mandar y escuchar avisos distribuidos.
#[cfg(target_os = "macos")]
mod prueba {
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use objc2::msg_send_id;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{
        NSDate, NSDefaultRunLoopMode, NSDistributedNotificationCenter, NSNotification, NSNumber,
        NSRunLoop, NSString,
    };

    /// Los estados oídos, en orden.
    pub type Oido = Rc<RefCell<Vec<(u64, String)>>>;

    /// Lo que se espera a lo más una respuesta.
    const PLAZO: Duration = Duration::from_secs(1);

    /// Manda `nombre`, sin `userInfo`, como lo haría Kandy.
    pub fn mandar(nombre: &str, enseguida: bool) {
        // SAFETY: un aviso distribuido sin objeto ni `userInfo`, en el hilo principal.
        unsafe {
            NSDistributedNotificationCenter::defaultCenter()
                .postNotificationName_object_userInfo_deliverImmediately(
                    &NSString::from_str(nombre),
                    None,
                    None,
                    enseguida,
                );
        }
    }

    /// Escucha `nombre` y apunta su `userInfo`: `esperan` y `tono`.
    pub fn oir(nombre: &str) -> Oido {
        let oido: Oido = Rc::default();
        let apunta = Rc::clone(&oido);
        let bloque = RcBlock::new(move |n: NonNull<NSNotification>| {
            // SAFETY: el aviso vive mientras dura el bloque; `userInfo` es un diccionario de propiedades.
            let info = unsafe { n.as_ref().userInfo() }.expect("trae userInfo");
            let clave = |k: &str| -> Retained<AnyObject> {
                // SAFETY: `objectForKey:` sobre un NSDictionary, con una clave NSString.
                unsafe { msg_send_id![&info, objectForKey: &*NSString::from_str(k)] }
            };
            // SAFETY: Tsuba manda `esperan` como NSNumber y `tono` como NSString.
            let (esperan, tono) = unsafe {
                (
                    Retained::cast::<NSNumber>(clave("esperan")).as_u64(),
                    Retained::cast::<NSString>(clave("tono")).to_string(),
                )
            };
            apunta.borrow_mut().push((esperan, tono));
        });
        // SAFETY: el observador vive lo que el proceso (`forget`); la cola nula corre el bloque en el hilo principal,
        // el que lo registra.
        unsafe {
            let observador = NSDistributedNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(&NSString::from_str(nombre)),
                    None,
                    None,
                    &bloque,
                );
            std::mem::forget(observador);
        }
        oido
    }

    /// Corre el bucle del hilo principal hasta que `listo` da algo, a lo más `PLAZO`.
    pub fn hasta<T>(mut listo: impl FnMut() -> Option<T>) -> Option<T> {
        let fin = Instant::now() + PLAZO;
        while Instant::now() < fin {
            if let Some(t) = listo() {
                return Some(t);
            }
            // SAFETY: corre el bucle del hilo principal un rato, en el hilo principal.
            unsafe {
                NSRunLoop::currentRunLoop().runMode_beforeDate(
                    NSDefaultRunLoopMode,
                    &NSDate::dateWithTimeIntervalSinceNow(0.02),
                );
            }
        }
        listo()
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
