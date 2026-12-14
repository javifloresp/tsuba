//! Lo que Tsuba le dice a Kandy, la app de la barra de menús: cuántos agentes esperan y el tono del más urgente. Va
//! con avisos distribuidos de macOS (`NSDistributedNotificationCenter`), con los nombres de Tsuba. Lo de AppKit corre en
//! el hilo principal y solo en la Mac; en Linux no se dice nada.

use tsuba_plugin::Clase;

/// Lo que va antes de cada nombre: el bundle id de Tsuba (`scripts/mac/empaquetar.sh`).
#[cfg(any(target_os = "macos", test))]
pub const BASE: &str = "mx.tsuba.tsuba.avisos";
/// Tsuba dice el estado: `userInfo = {"esperan": n, "tono": "permiso" | "pregunta" | "nada"}`.
#[cfg(any(target_os = "macos", test))]
pub const ESTADO: &str = ".estado";
/// Kandy pregunta el estado.
#[cfg(any(target_os = "macos", test))]
pub const PIDE: &str = ".estado.pide";
/// Kandy pide ir al primero que espera.
#[cfg(any(target_os = "macos", test))]
pub const IR: &str = ".ir";

/// Lo que pide Kandy.
#[cfg_attr(
    not(target_os = "macos"),
    expect(dead_code, reason = "en Linux no hay Kandy")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pide {
    /// Que se le diga el estado.
    Estado,
    /// Ir al primero que espera.
    Ir,
}

/// Lo que se le dice a Kandy de `Pila::esperan`: cuántos esperan y el tono del más urgente.
pub fn estado((esperan, clase): (usize, Option<Clase>)) -> (u64, &'static str) {
    let tono = match clase {
        Some(Clase::Permiso) => "permiso",
        Some(Clase::Pregunta) => "pregunta",
        Some(Clase::Termino) | None => "nada",
    };
    (esperan as u64, tono)
}

