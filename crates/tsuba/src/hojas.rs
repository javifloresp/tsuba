//! Las hojas del spec principal 6.1 («Hojas», boceto `github-v2.html`): cuando una capa o una ventana cambia de
//! sección, lo que no es de la sección (la placa, el grabado, la barra) se queda quieto, y la sección es una hoja que
//! se desliza 40 px en `MEDIO` con `sale` y se funde en `LENTO` con `ease`. La tipografía grande y las líneas de la hoja que
//! sale se apagan en `RAPIDO`; las líneas de la que entra llegan `LINEAS_ESPERAN` después. Con «reducir movimiento» solo
//! se funde. Aquí solo el cálculo, sin dibujar: lo dibuja cada vista con su reloj (`App::now`).

use std::time::{Duration, Instant};

use crate::look::{LENTO, MEDIO, RAPIDO, ease, sale};

/// Lo que se desliza una hoja, en px (`translateX(40px)` del boceto).
const PASO: f32 = 40.0;
/// Las líneas de la hoja que entra esperan a que se asiente y luego se encienden (`.hoja .lineas { transition: opacity
/// 120ms 150ms }`).
const LINEAS_ESPERAN: Duration = Duration::from_millis(150);
const LINEAS: Duration = Duration::from_millis(120);

/// Un cambio de hoja: de dónde entra la nueva (`desde`, en px) y adónde sale la vieja (`hacia`), y cuándo empezó.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cambio {
    pub desde: f32,
    pub hacia: f32,
    pub empezo: Instant,
}

/// Cómo se ve una hoja en un instante: corrida `x` px, al `alpha` de su fundido, y el alfa de su tipografía grande y
/// el de sus líneas, ya con el de la hoja.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub alpha: f32,
    pub grande: f32,
    /// Las líneas que unen los datos al grabado, en la ventana de ajustes; la capa partida no tiene.
    pub lineas: f32,
}

/// `desde` y `hacia` de un cambio de la sección `antes` a la `despues`. En pestañas lado a lado (PR · Issues) lo que
/// está a la derecha entra por la derecha; en Ajustes la nueva siempre entra por la izquierda y la vieja sale a la
/// derecha.
pub fn direccion(antes: usize, despues: usize, lado_a_lado: bool) -> (f32, f32) {
    if lado_a_lado && despues > antes {
        (PASO, -PASO)
    } else {
        (-PASO, PASO)
    }
}

/// La hoja vieja y la nueva de `c` en `ahora`. Con `reducir` no se mueven: solo se funden.
pub fn en(c: &Cambio, ahora: Instant, reducir: bool) -> (Pose, Pose) {
    let t = ahora.saturating_duration_since(c.empezo);
    let parte = |d: Duration, curva: fn(f32) -> f32| curva(t.as_secs_f32() / d.as_secs_f32());
    let (mueve, funde, apaga) = (parte(MEDIO, sale), parte(LENTO, ease), parte(RAPIDO, ease));
    let lineas = ease(t.saturating_sub(LINEAS_ESPERAN).as_secs_f32() / LINEAS.as_secs_f32());
    let corre = |x: f32| if reducir { 0.0 } else { x };
    let sale = 1.0 - funde;
    let vieja = Pose {
        x: corre(c.hacia * mueve),
        alpha: sale,
        grande: sale * (1.0 - apaga),
        lineas: sale * (1.0 - apaga),
    };
    let nueva = Pose {
        x: corre(c.desde * (1.0 - mueve)),
        alpha: funde,
        grande: funde,
        lineas: funde * lineas,
    };
    (vieja, nueva)
}

