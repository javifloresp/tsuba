//! Las columnas por día del registro (boceto `consumo.html`, propuesta 1, `.dias` y `.registro .dias::before`): un
//! lienzo de `registro_vista::DIAS` de alto, con la base y sus rayas, una columna fina por `Column` partida por
//! proyecto, el rótulo bajo la base, la marca del pico y, al pasar el puntero, lo que dice la columna.
//!
//! Al abrir la hoja o cambiar de rango, las columnas suben desde la base, una tras otra (`asienta`); al pasar el
//! puntero, el valor del día sale en `RAPIDO`. Lo que se mueve va con `look::sale` y la tinta con `look::ease`. Con
//! «reducir movimiento», todo de golpe.

use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path};
use iced::widget::text::LineHeight;
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse, window};
use tsuba_plugin::Column;

use crate::app::Message;
use crate::header::{cells, cortar, text_width};
use crate::look::{self, LENTO, MEDIO, RAPIDO, UI_FONT, UI_SIZE, ease, fade, sale};
use crate::motion::paso_con;
use crate::registro_vista::PAD_X;
use crate::sheet_spec::{MAX_CHARS, cut};

/// El área de las columnas (`.dias { padding: 34px 18px 24px }`): 34 arriba y 24 abajo; la base va en su borde de abajo.
pub(crate) const ARRIBA: f32 = 34.0;
pub(crate) const ABAJO: f32 = 24.0;
/// Lo ancho de cada columna (`.col .pila { width: 3px }`).
pub(crate) const COL_W: f32 = 3.0;
/// Lo más de columnas (un mes y un día) y de partes por columna (cuatro proyectos y el resto) que se dibujan: la
/// entrada del plugin no es de fiar.
pub(crate) const MAX_COLUMNAS: usize = 31;
pub(crate) const MAX_PARTES: usize = 5;
/// La letra de los textos (`.dia`, `.val`, `.marca`: 11 px) y lo que los separa de la base o de la columna (8 px).
const LETRA: f32 = 11.0;
const HUECO: f32 = 8.0;
/// El punto de la marca del pico (`.registro .marca::before`: 5 px) y su hueco hasta el texto (`.marca { gap: 6px }`).
const PUNTO: f32 = 5.0;
const PUNTO_GAP: f32 = 6.0;
/// Lo que tiene de tinta una columna en reposo (`.col .pila i`: hueso al 50 %) y una parte que no es la elegida
/// (`.pila i.fuera { opacity: 0.22 }`).
const REPOSO: f32 = 0.5;
const FUERA: f32 = 0.22;
/// Una marca o un valor en el primer 20 % va pegado a la izquierda de su columna; en el último 25 %, a la derecha
/// (`.col.ini`, `.col.fin` del boceto).
const INI: f32 = 0.2;
const FIN: f32 = 0.75;
/// Lo que sube una columna o una marca (`@keyframes asienta`): de 0.86 de su alto a entera en `LENTO`, y de no verse a
/// verse en `MEDIO`; cada columna 5 ms después de la anterior.
const ASIENTA: Duration = LENTO;
const DESDE: f32 = 0.86;
const COL_PASO: Duration = Duration::from_millis(5);
/// El valor de un día (`.col .val`): sale en `RAPIDO` y baja 3 px a su lugar.
const VALOR: Duration = RAPIDO;
const VALOR_BAJA: f32 = 3.0;

/// El lienzo de las columnas: `columnas` con el proyecto `elegido` (su lugar en `Ledger.projects`) marcado.
pub(crate) struct Dias<'a> {
    pub(crate) columnas: &'a [Column],
    pub(crate) elegido: Option<usize>,
    /// El avance de Space Mono a `UI_SIZE`.
    pub(crate) advance: f32,
    pub(crate) alpha: f32,
    /// Lo que llevan subiendo las columnas (`Momento::columnas`); sin eso, quietas.
    pub(crate) subida: Option<Duration>,
    /// «Reducir movimiento»: el valor de un día sale de golpe.
    pub(crate) reducir: bool,
}

/// Cuándo empieza a subir la columna `n`.
pub(crate) fn retraso(n: usize) -> Duration {
    COL_PASO * u32::try_from(n).unwrap_or(u32::MAX)
}

/// Lo que mide (en partes de su alto) y lo que se ve algo que sube `retraso` después del arranque, cuando han pasado
/// `pasado` desde él; sin arranque, entero.
pub(crate) fn asienta(retraso: Duration, pasado: Option<Duration>) -> (f32, f32) {
    let Some(pasado) = pasado else {
        return (1.0, 1.0);
    };
    let sube = paso_con(pasado, retraso, ASIENTA, sale);
    (
        DESDE + (1.0 - DESDE) * sube,
        paso_con(pasado, retraso, MEDIO, ease),
    )
}

