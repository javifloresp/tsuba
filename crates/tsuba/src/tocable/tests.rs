use std::time::{Duration, Instant};

use iced::advanced::Layout as Placement;
use iced::advanced::layout::{Limits, Node};
use iced::advanced::overlay::Nested;
use iced::advanced::renderer::{Headless, Style};
use iced::advanced::widget::Tree;
use iced::advanced::widget::operation::focusable::count;
use iced::advanced::widget::operation::{Focusable, Operation, Outcome, black_box};
use iced::advanced::{Shell, clipboard};
use iced::event::Status;
use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{self, Key, Modifiers};
use iced::widget::container;
use iced::widget::text::{LineHeight, Wrapping};
use iced::window::RedrawRequest;
use iced::{Color, Element, Event, Fill, Point, Rectangle, Size, Theme, Vector, mouse};

use super::*;
use crate::app::Message;
use crate::header::tests::{headless, is, px, render_a};
use crate::look::tests::poner;
use crate::look::{self, UI_FONT, fade, sobre};
use crate::tema::tests::{los_14, tema};
use crate::tema::{Tema, contraste};

/// Una vista con su árbol de widgets, para mandarle eventos con su instante y ver cómo queda.
pub(crate) struct Viva<'a> {
    pub(crate) element: Element<'a, Message>,
    pub(crate) tree: Tree,
    pub(crate) node: Node,
    pub(crate) renderer: iced::Renderer,
    pub(crate) mensajes: Vec<Message>,
    pub(crate) size: Size,
}

impl<'a> Viva<'a> {
    pub(crate) fn de(mut element: Element<'a, Message>, size: Size) -> Viva<'a> {
        let renderer = headless();
        let mut tree = Tree::new(element.as_widget());
        let node =
            element
                .as_widget_mut()
                .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
        Viva {
            element,
            tree,
            node,
            renderer,
            mensajes: Vec::new(),
            size,
        }
    }

    /// Le manda `ev`: los cuadros que pide y si alguien se quedó con el evento.
    pub(crate) fn manda(&mut self, ev: Event, cursor: mouse::Cursor) -> (RedrawRequest, Status) {
        let mut shell = Shell::new(&mut self.mensajes);
        self.element.as_widget_mut().update(
            &mut self.tree,
            &ev,
            Placement::new(&self.node),
            cursor,
            &self.renderer,
            &mut clipboard::Null,
            &mut shell,
            &Rectangle::with_size(self.size),
        );
        (shell.redraw_request(), shell.event_status())
    }

    pub(crate) fn cuadro(&mut self, t: Instant, cursor: mouse::Cursor) -> (RedrawRequest, Status) {
        self.manda(
            Event::Window(iced::window::Event::RedrawRequested(t)),
            cursor,
        )
    }

    pub(crate) fn raton(
        &mut self,
        ev: mouse::Event,
        cursor: mouse::Cursor,
    ) -> (RedrawRequest, Status) {
        self.manda(Event::Mouse(ev), cursor)
    }

    /// Lo dibujado, con lo que va encima (los globos de los `tooltip`), cada vez en un renderer nuevo: el de pruebas
    /// junta lo dibujado antes.
    pub(crate) fn pixeles(&mut self, cursor: mouse::Cursor) -> Vec<u8> {
        self.renderer = headless();
        let viewport = Rectangle::with_size(self.size);
        self.element.as_widget().draw(
            &self.tree,
            &mut self.renderer,
            &Theme::Dark,
            &Style::default(),
            Placement::new(&self.node),
            cursor,
            &viewport,
        );
        let capa = self.element.as_widget_mut().overlay(
            &mut self.tree,
            Placement::new(&self.node),
            &self.renderer,
            &viewport,
            Vector::ZERO,
        );
        if let Some(capa) = capa {
            let mut capa = Nested::new(capa);
            let node = capa.layout(&self.renderer, self.size);
            capa.draw(
                &mut self.renderer,
                &Theme::Dark,
                &Style::default(),
                Placement::new(&node),
                cursor,
            );
        }
        let shot = Size::new(self.size.width as u32, self.size.height as u32);
        Headless::screenshot(&mut self.renderer, shot, 1.0, Color::BLACK)
    }

    /// Corre `op` sobre su árbol y su layout, y luego lo que encadene (`Outcome::Chain`), como iced: lo que da al final.
    pub(crate) fn opera<T>(&mut self, op: &mut dyn Operation<T>) -> Option<T> {
        let mut sigue: Option<Box<dyn Operation<T>>> = None;
        loop {
            let actual: &mut dyn Operation<T> = match sigue.as_mut() {
                Some(s) => s.as_mut(),
                None => &mut *op,
            };
            self.element.as_widget_mut().operate(
                &mut self.tree,
                Placement::new(&self.node),
                &self.renderer,
                &mut black_box(&mut *actual),
            );
            match actual.finish() {
                Outcome::Some(t) => return Some(t),
                Outcome::None => return None,
                Outcome::Chain(next) => sigue = Some(next),
            }
        }
    }

    /// El puntero llega a `p` en `t0` y se queda: lo que dibuja antes, a medio `MEDIO` y en `t0 + MEDIO`.
    pub(crate) fn llega(&mut self, p: Point, t0: Instant) -> [Vec<u8>; 3] {
        let (fuera, sobre) = (mouse::Cursor::Unavailable, mouse::Cursor::Available(p));
        self.cuadro(t0, fuera);
        let reposo = self.pixeles(fuera);
        self.raton(mouse::Event::CursorMoved { position: p }, sobre);
        self.cuadro(t0, sobre);
        self.cuadro(t0 + MEDIO / 2, sobre);
        let medio = self.pixeles(sobre);
        self.cuadro(t0 + MEDIO, sobre);
        [reposo, medio, self.pixeles(sobre)]
    }

    /// Aprieta en `p` en `t` sin soltar: lo que dibuja en `t + RAPIDO`.
    pub(crate) fn aprieta(&mut self, p: Point, t: Instant) -> Vec<u8> {
        let sobre = mouse::Cursor::Available(p);
        self.raton(mouse::Event::CursorMoved { position: p }, sobre);
        self.raton(mouse::Event::ButtonPressed(mouse::Button::Left), sobre);
        self.cuadro(t, sobre);
        self.cuadro(t + RAPIDO, sobre);
        self.pixeles(sobre)
    }
}

/// Donde se dibuja: el `Tocable` de prueba mide `W` × `H` desde la esquina, y sobra lugar para apuntar afuera.
const VENTANA: Size = Size::new(200.0, 60.0);
const W: f32 = 100.0;
const H: f32 = 30.0;
const CENTRO: Point = Point::new(W / 2.0, H / 2.0);
const ENCIMA: mouse::Cursor = mouse::Cursor::Available(CENTRO);
const FUERA: mouse::Cursor = mouse::Cursor::Available(Point::new(150.0, 45.0));
/// Un px del fondo: lejos de la letra y del borde, y adentro aun encogido.
const FONDO: (f32, f32) = (10.0, 15.0);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// `s` en Space Mono de 12, de un renglón, sin color propio.
fn letra<'a>(s: &'a str) -> iced::widget::Text<'a> {
    crate::palette::tests::space_mono();
    iced::widget::text(s)
        .font(UI_FONT)
        .size(12.0)
        .line_height(LineHeight::Absolute(12.0.into()))
        .wrapping(Wrapping::None)
}

/// Un «×» con `ctl()` de `W` × `H`, sin `on_press`.
fn equis<'a>() -> Tocable<'a> {
    look::poner_tema(Tema::hueso());
    Tocable::new(container(letra("×")).center(Fill), ctl())
        .width(W)
        .height(H)
}

/// El mismo, que cierra la capa.
fn viva<'a>() -> Tocable<'a> {
    equis().on_press(Some(Message::CloseLayer))
}

fn pulso<'b>(v: &'b Viva<'_>) -> &'b Pulso {
    v.tree.state.downcast_ref::<Pulso>()
}

/// Los colores de `ctl()` en `t`.
fn color_en(v: &Viva<'_>, t: Instant) -> Aspecto {
    let (e, p) = pulso(v).en(t);
    ctl().en(e, p)
}

/// La escala de `ctl()` en `t`.
fn escala_en(v: &Viva<'_>, t: Instant) -> f32 {
    let (e, _) = pulso(v).en(t);
    ctl().en(e, pulso(v).encogido(t)).escala
}

/// Cómo se ve en `t` un `Tocable` con `estilo` que, elegido, va en `elegida`: lo encendido y lo presionado de su
/// `Pulso`, y su tramo de elegido.
fn aspecto_en(v: &Viva<'_>, t: Instant, estilo: Estilo, elegida: Estilo) -> Aspecto {
    let (e, p) = pulso(v).en(t);
    estilo
        .en(e, p)
        .hacia(&elegida.en(e, p), pulso(v).elegido.at(t))
}

/// Lo que pone el puntero sobre `v`.
pub(crate) fn mano(v: &Viva<'_>, cursor: mouse::Cursor) -> mouse::Interaction {
    v.element.as_widget().mouse_interaction(
        &v.tree,
        Placement::new(&v.node),
        cursor,
        &Rectangle::with_size(v.size),
        &v.renderer,
    )
}

/// El puntero entra en `t0` y se queda: en `t0 + MEDIO` ya está encendido del todo.
fn encendida<'a>(t: Tocable<'a>, t0: Instant) -> Viva<'a> {
    let mut v = Viva::de(Element::new(t), VENTANA);
    v.cuadro(t0, mouse::Cursor::Unavailable);
    v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
    v.cuadro(t0, ENCIMA);
    v.cuadro(t0 + MEDIO, ENCIMA);
    v
}

fn el_px(pixels: &[u8], (x, y): (f32, f32)) -> [u8; 3] {
    px(pixels, VENTANA.width, x, y)
}

/// Lo más claro de la columna `x` de la caja: la suma de los canales del px más claro.
fn columna(pixels: &[u8], x: f32) -> u32 {
    (0..H as u32)
        .map(|y| {
            el_px(pixels, (x, y as f32))
                .iter()
                .map(|&c| u32::from(c))
                .sum()
        })
        .max()
        .unwrap_or(0)
}

/// Cuánta luz tiene un px: la suma de sus canales.
fn suma(c: [u8; 3]) -> u32 {
    c.iter().map(|&c| u32::from(c)).sum()
}

/// La tinta al `alpha` sobre el negro de la captura.
fn tinta_al(alpha: f32) -> Color {
    sobre(look::tinta(), alpha, Color::BLACK)
}

