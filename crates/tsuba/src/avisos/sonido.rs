//! El sonido de cada clase de aviso, cuando sale por primera vez (`Pila::recien_vistos`): hyōshigi el permiso,
//! shakuhachi la pregunta y koto el Terminó. Suenan en la Mac con `NSSound`; en Linux, nada. De dónde sale cada uno y su
//! licencia: `assets/arte/FUENTES.md`.

use tsuba_plugin::Clase;

use super::urgencia;

/// El que suena cuando salen `nuevos` en la misma vuelta: uno solo, el más urgente.
pub fn cual(nuevos: &[Clase]) -> Option<Clase> {
    nuevos.iter().copied().min_by_key(|&c| urgencia(c))
}

/// El m4a de cada clase.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "en Linux no suena")
)]
fn datos(clase: Clase) -> &'static [u8] {
    match clase {
        Clase::Permiso => include_bytes!("../../assets/sonidos/hyoshigi.m4a"),
        Clase::Pregunta => include_bytes!("../../assets/sonidos/pregunta-shakuhachi.m4a"),
        Clase::Termino => include_bytes!("../../assets/sonidos/termino-koto.m4a"),
    }
}

/// Toca el de `clase` sin esperar a que acabe. En las pruebas solo lo apunta (`tocados`).
pub fn tocar(clase: Clase) {
    #[cfg(test)]
    TOCADOS.with_borrow_mut(|t| t.push(clase));
    #[cfg(all(target_os = "macos", not(test)))]
    mac::tocar(clase);
    #[cfg(all(not(target_os = "macos"), not(test)))]
    let _ = clase;
}

#[cfg(test)]
thread_local! {
    static TOCADOS: std::cell::RefCell<Vec<Clase>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Los que tocó este hilo.
#[cfg(all(test, target_os = "macos"))]
pub fn tocados() -> Vec<Clase> {
    TOCADOS.with_borrow(Clone::clone)
}

#[cfg(all(target_os = "macos", not(test)))]
mod mac {
    use std::cell::RefCell;

    use objc2::ClassType;
    use objc2::rc::Retained;
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSData;
    use tsuba_plugin::Clase;

    thread_local! {
        /// Uno por clase, hecho la primera vez que suena y guardado para siempre: sigue vivo hasta que acaba de sonar.
        /// Solo los usa el hilo de la interfaz.
        static SONIDOS: RefCell<[Option<Retained<NSSound>>; 3]> = const { RefCell::new([None, None, None]) };
    }

    pub(super) fn tocar(clase: Clase) {
        SONIDOS.with_borrow_mut(|sonidos| {
            let hueco = &mut sonidos[super::urgencia(clase) as usize];
            if hueco.is_none() {
                let datos = NSData::with_bytes(super::datos(clase));
                // SAFETY: `initWithData` sobre un `NSSound` recién reservado; él retiene los datos.
                *hueco = unsafe { NSSound::initWithData(NSSound::alloc(), &datos) };
            }
            if let Some(sonido) = hueco {
                // SAFETY: `play` regresa enseguida y suena aparte; `stop` vuelve al principio el que aún suena.
                unsafe {
                    sonido.stop();
                    sonido.play();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_at_once_ring_once_the_most_urgent() {
        use Clase::*;
        assert_eq!(cual(&[Termino, Termino, Pregunta]), Some(Pregunta));
        assert_eq!(cual(&[Termino, Permiso, Pregunta]), Some(Permiso));
        assert_eq!(cual(&[Termino]), Some(Termino));
        assert_eq!(cual(&[]), None);
    }

    #[test]
    fn each_class_has_its_sound() {
        for clase in [Clase::Permiso, Clase::Pregunta, Clase::Termino] {
            let datos = datos(clase);
            // Un m4a empieza con su caja `ftyp`: cuatro bytes de largo y el nombre.
            assert_eq!(datos.get(4..8), Some(&b"ftyp"[..]), "{clase:?}");
        }
        assert_ne!(datos(Clase::Permiso), datos(Clase::Pregunta));
        assert_ne!(datos(Clase::Pregunta), datos(Clase::Termino));
    }

    #[test]
    fn the_credit_is_in_the_sources() {
        let fuentes = include_str!("../../assets/arte/FUENTES.md");
        assert!(fuentes.contains("Torsodog"));
        assert!(fuentes.contains("CC BY 3.0"));
    }
}