/// Cuándo termina de subir la última de `n` cosas que suben una cada `cada`.
pub(crate) fn fin_de(n: usize, cada: Duration) -> Duration {
    cada * u32::try_from(n.saturating_sub(1)).unwrap_or(u32::MAX) + ASIENTA
}

/// Lo que recuerda el lienzo entre cuadros: la columna bajo el puntero y desde cuándo, para que su valor salga poco a
/// poco. El instante es el del último cuadro (`RedrawRequested`): el cambio arranca en el siguiente.
#[derive(Debug, Default)]
pub(crate) struct Pase {
    col: Option<usize>,
    /// Cambió de columna y su valor aún no empieza a salir.
    pendiente: bool,
    desde: Option<Instant>,
    now: Option<Instant>,
}

impl Pase {
    /// Lo que lleva de salir el valor de la columna `encima`, de 0 a 1 con `curva`. Si no es la que recuerda (se dibuja
    /// sin haber pasado por `update`), ya salió.
    fn va(&self, encima: Option<usize>, reducir: bool, curva: fn(f32) -> f32) -> f32 {
        if reducir || self.col != encima {
            return 1.0;
        }
        if self.pendiente {
            return 0.0;
        }
        match (self.desde, self.now) {
            (Some(desde), Some(now)) => paso_con(
                now.saturating_duration_since(desde),
                Duration::ZERO,
                VALOR,
                curva,
            ),
            _ => 1.0,
        }
    }
}

/// El x de la columna `i` de `n` en un lienzo de `w`: centrada en su parte (`.col { flex: 1 }`), en un px entero para
/// que sus 3 px se vean nítidos.
pub(crate) fn columna_x(i: usize, n: usize, w: f32) -> f32 {
    let parte = (w - 2.0 * PAD_X) / n.max(1) as f32;
    (PAD_X + (i as f32 + 0.5) * parte - COL_W / 2.0).round()
}

/// Lo que mide de alto una columna de `height` en un lienzo de `h`: un número que no es finito, 0.
pub(crate) fn columna_h(height: f32, h: f32) -> f32 {
    let v = if height.is_finite() {
        height.clamp(0.0, 1.0)
    } else {
        0.0
    };
    v * (h - ARRIBA - ABAJO).max(0.0)
}

/// Las partes de una columna, de abajo arriba, en fracciones de su alto: lo que no es un número positivo, 0; si suman
/// más de 1, en proporción. Sin partes (o todas en 0), una sola que no es de ningún proyecto.
pub(crate) fn partes(c: &Column) -> Vec<(Option<usize>, f32)> {
    let limpias: Vec<f32> = c
        .parts
        .iter()
        .take(MAX_PARTES)
        .map(|&f| if f.is_finite() { f.max(0.0) } else { 0.0 })
        .collect();
    let suma: f32 = limpias.iter().sum();
    if !(suma > 0.0 && suma.is_finite()) {
        return vec![(None, 1.0)];
    }
    let escala = if suma > 1.0 { 1.0 / suma } else { 1.0 };
    limpias
        .into_iter()
        .enumerate()
        .map(|(k, f)| (Some(k), f * escala))
        .collect()
}

impl Dias<'_> {
    /// Las columnas que se dibujan: las primeras `MAX_COLUMNAS`.
    fn columnas(&self) -> &[Column] {
        &self.columnas[..self.columnas.len().min(MAX_COLUMNAS)]
    }

    /// La columna bajo el puntero en `p` (relativo al lienzo de `w`): la de su parte, si no es futura.
    fn bajo(&self, p: Point, w: f32) -> Option<usize> {
        let columnas = self.columnas();
        let n = columnas.len();
        let parte = (w - 2.0 * PAD_X) / n.max(1) as f32;
        if n == 0 || parte <= 0.0 || p.x < PAD_X {
            return None;
        }
        let i = ((p.x - PAD_X) / parte) as usize;
        (i < n && !columnas[i].future).then_some(i)
    }

    fn adv(&self) -> f32 {
        self.advance * LETRA / UI_SIZE
    }

    /// Lo que mide `s` en Space Mono a 11 px.
    fn ancho(&self, s: &str) -> f32 {
        text_width(cells(s), self.adv())
    }
}