/// Un estilo quieto en `escala`, con la letra en tinta y sin fondo ni borde: solo cuenta el texto.
fn quieto_en(escala: f32) -> Estilo {
    let a = Aspecto {
        fondo: fade(look::tinta(), 0.0),
        borde: fade(look::tinta(), 0.0),
        tinta: look::tinta(),
        escala,
        flecha: 0.0,
    };
    Estilo {
        reposo: a,
        encima: a,
        presionado: a,
    }
}

/// «Instalar» a 12 px en un `Tocable` de 120 × 30 a `escala`, dibujado a 2×.
fn instalar(escala: f32) -> Vec<u8> {
    let tocable = Tocable::new(container(letra("Instalar")).center(Fill), quieto_en(escala))
        .width(120.0)
        .height(30.0)
        .on_press(Some(Message::CloseLayer));
    render_a(
        2,
        &Theme::Dark,
        &mut Tree::empty(),
        Element::new(tocable),
        Size::new(120.0, 30.0),
    )
}

/// La luminancia de cada px de una captura RGBA.
fn lumas(pixels: &[u8]) -> Vec<f32> {
    pixels
        .chunks_exact(4)
        .map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
        .collect()
}

/// Lo que cuenta como tinta sobre el negro de la captura.
const TINTA: f32 = 8.0;

/// La media de `|Δ luminancia|` entre px vecinos en horizontal, sobre los pares donde alguno tiene tinta: cuanto más
/// nítido, más brusco el paso de la letra al fondo.
fn nitidez(pixels: &[u8], ancho: usize) -> f32 {
    let l = lumas(pixels);
    let (mut suma, mut n) = (0.0, 0u32);
    for fila in l.chunks_exact(ancho) {
        for par in fila.windows(2) {
            if par[0] > TINTA || par[1] > TINTA {
                suma += (par[0] - par[1]).abs();
                n += 1;
            }
        }
    }
    suma / n.max(1) as f32
}

#[test]
fn the_shrunk_text_stays_sharp() {
    let ancho = 240;
    let entero = instalar(1.0);
    for escala in [ENCOGE, ENCOGE_ICONO] {
        let encogido = instalar(escala);
        let (e, n) = (nitidez(&encogido, ancho), nitidez(&entero, ancho));
        assert!(e >= 0.9 * n, "{escala}: {e} {n}");
    }
}

#[test]
fn a_style_mixes_its_three_states() {
    look::poner_tema(Tema::hueso());
    let e = ctl();
    assert_eq!(e.en(0.0, 0.0), e.reposo);
    assert_eq!(e.en(1.0, 0.0), e.encima);
    assert_eq!(e.en(1.0, 1.0), e.presionado);
    assert!((e.en(0.5, 0.0).fondo.a - (e.reposo.fondo.a + e.encima.fondo.a) / 2.0).abs() < 1e-6);
}

#[test]
fn ctl_follows_the_mock() {
    look::poner_tema(Tema::hueso());
    let tinta = look::tinta();
    let suave = look::suave();
    assert_eq!(
        ctl(),
        Estilo {
            reposo: Aspecto {
                fondo: fade(tinta, 0.0),
                borde: look::borde(),
                tinta: suave,
                escala: 1.0,
                flecha: 0.0,
            },
            encima: Aspecto {
                fondo: fade(tinta, FONDO_ENCIMA),
                borde: fade(tinta, BORDE_ENCIMA),
                tinta,
                escala: 1.0,
                flecha: 0.0,
            },
            presionado: Aspecto {
                fondo: fade(tinta, FONDO_PRESION),
                borde: tinta,
                tinta: suave,
                escala: ENCOGE_ICONO,
                flecha: 0.0,
            },
        }
    );
}

#[test]
fn a_row_follows_the_mock() {
    look::poner_tema(Tema::hueso());
    let (tinta, suave) = (look::tinta(), look::suave());
    let nada = fade(tinta, 0.0);
    let r = renglon(suave, tinta);
    assert_eq!(
        [r.reposo.fondo, r.encima.fondo, r.presionado.fondo],
        [nada, fade(tinta, FONDO_ENCIMA), fade(tinta, FONDO_PRESION)]
    );
    assert_eq!(
        [r.reposo.borde, r.encima.borde, r.presionado.borde],
        [nada; 3]
    );
    // Presionado, la letra vuelve a la de reposo (`:is(.renglon, .fila):active { color: var(--dim) }`).
    assert_eq!(
        [r.reposo.tinta, r.encima.tinta, r.presionado.tinta],
        [suave, tinta, suave]
    );
    assert_eq!(
        [r.reposo.escala, r.encima.escala, r.presionado.escala],
        [1.0, 1.0, ENCOGE_RENGLON]
    );
    assert_eq!(
        [r.reposo.flecha, r.encima.flecha, r.presionado.flecha],
        [0.0; 3]
    );
    // Sin realce, encima solo cambia la letra.
    let s = r.sin_realce();
    assert_eq!(s.encima.fondo, nada);
    assert_eq!(
        Estilo {
            encima: Aspecto {
                fondo: nada,
                ..r.encima
            },
            ..r
        },
        s
    );
    // Sin caja, tampoco al presionar: la letra, la mano y el encogido.
    assert_eq!(
        Estilo {
            presionado: Aspecto {
                fondo: nada,
                ..r.presionado
            },
            ..s
        },
        r.sin_caja()
    );
    assert_eq!(nada, super::nada());
}

#[test]
fn primary_follows_the_mock() {
    look::poner_tema(Tema::hueso());
    let (tinta, claro, suave, negro) = (look::tinta(), look::claro(), look::suave(), look::negro());
    assert_eq!(claro, sobre(Color::WHITE, 0.5, tinta));
    let lleno = |c: Color, escala: f32| Aspecto {
        fondo: c,
        borde: c,
        tinta: negro,
        escala,
        flecha: 0.0,
    };
    assert_eq!(
        principal(),
        Estilo {
            reposo: lleno(tinta, 1.0),
            encima: lleno(claro, 1.0),
            presionado: lleno(suave, ENCOGE),
        }
    );
    // En un tema claro, lo claro va hacia negro: más lejos de su letra, que ahí es clara.
    let _hueso = poner(tema("timbre"));
    assert!(look::tema().claro);
    assert_eq!(look::claro(), sobre(Color::BLACK, 0.5, look::tinta()));
}

#[test]
fn danger_follows_the_mock() {
    look::poner_tema(Tema::hueso());
    let oxido = look::oxido();
    assert_eq!(
        peligro(),
        Estilo {
            reposo: Aspecto {
                fondo: fade(oxido, 0.0),
                borde: fade(oxido, 0.55),
                tinta: oxido,
                escala: 1.0,
                flecha: 0.0,
            },
            encima: Aspecto {
                fondo: fade(oxido, 0.12),
                borde: oxido,
                tinta: oxido,
                escala: 1.0,
                flecha: 0.0,
            },
            presionado: Aspecto {
                fondo: fade(oxido, 0.20),
                borde: oxido,
                tinta: sobre(oxido, OXIDO_PRESIONADO, look::negro()),
                escala: ENCOGE,
                flecha: 0.0,
            },
        }
    );
    // En óxido y no en el rojo de `look::peligro`: «sin rojo, porque en Tsuba el óxido ya avisa». Algún tema los
    // distingue, así que la prueba también.
    let mut distinto = false;
    for (nombre, t) in los_14() {
        let _hueso = poner(t);
        assert_eq!(peligro().reposo.tinta, look::oxido(), "{nombre}");
        distinto |= look::oxido() != look::peligro();
    }
    assert!(distinto);
    // La letra presionada se oscurece lo más que deja el 3:1 en los 14 temas: una centésima más y hueso no llega.
    let presionado = |k: f32| {
        let o = look::oxido();
        let fondo = sobre(fade(o, 0.20), 0.20 * o.a, look::alzado());
        contraste(sobre(o, k, look::negro()), fondo)
    };
    assert!(presionado(OXIDO_PRESIONADO) >= 3.0);
    assert!(presionado(OXIDO_PRESIONADO - 0.01) < 3.0);
}

#[test]
fn without_a_border_no_border_is_asked() {
    look::poner_tema(Tema::hueso());
    // En wgpu el px del borde lleva su color en vez del relleno: uno de alfa 0 dejaría un aro sin fondo.
    let nada = fade(look::tinta(), 0.0);
    assert_eq!(borde_de(nada, 3.0).width, 0.0);
    assert_eq!(borde_de(look::borde(), 3.0).width, 1.0);
    assert_eq!(borde_de(fade(look::borde(), APAGADO), 3.0).width, 1.0);
    assert_eq!(borde_de(nada, 3.0).radius, 3.0.into());
    // Ningún estilo enciende un borde que no trae en reposo, ni apaga del todo el que trae: el ancho no salta.
    for (pieza, e) in [
        ("ctl", ctl()),
        ("secundario", secundario()),
        ("principal", principal()),
        ("peligro", peligro()),
        ("si", si()),
        ("ir", ir()),
        ("renglon", renglon(look::tinta(), look::tinta())),
        ("selector", selector(look::apagado(), look::suave())),
        (
            "opcion",
            opcion(look::borde(), look::apagado(), look::suave()),
        ),
        ("quieto", quieto(look::terminal(1.0), nada, look::tinta())),
        ("proyecto", proyecto()),
        ("cruz", cruz(look::apagado())),
        ("op", op()),
        ("pastilla", pastilla()),
    ] {
        let a = [e.reposo.borde.a, e.encima.borde.a, e.presionado.borde.a];
        assert!(
            a.iter().all(|&x| x == 0.0) || a.iter().all(|&x| x > 0.0),
            "{pieza}: {a:?}"
        );
    }
}

#[test]
fn the_buttons_read_in_every_theme() {
    for (nombre, t) in los_14() {
        let _hueso = poner(t);
        for (pieza, e) in [
            ("ctl", ctl()),
            ("secundario", secundario()),
            ("principal", principal()),
            ("peligro", peligro()),
            ("si", si()),
            ("ir", ir()),
            // Los renglones y los chips del rango, con las letras con que se usan.
            ("renglon", renglon(look::tinta(), look::tinta())),
            (
                "renglon suave",
                renglon(look::suave(), look::tinta()).sin_realce(),
            ),
            (
                "renglon tinta",
                renglon(look::tinta(), look::tinta()).sin_realce(),
            ),
            ("selector", selector(look::apagado(), look::suave())),
            ("selector cubierto", selector(look::tinta(), look::tinta())),
            // Un candidato del relevo, y el elegido.
            (
                "opcion",
                opcion(fade(look::tinta(), 0.0), look::tinta(), look::tinta()),
            ),
            (
                "quieto",
                quieto(look::terminal(1.0), fade(look::tinta(), 0.0), look::tinta()),
            ),
            ("op", op()),
            ("pastilla", pastilla()),
        ] {
            for (estado, a) in [
                ("reposo", e.reposo),
                ("encima", e.encima),
                ("presionado", e.presionado),
            ] {
                let fondo = sobre(a.fondo, a.fondo.a, look::alzado());
                let k = contraste(a.tinta, fondo);
                let umbral = if estado == "reposo" { 4.5 } else { 3.0 };
                assert!(k >= umbral, "{nombre}, {pieza}, {estado}: {k}");
            }
        }
    }
}

