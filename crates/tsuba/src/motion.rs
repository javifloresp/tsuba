//! Lo que se mueve en el marco, sin dibujar nada: la pastilla de la ficha activa (`Slide`) y el ancho de la ficha
//! que nace o se va (`Grow`). Todo dura `MEDIO` con `sale`, y todo se pregunta con un instante: la app guarda el
//! del último cuadro y pide cuadros solo mientras algo se mueve. La rejilla nunca se anima. Lo del registro del consumo
//! lleva sus propias duraciones y curvas (`Slide::en`, `paso_con`, `Tramo::con`), y también el marco de la ficha que
//! apuntas (`Marco`).

use std::time::{Duration, Instant};

use iced::Animation;
use iced::animation::Easing;

use crate::look::{LENTO, MEDIO, ease, sale};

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

    /// Quieto en `(x, w)`, y cuando se mueva, en `dura` con `curva` en vez de `MEDIO` con `sale` (la pastilla del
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

/// Cómo va el marco a la ficha que apunta (`Marco::apunta`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hacia {
    /// Se ve en ella. Si es la misma y la fila se movió, la sigue al instante, como la pastilla.
    Ella,
    /// Se ve en ella y la fila se acomoda (una ficha nace, se va o cambia de lugar): la sigue deslizándose, como la
    /// pastilla.
    ConLaFila,
    /// Es la activa: va hacia ella mientras se funde, como en el boceto; así, al seguir a una vecina, sale de la activa
    /// y no la cruza entera.
    LaActiva,
}

/// El marco de la ficha que apuntas: uno solo, que se desliza de una ficha a otra en `LENTO` con `sale`, aparece donde
/// llegas y se funde en `MEDIO`.
pub struct Marco {
    slide: Slide,
    alfa: Tramo,
    /// La ficha de la fila a la que va.
    en: Option<usize>,
}

impl Marco {
    /// Apagado.
    pub fn new() -> Marco {
        Marco {
            slide: Slide::en(0.0, 0.0, LENTO, sale),
            alfa: Tramo::new(0.0).con(ease),
            en: None,
        }
    }

    /// `Some((i, x, w))`: la ficha i de la fila, en `(x, w)`; `None`: nada que apuntar, y se funde donde está. Apagado,
    /// aparece donde llegas; encendido, se desliza a otra ficha. Con `reducir`, todo llega en el mismo instante.
    pub fn apunta(
        &mut self,
        a: Option<(usize, f32, f32)>,
        hacia: Hacia,
        now: Instant,
        reducir: bool,
    ) {
        let dura = if reducir { Duration::ZERO } else { MEDIO };
        let Some((i, x, w)) = a else {
            self.alfa.ir(0.0, dura, now);
            return;
        };
        let apagado = self.alfa.at(now) == 0.0;
        let misma = self.en == Some(i) && hacia == Hacia::Ella && !self.slide.moving(now);
        if reducir || apagado || misma {
            self.slide = Slide::en(x, w, LENTO, sale);
        } else {
            self.slide.go(x, w, now);
        }
        self.en = Some(i);
        let alfa = if hacia == Hacia::LaActiva { 0.0 } else { 1.0 };
        self.alfa.ir(alfa, dura, now);
    }

    /// Su x, su ancho y su alfa en `now`; `None` si no se ve.
    pub fn at(&self, now: Instant) -> Option<(f32, f32, f32)> {
        let alfa = self.alfa.at(now);
        (alfa > 0.0).then(|| {
            let (x, w) = self.slide.at(now);
            (x, w, alfa)
        })
    }

    /// Si se ve algo que se mueve: ya fundido, lo que le quede de deslizarse no pide cuadros.
    pub fn moving(&self, now: Instant) -> bool {
        self.alfa.moving(now) || (self.at(now).is_some() && self.slide.moving(now))
    }
}

impl Default for Marco {
    fn default() -> Marco {
        Marco::new()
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

/// Un valor que se mueve en `MEDIO` con `sale`.
fn animation(v: f32) -> Animation<f32> {
    animation_en(v, MEDIO, sale)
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

/// Un valor que va hacia su destino con su curva (`sale` si no se dice otra), en lo que diga cada cambio: un botón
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
            curva: sale,
        }
    }

