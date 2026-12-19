//! El sonido de cada clase de aviso, cuando sale por primera vez (`Pila::recien_vistos`): hyōshigi el permiso,
//! shakuhachi la pregunta y koto el Terminó. Suenan en la Mac con `NSSound` (m4a) y en Linux con `pw-play` de PipeWire
//! (los mismos en Ogg Vorbis: `pw-play` no lee AAC). De dónde sale cada uno y su licencia: `assets/arte/FUENTES.md`.

use tsuba_plugin::Clase;

use super::urgencia;

/// El que suena cuando salen `nuevos` en la misma vuelta: uno solo, el más urgente.
pub fn cual(nuevos: &[Clase]) -> Option<Clase> {
    nuevos.iter().copied().min_by_key(|&c| urgencia(c))
}

/// El m4a de cada clase, el que suena en la Mac.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "en Linux suena el ogg")
)]
fn datos(clase: Clase) -> &'static [u8] {
    match clase {
        Clase::Permiso => include_bytes!("../../assets/sonidos/hyoshigi.m4a"),
        Clase::Pregunta => include_bytes!("../../assets/sonidos/pregunta-shakuhachi.m4a"),
        Clase::Termino => include_bytes!("../../assets/sonidos/termino-koto.m4a"),
    }
}

/// El mismo sonido en Ogg Vorbis, el que suena en Linux.
#[cfg_attr(
    all(target_os = "macos", not(test)),
    expect(dead_code, reason = "en la Mac suena el m4a")
)]
fn ogg(clase: Clase) -> &'static [u8] {
    match clase {
        Clase::Permiso => include_bytes!("../../assets/sonidos/hyoshigi.ogg"),
        Clase::Pregunta => include_bytes!("../../assets/sonidos/pregunta-shakuhachi.ogg"),
        Clase::Termino => include_bytes!("../../assets/sonidos/termino-koto.ogg"),
    }
}

/// Toca el de `clase` sin esperar a que acabe. En las pruebas solo lo apunta (`tocados`).
pub fn tocar(clase: Clase) {
    #[cfg(test)]
    TOCADOS.with_borrow_mut(|t| t.push(clase));
    #[cfg(all(target_os = "macos", not(test)))]
    mac::tocar(clase);
    #[cfg(all(not(target_os = "macos"), not(test)))]
    linux::tocar(clase);
}

#[cfg(test)]
thread_local! {
    static TOCADOS: std::cell::RefCell<Vec<Clase>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Los que tocó este hilo.
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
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

#[cfg(all(not(target_os = "macos"), not(test)))]
mod linux {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use tsuba_plugin::Clase;

    /// Lo toca `pw-play` leyendo el ogg de su entrada, en un hilo para no esperar a que acabe. Sin PipeWire (no está
    /// `pw-play`, o falla), no suena: el aviso sale igual.
    pub(super) fn tocar(clase: Clase) {
        let _ = std::thread::Builder::new()
            .name("tsuba-sonido".into())
            .spawn(move || {
                let Ok(mut hijo) = Command::new("pw-play")
                    .arg("-")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                else {
                    return;
                };
                if let Some(mut entrada) = hijo.stdin.take() {
                    let _ = entrada.write_all(super::ogg(clase));
                }
                // Cerrada su entrada, termina al acabar de sonar: se espera para no dejar un proceso zombi.
                let _ = hijo.wait();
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
    fn each_class_has_its_ogg_for_linux() {
        for clase in [Clase::Permiso, Clase::Pregunta, Clase::Termino] {
            // Un Ogg empieza con «OggS», y el primer paquete de Vorbis dice «vorbis».
            let datos = ogg(clase);
            assert_eq!(datos.get(0..4), Some(&b"OggS"[..]), "{clase:?}");
            assert!(
                datos.windows(6).take(64).any(|w| w == b"vorbis"),
                "{clase:?}"
            );
        }
        assert_ne!(ogg(Clase::Permiso), ogg(Clase::Pregunta));
        assert_ne!(ogg(Clase::Pregunta), ogg(Clase::Termino));
    }

    #[test]
    fn the_credit_is_in_the_sources() {
        let fuentes = include_str!("../../assets/arte/FUENTES.md");
        assert!(fuentes.contains("Torsodog"));
        assert!(fuentes.contains("CC BY 3.0"));
    }
}