#[test]
fn yes_and_go_follow_the_mock() {
    look::poner_tema(Tema::hueso());
    let (tinta, suave, apagado, alzado) = (
        look::tinta(),
        look::suave(),
        look::apagado(),
        look::alzado(),
    );
    let lleno = |a: f32| Aspecto {
        fondo: fade(tinta, a),
        borde: tinta,
        tinta,
        escala: 1.0,
        flecha: 0.0,
    };
    assert_eq!(
        si(),
        Estilo {
            reposo: lleno(0.14),
            encima: lleno(0.28),
            presionado: Aspecto {
                tinta: suave,
                escala: ENCOGE,
                ..lleno(0.36)
            },
        }
    );
    // «Ir ›» sin caja: su fondo es el de la placa, que despega la letra del grabado.
    let ir_en = |letra: Color, escala: f32, flecha: f32| Aspecto {
        fondo: alzado,
        borde: fade(tinta, 0.0),
        tinta: letra,
        escala,
        flecha,
    };
    assert_eq!(
        ir(),
        Estilo {
            reposo: ir_en(apagado, 1.0, 0.0),
            encima: ir_en(tinta, 1.0, FLECHA_PX),
            presionado: ir_en(tinta, ENCOGE, FLECHA_PX),
        }
    );
    assert_eq!((FLECHA_PX, FLECHA_HUECO), (2.0, 6.0));
}

#[test]
fn the_arrow_moves_with_sale_and_the_colors_with_ease() {
    let t0 = Instant::now();
    let flecha = |s| Tocable::new(letra("Ir"), ir()).flecha(letra(s));
    let mut v = encendida(
        flecha("›")
            .width(W)
            .height(H)
            .on_press(Some(Message::CloseLayer)),
        t0 - MEDIO,
    );
    // `encendida` lo deja asentado en `t0`; se apaga y se mira a la mitad.
    v.raton(
        mouse::Event::CursorMoved {
            position: Point::new(150.0, 45.0),
        },
        FUERA,
    );
    v.cuadro(t0, FUERA);
    let medio = t0 + MEDIO / 2;
    let (encima, _) = pulso(&v).en(medio);
    let corrido = pulso(&v).corrido(medio);
    assert!((encima - (1.0 - ease(0.5))).abs() < 1e-4, "{encima}");
    assert!((corrido - (1.0 - sale(0.5))).abs() < 1e-4, "{corrido}");
    assert_eq!(v.cuadro(t0 + MEDIO, FUERA).0, RedrawRequest::Wait);
    assert_eq!(pulso(&v).corrido(t0 + MEDIO), 0.0);
}

#[test]
fn the_arrow_sits_after_its_text_and_does_not_move_the_layout() {
    let con = |s| {
        Tocable::new(letra("Ir"), ir())
            .flecha(letra(s))
            .height(H)
            .on_press(Some(Message::CloseLayer))
    };
    let v = Viva::de(Element::new(con("›")), VENTANA);
    let hijos = v.node.children();
    let (texto, flecha) = (hijos[0].bounds(), hijos[1].bounds());
    assert_eq!(texto.x, 0.0);
    assert!(
        (flecha.x - (texto.width + FLECHA_HUECO)).abs() < 1e-4,
        "{texto:?} {flecha:?}"
    );
    assert!((v.node.bounds().width - (flecha.x + flecha.width)).abs() < 1e-4);
    // Cada uno, centrado en su alto.
    for b in [texto, flecha] {
        assert!((b.y + b.height / 2.0 - H / 2.0).abs() < 1e-4, "{b:?}");
    }
}

#[test]
fn the_radius_rounds_the_box() {
    look::poner_tema(Tema::hueso());
    let caja = |r: f32| {
        let t = Tocable::new(iced::widget::space(), principal())
            .width(W)
            .height(H)
            .radio(r)
            .on_press(Some(Message::CloseLayer));
        Viva::de(Element::new(t), VENTANA).pixeles(mouse::Cursor::Unavailable)
    };
    // La esquina, vacía con radio; recta, llena. El centro, lleno en las dos.
    let (redonda, recta) = (caja(6.0), caja(0.0));
    assert!(is(el_px(&redonda, (0.0, 0.0)), Color::BLACK));
    assert!(is(el_px(&recta, (0.0, 0.0)), look::tinta()));
    assert!(is(el_px(&redonda, FONDO), look::tinta()));
}

#[test]
fn secondary_follows_the_mock() {
    look::poner_tema(Tema::hueso());
    let tinta = look::tinta();
    let suave = look::suave();
    assert_eq!(
        secundario(),
        Estilo {
            reposo: Aspecto {
                fondo: fade(tinta, 0.0),
                borde: look::borde(),
                tinta: suave,
                escala: 1.0,
                flecha: 0.0,
            },
            encima: Aspecto {
                fondo: fade(tinta, FONDO_ENCIMA),
                borde: fade(tinta, BORDE_ENCIMA),
                tinta,
                escala: 1.0,
                flecha: 0.0,
            },
            presionado: Aspecto {
                fondo: fade(tinta, FONDO_PRESION),
                borde: tinta,
                tinta: suave,
                escala: ENCOGE,
                flecha: 0.0,
            },
        }
    );
}

#[test]
fn the_range_and_a_project_have_no_box() {
    look::poner_tema(Tema::hueso());
    let tinta = look::tinta();
    let nada = fade(tinta, 0.0);
    let (r, e) = (look::apagado(), look::suave());
    let s = selector(r, e);
    let p = proyecto();
    for a in [p.reposo, p.encima, p.presionado] {
        assert_eq!((a.fondo, a.borde, a.flecha), (nada, nada, 0.0));
    }
    // El rango, una opción sin borde: sin caja en reposo, y encima y presionado, el fondo del 6 y del 16 %.
    for a in [s.reposo, s.encima, s.presionado] {
        assert_eq!((a.borde, a.flecha), (nada, 0.0));
    }
    assert_eq!(
        [s.reposo.fondo, s.encima.fondo, s.presionado.fondo],
        [nada, fade(tinta, FONDO_ENCIMA), fade(tinta, FONDO_PRESION)]
    );
    assert_eq!(
        [s.reposo.tinta, s.encima.tinta, s.presionado.tinta],
        [r, e, r]
    );
    assert_eq!(
        [p.reposo.tinta, p.encima.tinta, p.presionado.tinta],
        [nada; 3]
    );
    assert_eq!(
        [s.reposo.escala, s.encima.escala, s.presionado.escala],
        [1.0, 1.0, ENCOGE]
    );
    assert_eq!(
        [p.reposo.escala, p.encima.escala, p.presionado.escala],
        [1.0, 1.0, ENCOGE_RENGLON]
    );
}

#[test]
fn an_option_and_a_still_one_follow_the_mock() {
    look::poner_tema(Tema::hueso());
    let (tinta, apagado, suave, borde) =
        (look::tinta(), look::apagado(), look::suave(), look::borde());
    let nada = fade(tinta, 0.0);
    let en = |fondo: Color, borde: Color, letra: Color, escala: f32| Aspecto {
        fondo,
        borde,
        tinta: letra,
        escala,
        flecha: 0.0,
    };
    // Con borde: encima, el fondo al 6 %, el borde al 70 % y la letra de encima; presionada, el fondo al 16 %, el borde
    // en tinta, la letra de reposo, y se encoge.
    assert_eq!(
        opcion(borde, apagado, suave),
        Estilo {
            reposo: en(nada, borde, apagado, 1.0),
            encima: en(
                fade(tinta, FONDO_ENCIMA),
                fade(tinta, BORDE_ENCIMA),
                suave,
                1.0
            ),
            presionado: en(fade(tinta, FONDO_PRESION), tinta, apagado, ENCOGE),
        }
    );
    // Sin borde (alfa 0), no lo gana ni encima ni presionada.
    let sin = opcion(nada, apagado, suave);
    assert_eq!(
        [sin.reposo.borde, sin.encima.borde, sin.presionado.borde],
        [nada; 3]
    );
    assert_eq!(sin.encima.fondo, fade(tinta, FONDO_ENCIMA));
    // Lo elegido que no se enciende: encima, igual que en reposo; presionado, solo se encoge.
    let (f, b) = (look::terminal(1.0), look::linea_fuerte());
    let q = quieto(f, b, tinta);
    assert_eq!(q.reposo, en(f, b, tinta, 1.0));
    assert_eq!(q.encima, q.reposo);
    assert_eq!(q.presionado, en(f, b, tinta, ENCOGE));
}

#[test]
fn the_marks_light_on_hover_and_shrink_with_it() {
    look::poner_tema(Tema::hueso());
    let marca = Rectangle::new(Point::new(0.0, 10.0), Size::new(10.0, 10.0));
    let (reposo, encima) = (fade(look::tinta(), 0.3), look::tinta());
    let t0 = Instant::now();
    let fila = Tocable::new(iced::widget::space(), proyecto())
        .width(W)
        .height(H)
        .on_press(Some(Message::CloseLayer))
        .marcas(vec![marca], reposo, encima);
    let mut v = Viva::de(Element::new(fila), VENTANA);
    v.cuadro(t0, mouse::Cursor::Unavailable);
    let p = el_px(&v.pixeles(mouse::Cursor::Unavailable), (5.0, 15.0));
    assert!(is(p, tinta_al(0.3)), "{p:?}");
    v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
    v.cuadro(t0, ENCIMA);
    v.cuadro(t0 + MEDIO, ENCIMA);
    let p = el_px(&v.pixeles(ENCIMA), (5.0, 15.0));
    assert!(is(p, look::tinta()), "{p:?}");
    // Se dibujan con lo demás, encogidas sobre el centro: a la mitad, la marca de la orilla va de 25 a 30.
    let mitad = Tocable::new(iced::widget::space(), quieto_en(0.5))
        .width(W)
        .height(H)
        .on_press(Some(Message::CloseLayer))
        .marcas(vec![marca], encima, encima);
    let mut v = Viva::de(Element::new(mitad), VENTANA);
    let pixels = v.pixeles(mouse::Cursor::Unavailable);
    assert!(is(el_px(&pixels, (2.0, 15.0)), Color::BLACK));
    assert!(is(el_px(&pixels, (27.0, 15.0)), look::tinta()));
}