    /// El mismo, con `curva` en vez de `sale`.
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
/// como origen el valor de ese instante y cuenta `MEDIO` desde ahí: nada salta. Al terminar da el destino exacto.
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
        assert_eq!(slide.at(t0 + MEDIO), (300.0, 120.0));
        assert!(!slide.moving(t0 + MEDIO));
        // Ya quieto, se queda en el destino.
        assert_eq!(slide.at(t0 + ms(400)), (300.0, 120.0));
    }

    #[test]
    fn slide_follows_sale() {
        let t0 = Instant::now();
        let mut slide = Slide::new(0.0, 100.0);
        slide.go(200.0, 140.0, t0);
        let (x, w) = slide.at(t0 + MEDIO / 2);
        let eased = sale(0.5);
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
        // Y el tiempo vuelve a contar desde el cambio: llega 180 ms después de él.
        assert!(slide.moving(t0 + MEDIO));
        assert_eq!(slide.at(t1 + MEDIO), (600.0, 160.0));
        assert!(!slide.moving(t1 + MEDIO));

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
        assert_eq!(slide.at(t + MEDIO), (120.0, 103.0));
    }

    #[test]
    fn retarget_to_the_same_place_keeps_going() {
        let t0 = Instant::now();
        let mut slide = Slide::new(0.0, 100.0);
        slide.go(300.0, 100.0, t0);
        // Pedir el mismo destino a medio camino no reinicia el reloj.
        slide.go(300.0, 100.0, t0 + ms(80));
        assert!(!slide.moving(t0 + MEDIO));
        assert_eq!(slide.at(t0 + MEDIO), (300.0, 100.0));
    }

    #[test]
    fn slide_with_its_own_duration() {
        let t0 = Instant::now();
        let mut slide = Slide::en(0.0, 50.0, ms(220), crate::look::sale);
        assert!(!slide.moving(t0));
        slide.go(100.0, 80.0, t0);
        // Dura lo suyo, no `MEDIO`, con su curva.
        assert!(slide.moving(t0 + MEDIO));
        let (x, _) = slide.at(t0 + ms(110));
        assert!((x - 100.0 * crate::look::sale(0.5)).abs() < 0.05, "x = {x}");
        assert_eq!(slide.at(t0 + ms(220)), (100.0, 80.0));
        assert!(!slide.moving(t0 + ms(220)));
    }

    #[test]
    fn step_waits_its_delay_then_eases() {
        let paso = |pasado, retraso, dura| paso_con(pasado, retraso, dura, sale);
        assert_eq!(paso(ms(10), ms(20), ms(100)), 0.0);
        assert_eq!(paso(ms(20), ms(20), ms(100)), 0.0);
        assert!((paso(ms(70), ms(20), ms(100)) - sale(0.5)).abs() < 1e-4);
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
        let half = birth.at(t0 + MEDIO / 2);
        assert!((half - 120.0 * sale(0.5)).abs() < 0.05, "{half}");
        assert_eq!(birth.at(t0 + MEDIO), 120.0);
        assert_eq!(birth.share(t0 + MEDIO), 1.0);
        assert!(birth.done(t0 + MEDIO));

        let death = Grow::death(120.0, t0);
        assert_eq!(death.at(t0), 120.0);
        assert_eq!(death.share(t0), 1.0);
        assert!(!death.done(t0));
        assert_eq!(death.at(t0 + MEDIO), 0.0);
        assert_eq!(death.share(t0 + MEDIO), 0.0);
        assert!(death.done(t0 + MEDIO));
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
        assert_eq!(death.at(t1 + MEDIO), 0.0);
        assert!(death.done(t1 + MEDIO));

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
        assert_eq!(death.at(t1 + MEDIO), 0.0);
    }

    /// Un marco ya entero en la ficha 1, en `(100, 80)`, a partir de `t0 + MEDIO`.
    fn entero(t0: Instant) -> Marco {
        let mut m = Marco::new();
        m.apunta(Some((1, 100.0, 80.0)), Hacia::Ella, t0, false);
        assert_eq!(m.at(t0 + MEDIO), Some((100.0, 80.0, 1.0)));
        m
    }

    #[test]
    fn the_frame_appears_where_you_arrive() {
        let t0 = Instant::now();
        let mut m = Marco::new();
        assert_eq!(m.at(t0), None);
        assert!(!m.moving(t0));
        m.apunta(Some((1, 100.0, 80.0)), Hacia::Ella, t0, false);
        let (x, w, a) = m.at(t0 + MEDIO / 2).unwrap();
        assert_eq!((x, w), (100.0, 80.0));
        assert!((a - ease(0.5)).abs() < 1e-3);
        assert!(m.moving(t0 + MEDIO / 2));
        assert_eq!(m.at(t0 + MEDIO), Some((100.0, 80.0, 1.0)));
        assert!(!m.moving(t0 + MEDIO));
    }

    #[test]
    fn the_frame_slides_to_the_next_ficha_in_lento() {
        let t0 = Instant::now();
        let mut m = entero(t0);
        let t1 = t0 + MEDIO;
        m.apunta(Some((2, 200.0, 60.0)), Hacia::Ella, t1, false);
        let (x, w, a) = m.at(t1 + LENTO / 2).unwrap();
        assert!((x - (100.0 + 100.0 * sale(0.5))).abs() < 0.05, "x = {x}");
        assert!((w - (80.0 - 20.0 * sale(0.5))).abs() < 0.05, "w = {w}");
        assert_eq!(a, 1.0);
        assert!(m.moving(t1 + LENTO / 2));
        assert_eq!(m.at(t1 + LENTO), Some((200.0, 60.0, 1.0)));
        assert!(!m.moving(t1 + LENTO));
    }

    #[test]
    fn the_frame_fades_out_in_medio() {
        let t0 = Instant::now();
        let mut m = entero(t0);
        let t2 = t0 + MEDIO;
        m.apunta(None, Hacia::Ella, t2, false);
        let (x, w, a) = m.at(t2 + MEDIO / 2).unwrap();
        assert_eq!((x, w), (100.0, 80.0));
        assert!((a - (1.0 - ease(0.5))).abs() < 1e-3);
        assert_eq!(m.at(t2 + MEDIO), None);
        assert!(!m.moving(t2 + MEDIO));
        // Ya apagado, aparece donde llegas, sin deslizarse desde donde se fue.
        let t3 = t2 + MEDIO;
        m.apunta(Some((3, 400.0, 50.0)), Hacia::Ella, t3, false);
        assert_eq!(
            m.at(t3 + MEDIO / 2).map(|(x, w, _)| (x, w)),
            Some((400.0, 50.0))
        );
    }

    #[test]
    fn on_the_same_ficha_it_follows_the_row() {
        let t0 = Instant::now();
        // Con la fila quieta (una etiqueta nueva), al instante, como la pastilla.
        let mut m = entero(t0);
        let t1 = t0 + MEDIO;
        m.apunta(Some((1, 120.0, 90.0)), Hacia::Ella, t1, false);
        assert_eq!(m.at(t1), Some((120.0, 90.0, 1.0)));
        assert!(!m.moving(t1));
        // Mientras la fila se acomoda, deslizándose.
        let mut m = entero(t0);
        m.apunta(Some((1, 120.0, 90.0)), Hacia::ConLaFila, t1, false);
        assert_eq!(m.at(t1), Some((100.0, 80.0, 1.0)));
        assert!(m.moving(t1));
        assert_eq!(m.at(t1 + LENTO), Some((120.0, 90.0, 1.0)));
    }

    #[test]
    fn toward_the_active_it_slides_while_it_fades() {
        let t0 = Instant::now();
        let mut m = entero(t0);
        let t1 = t0 + MEDIO;
        m.apunta(Some((0, 20.0, 70.0)), Hacia::LaActiva, t1, false);
        let (x, _, a) = m.at(t1 + MEDIO / 2).unwrap();
        assert!(x < 100.0, "va hacia la activa: {x}");
        assert!((a - (1.0 - ease(0.5))).abs() < 1e-3);
        // Ya fundido no pide cuadros, aunque el deslizamiento dure algo más.
        assert_eq!(m.at(t1 + MEDIO), None);
        assert!(!m.moving(t1 + MEDIO));
        // A medio fundido, la vecina lo trae de vuelta desde donde iba.
        let mut m = entero(t0);
        m.apunta(Some((0, 20.0, 70.0)), Hacia::LaActiva, t1, false);
        let t2 = t1 + MEDIO / 2;
        let iba = m.at(t2).unwrap();
        m.apunta(Some((2, 200.0, 60.0)), Hacia::Ella, t2, false);
        assert_eq!(m.at(t2), Some(iba));
        assert_eq!(m.at(t2 + LENTO), Some((200.0, 60.0, 1.0)));
    }

    #[test]
    fn with_reduce_the_frame_arrives_on_the_first_frame() {
        let t0 = Instant::now();
        let mut m = Marco::new();
        m.apunta(Some((1, 100.0, 80.0)), Hacia::Ella, t0, true);
        assert_eq!(m.at(t0), Some((100.0, 80.0, 1.0)));
        assert!(!m.moving(t0));
        m.apunta(Some((2, 200.0, 60.0)), Hacia::Ella, t0, true);
        assert_eq!(m.at(t0), Some((200.0, 60.0, 1.0)));
        assert!(!m.moving(t0));
        m.apunta(Some((2, 210.0, 60.0)), Hacia::ConLaFila, t0, true);
        assert_eq!(m.at(t0), Some((210.0, 60.0, 1.0)));
        assert!(!m.moving(t0));
        m.apunta(None, Hacia::Ella, t0, true);
        assert_eq!(m.at(t0), None);
        assert!(!m.moving(t0));
    }
}