/// Si el cambio todavía se mueve en `ahora`: mientras tanto se piden cuadros.
pub fn moviendo(c: &Cambio, ahora: Instant) -> bool {
    ahora < c.empezo + LENTO.max(LINEAS_ESPERAN + LINEAS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn cambio(desde: f32, hacia: f32) -> Cambio {
        Cambio {
            desde,
            hacia,
            empezo: Instant::now(),
        }
    }

    #[test]
    fn issues_enter_from_the_right() {
        // PR es la primera pestaña e Issues la segunda: Issues entra por la derecha y PR sale por la izquierda.
        assert_eq!(direccion(0, 1, true), (40.0, -40.0));
    }

    #[test]
    fn pr_enters_from_the_left() {
        assert_eq!(direccion(1, 0, true), (-40.0, 40.0));
    }

    #[test]
    fn settings_always_enter_from_the_left() {
        for (antes, despues) in [(0, 1), (1, 0), (2, 5), (5, 2)] {
            assert_eq!(direccion(antes, despues, false), (-40.0, 40.0));
        }
    }

    #[test]
    fn the_sheets_slide_and_fade_with_the_spec_times() {
        let c = cambio(40.0, -40.0);
        let (vieja, nueva) = en(&c, c.empezo, false);
        assert_eq!((vieja.x, vieja.alpha), (0.0, 1.0));
        assert_eq!((nueva.x, nueva.alpha), (40.0, 0.0));
        // Al terminar el deslizamiento, cada una en su lugar; el fundido todavía va.
        let (vieja, nueva) = en(&c, c.empezo + MEDIO, false);
        assert_eq!((vieja.x, nueva.x), (-40.0, 0.0));
        assert!(nueva.alpha > 0.9 && nueva.alpha < 1.0, "{}", nueva.alpha);
        let (vieja, nueva) = en(&c, c.empezo + LENTO, false);
        assert_eq!((vieja.alpha, nueva.alpha), (0.0, 1.0));
        // A la mitad, lo que diga la curva.
        let (_, nueva) = en(&c, c.empezo + LENTO / 2, false);
        assert!((nueva.alpha - ease(0.5)).abs() < 1e-3);
        assert!(moviendo(&c, c.empezo + LENTO));
        assert!(!moviendo(&c, c.empezo + ms(270)));
    }

    #[test]
    fn big_type_of_the_old_sheet_is_gone_by_120_ms() {
        let c = cambio(40.0, -40.0);
        let (vieja, _) = en(&c, c.empezo + ms(60), false);
        assert!(
            vieja.grande > 0.0 && vieja.grande < vieja.alpha,
            "{vieja:?}"
        );
        let (vieja, _) = en(&c, c.empezo + RAPIDO, false);
        assert_eq!((vieja.grande, vieja.lineas), (0.0, 0.0));
        // La hoja misma todavía se ve.
        assert!(vieja.alpha > 0.0, "{vieja:?}");
    }

    #[test]
    fn new_lines_wait_150_ms() {
        let c = cambio(-40.0, 40.0);
        let (_, nueva) = en(&c, c.empezo + ms(150), false);
        assert_eq!(nueva.lineas, 0.0);
        assert!(nueva.alpha > 0.9, "{nueva:?}");
        let (_, nueva) = en(&c, c.empezo + ms(200), false);
        assert!(nueva.lineas > 0.0 && nueva.lineas < 1.0, "{nueva:?}");
        let (_, nueva) = en(&c, c.empezo + ms(270), false);
        assert_eq!(nueva.lineas, 1.0);
        // La tipografía grande de la nueva entra con la hoja.
        let (_, nueva) = en(&c, c.empezo + ms(100), false);
        assert_eq!(nueva.grande, nueva.alpha);
    }

    #[test]
    fn reduced_motion_only_fades() {
        let c = cambio(40.0, -40.0);
        for t in [0, 30, 85, 170, 210, 400] {
            let (vieja, nueva) = en(&c, c.empezo + ms(t), true);
            assert_eq!((vieja.x, nueva.x), (0.0, 0.0), "{t} ms");
            let (vieja_mueve, nueva_mueve) = en(&c, c.empezo + ms(t), false);
            assert_eq!(
                (vieja.alpha, nueva.alpha),
                (vieja_mueve.alpha, nueva_mueve.alpha)
            );
        }
    }
}