#[test]
fn hover_reaches_six_percent_in_medio() {
    let t0 = Instant::now();
    let mut v = Viva::de(Element::new(viva()), VENTANA);
    v.cuadro(t0, mouse::Cursor::Unavailable);
    v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
    v.cuadro(t0, ENCIMA);
    let medio = color_en(&v, t0 + ms(90)).fondo.a;
    assert!((medio - FONDO_ENCIMA * ease(0.5)).abs() < 1e-5, "{medio}");
    assert!((color_en(&v, t0 + MEDIO).fondo.a - FONDO_ENCIMA).abs() < 1e-5);
    // Y así se dibuja.
    v.cuadro(t0 + MEDIO, ENCIMA);
    let p = el_px(&v.pixeles(ENCIMA), FONDO);
    assert!(is(p, tinta_al(FONDO_ENCIMA)), "{p:?}");
}

#[test]
fn a_press_shrinks_in_rapido_and_returns_in_medio() {
    let t0 = Instant::now();
    let mut v = encendida(viva(), t0);
    let t1 = t0 + ms(500);
    v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
    v.cuadro(t1, ENCIMA);
    let medio = escala_en(&v, t1 + ms(60));
    assert!(
        (medio - (1.0 - (1.0 - ENCOGE_ICONO) * sale(0.5))).abs() < 1e-5,
        "{medio}"
    );
    assert!((escala_en(&v, t1 + RAPIDO) - ENCOGE_ICONO).abs() < 1e-5);
    // Asentado, su fondo al 16 %.
    v.cuadro(t1 + RAPIDO, ENCIMA);
    let p = el_px(&v.pixeles(ENCIMA), FONDO);
    assert!(is(p, tinta_al(FONDO_PRESION)), "{p:?}");
    // Al soltar también sale rápido y se asienta: a la mitad ya recorrió más de la mitad.
    let t2 = t1 + ms(300);
    v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), ENCIMA);
    v.cuadro(t2, ENCIMA);
    let vuelta = escala_en(&v, t2 + ms(90));
    assert!(
        (vuelta - (ENCOGE_ICONO + (1.0 - ENCOGE_ICONO) * sale(0.5))).abs() < 1e-5,
        "{vuelta}"
    );
    assert!(vuelta > (1.0 + ENCOGE_ICONO) / 2.0, "{vuelta}");
    assert!((escala_en(&v, t2 + MEDIO) - 1.0).abs() < 1e-5);
    assert!(
        matches!(v.mensajes.as_slice(), [Message::CloseLayer]),
        "{:?}",
        v.mensajes
    );
}

#[test]
fn the_shrink_is_drawn_about_the_center() {
    let t0 = Instant::now();
    let mut v = encendida(viva(), t0);
    v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
    v.cuadro(t0 + ms(500), ENCIMA);
    v.cuadro(t0 + ms(800), ENCIMA);
    let pixels = v.pixeles(ENCIMA);
    // Encogido a 0.94 sobre su centro: el borde se corre 100 × 0.06 / 2 = 3 px hacia adentro.
    assert_eq!(columna(&pixels, 0.0), 0);
    assert!(columna(&pixels, 3.0) > 400, "{}", columna(&pixels, 3.0));
    // Donde se recibe el clic no se encoge: en la esquina, fuera de lo dibujado, sigue presionado, con mano, y al
    // soltar ahí cierra; y otro apretar en la esquina también es suyo.
    let esquina = Point::new(1.0, 1.0);
    let en_esquina = mouse::Cursor::Available(esquina);
    v.raton(mouse::Event::CursorMoved { position: esquina }, en_esquina);
    v.cuadro(t0 + ms(900), en_esquina);
    let pixels = v.pixeles(en_esquina);
    assert_eq!(columna(&pixels, 0.0), 0);
    assert!(columna(&pixels, 3.0) > 400, "{}", columna(&pixels, 3.0));
    assert_eq!(mano(&v, en_esquina), mouse::Interaction::Pointer);
    v.raton(
        mouse::Event::ButtonReleased(mouse::Button::Left),
        en_esquina,
    );
    assert!(
        matches!(v.mensajes.as_slice(), [Message::CloseLayer]),
        "{:?}",
        v.mensajes
    );
    let (_, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), en_esquina);
    assert_eq!(status, Status::Captured);
}

#[test]
fn at_rest_it_asks_for_no_frames() {
    let t0 = Instant::now();
    let mut v = Viva::de(Element::new(viva()), VENTANA);
    assert_eq!(v.cuadro(t0, FUERA).0, RedrawRequest::Wait);
    assert_eq!(
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA)
            .0,
        RedrawRequest::NextFrame
    );
    assert_eq!(v.cuadro(t0, ENCIMA).0, RedrawRequest::NextFrame);
    assert_eq!(v.cuadro(t0 + ms(90), ENCIMA).0, RedrawRequest::NextFrame);
    // Asentado encima, ni un cuadro más ni el puntero quieto piden nada.
    assert_eq!(v.cuadro(t0 + MEDIO, ENCIMA).0, RedrawRequest::Wait);
    assert_eq!(v.cuadro(t0 + ms(400), ENCIMA).0, RedrawRequest::Wait);
    assert_eq!(
        v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA)
            .0,
        RedrawRequest::Wait
    );
    // Al salir se mueve, y asentado afuera tampoco pide nada.
    let afuera = Point::new(150.0, 45.0);
    assert_eq!(
        v.raton(mouse::Event::CursorMoved { position: afuera }, FUERA)
            .0,
        RedrawRequest::NextFrame
    );
    let t1 = t0 + ms(500);
    assert_eq!(v.cuadro(t1, FUERA).0, RedrawRequest::NextFrame);
    assert_eq!(v.cuadro(t1 + MEDIO, FUERA).0, RedrawRequest::Wait);
    assert_eq!(v.cuadro(t1 + ms(400), FUERA).0, RedrawRequest::Wait);
    assert_eq!(
        v.raton(mouse::Event::CursorMoved { position: afuera }, FUERA)
            .0,
        RedrawRequest::Wait
    );
}

#[test]
fn going_inert_returns_to_rest_without_a_jump() {
    let t0 = Instant::now();
    let mut v = encendida(viva(), t0);
    v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
    let t1 = t0 + ms(500);
    v.cuadro(t1, ENCIMA);
    v.cuadro(t1 + RAPIDO, ENCIMA);
    let presionada = el_px(&v.pixeles(ENCIMA), FONDO);
    // Su clic cerró la hoja: la vista se vuelve a armar con el mismo árbol, ya inerte.
    v.element = Element::new(viva().inerte(true));
    v.tree.diff(v.element.as_widget());
    let t2 = t0 + ms(800);
    assert_eq!(v.cuadro(t2, ENCIMA).0, RedrawRequest::NextFrame);
    // A la mitad, entre presionado y reposo, en la escala y en lo dibujado.
    let medio = t2 + ms(90);
    assert_eq!(v.cuadro(medio, ENCIMA).0, RedrawRequest::NextFrame);
    let escala = escala_en(&v, medio);
    assert!(ENCOGE_ICONO < escala && escala < 1.0, "{escala}");
    let fondo = color_en(&v, medio).fondo.a;
    assert!(0.0 < fondo && fondo < FONDO_PRESION, "{fondo}");
    let p = el_px(&v.pixeles(ENCIMA), FONDO);
    assert!(
        0 < suma(p) && suma(p) < suma(presionada),
        "{p:?} {presionada:?}"
    );
    // Al final, en reposo y sin pedir cuadros: como uno que nunca se tocó.
    assert_eq!(v.cuadro(t2 + MEDIO, ENCIMA).0, RedrawRequest::Wait);
    assert_eq!(pulso(&v).en(t2 + MEDIO), (0.0, 0.0));
    assert_eq!(pulso(&v).encogido(t2 + MEDIO), 0.0);
    let quieta = v.pixeles(ENCIMA);
    let mut nueva = Viva::de(Element::new(viva()), VENTANA);
    assert!(quieta == nueva.pixeles(mouse::Cursor::Unavailable));
    assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
}

#[test]
fn with_reduce_motion_it_arrives_on_the_first_frame() {
    let t0 = Instant::now();
    let mut v = Viva::de(Element::new(viva().reducir(true)), VENTANA);
    v.cuadro(t0, mouse::Cursor::Unavailable);
    v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
    assert_eq!(v.cuadro(t0, ENCIMA).0, RedrawRequest::Wait);
    assert!((color_en(&v, t0).fondo.a - FONDO_ENCIMA).abs() < 1e-5);
    let p = el_px(&v.pixeles(ENCIMA), FONDO);
    assert!(is(p, tinta_al(FONDO_ENCIMA)), "{p:?}");
}

#[test]
fn without_on_press_it_is_off() {
    let mut v = Viva::de(Element::new(equis()), VENTANA);
    assert_eq!(mano(&v, ENCIMA), mouse::Interaction::default());
    v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
    let (_, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
    assert_eq!(status, Status::Ignored);
    let apagada = columna(&v.pixeles(ENCIMA), 0.0);
    let mut vivo = Viva::de(Element::new(viva()), VENTANA);
    let viva = columna(&vivo.pixeles(mouse::Cursor::Unavailable), 0.0);
    assert!(
        f64::from(apagada) <= 0.45 * f64::from(viva),
        "{apagada} {viva}"
    );
}

#[test]
fn an_inert_one_looks_alive_but_does_nothing() {
    let t0 = Instant::now();
    let mut v = Viva::de(Element::new(viva().inerte(true)), VENTANA);
    v.cuadro(t0, ENCIMA);
    v.raton(mouse::Event::CursorMoved { position: CENTRO }, ENCIMA);
    let (r, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
    assert_eq!((r, status), (RedrawRequest::Wait, Status::Ignored));
    v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), ENCIMA);
    v.cuadro(t0 + MEDIO, ENCIMA);
    assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    assert_eq!(mano(&v, ENCIMA), mouse::Interaction::default());
    let inerte = v.pixeles(ENCIMA);
    let mut vivo = Viva::de(Element::new(viva()), VENTANA);
    assert!(inerte == vivo.pixeles(mouse::Cursor::Unavailable));
}