impl canvas::Program<Message> for Dias<'_> {
    /// La columna bajo el puntero la última vez: si cambia, se vuelve a dibujar, y mientras su valor sale, también.
    type State = Pase;

    fn update(
        &self,
        pase: &mut Pase,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Window(window::Event::RedrawRequested(at)) => {
                pase.now = Some(*at);
                if pase.pendiente {
                    pase.pendiente = false;
                    pase.desde = Some(*at);
                }
                let sigue = pase.col.is_some() && pase.va(pase.col, self.reducir, ease) < 1.0;
                sigue.then(Action::request_redraw)
            }
            Event::Mouse(_) => {
                let ahora = cursor
                    .position_in(bounds)
                    .and_then(|p| self.bajo(p, bounds.width));
                if ahora == pase.col {
                    return None;
                }
                pase.col = ahora;
                pase.pendiente = ahora.is_some();
                Some(Action::request_redraw())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        pase: &Pase,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let (w, h) = (bounds.width, bounds.height);
        let mut frame = Frame::new(renderer, bounds.size());
        let a = self.alpha;
        let base = h - ABAJO;
        let alto = (base - ARRIBA).max(0.0);
        // La base en `linea_fuerte` y, encima, las rayas suaves arriba, a un tercio y a dos (`.dias::before`).
        let ancho = (w - 2.0 * PAD_X).max(0.0);
        for k in 0..3 {
            let y = (ARRIBA + alto * k as f32 / 3.0).round();
            frame.fill_rectangle(
                Point::new(PAD_X, y),
                Size::new(ancho, 1.0),
                fade(look::linea_suave(), a),
            );
        }
        frame.fill_rectangle(
            Point::new(PAD_X, base - 1.0),
            Size::new(ancho, 1.0),
            fade(look::linea_fuerte(), a),
        );
        let columnas = self.columnas();
        let n = columnas.len();
        let encima = cursor.position_in(bounds).and_then(|p| self.bajo(p, w));
        let tinta = look::tinta();
        let reposo = Color { a: REPOSO, ..tinta };
        let fuera = Color {
            a: REPOSO * FUERA,
            ..tinta
        };
        for (i, c) in columnas.iter().enumerate() {
            let x = columna_x(i, n, w);
            // Sube desde la base (`transform-origin: bottom`) y aparece.
            let (escala, se_ve) = asienta(retraso(i), self.subida);
            let a = a * se_ve;
            if c.future {
                // Aún no llega: una raya de 1 px (`.col.futuro .pila`).
                frame.fill_rectangle(
                    Point::new(x, base - 1.0),
                    Size::new(COL_W, 1.0),
                    fade(look::linea_suave(), a),
                );
            } else {
                let ch = columna_h(c.height, h) * escala;
                let pico = !c.mark.is_empty();
                let lit = encima == Some(i);
                let mut y = base;
                for (k, f) in partes(c) {
                    // Al pasar, lo que no está atenuado se enciende en tinta (`.col:hover .pila i:not(.fuera)`); el
                    // pico se queda en óxido.
                    let color = match self.elegido {
                        Some(e) if k == Some(e) && lit && !pico => tinta,
                        Some(e) if k == Some(e) => look::oxido(),
                        Some(_) => fuera,
                        None if pico => look::oxido(),
                        None if lit => tinta,
                        None => reposo,
                    };
                    let ph = f * ch;
                    frame.fill_rectangle(
                        Point::new(x, y - ph),
                        Size::new(COL_W, ph),
                        fade(color, a),
                    );
                    y -= ph;
                }
            }
            let cx = x + COL_W / 2.0;
            let label = cut(&c.label, MAX_CHARS);
            if !label.is_empty() {
                let lw = self.ancho(&label);
                self.texto(
                    &mut frame,
                    &label,
                    cx - lw / 2.0,
                    base + HUECO,
                    look::apagado(),
                );
            }
        }
        // Lo de encima de las columnas va después, sobre las columnas vecinas. Sobre su columna mientras sube, con su
        // escala y su tinta: la marca del pico no se adelanta a ella.
        for (i, c) in columnas.iter().enumerate() {
            if c.future {
                continue;
            }
            let (escala, se_ve) = asienta(retraso(i), self.subida);
            let tope = base - columna_h(c.height, h) * escala - HUECO - LETRA;
            if !c.mark.is_empty() {
                self.marca(&mut frame, i, n, w, tope, &c.mark, self.alpha * se_ve);
            } else if encima == Some(i) {
                let baja = pase.va(encima, self.reducir, sale);
                let tinta = pase.va(encima, self.reducir, ease);
                self.valor(
                    &mut frame,
                    i,
                    n,
                    w,
                    tope + VALOR_BAJA * (1.0 - baja),
                    c,
                    tinta,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

impl Dias<'_> {
    /// El x donde empieza algo de `ancho` sobre la columna `i` de `n`: centrado en ella, o pegado a su orilla cerca de
    /// los bordes (`INI`, `FIN`), sin salir del área.
    fn lugar(&self, i: usize, n: usize, w: f32, ancho: f32) -> f32 {
        let parte = (w - 2.0 * PAD_X) / n.max(1) as f32;
        let frac = (i as f32 + 0.5) / n.max(1) as f32;
        let x = if frac < INI {
            PAD_X + i as f32 * parte
        } else if frac > FIN {
            PAD_X + (i + 1) as f32 * parte - ancho
        } else {
            columna_x(i, n, w) + COL_W / 2.0 - ancho / 2.0
        };
        x.clamp(0.0, (w - ancho).max(0.0))
    }

    /// La marca del pico (`.marca`): el punto y el texto en óxido, con `alpha` de tinta; cerca del borde derecho, el
    /// punto a la derecha.
    #[allow(clippy::too_many_arguments)]
    fn marca(
        &self,
        frame: &mut Frame,
        i: usize,
        n: usize,
        w: f32,
        tope: f32,
        mark: &str,
        alpha: f32,
    ) {
        let room = (w - PUNTO - PUNTO_GAP).max(0.0);
        let texto = cortar(&cut(mark, MAX_CHARS), self.adv(), room);
        let tw = self.ancho(&texto);
        let ancho = PUNTO + PUNTO_GAP + tw;
        let x = self.lugar(i, n, w, ancho);
        let frac = (i as f32 + 0.5) / n.max(1) as f32;
        let (punto_x, texto_x) = if frac > FIN {
            (x + tw + PUNTO_GAP, x)
        } else {
            (x, x + PUNTO + PUNTO_GAP)
        };
        let centro = Point::new(punto_x + PUNTO / 2.0, tope + LETRA / 2.0);
        frame.fill(
            &Path::circle(centro, PUNTO / 2.0),
            fade(look::oxido(), alpha),
        );
        self.letras(frame, &texto, texto_x, tope, look::oxido(), alpha);
    }

    /// Lo que dice la columna bajo el puntero (`.col .val`): su `when` en `apagado` y su `value` en tinta, con `va` de
    /// su tinta (sale poco a poco).
    #[allow(clippy::too_many_arguments)]
    fn valor(&self, frame: &mut Frame, i: usize, n: usize, w: f32, tope: f32, c: &Column, va: f32) {
        let cuando = cut(&c.when, MAX_CHARS);
        let valor = cut(&c.value, MAX_CHARS);
        let espacio = if cuando.is_empty() || valor.is_empty() {
            0.0
        } else {
            self.adv()
        };
        let (cw, vw) = (self.ancho(&cuando), self.ancho(&valor));
        let x = self.lugar(i, n, w, cw + espacio + vw);
        let a = self.alpha * va;
        self.letras(frame, &cuando, x, tope, look::apagado(), a);
        self.letras(frame, &valor, x + cw + espacio, tope, look::tinta(), a);
    }

    /// `s` en Space Mono a 11 px desde `(x, y)`, en `color`, con su halo del color de la hoja: puede caer sobre el
    /// grabado (`dossier::con_halo`, el `text-shadow` de `.hoja`).
    fn texto(&self, frame: &mut Frame, s: &str, x: f32, y: f32, color: Color) {
        self.letras(frame, s, x, y, color, self.alpha);
    }

    /// `texto` con su tinta y su halo fundidos con `alpha`.
    fn letras(&self, frame: &mut Frame, s: &str, x: f32, y: f32, color: Color, alpha: f32) {
        if s.is_empty() {
            return;
        }
        let letra = |position: Point, color: Color| canvas::Text {
            content: s.to_owned(),
            position,
            color,
            size: Pixels(LETRA),
            line_height: LineHeight::Absolute(LETRA.into()),
            font: UI_FONT,
            ..canvas::Text::default()
        };
        let fondo = fade(look::alzado(), alpha);
        for (dx, dy) in [
            (-1.0, -1.0),
            (0.0, -1.0),
            (1.0, -1.0),
            (-1.0, 0.0),
            (1.0, 0.0),
            (-1.0, 1.0),
            (0.0, 1.0),
            (1.0, 1.0),
        ] {
            frame.fill_text(letra(Point::new(x + dx, y + dy), fondo));
        }
        frame.fill_text(letra(Point::new(x, y), fade(color, alpha)));
    }
}
