//! Lo que se mueve en el marco, sin dibujar nada: la pastilla de la ficha activa (`Slide`) y el ancho de la ficha
//! que nace o se va (`Grow`). Todo dura `MOVE` con `ease_out`, y todo se pregunta con un instante: la app guarda el
//! del último cuadro y pide cuadros solo mientras algo se mueve. La rejilla nunca se anima. Lo del registro del consumo
//! lleva sus propias duraciones y curvas (`Slide::en`, `paso_con`, `Tramo::con`).

use std::time::{Duration, Instant};

use iced::Animation;
use iced::animation::Easing;

use crate::look::{MOVE, ease_out};

/// La pastilla: su x y su ancho, en px lógicos de la ventana.
pub struct Slide {
    x: Animation<f32>,
    w: Animation<f32>,
}

impl Slide {
    /// Quieto en `(x, w)`.
    pub fn new(x: f32, w: f32) -> Slide {
        Slide {
            x: animation(x),
            w: animation(w),
        }
    }

    /// Quieto en `(x, w)`, y cuando se mueva, en `dura` con `curva` en vez de `MOVE` con `ease_out` (la pastilla del
    /// rango del registro).
    pub fn en(x: f32, w: f32, dura: Duration, curva: fn(f32) -> f32) -> Slide {
        Slide {
            x: animation_en(x, dura, curva),
            w: animation_en(w, dura, curva),
        }
    }

    /// Va hacia `(x, w)` desde donde esté en `now`: si ya se movía, sigue desde ahí, sin volver al inicio. Pedir el
    /// destino que ya tiene no reinicia el reloj.
    pub fn go(&mut self, x: f32, w: f32, now: Instant) {
        self.x.go_mut(x, now);
        self.w.go_mut(w, now);
    }

    pub fn at(&self, now: Instant) -> (f32, f32) {
        (value(&self.x, now), value(&self.w, now))
    }

    pub fn moving(&self, now: Instant) -> bool {
        self.x.is_animating(now) || self.w.is_animating(now)
    }
}

/// El ancho de una ficha que nace (de 0 a `w`) o se va (de `w` a 0).
pub struct Grow {
    width: f32,
    /// La parte de `width` que se ve.
    share: Animation<f32>,
}

impl Grow {
    pub fn birth(w: f32, now: Instant) -> Grow {
        Grow {
            width: w,
            share: animation(0.0).go(1.0, now),
        }
    }

    pub fn death(w: f32, now: Instant) -> Grow {
        Grow {
            width: w,
            share: animation(1.0).go(0.0, now),
        }
    }

    /// La ficha que nacía se va: se encoge desde donde iba, sin saltar a su ancho entero. `width` es su ancho entero
    /// de ahora, no el de cuando nació: si su etiqueta cambió mientras crecía, la fila ya la mostraba con ése.
    pub fn turn(self, width: f32, now: Instant) -> Grow {
        Grow {
            width,
            share: self.share.go(0.0, now),
        }
    }

    /// El ancho que se ve.
    pub fn at(&self, now: Instant) -> f32 {
        self.width * self.share(now)
    }

    /// La parte del ancho que se ve, de 0 a 1.
    pub fn share(&self, now: Instant) -> f32 {
        value(&self.share, now)
    }

    pub fn done(&self, now: Instant) -> bool {
        !self.share.is_animating(now)
    }
}

/// Lo que a una ficha le falta para llegar a su lugar, en px: se aparta de la que se arrastra, o se acomoda al soltarla.
pub struct Desvio(Animation<f32>);

impl Desvio {
    pub fn new(px: f32, now: Instant) -> Desvio {
        Desvio(animation(px).go(0.0, now))
    }

    pub fn at(&self, now: Instant) -> f32 {
        value(&self.0, now)
    }

    pub fn done(&self, now: Instant) -> bool {
        !self.0.is_animating(now)
    }
}

/// Un valor que se mueve en `MOVE` con `ease_out`.
fn animation(v: f32) -> Animation<f32> {
    animation_en(v, MOVE, ease_out)
}