#[test]
fn an_inert_disabled_one_stays_at_forty() {
    let mut v = Viva::de(Element::new(equis().inerte(true)), VENTANA);
    let mut apagado = Viva::de(Element::new(equis()), VENTANA);
    let mut vivo = Viva::de(Element::new(viva()), VENTANA);
    let inerte = v.pixeles(mouse::Cursor::Unavailable);
    assert!(inerte == apagado.pixeles(mouse::Cursor::Unavailable));
    assert!(inerte != vivo.pixeles(mouse::Cursor::Unavailable));
}

#[test]
fn dragging_out_and_releasing_does_not_click() {
    let t0 = Instant::now();
    let mut v = encendida(viva(), t0);
    v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
    v.cuadro(t0 + ms(300), ENCIMA);
    let t1 = t0 + ms(500);
    assert_eq!(pulso(&v).en(t1), (1.0, 1.0));
    v.raton(
        mouse::Event::CursorMoved {
            position: Point::new(150.0, 45.0),
        },
        FUERA,
    );
    v.cuadro(t1, FUERA);
    v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), FUERA);
    v.cuadro(t1 + ms(10), FUERA);
    assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    assert_eq!(pulso(&v).en(t1 + MEDIO), (0.0, 0.0));
}

#[test]
fn leaving_the_window_turns_it_off() {
    let t0 = Instant::now();
    let mut v = encendida(viva(), t0);
    let t1 = t0 + ms(500);
    assert_eq!(pulso(&v).en(t1).0, 1.0);
    v.cuadro(t1, mouse::Cursor::Unavailable);
    assert_eq!(pulso(&v).en(t1 + MEDIO).0, 0.0);
}

#[test]
fn a_quick_tap_does_not_jump() {
    let t0 = Instant::now();
    let mut v = encendida(viva(), t0);
    let t1 = t0 + ms(500);
    v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), ENCIMA);
    v.cuadro(t1, ENCIMA);
    let suelta = t1 + ms(30);
    let antes = escala_en(&v, suelta);
    assert!(ENCOGE_ICONO < antes && antes < 1.0, "{antes}");
    v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), ENCIMA);
    v.cuadro(suelta, ENCIMA);
    let despues = escala_en(&v, suelta);
    assert!((antes - despues).abs() < 1e-5, "{antes} {despues}");
}

#[test]
fn the_sheet_fade_reaches_the_button() {
    let t0 = Instant::now();
    let mut v = encendida(viva().alfa(0.5), t0);
    let p = el_px(&v.pixeles(ENCIMA), FONDO);
    // A la mitad de su hoja: ni al 6 % entero ni sin fondo.
    assert!(is(p, tinta_al(0.5 * FONDO_ENCIMA)), "{p:?}");
    assert!(
        !is(p, tinta_al(FONDO_ENCIMA)) && !is(p, Color::BLACK),
        "{p:?}"
    );
}

#[test]
fn the_pointer_shows_only_where_it_acts() {
    let v = Viva::de(Element::new(viva()), VENTANA);
    assert_eq!(mano(&v, ENCIMA), mouse::Interaction::Pointer);
    assert_eq!(mano(&v, FUERA), mouse::Interaction::default());
}

#[test]
fn the_ficha_x_follows_the_mock() {
    use crate::look::{INK, MUTED, SOFT_INK};
    look::poner_tema(Tema::hueso());
    let c = cruz(MUTED);
    assert_eq!(c.reposo.tinta, MUTED);
    assert_eq!(c.encima.tinta, INK);
    assert_eq!(
        (c.presionado.tinta, c.presionado.escala),
        (SOFT_INK, ENCOGE_ICONO)
    );
    for a in [c.reposo, c.encima, c.presionado] {
        assert_eq!((a.fondo.a, a.borde.a), (0.0, 0.0), "sin caja");
        assert_eq!(a.flecha, 0.0);
    }
    assert_eq!([c.reposo.escala, c.encima.escala], [1.0, 1.0]);
}

#[test]
fn an_icon_follows_the_mock() {
    look::poner_tema(Tema::hueso());
    let (tinta, nada) = (look::tinta(), super::nada());
    let i = icono();
    // En reposo, tenue como la × de las fichas (H11); encima, en tinta; presionado, en `suave`.
    assert_eq!(
        [i.reposo.tinta, i.encima.tinta, i.presionado.tinta],
        [look::tenue(), tinta, look::suave()]
    );
    assert_eq!(
        [i.reposo.fondo, i.encima.fondo, i.presionado.fondo],
        [nada, fade(tinta, FONDO_ENCIMA), fade(tinta, FONDO_PRESION)]
    );
    assert_eq!(
        [i.reposo.borde, i.encima.borde, i.presionado.borde],
        [nada; 3]
    );
    assert_eq!(
        [i.reposo.escala, i.encima.escala, i.presionado.escala],
        [1.0, 1.0, ENCOGE_ICONO]
    );
    assert_eq!(
        [i.reposo.flecha, i.encima.flecha, i.presionado.flecha],
        [0.0; 3]
    );
}

#[test]
fn the_ficha_x_asks_for_no_border_and_rests_with_wait() {
    use crate::look::MUTED;
    look::poner_tema(Tema::hueso());
    let c = cruz(MUTED);
    for a in [c.reposo, c.encima, c.presionado] {
        assert_eq!(borde_de(a.borde, 0.0).width, 0.0);
    }
    let x = Tocable::new(container(letra("×")).center(Fill), c)
        .width(W)
        .height(H)
        .on_press(Some(Message::CloseTab(7)));
    let t0 = Instant::now();
    let mut v = encendida(x, t0);
    // Asentada encima, no pide cuadros.
    assert_eq!(v.cuadro(t0 + MEDIO, ENCIMA).0, RedrawRequest::Wait);
    // Al salir se mueve, y asentada afuera tampoco pide nada.
    let afuera = Point::new(150.0, 45.0);
    v.raton(mouse::Event::CursorMoved { position: afuera }, FUERA);
    let t1 = t0 + ms(500);
    assert_eq!(v.cuadro(t1, FUERA).0, RedrawRequest::NextFrame);
    assert_eq!(v.cuadro(t1 + MEDIO, FUERA).0, RedrawRequest::Wait);
}

/// Una pestaña del riel de Ajustes de `W` × `H`: `op()` y, elegida (`si`), `pastilla()`.
fn pestana<'a>(si: bool) -> Tocable<'a> {
    look::poner_tema(Tema::hueso());
    Tocable::new(container(letra("Temas")).center(Fill), op())
        .elegida(pastilla(), si)
        .width(W)
        .height(H)
        .on_press(Some(Message::AjustesElegir(5)))
}

/// La vista de `v` se vuelve a armar con el mismo árbol, ahora con `t`: como la app tras un mensaje.
fn rearma<'a>(v: &mut Viva<'a>, t: Tocable<'a>) {
    v.element = Element::new(t);
    v.tree.diff(v.element.as_widget());
}

#[test]
fn a_chosen_one_crosses_in_medio() {
    let t0 = Instant::now();
    let mut v = Viva::de(Element::new(pestana(false)), VENTANA);
    assert_eq!(v.cuadro(t0, FUERA).0, RedrawRequest::Wait);
    rearma(&mut v, pestana(true));
    // Cualquier evento que la vea elegida pide el cuadro que arranca el cruce.
    let afuera = Point::new(150.0, 45.0);
    assert_eq!(
        v.raton(mouse::Event::CursorMoved { position: afuera }, FUERA)
            .0,
        RedrawRequest::NextFrame
    );
    assert_eq!(v.cuadro(t0, FUERA).0, RedrawRequest::NextFrame);
    let (de, a) = (op().reposo.fondo, pastilla().reposo.fondo);
    let medio = aspecto_en(&v, t0 + MEDIO / 2, op(), pastilla()).fondo;
    assert!(de.a < medio.a && medio.a < a.a, "{medio:?}");
    assert!((medio.a - ease(0.5)).abs() < 1e-5, "{medio:?}");
    assert_eq!(v.cuadro(t0 + MEDIO / 2, FUERA).0, RedrawRequest::NextFrame);
    let p = el_px(&v.pixeles(FUERA), FONDO);
    assert!(!is(p, Color::BLACK) && !is(p, tinta_al(1.0)), "{p:?}");
    // En `MEDIO` llega, y quieto no pide más cuadros.
    assert_eq!(
        aspecto_en(&v, t0 + MEDIO, op(), pastilla()),
        pastilla().reposo
    );
    assert_eq!(v.cuadro(t0 + MEDIO, FUERA).0, RedrawRequest::Wait);
    let p = el_px(&v.pixeles(FUERA), FONDO);
    assert!(is(p, tinta_al(1.0)), "{p:?}");
    assert_eq!(v.cuadro(t0 + ms(500), FUERA).0, RedrawRequest::Wait);
}

#[test]
fn born_chosen_it_does_not_cross() {
    let t0 = Instant::now();
    let mut v = Viva::de(Element::new(pestana(true)), VENTANA);
    assert_eq!(v.cuadro(t0, FUERA).0, RedrawRequest::Wait);
    assert_eq!(aspecto_en(&v, t0, op(), pastilla()), pastilla().reposo);
    let p = el_px(&v.pixeles(FUERA), FONDO);
    assert!(is(p, tinta_al(1.0)), "{p:?}");
    // Elegida no se apaga ni deja de responder.
    assert_eq!(mano(&v, ENCIMA), mouse::Interaction::Pointer);
}

#[test]
fn with_reduce_motion_the_choice_arrives_at_once() {
    let t0 = Instant::now();
    let mut v = Viva::de(Element::new(pestana(false).reducir(true)), VENTANA);
    v.cuadro(t0, FUERA);
    rearma(&mut v, pestana(true).reducir(true));
    assert_eq!(v.cuadro(t0, FUERA).0, RedrawRequest::Wait);
    assert_eq!(aspecto_en(&v, t0, op(), pastilla()), pastilla().reposo);
    let p = el_px(&v.pixeles(FUERA), FONDO);
    assert!(is(p, tinta_al(1.0)), "{p:?}");
}

#[test]
fn the_pill_follows_the_mock() {
    look::poner_tema(Tema::hueso());
    let (tinta, suave, claro, negro) = (look::tinta(), look::suave(), look::claro(), look::negro());
    let nada = fade(tinta, 0.0);
    let lleno = |c: Color, escala: f32| Aspecto {
        fondo: c,
        borde: nada,
        tinta: negro,
        escala,
        flecha: 0.0,
    };
    assert_eq!(
        pastilla(),
        Estilo {
            reposo: lleno(tinta, 1.0),
            encima: lleno(claro, 1.0),
            presionado: lleno(claro, ENCOGE),
        }
    );
    let sin_caja = |fondo: Color, tinta: Color, escala: f32| Aspecto {
        fondo,
        borde: nada,
        tinta,
        escala,
        flecha: 0.0,
    };
    assert_eq!(
        op(),
        Estilo {
            reposo: sin_caja(nada, suave, 1.0),
            encima: sin_caja(fade(tinta, FONDO_ENCIMA), tinta, 1.0),
            presionado: sin_caja(fade(tinta, FONDO_PRESION), suave, ENCOGE),
        }
    );
}