/// Le dice a Kandy el estado. En las pruebas solo lo apunta (`anunciados`).
pub fn anunciar(estado: (u64, &'static str)) {
    #[cfg(test)]
    ANUNCIADOS.with_borrow_mut(|a| a.push(estado));
    #[cfg(all(target_os = "macos", not(test)))]
    mac::anunciar(BASE, estado);
    #[cfg(all(not(target_os = "macos"), not(test)))]
    let _ = estado;
}

#[cfg(test)]
thread_local! {
    static ANUNCIADOS: std::cell::RefCell<Vec<(u64, &'static str)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Lo que se le dijo a Kandy en este hilo.
#[cfg(all(test, target_os = "macos"))]
pub fn anunciados() -> Vec<(u64, &'static str)> {
    ANUNCIADOS.with_borrow(Clone::clone)
}

/// Lo que pide Kandy, como lo oye `mac::escuchar`.
#[cfg(target_os = "macos")]
pub fn pedidos() -> impl iced::futures::Stream<Item = Pide> {
    use iced::futures::{SinkExt, StreamExt};

    iced::stream::channel(1, async |mut out| {
        let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
        mac::por_aqui(tx);
        while let Some(pide) = rx.next().await {
            if out.send(pide).await.is_err() {
                return;
            }
        }
    })
}

/// Lo de AppKit: escuchar lo que pide Kandy y decirle el estado, con los nombres sobre `base` (`BASE` en la app).
#[cfg(target_os = "macos")]
#[cfg_attr(
    test,
    allow(
        dead_code,
        reason = "las pruebas de la app no hablan con AppKit: eso lo prueba tests/avisos_kandy.rs"
    )
)]
pub mod mac {
    use std::cell::OnceCell;
    use std::sync::{Mutex, PoisonError};

    use iced::futures::channel::mpsc::UnboundedSender;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{ClassType, DeclaredClass, declare_class, msg_send_id, sel};
    use objc2_foundation::{
        MainThreadMarker, NSDictionary, NSDistributedNotificationCenter,
        NSNotificationSuspensionBehavior, NSNumber, NSString,
    };

    use super::{ESTADO, IR, PIDE, Pide};

    /// Por dónde llega a la app lo que pide Kandy: lo pone `pedidos` al arrancar.
    static PEDIDOS: Mutex<Option<UnboundedSender<Pide>>> = Mutex::new(None);

    /// Por dónde llega lo que pide Kandy.
    pub fn por_aqui(tx: UnboundedSender<Pide>) {
        *PEDIDOS.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx);
    }

    /// Lo pasa a la app. Si todavía no escucha, se pierde, como lo que llega antes de `escuchar`: un `.estado.pide` no
    /// hace falta, porque Tsuba dice su estado en su primera vuelta y un Kandy que escucha lo oye; un `.ir` tan temprano
    /// no se cumple.
    fn pedir(pide: Pide) {
        if let Some(tx) = PEDIDOS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            let _ = tx.unbounded_send(pide);
        }
    }

    declare_class!(
        /// El que oye los avisos de Kandy.
        struct Oyente;

        // SAFETY: NSObject no pide nada a sus subclases; se crea y se registra en el hilo principal, y los avisos
        // distribuidos llegan por el bucle del hilo que lo registró (`MainThreadOnly`); no implementa `Drop`.
        unsafe impl ClassType for Oyente {
            type Super = NSObject;
            type Mutability = objc2::mutability::MainThreadOnly;
            const NAME: &'static str = "TsubaKandyOyente";
        }

        impl DeclaredClass for Oyente {}

        unsafe impl Oyente {
            #[method(pide:)]
            fn pide(&self, _aviso: Option<&AnyObject>) {
                pedir(Pide::Estado);
            }

            #[method(ir:)]
            fn ir(&self, _aviso: Option<&AnyObject>) {
                pedir(Pide::Ir);
            }
        }
    );

    impl Oyente {
        fn new(mtm: MainThreadMarker) -> Retained<Oyente> {
            let this = mtm.alloc::<Oyente>().set_ivars(());
            // SAFETY: `init` de NSObject, con los ivars (ninguno) ya puestos.
            unsafe { msg_send_id![super(this), init] }
        }
    }

    thread_local! {
        /// El centro no retiene a sus observadores: vive aquí lo que la app.
        static OYENTE: OnceCell<Retained<Oyente>> = const { OnceCell::new() };
    }

    /// Escucha lo que pide Kandy. Solo en el hilo principal, cuyo bucle entrega los avisos; la segunda vez no hace nada.
    ///
    /// Con la app atrás AppKit suspende los avisos distribuidos, y Kandy pregunta justo entonces: se oyen con
    /// `DeliverImmediately`, aunque Kandy no lo pida al mandarlos.
    pub fn escuchar(base: &str) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        OYENTE.with(|oyente| {
            if oyente.get().is_some() {
                return;
            }
            let oyente = oyente.get_or_init(|| Oyente::new(mtm));
            // SAFETY: el observador vive lo que el hilo principal (`OYENTE`) y responde a los dos selectores, que reciben
            // el aviso; en el hilo principal.
            unsafe {
                let centro = NSDistributedNotificationCenter::defaultCenter();
                for (sufijo, accion) in [(PIDE, sel!(pide:)), (IR, sel!(ir:))] {
                    centro.addObserver_selector_name_object_suspensionBehavior(
                        oyente,
                        accion,
                        Some(&NSString::from_str(&format!("{base}{sufijo}"))),
                        None,
                        NSNotificationSuspensionBehavior::DeliverImmediately,
                    );
                }
            }
        });
    }

    /// Le dice a Kandy el estado, aunque él esté suspendido.
    pub fn anunciar(base: &str, (esperan, tono): (u64, &'static str)) {
        let claves = [
            &*NSString::from_str("esperan"),
            &*NSString::from_str("tono"),
        ];
        let valores: Vec<Retained<NSObject>> = vec![
            Retained::into_super(Retained::into_super(NSNumber::new_u64(esperan))),
            Retained::into_super(NSString::from_str(tono)),
        ];
        let info = NSDictionary::<NSString, NSObject>::from_vec(&claves, valores);
        // SAFETY: el mismo diccionario, con claves y valores vistos como objetos cualquiera; un aviso distribuido
        // con solo números y textos en su `userInfo`.
        unsafe {
            let info: Retained<NSDictionary> = Retained::cast(info);
            NSDistributedNotificationCenter::defaultCenter()
                .postNotificationName_object_userInfo_deliverImmediately(
                    &NSString::from_str(&format!("{base}{ESTADO}")),
                    None,
                    Some(&info),
                    true,
                );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_for_kandy() {
        assert_eq!(estado((0, None)), (0, "nada"));
        assert_eq!(estado((2, Some(Clase::Permiso))), (2, "permiso"));
        assert_eq!(estado((1, Some(Clase::Pregunta))), (1, "pregunta"));
    }

    #[test]
    fn the_names_are_tsubas() {
        assert_eq!(format!("{BASE}{ESTADO}"), "mx.tsuba.tsuba.avisos.estado");
        assert_eq!(format!("{BASE}{PIDE}"), "mx.tsuba.tsuba.avisos.estado.pide");
        assert_eq!(format!("{BASE}{IR}"), "mx.tsuba.tsuba.avisos.ir");
    }
}