/// Un valor que se mueve en `dura` con `curva`.
fn animation_en(v: f32, dura: Duration, curva: fn(f32) -> f32) -> Animation<f32> {
    Animation::new(v)
        .duration(dura)
        .easing(Easing::Custom(curva))
}

/// Lo que lleva, de 0 a 1 con `curva`, algo que empieza `retraso` después de su arranque y dura `dura`, cuando han
/// pasado `pasado` desde el arranque: lo que entra escalonado (columnas, filas, cifras), cada uno con su retraso.
pub fn paso_con(pasado: Duration, retraso: Duration, dura: Duration, curva: fn(f32) -> f32) -> f32 {
    let corre = pasado.saturating_sub(retraso);
    if corre >= dura {
        return 1.0;
    }
    curva(corre.as_secs_f32() / dura.as_secs_f32())
}

/// Un valor que va hacia su destino con su curva (`ease_out` si no se dice otra), en lo que diga cada cambio: un botón
/// tarda 120 ms en hundirse y 180 en volver. Al cambiar de destino a medio camino sigue desde donde iba.
#[derive(Clone, Copy, Debug)]
pub struct Tramo {
    de: f32,
    a: f32,
    desde: Option<Instant>,
    dura: Duration,
    curva: fn(f32) -> f32,
}

impl Tramo {
    /// Quieto en `v`.
    pub fn new(v: f32) -> Tramo {
        Tramo {
            de: v,
            a: v,
            desde: None,
            dura: Duration::ZERO,
            curva: ease_out,
        }
    }

    /// El mismo, con `curva` en vez de `ease_out`.
    pub fn con(self, curva: fn(f32) -> f32) -> Tramo {
        Tramo { curva, ..self }
    }

    /// Va hacia `a` en `dura` desde donde esté en `now`. Pedir el destino que ya tiene no reinicia el reloj.
    pub fn ir(&mut self, a: f32, dura: Duration, now: Instant) {
        if a == self.a {
            return;
        }
        *self = Tramo {
            de: self.at(now),
            a,
            desde: Some(now),
            dura,
            curva: self.curva,
        };
    }

    pub fn destino(&self) -> f32 {
        self.a
    }

    pub fn at(&self, now: Instant) -> f32 {
        match self.desde {
            Some(desde) => {
                let t = paso_con(
                    now.saturating_duration_since(desde),
                    Duration::ZERO,
                    self.dura,
                    self.curva,
                );
                self.de + (self.a - self.de) * t
            }
            None => self.a,
        }
    }

    pub fn moving(&self, now: Instant) -> bool {
        self.desde
            .is_some_and(|desde| now.saturating_duration_since(desde) < self.dura)
    }
}