#[test]
fn con_flecha_and_encoge_touch_only_their_field() {
    look::poner_tema(Tema::hueso());
    let r = renglon(look::suave(), look::tinta());
    let f = r.con_flecha();
    assert_eq!([f.encima.flecha, f.presionado.flecha], [FLECHA_PX; 2]);
    assert_eq!(
        Estilo {
            reposo: r.reposo,
            encima: Aspecto {
                flecha: r.encima.flecha,
                ..f.encima
            },
            presionado: Aspecto {
                flecha: r.presionado.flecha,
                ..f.presionado
            },
        },
        r
    );
    assert_eq!(f.reposo, r.reposo);
    let e = r.encoge(ENCOGE);
    assert_eq!(e.presionado.escala, ENCOGE);
    assert_eq!(
        Estilo {
            presionado: Aspecto {
                escala: r.presionado.escala,
                ..e.presionado
            },
            ..e
        },
        r
    );
}

/// Donde se dibuja una fila de `Tocable` de `W` × `H`, a `LEJOS` de la orilla (el anillo cabe) y a `ENTRE` uno de otro.
const FILA: Size = Size::new(360.0, 50.0);
const LEJOS: f32 = 10.0;
const ENTRE: f32 = 20.0;
const SIN_PUNTERO: mouse::Cursor = mouse::Cursor::Unavailable;

/// Un secundario de `W` × `H` que manda `AjustesElegir(n)`.
fn boton<'a>(n: usize) -> Tocable<'a> {
    look::poner_tema(Tema::hueso());
    Tocable::new(container(letra("ir")).center(Fill), secundario())
        .width(W)
        .height(H)
        .on_press(Some(Message::AjustesElegir(n)))
}

fn en_fila<'a>(piezas: Vec<Tocable<'a>>) -> Element<'a, Message> {
    iced::widget::Row::with_children(piezas.into_iter().map(Element::new))
        .spacing(ENTRE)
        .padding(LEJOS)
        .into()
}

fn fila<'a>(piezas: Vec<Tocable<'a>>) -> Viva<'a> {
    Viva::de(en_fila(piezas), FILA)
}

/// La fila de `v` se vuelve a armar con el mismo árbol y el mismo lugar: como la app tras un mensaje.
fn rearma_fila<'a>(v: &mut Viva<'a>, piezas: Vec<Tocable<'a>>) {
    v.element = en_fila(piezas);
    v.tree.diff(v.element.as_widget());
}

/// El `Pulso` de la pieza `i` de la fila.
fn pulso_de<'b>(v: &'b Viva<'_>, i: usize) -> &'b Pulso {
    v.tree.children[i].state.downcast_ref::<Pulso>()
}

/// Dónde empieza la pieza `i` de la fila.
fn x_de(i: usize) -> f32 {
    LEJOS + (W + ENTRE) * i as f32
}

/// El px de la columna `x`, a media altura de la fila.
fn a_media_altura(pixels: &[u8], x: f32) -> [u8; 3] {
    px(pixels, FILA.width, x, LEJOS + H / 2.0)
}

/// Si `p` es `c`, salvo ±8.
fn casi(p: [u8; 3], c: Color) -> bool {
    let [r, g, b, _] = c.into_rgba8();
    p.iter().zip([r, g, b]).all(|(&a, b)| a.abs_diff(b) <= 8)
}

/// Si la columna `x` lleva el anillo, en tinta.
fn anillo_en(pixels: &[u8], x: f32) -> bool {
    casi(a_media_altura(pixels, x), look::tinta())
}

/// Si en la columna `x` no hay nada: el negro de la captura.
fn vacio_en(pixels: &[u8], x: f32) -> bool {
    a_media_altura(pixels, x) == [0, 0, 0]
}

/// Cuáles piezas de la fila llevan el anillo a su izquierda.
fn con_anillo(pixels: &[u8], n: usize) -> Vec<usize> {
    (0..n)
        .filter(|&i| anillo_en(pixels, x_de(i) - FOCO_HUECO - FOCO_ANCHO))
        .collect()
}

/// Tab (o ⇧Tab, con `atras`) dentro de `v`.
fn tab(v: &mut Viva<'_>, atras: bool) {
    v.opera(&mut rodea::<()>(atras));
}

/// La pieza con el foco, según `count()`.
fn enfocada(v: &mut Viva<'_>) -> Option<usize> {
    v.opera(&mut count()).and_then(|c| c.focused)
}

fn tecla(key: Key, code: Code, modifiers: Modifiers, text: Option<&str>) -> Event {
    Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: keyboard::Location::Standard,
        modifiers,
        text: text.map(Into::into),
        repeat: false,
    })
}

fn suelta(key: Key, code: Code) -> Event {
    Event::Keyboard(keyboard::Event::KeyReleased {
        key: key.clone(),
        modified_key: key,
        physical_key: Physical::Code(code),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
    })
}

fn enter() -> (Key, Code) {
    (Key::Named(Named::Enter), Code::Enter)
}

#[test]
fn tab_puts_the_ring_two_px_out() {
    let mut v = fila(vec![boton(0), boton(1)]);
    let x = x_de(0);
    assert!(vacio_en(&v.pixeles(SIN_PUNTERO), x - 3.0));
    tab(&mut v, false);
    assert_eq!(enfocada(&mut v), Some(0));
    let p = v.pixeles(SIN_PUNTERO);
    // Por fuera: 1 px de tinta a 2 px del borde, a cada lado; el hueco queda vacío.
    assert!(anillo_en(&p, x - 3.0), "{:?}", a_media_altura(&p, x - 3.0));
    assert!(vacio_en(&p, x - 2.0) && vacio_en(&p, x - 1.0));
    assert!(
        anillo_en(&p, x + W + 2.0),
        "{:?}",
        a_media_altura(&p, x + W + 2.0)
    );
    assert!(vacio_en(&p, x + W) && vacio_en(&p, x + W + 1.0));
    assert!(casi(
        px(&p, FILA.width, x + W / 2.0, LEJOS - 3.0),
        look::tinta()
    ));
    // La otra no lo lleva.
    assert_eq!(con_anillo(&p, 2), [0]);
}

#[test]
fn rodea_wraps_both_ways() {
    let mut v = fila(vec![boton(0), boton(1), boton(2)]);
    let vistas: Vec<_> = (0..4)
        .map(|_| {
            tab(&mut v, false);
            enfocada(&mut v)
        })
        .collect();
    assert_eq!(vistas, [Some(0), Some(1), Some(2), Some(0)]);
    // De la primera, hacia atrás, a la última; y un solo anillo.
    tab(&mut v, true);
    assert_eq!(enfocada(&mut v), Some(2));
    assert_eq!(con_anillo(&v.pixeles(SIN_PUNTERO), 3), [2]);
    // Sin foco, hacia atrás empieza por la última.
    let mut v = fila(vec![boton(0), boton(1), boton(2)]);
    tab(&mut v, true);
    assert_eq!(enfocada(&mut v), Some(2));
}

#[test]
fn off_and_inert_ones_are_not_focusable() {
    let mut v = fila(vec![
        boton(0).on_press(None),
        boton(1),
        boton(2).inerte(true),
    ]);
    assert_eq!(v.opera(&mut count()).map(|c| c.total), Some(1));
    tab(&mut v, false);
    tab(&mut v, false);
    assert_eq!(enfocada(&mut v), Some(0));
    assert_eq!(con_anillo(&v.pixeles(SIN_PUNTERO), 3), [1]);
}

#[test]
fn enter_and_space_press_the_focused_one() {
    let teclas = [
        (Key::Named(Named::Enter), Code::Enter, None),
        (Key::Named(Named::Space), Code::Space, Some(" ")),
        (Key::Character(" ".into()), Code::Space, Some(" ")),
    ];
    for (key, code, text) in teclas {
        let t0 = Instant::now();
        let mut v = fila(vec![boton(0)]);
        v.cuadro(t0, SIN_PUNTERO);
        tab(&mut v, false);
        let (pide, status) = v.manda(
            tecla(key.clone(), code, Modifiers::empty(), text),
            SIN_PUNTERO,
        );
        assert_eq!(status, Status::Captured, "{key:?}");
        assert_eq!(pide, RedrawRequest::NextFrame);
        // Presionado como con el ratón, aunque el puntero no esté encima: a `RAPIDO` ya se encogió a `ENCOGE`.
        let t1 = t0 + ms(500);
        v.cuadro(t1, SIN_PUNTERO);
        assert_eq!(pulso_de(&v, 0).presionado.destino(), 1.0);
        let encogido = pulso_de(&v, 0).encogido(t1 + RAPIDO);
        assert!((secundario().en(0.0, encogido).escala - ENCOGE).abs() < 1e-5);
        // Un cuadro o el puntero que se mueve no lo sueltan.
        v.raton(
            mouse::Event::CursorMoved {
                position: Point::new(5.0, 45.0),
            },
            mouse::Cursor::Available(Point::new(5.0, 45.0)),
        );
        v.cuadro(t1 + RAPIDO, SIN_PUNTERO);
        assert_eq!(pulso_de(&v, 0).presionado.destino(), 1.0);
        assert!(v.mensajes.is_empty());
        // Al soltar la tecla manda, una vez, y vuelve en `MEDIO`.
        let (_, status) = v.manda(suelta(key.clone(), code), SIN_PUNTERO);
        assert_eq!(status, Status::Captured);
        assert!(
            matches!(v.mensajes.as_slice(), [Message::AjustesElegir(0)]),
            "{:?}",
            v.mensajes
        );
        let t2 = t1 + ms(500);
        v.cuadro(t2, SIN_PUNTERO);
        assert!(pulso_de(&v, 0).encogido(t2 + MEDIO / 2) < 1.0 - 1e-3);
        assert_eq!(pulso_de(&v, 0).encogido(t2 + MEDIO), 0.0);
        let (_, status) = v.manda(suelta(key.clone(), code), SIN_PUNTERO);
        assert_eq!(status, Status::Ignored);
        assert_eq!(v.mensajes.len(), 1);
    }
    // Sin foco, o con un modificador, Enter no es suyo.
    let mut v = fila(vec![boton(0)]);
    let (key, code) = enter();
    let (_, status) = v.manda(
        tecla(key.clone(), code, Modifiers::empty(), None),
        SIN_PUNTERO,
    );
    assert_eq!(status, Status::Ignored);
    v.manda(suelta(key.clone(), code), SIN_PUNTERO);
    tab(&mut v, false);
    let (_, status) = v.manda(tecla(key.clone(), code, Modifiers::LOGO, None), SIN_PUNTERO);
    assert_eq!(status, Status::Ignored);
    v.manda(suelta(key, code), SIN_PUNTERO);
    assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
}

#[test]
fn one_without_space_is_pressed_only_with_enter() {
    // El renglón de un vistazo: el espacio sigue a la terminal y no lo aprieta; Enter, sí.
    for key in [Key::Named(Named::Space), Key::Character(" ".into())] {
        let mut v = fila(vec![boton(0).sin_espacio(true)]);
        tab(&mut v, false);
        let (_, status) = v.manda(
            tecla(key.clone(), Code::Space, Modifiers::empty(), Some(" ")),
            SIN_PUNTERO,
        );
        assert_eq!(status, Status::Ignored, "{key:?}");
        assert_eq!(pulso_de(&v, 0).presionado.destino(), 0.0);
        let (_, status) = v.manda(suelta(key.clone(), Code::Space), SIN_PUNTERO);
        assert_eq!(status, Status::Ignored, "{key:?}");
        assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
        let (key, code) = enter();
        let (_, status) = v.manda(
            tecla(key.clone(), code, Modifiers::empty(), None),
            SIN_PUNTERO,
        );
        assert_eq!(status, Status::Captured);
        v.manda(suelta(key, code), SIN_PUNTERO);
        assert!(
            matches!(v.mensajes.as_slice(), [Message::AjustesElegir(0)]),
            "{:?}",
            v.mensajes
        );
    }
}

#[test]
fn a_click_puts_the_ring_away() {
    let mut v = fila(vec![boton(0), boton(1)]);
    tab(&mut v, false);
    // Un clic afuera: el anillo se va, sin quedarse con el evento.
    let afuera = mouse::Cursor::Available(Point::new(5.0, 45.0));
    let (pide, status) = v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), afuera);
    assert_eq!(status, Status::Ignored);
    assert_eq!(pide, RedrawRequest::NextFrame);
    assert_eq!(enfocada(&mut v), None);
    assert!(con_anillo(&v.pixeles(afuera), 2).is_empty());
    v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), afuera);
    // El siguiente Tab empieza por la primera.
    tab(&mut v, false);
    assert_eq!(enfocada(&mut v), Some(0));
    // Un clic en otra pieza, o con otro botón, también.
    let en_1 = Point::new(x_de(1) + W / 2.0, LEJOS + H / 2.0);
    let sobre_1 = mouse::Cursor::Available(en_1);
    v.raton(mouse::Event::CursorMoved { position: en_1 }, sobre_1);
    v.raton(mouse::Event::ButtonPressed(mouse::Button::Left), sobre_1);
    v.raton(mouse::Event::ButtonReleased(mouse::Button::Left), sobre_1);
    assert_eq!(enfocada(&mut v), None);
    assert!(matches!(v.mensajes.as_slice(), [Message::AjustesElegir(1)]));
    tab(&mut v, false);
    v.raton(mouse::Event::ButtonPressed(mouse::Button::Right), afuera);
    assert_eq!(enfocada(&mut v), None);
    // Y un dedo, como un clic.
    tab(&mut v, false);
    let dedo = iced::touch::Event::FingerPressed {
        id: iced::touch::Finger(0),
        position: Point::new(5.0, 45.0),
    };
    let (_, status) = v.manda(Event::Touch(dedo), afuera);
    assert_eq!(status, Status::Ignored);
    assert_eq!(enfocada(&mut v), None);
}

#[test]
fn the_ring_asks_for_no_frames_and_does_not_shrink() {
    let t0 = Instant::now();
    let mut v = fila(vec![boton(0)]);
    assert_eq!(v.cuadro(t0, SIN_PUNTERO).0, RedrawRequest::Wait);
    tab(&mut v, false);
    assert_eq!(v.cuadro(t0 + ms(10), SIN_PUNTERO).0, RedrawRequest::Wait);
    assert_eq!(v.cuadro(t0 + ms(500), SIN_PUNTERO).0, RedrawRequest::Wait);
    // Presionada con Enter, a `RAPIDO` la pieza se encoge y el anillo no.
    let (key, code) = enter();
    v.manda(tecla(key, code, Modifiers::empty(), None), SIN_PUNTERO);
    let t1 = t0 + ms(600);
    v.cuadro(t1, SIN_PUNTERO);
    v.cuadro(t1 + RAPIDO, SIN_PUNTERO);
    let p = v.pixeles(SIN_PUNTERO);
    let x = x_de(0);
    assert!(anillo_en(&p, x - 3.0), "{:?}", a_media_altura(&p, x - 3.0));
    assert!(vacio_en(&p, x - 2.0) && vacio_en(&p, x - 4.0));
    assert!(anillo_en(&p, x + W + 2.0));
}

#[test]
fn the_ring_goes_over_a_filled_neighbour() {
    look::poner_tema(Tema::hueso());
    let rojo = Color::from_rgb(1.0, 0.0, 0.0);
    let vecino = container(letra(""))
        .width(20.0)
        .height(H)
        .style(move |_| container::Style::default().background(rojo));
    let fila_con_vecino = iced::widget::row![Element::new(boton(0)), vecino]
        .spacing(1.0)
        .padding(LEJOS);
    let mut v = Viva::de(fila_con_vecino.into(), FILA);
    tab(&mut v, false);
    let p = v.pixeles(SIN_PUNTERO);
    // El vecino empieza 1 px después de la pieza: el anillo, a 2 px, cae sobre él y se ve encima.
    let x = x_de(0) + W;
    assert!(anillo_en(&p, x + 2.0), "{:?}", a_media_altura(&p, x + 2.0));
    assert!(casi(a_media_altura(&p, x + 4.0), rojo));
}

#[test]
fn an_off_one_loses_its_focus() {
    let t0 = Instant::now();
    let mut v = fila(vec![boton(0)]);
    tab(&mut v, false);
    rearma_fila(&mut v, vec![boton(0).on_press(None)]);
    v.cuadro(t0, SIN_PUNTERO);
    assert!(!pulso_de(&v, 0).foco);
    assert!(con_anillo(&v.pixeles(SIN_PUNTERO), 1).is_empty());
    rearma_fila(&mut v, vec![boton(0)]);
    v.cuadro(t0 + ms(10), SIN_PUNTERO);
    assert_eq!(enfocada(&mut v), None);
}

#[test]
fn an_inert_one_keeps_its_ring_until_it_answers_again() {
    let t0 = Instant::now();
    let mut v = fila(vec![boton(0)]);
    tab(&mut v, false);
    // Su hoja se va: el anillo se funde con ella.
    rearma_fila(&mut v, vec![boton(0).inerte(true).alfa(0.5)]);
    v.cuadro(t0, SIN_PUNTERO);
    let p = v.pixeles(SIN_PUNTERO);
    let x = x_de(0) - 3.0;
    assert!(
        casi(a_media_altura(&p, x), tinta_al(0.5)),
        "{:?}",
        a_media_altura(&p, x)
    );
    // Vuelve a abrirse antes de irse del todo, sobre el mismo árbol: nace sin foco.
    rearma_fila(&mut v, vec![boton(0)]);
    v.cuadro(t0 + ms(10), SIN_PUNTERO);
    assert_eq!(enfocada(&mut v), None);
    assert!(vacio_en(&v.pixeles(SIN_PUNTERO), x));
}

#[test]
fn with_no_radius_the_ring_is_square() {
    let mut v = fila(vec![boton(0)]);
    tab(&mut v, false);
    let p = v.pixeles(SIN_PUNTERO);
    // Las cuatro esquinas de afuera del anillo llevan tinta, como un `outline` sobre una caja sin `border-radius`. El
    // renderer de pruebas (tiny-skia) traza la línea de 1 px y deja sus esquinas al 75 %; con esquinas redondeadas no
    // llegaban ni al 5 %.
    let [r, g, b, _] = look::tinta().into_rgba8();
    let tinta = suma([r, g, b]);
    let (x0, y0) = (x_de(0) - 3.0, LEJOS - 3.0);
    let (x1, y1) = (x_de(0) + W + 2.0, LEJOS + H + 2.0);
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let esquina = px(&p, FILA.width, x, y);
        assert!(suma(esquina) * 10 >= tinta * 7, "{x},{y}: {esquina:?}");
    }
}

#[test]
fn a_ring_on_a_fractional_edge_is_not_cut() {
    // La pieza empieza en 10.6: la orilla de afuera del anillo cae en 7.6, a media columna. La ventana corta el anillo
    // por la derecha, y el renderer lo recorta entonces con una máscara sin suavizar: sin el px de más
    // (`expand(1.0)`), la columna 7 quedaría negra.
    let ventana = Size::new(112.0, FILA.height);
    let pieza = iced::widget::Row::with_children([Element::new(boton(0))]).padding(Padding {
        left: 10.6,
        top: 10.6,
        ..Padding::ZERO
    });
    let mut v = Viva::de(pieza.into(), ventana);
    tab(&mut v, false);
    let p = v.pixeles(SIN_PUNTERO);
    // El anillo cubre el 40 % de la columna: lleva al menos una quinta parte de la tinta.
    let [r, g, b, _] = look::tinta().into_rgba8();
    let columna = px(&p, ventana.width, 7.0, 10.6 + H / 2.0);
    assert!(suma(columna) * 5 >= suma([r, g, b]), "{columna:?}");
}

#[test]
fn a_focus_lost_between_press_and_release_sends_nothing() {
    let t0 = Instant::now();
    let mut v = fila(vec![boton(0), boton(1)]);
    tab(&mut v, false);
    let (key, code) = enter();
    v.manda(
        tecla(key.clone(), code, Modifiers::empty(), None),
        SIN_PUNTERO,
    );
    // Con Enter abajo, Tab pasa a la otra; la tecla sigue repitiendo y luego se suelta.
    tab(&mut v, false);
    let repite = Event::Keyboard(keyboard::Event::KeyPressed {
        key: key.clone(),
        modified_key: key.clone(),
        physical_key: Physical::Code(code),
        location: keyboard::Location::Standard,
        modifiers: Modifiers::empty(),
        text: None,
        repeat: true,
    });
    let (_, status) = v.manda(repite, SIN_PUNTERO);
    assert_eq!(status, Status::Ignored);
    v.manda(suelta(key, code), SIN_PUNTERO);
    assert!(v.mensajes.is_empty(), "{:?}", v.mensajes);
    v.cuadro(t0, SIN_PUNTERO);
    assert_eq!(pulso_de(&v, 0).presionado.destino(), 0.0);
    assert_eq!(pulso_de(&v, 1).presionado.destino(), 0.0);
}