/// Dónde va `a` en `now`. Al cambiar de destino a medio camino, iced (lilt 0.8.2, `Animation::transition`) toma
/// como origen el valor de ese instante y cuenta `MOVE` desde ahí: nada salta. Al terminar da el destino exacto.
fn value(a: &Animation<f32>, now: Instant) -> f32 {
    a.interpolate_with(|v| v, now)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const EPS: f32 = 1e-3;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn close(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < EPS && (a.1 - b.1).abs() < EPS
    }

    #[test]
    fn slide_reaches_target_in_move() {
        let t0 = Instant::now();
        let mut slide = Slide::new(100.0, 80.0);
        assert!(!slide.moving(t0));
        slide.go(300.0, 120.0, t0);
        assert_eq!(slide.at(t0), (100.0, 80.0));
        assert!(slide.moving(t0 + ms(169)));
        assert_eq!(slide.at(t0 + MOVE), (300.0, 120.0));
        assert!(!slide.moving(t0 + MOVE));
        // Ya quieto, se queda en el destino.
        assert_eq!(slide.at(t0 + ms(400)), (300.0, 120.0));
    }

    #[test]
    fn slide_follows_ease_out() {
        let t0 = Instant::now();
        let mut slide = Slide::new(0.0, 100.0);
        slide.go(200.0, 140.0, t0);
        let (x, w) = slide.at(t0 + MOVE / 2);
        let eased = ease_out(0.5);
        assert!((x - 200.0 * eased).abs() < 0.05, "x = {x}");
        assert!((w - (100.0 + 40.0 * eased)).abs() < 0.05, "w = {w}");
        // No es lineal: a la mitad del tiempo ya recorrió más de la mitad.
        assert!(x > 150.0, "x = {x}");
    }

    #[test]
    fn retarget_mid_flight_continues() {
        let t0 = Instant::now();
        let mut slide = Slide::new(0.0, 100.0);
        slide.go(300.0, 100.0, t0);
        let t1 = t0 + ms(80);
        let before = slide.at(t1);
        assert!(before.0 > 0.0 && before.0 < 300.0, "{before:?}");
        // Otra ficha a medio camino: sigue desde donde iba, no salta al inicio ni a la ficha vieja.
        slide.go(600.0, 160.0, t1);
        assert!(
            close(slide.at(t1), before),
            "{:?} contra {before:?}",
            slide.at(t1)
        );
        let next = slide.at(t1 + ms(10));
        assert!(next.0 > before.0 && next.0 < 600.0, "{next:?}");
        // Y el tiempo vuelve a contar desde el cambio: llega 170 ms después de él.
        assert!(slide.moving(t0 + MOVE));
        assert_eq!(slide.at(t1 + MOVE), (600.0, 160.0));
        assert!(!slide.moving(t1 + MOVE));

        // Varias veces seguidas, y de regreso a la de origen: nunca un salto.
        let mut slide = Slide::new(0.0, 100.0);
        let mut t = t0;
        let mut last = slide.at(t);
        for (i, x) in [300.0, 0.0, 450.0, 120.0].into_iter().enumerate() {
            slide.go(x, 100.0 + i as f32, t);
            assert!(
                close(slide.at(t), last),
                "{:?} contra {last:?}",
                slide.at(t)
            );
            t += ms(40);
            last = slide.at(t);
        }
        assert_eq!(slide.at(t + MOVE), (120.0, 103.0));
    }

    #[test]
    fn retarget_to_the_same_place_keeps_going() {
        let t0 = Instant::now();
        let mut slide = Slide::new(0.0, 100.0);
        slide.go(300.0, 100.0, t0);
        // Pedir el mismo destino a medio camino no reinicia el reloj.
        slide.go(300.0, 100.0, t0 + ms(80));
        assert!(!slide.moving(t0 + MOVE));
        assert_eq!(slide.at(t0 + MOVE), (300.0, 100.0));
    }

    #[test]
    fn slide_with_its_own_duration() {
        let t0 = Instant::now();
        let mut slide = Slide::en(0.0, 50.0, ms(220), crate::look::sale);
        assert!(!slide.moving(t0));
        slide.go(100.0, 80.0, t0);
        // Dura lo suyo, no `MOVE`, con su curva.
        assert!(slide.moving(t0 + MOVE));
        let (x, _) = slide.at(t0 + ms(110));
        assert!((x - 100.0 * crate::look::sale(0.5)).abs() < 0.05, "x = {x}");
        assert_eq!(slide.at(t0 + ms(220)), (100.0, 80.0));
        assert!(!slide.moving(t0 + ms(220)));
    }

    #[test]
    fn step_waits_its_delay_then_eases() {
        let paso = |pasado, retraso, dura| paso_con(pasado, retraso, dura, ease_out);
        assert_eq!(paso(ms(10), ms(20), ms(100)), 0.0);
        assert_eq!(paso(ms(20), ms(20), ms(100)), 0.0);
        assert!((paso(ms(70), ms(20), ms(100)) - ease_out(0.5)).abs() < 1e-4);
        assert_eq!(paso(ms(120), ms(20), ms(100)), 1.0);
        assert_eq!(paso(ms(500), ms(20), ms(100)), 1.0);
        // Sin duración, ya llegó.
        assert_eq!(paso(Duration::ZERO, Duration::ZERO, Duration::ZERO), 1.0);
        // Con otra curva, la suya.
        let t = paso_con(ms(70), ms(20), ms(100), crate::look::ease);
        assert!((t - crate::look::ease(0.5)).abs() < 1e-4);
    }

    #[test]
    fn a_stretch_turns_from_where_it_is() {
        let t0 = Instant::now();
        let mut t = Tramo::new(0.0);
        assert_eq!(t.at(t0), 0.0);
        assert!(!t.moving(t0));
        t.ir(1.0, ms(200), t0);
        assert_eq!(t.destino(), 1.0);
        assert!(t.moving(t0 + ms(100)));
        let medio = t.at(t0 + ms(100));
        assert!(medio > 0.5 && medio < 1.0, "{medio}");
        // De regreso a medio camino: desde donde iba, con su propia duración.
        t.ir(0.0, ms(120), t0 + ms(100));
        assert!((t.at(t0 + ms(100)) - medio).abs() < EPS);
        assert!(t.moving(t0 + ms(219)));
        assert_eq!(t.at(t0 + ms(220)), 0.0);
        assert!(!t.moving(t0 + ms(220)));
        // Pedir el destino que ya tiene no reinicia el reloj.
        t.ir(1.0, ms(200), t0 + ms(300));
        t.ir(1.0, ms(200), t0 + ms(400));
        assert_eq!(t.at(t0 + ms(500)), 1.0);
        // Sin duración llega de golpe.
        t.ir(0.0, Duration::ZERO, t0 + ms(600));
        assert_eq!(t.at(t0 + ms(600)), 0.0);
        assert!(!t.moving(t0 + ms(600)));
        // Con su curva, la suya, también tras cambiar de destino.
        let mut t = Tramo::new(0.0).con(crate::look::ease);
        t.ir(1.0, ms(200), t0);
        assert!((t.at(t0 + ms(100)) - crate::look::ease(0.5)).abs() < 1e-4);
    }

    #[test]
    fn grow_birth_and_death() {
        let t0 = Instant::now();
        let birth = Grow::birth(120.0, t0);
        assert_eq!(birth.at(t0), 0.0);
        assert!(!birth.done(t0));
        let half = birth.at(t0 + MOVE / 2);
        assert!((half - 120.0 * ease_out(0.5)).abs() < 0.05, "{half}");
        assert_eq!(birth.at(t0 + MOVE), 120.0);
        assert_eq!(birth.share(t0 + MOVE), 1.0);
        assert!(birth.done(t0 + MOVE));

        let death = Grow::death(120.0, t0);
        assert_eq!(death.at(t0), 120.0);
        assert_eq!(death.share(t0), 1.0);
        assert!(!death.done(t0));
        assert_eq!(death.at(t0 + MOVE), 0.0);
        assert_eq!(death.share(t0 + MOVE), 0.0);
        assert!(death.done(t0 + MOVE));
    }

    #[test]
    fn turn_shrinks_from_where_it_was() {
        let t0 = Instant::now();
        let birth = Grow::birth(120.0, t0);
        let t1 = t0 + ms(60);
        let was = birth.at(t1);
        let death = birth.turn(120.0, t1);
        assert!(
            (death.at(t1) - was).abs() < EPS,
            "{} contra {was}",
            death.at(t1)
        );
        assert!(death.at(t1 + ms(10)) < was);
        assert_eq!(death.at(t1 + MOVE), 0.0);
        assert!(death.done(t1 + MOVE));

        // La etiqueta cambió mientras nacía: la ficha se veía con su ancho de ahora, y se encoge desde ahí.
        let birth = Grow::birth(120.0, t0);
        let share = birth.share(t1);
        let death = birth.turn(180.0, t1);
        assert!(
            (death.at(t1) - 180.0 * share).abs() < EPS,
            "{} contra {}",
            death.at(t1),
            180.0 * share
        );
        assert_eq!(death.at(t1 + MOVE), 0.0);
    }
}