/// Un enfocable de prueba que cuenta cuántas veces le piden el foco.
struct Campo {
    foco: bool,
    pedidas: usize,
}

impl Focusable for Campo {
    fn is_focused(&self) -> bool {
        self.foco
    }

    fn focus(&mut self) {
        self.foco = true;
        self.pedidas += 1;
    }

    fn unfocus(&mut self) {
        self.foco = false;
    }
}

#[test]
fn tab_does_not_refocus_the_only_one() {
    // Con un solo enfocable que ya tiene el foco (un campo), Tab no se lo vuelve a dar: a un `text_input` le movería
    // el cursor al final.
    let mut campo = Campo {
        foco: true,
        pedidas: 0,
    };
    let mut op = rodea::<()>(false);
    let lugar = Rectangle::with_size(Size::new(10.0, 10.0));
    op.focusable(None, lugar, &mut campo);
    let Outcome::Chain(mut sigue) = op.finish() else {
        panic!("rodea encadena la que enfoca");
    };
    sigue.focusable(None, lugar, &mut campo);
    assert!(campo.foco);
    assert_eq!(campo.pedidas, 0);
}

/// Lo que se ve de la lista de `lista`.
const ALTO_LISTA: f32 = 100.0;
const LISTA: Size = Size::new(200.0, 200.0);
const LISTA_ID: &str = "lista";

/// Diez botones de `H` en un `scrollable` de `ALTO_LISTA`, y uno más después, fuera de él (F10); todo en un contenedor
/// con `LISTA_ID`, como una capa.
fn lista<'a>() -> Viva<'a> {
    lista_con(false)
}

/// `lista`, y con `funde` su `scrollable` va en `desvanece`, como en Temas, Lados, Fuente, Atajos y «Nombre y cara».
fn lista_con<'a>(funde: bool) -> Viva<'a> {
    let dentro = iced::widget::Column::with_children((0..10).map(|n| Element::new(boton(n))));
    let scroll = iced::widget::scrollable(dentro).height(ALTO_LISTA);
    let scroll = if funde {
        crate::dossier::desvanece(scroll, look::alzado())
    } else {
        scroll.into()
    };
    let todo = iced::widget::column![scroll, Element::new(boton(10))].padding(LEJOS);
    Viva::de(container(todo).id(LISTA_ID).into(), LISTA)
}

/// Cuánto va desplazado, hacia abajo, cada `scrollable` de `v`.
fn desplazados(v: &mut Viva<'_>) -> Vec<f32> {
    struct Desplazados(Vec<f32>);
    impl Operation<Vec<f32>> for Desplazados {
        fn scrollable(
            &mut self,
            _: Option<&Id>,
            _: Rectangle,
            _: Rectangle,
            translation: Vector,
            _: &mut dyn operation::Scrollable,
        ) {
            self.0.push(translation.y);
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Vec<f32>>)) {
            operate(self);
        }

        fn finish(&self) -> Outcome<Vec<f32>> {
            Outcome::Some(self.0.clone())
        }
    }
    v.opera(&mut Desplazados(Vec::new())).unwrap_or_default()
}

/// Le da el foco al enfocable `n` de `v` y se lo quita a los demás, sin desplazar nada.
fn enfoca(v: &mut Viva<'_>, n: usize) {
    struct Enfoca(usize, usize);
    impl Operation for Enfoca {
        fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
            if self.0 == self.1 {
                state.focus();
            } else {
                state.unfocus();
            }
            self.1 += 1;
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
            operate(self);
        }
    }
    v.opera(&mut Enfoca(n, 0));
    assert_eq!(enfocada(v), Some(n));
}

/// Lo que sobra alrededor de una pieza para ver su anillo.
const MARGEN: f32 = FOCO_HUECO + FOCO_ANCHO;

#[test]
fn the_focused_one_scrolls_into_view() {
    let mut v = lista();
    // Con el primero, nada que desplazar.
    enfoca(&mut v, 0);
    v.opera(&mut muestra::<()>());
    assert_eq!(desplazados(&mut v), [0.0]);
    // El 4 baja lo justo para verse entero con su anillo: su orilla de abajo, más el anillo, en la de lo visible.
    enfoca(&mut v, 4);
    v.opera(&mut muestra::<()>());
    let abajo = 5.0 * H + MARGEN - ALTO_LISTA;
    assert_eq!(desplazados(&mut v), [abajo]);
    let (arriba_4, abajo_4) = (4.0 * H - MARGEN - abajo, 5.0 * H + MARGEN - abajo);
    assert!(
        arriba_4 >= 0.0 && abajo_4 <= ALTO_LISTA,
        "{arriba_4} {abajo_4}"
    );
    // Y su anillo se ve: la línea de abajo, en el último px de lo visible.
    let p = v.pixeles(SIN_PUNTERO);
    assert!(casi(
        px(&p, LISTA.width, LEJOS + W / 2.0, LEJOS + ALTO_LISTA - 1.0),
        look::tinta()
    ));
    // El que va después del `scrollable` no es suyo: no lo mueve.
    enfoca(&mut v, 10);
    v.opera(&mut muestra::<()>());
    assert_eq!(desplazados(&mut v), [abajo]);
    // El 1, que quedó arriba: sube lo justo, con su anillo en la orilla de arriba.
    enfoca(&mut v, 1);
    v.opera(&mut muestra::<()>());
    assert_eq!(desplazados(&mut v), [H - MARGEN]);
}

#[test]
fn the_focused_one_stays_clear_of_the_fade() {
    // Con `desvanece` al pie, baja hasta dejarlo encima de lo fundido, no debajo.
    use crate::dossier::DESVANECE;
    let mut v = lista_con(true);
    enfoca(&mut v, 4);
    v.opera(&mut muestra::<()>());
    assert_eq!(
        desplazados(&mut v),
        [5.0 * H + MARGEN + DESVANECE - ALTO_LISTA]
    );
    // Su línea de abajo, en tinta entera, justo encima de lo que se funde.
    let p = v.pixeles(SIN_PUNTERO);
    let y = LEJOS + ALTO_LISTA - DESVANECE - 1.0;
    assert!(casi(px(&p, LISTA.width, LEJOS + W / 2.0, y), look::tinta()));
    // El 9, al final de la lista, donde ya no se funde nada: baja solo hasta el final, sin margen.
    enfoca(&mut v, 9);
    v.opera(&mut muestra::<()>());
    assert_eq!(desplazados(&mut v), [10.0 * H - ALTO_LISTA]);
    // Y de vuelta al 4, que quedó arriba: sube como sin fundido.
    enfoca(&mut v, 4);
    v.opera(&mut muestra::<()>());
    assert_eq!(desplazados(&mut v), [4.0 * H - MARGEN]);
}

#[test]
fn tab_shows_what_it_focuses() {
    // En la misma operación, no en una tarea aparte: iced corre lo encadenado de una operación antes de redibujar, y
    // una segunda tarea llegaría después, sin pedir el cuadro que la mostraría.
    let mut v = lista();
    for _ in 0..5 {
        tab(&mut v, false);
    }
    assert_eq!(enfocada(&mut v), Some(4));
    assert_eq!(desplazados(&mut v), [5.0 * H + MARGEN - ALTO_LISTA]);
    // Con lo que pide la app (`recorre`, en su contenedor): ⇧Tab va al último, el de fuera, que no desplaza nada, y
    // luego al 9, el último de la lista: baja hasta el final, que no da para más (su anillo de abajo se corta).
    let atras = |v: &mut Viva<'_>| {
        let ops = crate::ajustes::tests::acciones(recorre(Id::new(LISTA_ID), true));
        assert_eq!(ops.len(), 1, "una sola operación");
        for op in ops {
            let iced_runtime::Action::Widget(mut op) = op else {
                panic!("una operación");
            };
            v.opera(op.as_mut());
        }
    };
    let mut v = lista();
    atras(&mut v);
    assert_eq!(enfocada(&mut v), Some(10));
    assert_eq!(desplazados(&mut v), [0.0]);
    atras(&mut v);
    assert_eq!(enfocada(&mut v), Some(9));
    assert_eq!(desplazados(&mut v), [10.0 * H - ALTO_LISTA]);
}

#[test]
fn arrows_put_the_tab_focus_away() {
    // Las flechas mueven lo elegido, no el foco (D2): sueltan el de Tab. El campo que se nombra lo recupera, sin que
    // se lo vuelvan a dar si ya lo tiene (a un `text_input` le movería el cursor al final).
    let lugar = Rectangle::with_size(Size::new(10.0, 10.0));
    let campo_id = Id::new("campo");
    let nuevo = |foco| Campo { foco, pedidas: 0 };
    let (mut campo, mut boton) = (nuevo(false), nuevo(true));
    let mut op = deja::<()>(Some(campo_id.clone()));
    op.focusable(Some(&campo_id), lugar, &mut campo);
    op.focusable(None, lugar, &mut boton);
    assert!(campo.foco && !boton.foco);
    assert_eq!(campo.pedidas, 1);
    let mut op = deja::<()>(Some(campo_id.clone()));
    op.focusable(Some(&campo_id), lugar, &mut campo);
    assert!(campo.foco);
    assert_eq!(campo.pedidas, 1);
    // Sin campo, nadie se queda con el foco.
    let mut op = deja::<()>(None);
    op.focusable(Some(&campo_id), lugar, &mut campo);
    assert!(!campo.foco);
    // Con lo que pide la app (`quita_foco`): solo dentro de su contenedor.
    let mut v = lista();
    enfoca(&mut v, 3);
    let t0 = Instant::now();
    assert_eq!(v.cuadro(t0, SIN_PUNTERO).0, RedrawRequest::Wait);
    for op in crate::ajustes::tests::acciones(quita_foco(Id::new(LISTA_ID), None)) {
        let iced_runtime::Action::Widget(mut op) = op else {
            panic!("una operación");
        };
        v.opera(op.as_mut());
    }
    assert_eq!(enfocada(&mut v), None);
    // Y en reposo no pide cuadros.
    assert_eq!(v.cuadro(t0, SIN_PUNTERO).0, RedrawRequest::Wait);
}
