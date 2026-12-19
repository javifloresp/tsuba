//! Lo que se toca (`.t` del boceto `interaccion.html`): la pieza común que da a cada botón sus estados con tiempo.
//! Encima, presionado y apagado salen de un `Estilo` con tres `Aspecto` (reposo, encima y presionado), uno por pieza
//! del boceto. El estado vive en el árbol del widget (`Pulso`): pide sus propios cuadros solo mientras algo se mueve, y
//! en reposo ninguno.
//!
//! Al presionar se encoge sobre su centro (`.t:active { transform: scale(…) }`): se dibuja con
//! `with_transformation`, así que ni el layout ni el lugar donde recibe el clic cambian. El texto escalado se vuelve a
//! rasterizar a su tamaño (tiny-skia y wgpu), y no sale borroso (`the_shrunk_text_stays_sharp`).
//!
//! Los colores van con `ease` y lo que se mueve (el encogido y la flecha) con `sale`, cada curva sobre el tiempo de su
//! tramo, como una `transition` de CSS: al apretar y al soltar sale rápido y se asienta. En `MEDIO` al entrar o salir
//! el puntero y al soltar, y en `RAPIDO` al presionar. Lo elegido cruza de su `Estilo` al de elegido
//! (`Tocable::elegida`) también en `MEDIO`, con `ease`. Con «reducir movimiento», todo llega en el primer cuadro.
//!
//! Lo que responde se puede enfocar con Tab (`rodea`), como `:focus-visible`: lleva un anillo de tinta a `FOCO_HUECO`
//! por fuera, que no se encoge, no reserva lugar y aparece y se va de golpe. Enter y espacio lo aprietan como un clic
//! (solo Enter con `Tocable::sin_espacio`), y un clic en cualquier lugar le quita el foco. Lo que enfoca Tab se
//! desplaza a la vista (`muestra`), y las flechas, que mueven lo elegido, le quitan el foco (`quita_foco`).

use std::time::{Duration, Instant};

use iced::advanced::widget::operation::focusable::Count;
use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, Scrollable};
use iced::advanced::widget::operation::{self, Focusable, Outcome};
use iced::advanced::widget::{Id, Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Layout, Renderer as _, Shell, layout, renderer};
use iced::{
    Border, Color, Element, Event, Length, Padding, Point, Rectangle, Renderer, Size, Task, Theme,
    Transformation, Vector, keyboard, mouse, touch, window,
};

use crate::app::Message;
use crate::look::{self, MEDIO, RAPIDO, ease, fade, mezcla, sale};
use crate::motion::Tramo;

/// El hueco entre la pieza y su anillo del foco (`outline-offset: 2px`).
pub(crate) const FOCO_HUECO: f32 = 2.0;
/// El ancho del anillo del foco (`outline: 1px solid var(--tinta)`).
pub(crate) const FOCO_ANCHO: f32 = 1.0;
/// El fondo encima: tinta al 6 % (`--fondo-encima`).
pub(crate) const FONDO_ENCIMA: f32 = 0.06;
/// El fondo presionado: tinta al 16 % (`--fondo-presion`).
pub(crate) const FONDO_PRESION: f32 = 0.16;
/// El borde encima: tinta al 70 % (`--borde-encima`).
pub(crate) const BORDE_ENCIMA: f32 = 0.70;
/// Lo apagado: todo al 40 % (`--apagado`).
pub(crate) const APAGADO: f32 = 0.4;
/// Lo que encoge un botón al presionarlo (`--encoger: 0.97`).
pub(crate) const ENCOGE: f32 = 0.97;
/// Lo que encogen el «–» y la «×» al presionarlos (`.ctl { --encoger: 0.94 }`).
pub(crate) const ENCOGE_ICONO: f32 = 0.94;
/// Lo que encoge un renglón al presionarlo (`.renglon { --encoger: 0.99 }`).
pub(crate) const ENCOGE_RENGLON: f32 = 0.99;
/// Lo que queda de óxido en la letra del peligro presionado, el resto hacia `negro`. El boceto dice 80 %, pero así no
/// llega al 3:1 sobre su fondo al 20 % en 11 de los 14 temas (2.57 en hueso). Es la mezcla más oscura, de centésima en
/// centésima, que llega a 3:1 en todos (`the_buttons_read_in_every_theme`): el mínimo es 3.045, en hueso.
pub(crate) const OXIDO_PRESIONADO: f32 = 0.89;
/// Lo que avanza una flecha «›» encima y presionado (`translateX(2px)`).
pub(crate) const FLECHA_PX: f32 = 2.0;
/// Lo que separa el texto de su flecha (`.btn { gap: 6px }`).
pub(crate) const FLECHA_HUECO: f32 = 6.0;
/// El subrayado de un enlace en reposo: tinta al 40 % (`.enlace { text-decoration-color }`).
pub(crate) const SUBRAYA: f32 = 0.4;

/// Cómo se ve en un estado: su fondo, su borde de 1 px, la letra de lo que lleva sin color propio, su escala sobre el
/// centro y lo que se corre su flecha a la derecha, en px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Aspecto {
    pub(crate) fondo: Color,
    pub(crate) borde: Color,
    pub(crate) tinta: Color,
    pub(crate) escala: f32,
    pub(crate) flecha: f32,
}

impl Aspecto {
    /// De este a `otro` en `t`: los colores canal por canal y lo demás en línea recta.
    fn hacia(&self, otro: &Aspecto, t: f32) -> Aspecto {
        let recta = |a: f32, b: f32| a + (b - a) * t;
        Aspecto {
            fondo: mezcla(self.fondo, otro.fondo, t),
            borde: mezcla(self.borde, otro.borde, t),
            tinta: mezcla(self.tinta, otro.tinta, t),
            escala: recta(self.escala, otro.escala),
            flecha: recta(self.flecha, otro.flecha),
        }
    }
}

/// Los tres aspectos de una pieza.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Estilo {
    pub(crate) reposo: Aspecto,
    pub(crate) encima: Aspecto,
    pub(crate) presionado: Aspecto,
}

impl Estilo {
    /// El aspecto con `encima` y `presionado` de 0 a 1: de reposo hacia encima con `encima`, y de ahí hacia presionado
    /// con `presionado`. En línea recta: las curvas ya vienen en lo que lleva cada tramo (`Pulso`).
    pub(crate) fn en(&self, encima: f32, presionado: f32) -> Aspecto {
        self.reposo
            .hacia(&self.encima, encima)
            .hacia(&self.presionado, presionado)
    }

    /// El mismo, sin fondo encima: solo al presionarlo («N mensajes» y un mensaje del hilo, que encima solo encienden
    /// su letra).
    pub(crate) fn sin_realce(mut self) -> Estilo {
        self.encima.fondo = fade(self.encima.fondo, 0.0);
        self
    }

    /// El mismo, sin fondo ni encima ni presionado: su letra, su mano y su encogido, y nada más.
    pub(crate) fn sin_caja(self) -> Estilo {
        let mut s = self.sin_realce();
        s.presionado.fondo = fade(s.presionado.fondo, 0.0);
        s
    }

    /// El mismo, con la flecha corrida `FLECHA_PX` encima y presionado (`.renglon:hover .flecha`).
    pub(crate) fn con_flecha(mut self) -> Estilo {
        self.encima.flecha = FLECHA_PX;
        self.presionado.flecha = FLECHA_PX;
        self
    }

    /// El mismo, encogido a `e` al presionarlo (`ENCOGE`, `ENCOGE_ICONO` o `ENCOGE_RENGLON`).
    pub(crate) fn encoge(mut self, e: f32) -> Estilo {
        self.presionado.escala = e;
        self
    }
}

/// El «–» y la «×» (pieza 9, `.ctl`): un cuadro con borde al 36 % que marca el blanco antes de apuntar. Encima, la letra
/// sube a tinta, el fondo al 6 % y el borde al 70 %; presionado, el borde en tinta, el fondo al 16 %, la letra vuelve a
/// `suave` y se encoge a `ENCOGE_ICONO`.
pub(crate) fn ctl() -> Estilo {
    let tinta = look::tinta();
    let reposo = Aspecto {
        fondo: fade(tinta, 0.0),
        borde: look::borde(),
        tinta: look::suave(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            borde: fade(tinta, BORDE_ENCIMA),
            tinta,
            ..reposo
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            borde: tinta,
            tinta: look::suave(),
            escala: ENCOGE_ICONO,
            flecha: 0.0,
        },
    }
}

/// Lo que no se ve: un fondo, un borde o una letra transparentes.
pub(crate) fn nada() -> Color {
    fade(look::tinta(), 0.0)
}

/// La × de una ficha (pieza 5, `.ficha .x`): sin caja. La letra en `reposo`, en tinta con el puntero encima; presionada,
/// en `suave` y encogida a `ENCOGE_ICONO`.
pub(crate) fn cruz(reposo: Color) -> Estilo {
    let quieta = Aspecto {
        fondo: nada(),
        borde: nada(),
        tinta: reposo,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieta,
        encima: Aspecto {
            tinta: look::tinta(),
            ..quieta
        },
        presionado: Aspecto {
            tinta: look::suave(),
            escala: ENCOGE_ICONO,
            ..quieta
        },
    }
}

/// Un ícono sin caja (el engrane, la campana, una cara, «+N»): la letra en `tenue`. Encima, el fondo de tinta
/// al 6 % y la letra en tinta; presionado, el fondo al 16 %, la letra en `suave` y se encoge a `ENCOGE_ICONO`. Lo
/// que ya lleva color (los íconos de `icons.rs`) lo conserva.
pub(crate) fn icono() -> Estilo {
    let tinta = look::tinta();
    let quieto = Aspecto {
        fondo: nada(),
        borde: nada(),
        tinta: look::tenue(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieto,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            tinta,
            ..quieto
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            tinta: look::suave(),
            escala: ENCOGE_ICONO,
            ..quieto
        },
    }
}

/// El botón principal (pieza 1, `.btn.lleno`): lleno de tinta, con la letra en `negro`. Encima, lo lleno pasa a
/// `look::claro()`; presionado, a `suave`, y se encoge a `ENCOGE`.
pub(crate) fn principal() -> Estilo {
    let lleno = |c: Color| Aspecto {
        fondo: c,
        borde: c,
        tinta: look::negro(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: lleno(look::tinta()),
        encima: lleno(look::claro()),
        presionado: Aspecto {
            escala: ENCOGE,
            ..lleno(look::suave())
        },
    }
}

/// El botón secundario (pieza 2, `.btn`): sin relleno, con borde al 36 %. Encima, la letra sube de `suave` a tinta, el
/// fondo al 6 % y el borde al 70 %; presionado, el borde en tinta, el fondo al 16 %, la letra vuelve a `suave` y se
/// encoge a `ENCOGE`.
pub(crate) fn secundario() -> Estilo {
    let tinta = look::tinta();
    let reposo = Aspecto {
        fondo: fade(tinta, 0.0),
        borde: look::borde(),
        tinta: look::suave(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            borde: fade(tinta, BORDE_ENCIMA),
            tinta,
            ..reposo
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            borde: tinta,
            tinta: look::suave(),
            escala: ENCOGE,
            flecha: 0.0,
        },
    }
}

/// El botón de peligro (pieza 3, `.btn.peligro`): letra y borde en óxido, y no en el rojo de `look::peligro` («sin rojo,
/// porque en Tsuba el óxido ya avisa»). El borde va al 55 %; encima, entero y el fondo al 12 %; presionado, el fondo al
/// 20 %, la letra un poco hacia `negro` (`OXIDO_PRESIONADO`) y se encoge a `ENCOGE`.
pub(crate) fn peligro() -> Estilo {
    let oxido = look::oxido();
    let reposo = Aspecto {
        fondo: fade(oxido, 0.0),
        borde: fade(oxido, 0.55),
        tinta: oxido,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo,
        encima: Aspecto {
            fondo: fade(oxido, 0.12),
            borde: oxido,
            ..reposo
        },
        presionado: Aspecto {
            fondo: fade(oxido, 0.20),
            borde: oxido,
            tinta: look::sobre(oxido, OXIDO_PRESIONADO, look::negro()),
            escala: ENCOGE,
            flecha: 0.0,
        },
    }
}

/// «Sí» en un aviso (pieza 12, `.aviso .si`): lleno de tinta al 14 %, con borde y letra en tinta. Encima, el fondo al
/// 28 %; presionado, al 36 %, la letra vuelve a `suave` y se encoge a `ENCOGE`.
pub(crate) fn si() -> Estilo {
    let tinta = look::tinta();
    let lleno = |a: f32| Aspecto {
        fondo: fade(tinta, a),
        borde: tinta,
        tinta,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: lleno(0.14),
        encima: lleno(0.28),
        presionado: Aspecto {
            tinta: look::suave(),
            escala: ENCOGE,
            ..lleno(0.36)
        },
    }
}

/// «Ir ›» en un aviso (pieza 12, `.aviso .ir`): sin caja, sobre el fondo de la placa (`alzado`), que despega la letra
/// del grabado. La letra sube de `apagado` a tinta encima, la flecha avanza `FLECHA_PX`, y presionado se encoge a
/// `ENCOGE`.
pub(crate) fn ir() -> Estilo {
    let reposo = Aspecto {
        fondo: look::alzado(),
        borde: fade(look::tinta(), 0.0),
        tinta: look::apagado(),
        escala: 1.0,
        flecha: 0.0,
    };
    let encima = Aspecto {
        tinta: look::tinta(),
        ..reposo
    };
    Estilo {
        reposo,
        encima,
        presionado: encima,
    }
    .con_flecha()
    .encoge(ENCOGE)
}

/// Un chip del rango del consumo (`.rango button`): una `opcion` sin borde, la pastilla la dibuja el rango. Su letra en
/// `reposo` y, encima, en `encima`, con el fondo de tinta al 6 %; presionado, el fondo al 16 %, la letra vuelve a
/// `reposo` y se encoge a `ENCOGE`.
pub(crate) fn selector(reposo: Color, encima: Color) -> Estilo {
    opcion(fade(look::tinta(), 0.0), reposo, encima)
}

/// Un proyecto del consumo (`.registro .proy`): sin caja ni letra propia (lo que lleva trae su color, y sus marcas las
/// enciende `Tocable::marcas`); presionado, solo se encoge a `ENCOGE_RENGLON`.
pub(crate) fn proyecto() -> Estilo {
    let quieto = Aspecto {
        fondo: nada(),
        borde: nada(),
        tinta: nada(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieto,
        encima: quieto,
        presionado: Aspecto {
            escala: ENCOGE_RENGLON,
            ..quieto
        },
    }
}

/// Un renglón del tablero de agentes (`.renglon` del boceto): sin caja, con la letra en `reposo` y, encima, en
/// `encima`, y el fondo de tinta al 6 %; presionado, el fondo al 16 %, la letra vuelve a `reposo` y se encoge a
/// `ENCOGE_RENGLON`.
pub(crate) fn renglon(reposo: Color, encima: Color) -> Estilo {
    let tinta = look::tinta();
    let quieto = Aspecto {
        fondo: fade(tinta, 0.0),
        borde: fade(tinta, 0.0),
        tinta: reposo,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieto,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            tinta: encima,
            ..quieto
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            escala: ENCOGE_RENGLON,
            ..quieto
        },
    }
}

/// Lo que no está elegido en un selector (`.rango button`): su reposo de hoy, con `borde` (de alfa 0 si no lleva), la
/// letra en `reposo` y sin fondo. Encima, el fondo de tinta al 6 %, el borde al 70 % si lo tiene y la letra en
/// `encima`; presionado, el fondo al 16 %, el borde en tinta si lo tiene, la letra vuelve a `reposo` y se encoge a
/// `ENCOGE`.
pub(crate) fn opcion(borde: Color, reposo: Color, encima: Color) -> Estilo {
    let tinta = look::tinta();
    let con_borde = |c: Color| if borde.a > 0.0 { c } else { borde };
    let quieta = Aspecto {
        fondo: fade(tinta, 0.0),
        borde,
        tinta: reposo,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieta,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            borde: con_borde(fade(tinta, BORDE_ENCIMA)),
            tinta: encima,
            ..quieta
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            borde: con_borde(tinta),
            ..quieta
        },
    }
    .encoge(ENCOGE)
}

/// Lo elegido que no se enciende: su `fondo`, su `borde` y su `tinta` de hoy, en reposo y encima; presionado, solo se
/// encoge a `ENCOGE`.
pub(crate) fn quieto(fondo: Color, borde: Color, tinta: Color) -> Estilo {
    let quieta = Aspecto {
        fondo,
        borde,
        tinta,
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieta,
        encima: quieta,
        presionado: quieta,
    }
    .encoge(ENCOGE)
}

/// Una pestaña sin elegir del riel de Ajustes (`.op`): sin caja, con la letra en `suave`. Encima, el fondo de tinta al
/// 6 % y la letra en tinta; presionada, el fondo al 16 %, la letra vuelve a `suave` y se encoge a `ENCOGE`.
pub(crate) fn op() -> Estilo {
    let tinta = look::tinta();
    let quieta = Aspecto {
        fondo: fade(tinta, 0.0),
        borde: fade(tinta, 0.0),
        tinta: look::suave(),
        escala: 1.0,
        flecha: 0.0,
    };
    Estilo {
        reposo: quieta,
        encima: Aspecto {
            fondo: fade(tinta, FONDO_ENCIMA),
            tinta,
            ..quieta
        },
        presionado: Aspecto {
            fondo: fade(tinta, FONDO_PRESION),
            ..quieta
        },
    }
    .encoge(ENCOGE)
}

/// Lo elegido en pastilla hueso (`.op[aria-selected]`): lleno de tinta, sin borde y con la letra en `negro`. Encima, lo
/// lleno pasa a `look::claro()`; presionada, igual que encima, y se encoge a `ENCOGE`.
pub(crate) fn pastilla() -> Estilo {
    let lleno = |c: Color| Aspecto {
        fondo: c,
        borde: fade(look::tinta(), 0.0),
        tinta: look::negro(),
        escala: 1.0,
        flecha: 0.0,
    };
    let encima = lleno(look::claro());
    Estilo {
        reposo: lleno(look::tinta()),
        encima,
        presionado: encima,
    }
    .encoge(ENCOGE)
}

/// El enlace en texto (pieza 10, `.enlace`): sin caja, letra en tinta; presionado, letra `suave` y se encoge a
/// `ENCOGE`. Su subrayado de 1 px va en `Tocable::marcas`: tinta al `SUBRAYA` en reposo y tinta entera encima.
pub(crate) fn enlace() -> Estilo {
    cruz(look::tinta()).encoge(ENCOGE)
}

/// El borde que pide su cuadro, ya con `alfa` y apagado: de 1 px en `color`, o de ninguno si `color` no se ve. En wgpu
/// el px del borde lleva su color en vez del relleno (`solid.wgsl`): uno transparente dejaría un aro sin fondo.
fn borde_de(color: Color, radio: f32) -> Border {
    Border {
        color,
        width: if color.a > 0.0 { 1.0 } else { 0.0 },
        radius: radio.into(),
    }
}

/// El anillo del foco alrededor de `b`: 1 px de tinta con `alfa`, a `FOCO_HUECO` por fuera, sin encogerse con la pieza.
/// Sin `radio`, cuadrado (un `outline` sobre una caja sin `border-radius`); con él, el radio de su orilla de afuera
/// sigue al de la pieza. Va en su propia capa, encima de lo que se dibuje después (un vecino relleno), y recortado a
/// `viewport` (con 1 px de holgura, para que el redondeo a px enteros no se coma la línea): donde un desplazable
/// recorta, se corta en su orilla.
fn anillo(renderer: &mut Renderer, b: Rectangle, radio: f32, alfa: f32, viewport: &Rectangle) {
    if alfa <= 0.0 {
        return;
    }
    let r = b.expand(FOCO_HUECO + FOCO_ANCHO);
    let Some(visible) = r.expand(1.0).intersection(viewport) else {
        return;
    };
    renderer.with_layer(visible, |renderer| {
        renderer.fill_quad(
            renderer::Quad {
                bounds: r,
                border: Border {
                    color: fade(look::tinta(), alfa),
                    width: FOCO_ANCHO,
                    radius: if radio > 0.0 {
                        radio + FOCO_HUECO + FOCO_ANCHO
                    } else {
                        0.0
                    }
                    .into(),
                },
                ..renderer::Quad::default()
            },
            nada(),
        );
    });
}

/// Algo que se toca, con su `Estilo`. Sin `on_press` está apagado: en reposo al 40 %, sin mano y sin quedarse con los
/// eventos. Inerte (su hoja se va o aún no responde) tampoco responde, y lo que traía vuelve a reposo a su tiempo. No
/// reenvía el `overlay` de su contenido: un globo va por fuera, con un `tooltip` que lo envuelve.
///
/// Se vuelve `Element` con `Element::new`, como los demás widgets propios, y no con un `impl From<Tocable> for
/// Element<Message>`: rustc tomaría ese `impl` (un rasgo y un tipo públicos de iced) por alcanzable desde fuera, y con
/// él `Message` y todas sus variantes, que dejarían de contar como código muerto (`expect(dead_code)` de Linux).
pub(crate) struct Tocable<'a> {
    content: Element<'a, Message>,
    flecha: Option<Element<'a, Message>>,
    estilo: Estilo,
    /// Su estilo cuando está elegido, y si lo está.
    elegida: Estilo,
    elegido: bool,
    on_press: Option<Message>,
    inerte: bool,
    /// Si inerte suelta el foco en vez de fundirse con él (`Tocable::suelta_el_foco`).
    suelta_el_foco: bool,
    width: Length,
    height: Length,
    radio: f32,
    alfa: f32,
    reducir: bool,
    marcas: Vec<Rectangle>,
    marca: [Color; 2],
    /// Lleva el anillo aunque iced no le dé el foco (`Tocable::anillo`).
    anillo: bool,
    /// Con el foco, el espacio no lo aprieta (`Tocable::sin_espacio`).
    sin_espacio: bool,
}

/// La tecla que aprieta lo enfocado, como un clic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tecla {
    Enter,
    Espacio,
}

impl Tecla {
    /// Enter, o espacio (con nombre o como el carácter, como `partida_tecla`).
    fn de(key: &keyboard::Key) -> Option<Tecla> {
        match key {
            keyboard::Key::Named(keyboard::key::Named::Enter) => Some(Tecla::Enter),
            keyboard::Key::Named(keyboard::key::Named::Space) => Some(Tecla::Espacio),
            keyboard::Key::Character(c) if c.as_str() == " " => Some(Tecla::Espacio),
            _ => None,
        }
    }
}

/// Lo que recuerda un `Tocable` entre cuadros.
pub(crate) struct Pulso {
    apretado: bool,
    /// Si tiene el foco del teclado (lo pone Tab, con `rodea`).
    foco: bool,
    /// La tecla que lo aprieta, con el foco: presionado aunque el puntero no esté encima, hasta soltarla.
    tecla: Option<Tecla>,
    /// Si estaba inerte en su último evento: al volver a responder (su hoja se reabre) pierde el foco.
    inerte: bool,
    /// Lo encendido y lo presionado de los colores, de 0 a 1 con `ease`.
    encima: Tramo,
    presionado: Tramo,
    /// Lo presionado de la escala: el mismo camino que `presionado`, con `sale`.
    encoge: Tramo,
    /// Lo encendido de la flecha: el mismo camino que `encima`, con `sale`.
    corre: Tramo,
    /// Lo elegido, de 0 a 1 con `ease`: de `estilo` hacia `elegida`.
    elegido: Tramo,
    /// A dónde van desde el último evento: arrancan en el siguiente cuadro.
    quiere: (f32, f32),
    now: Option<Instant>,
}

impl Pulso {
    /// En reposo y, si nace `elegido`, ya en su estilo de elegido, sin cruzar.
    fn de(elegido: bool) -> Pulso {
        Pulso {
            apretado: false,
            foco: false,
            tecla: None,
            inerte: false,
            encima: Tramo::new(0.0).con(ease),
            presionado: Tramo::new(0.0).con(ease),
            encoge: Tramo::new(0.0).con(sale),
            corre: Tramo::new(0.0).con(sale),
            elegido: Tramo::new(uno_si(elegido)).con(ease),
            quiere: (0.0, 0.0),
            now: None,
        }
    }

    /// Lo encendido y lo presionado de los colores en `now`, ya con `ease`.
    pub(crate) fn en(&self, now: Instant) -> (f32, f32) {
        (self.encima.at(now), self.presionado.at(now))
    }

    /// Lo presionado de la escala en `now`, ya con `sale`.
    pub(crate) fn encogido(&self, now: Instant) -> f32 {
        self.encoge.at(now)
    }

    /// Lo encendido de la flecha en `now`, ya con `sale`.
    pub(crate) fn corrido(&self, now: Instant) -> f32 {
        self.corre.at(now)
    }

    /// Pierde el foco y suelta su tecla; si lo tenía, pide un cuadro para quitar el anillo.
    fn desenfoca(&mut self, shell: &mut Shell<'_, Message>) {
        if self.foco {
            shell.request_redraw();
        }
        self.unfocus();
    }

    /// Lo que hace un evento a lo que responde: apretar encima lo captura; soltar después de apretar lo captura y, si
    /// sigue encima, manda `on_press`. Con el foco, Enter o espacio (solo Enter, `sin_espacio`) sin modificadores
    /// aprietan y su soltar manda, esté donde esté el puntero. Y a dónde van sus tramos.
    fn atiende(
        &mut self,
        event: &Event,
        sobre: bool,
        on_press: &Option<Message>,
        sin_espacio: bool,
        shell: &mut Shell<'_, Message>,
    ) {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if sobre =>
            {
                self.apretado = true;
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. })
                if self.apretado =>
            {
                self.apretado = false;
                if let Some(m) = on_press.clone().filter(|_| sobre) {
                    shell.publish(m);
                }
                shell.capture_event();
            }
            Event::Touch(touch::Event::FingerLost { .. }) => self.apretado = false,
            // Una tecla que ya venía abajo (se repite) no empieza a apretar: el foco llegó con ella apretada.
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                modifiers,
                repeat,
                ..
            }) if self.foco && modifiers.is_empty() && (!repeat || self.tecla.is_some()) => {
                if let Some(t) = Tecla::de(key).filter(|t| !sin_espacio || *t == Tecla::Enter) {
                    self.tecla.get_or_insert(t);
                    shell.capture_event();
                }
            }
            Event::Keyboard(keyboard::Event::KeyReleased { key, .. })
                if self.tecla.is_some() && self.tecla == Tecla::de(key) =>
            {
                self.tecla = None;
                if let Some(m) = on_press.clone() {
                    shell.publish(m);
                }
                shell.capture_event();
            }
            _ => {}
        }
        self.quiere = (
            uno_si(sobre),
            uno_si(sobre && self.apretado || self.tecla.is_some()),
        );
    }

    fn moving(&self, now: Instant) -> bool {
        self.encima.moving(now)
            || self.presionado.moving(now)
            || self.encoge.moving(now)
            || self.corre.moving(now)
            || self.elegido.moving(now)
    }
}

impl Focusable for Pulso {
    fn is_focused(&self) -> bool {
        self.foco
    }

    fn focus(&mut self) {
        self.foco = true;
    }

    fn unfocus(&mut self) {
        self.foco = false;
        self.tecla = None;
    }
}

/// Pasa el foco al siguiente enfocable (al anterior con `atras`), dando la vuelta; sin foco, al primero (al último con
/// `atras`). Como `focus_next` de iced, en dos pasadas: la primera cuenta como `count()` y encadena la que enfoca, que
/// desenfoca a todos los demás. No con `operation::then`, que pide un `fn` y no deja llevar `atras`. Al final encadena
/// `muestra`, que desplaza lo enfocado a la vista: en la misma operación y no en otra `Task` (`Task::chain`), porque
/// iced corre en el `update` solo las acciones que ya están listas y pide el cuadro después; la de una segunda tarea le
/// llega más tarde, por fuera (`UserEvent`), y nadie pide el cuadro que mostraría el desplazamiento (iced_winit 0.14.1,
/// `lib.rs:748`, `:1236-1255` y `:1318-1332`).
pub(crate) fn rodea<T: Send + 'static>(atras: bool) -> impl Operation<T> {
    struct Cuenta {
        atras: bool,
        count: Count,
    }

    impl<T: Send + 'static> Operation<T> for Cuenta {
        fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
            if state.is_focused() {
                self.count.focused = Some(self.count.total);
            }
            self.count.total += 1;
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
            operate(self);
        }

        fn finish(&self) -> Outcome<T> {
            let Count { focused, total } = self.count;
            let destino = match (focused, self.atras) {
                _ if total == 0 => return Outcome::None,
                (None, false) => 0,
                (None, true) => total - 1,
                (Some(i), false) => (i + 1) % total,
                (Some(i), true) => (i + total - 1) % total,
            };
            Outcome::Chain(Box::new(Enfoca { destino, i: 0 }))
        }
    }

    struct Enfoca {
        destino: usize,
        i: usize,
    }

    impl<T: Send + 'static> Operation<T> for Enfoca {
        fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
            // Al que ya lo tiene no se lo vuelve a dar: a un campo le movería el cursor al final.
            if self.i == self.destino {
                if !state.is_focused() {
                    state.focus();
                }
            } else {
                state.unfocus();
            }
            self.i += 1;
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
            operate(self);
        }

        fn finish(&self) -> Outcome<T> {
            Outcome::Chain(Box::new(muestra()))
        }
    }

    Cuenta {
        atras,
        count: Count::default(),
    }
}

/// Tab (⇧Tab con `atras`) dentro del contenedor `id`: `rodea` solo sobre lo que hay ahí. iced corre la operación en
/// todas las ventanas a la vez, y lo de fuera de `id` ni se enfoca ni pierde el foco.
pub(crate) fn recorre(id: Id, atras: bool) -> Task<Message> {
    iced::advanced::widget::operate(operation::scope(id, rodea(atras)))
}

/// Lo que se funde al pie de un `scrollable` (`dossier::desvanece`): lo anuncia con `Operation::custom` justo antes de
/// él, y `muestra` no deja lo enfocado debajo.
pub(crate) struct FundeAbajo(pub(crate) f32);

/// Lo enfocado, si cae fuera de lo que se ve del `scrollable` que lo contiene, se desplaza lo justo para verse entero
/// con su anillo (`FOCO_HUECO + FOCO_ANCHO` de margen), hacia abajo o hacia arriba (D4); si al pie se funde
/// (`FundeAbajo`), por encima de lo fundido, salvo al final de la lista, donde ya no se funde. En dos pasadas (F10): un
/// `scrollable` presta su estado solo mientras se anuncia, antes de su contenido. La primera lleva la pila de los que
/// envuelven a cada enfocable y halla cuál y a dónde; la segunda le pide `scroll_to` a ese, por su número de orden.
///
/// Solo mueve el `scrollable` más cercano: con uno dentro de otro, el de fuera se quedaría donde está. Hoy en Tsuba no
/// hay enfocables en desplazables anidados.
pub(crate) fn muestra<T: Send + 'static>() -> impl Operation<T> {
    /// Un `scrollable` recorrido: su número de orden, dónde está, lo que mide su contenido y cuánto va desplazado. Sin
    /// `anchor_bottom` (Tsuba no lo usa), su desplazamiento es lo que pide `scroll_to`.
    #[derive(Clone, Copy)]
    struct Marco {
        n: usize,
        bounds: Rectangle,
        contenido: Rectangle,
        va: Vector,
        /// Lo que se funde al pie (`FundeAbajo`).
        funde: f32,
    }

    impl Marco {
        /// A dónde desplazarlo para ver `r` entero, y encima de lo que se funde al pie; `None` si ya se ve o si no
        /// puede. Al final de la lista no se funde nada, y el recorte de `eje` no deja pasar de ahí.
        fn para_ver(&self, r: Rectangle) -> Option<AbsoluteOffset<Option<f32>>> {
            let (b, c) = (self.bounds, self.contenido);
            let alto = r.height + self.funde;
            let x = eje(r.x, r.width, b.x, b.width, c.width, self.va.x);
            let y = eje(r.y, alto, b.y, b.height, c.height, self.va.y);
            (x.is_some() || y.is_some()).then_some(AbsoluteOffset { x, y })
        }
    }

    struct Busca {
        vistos: usize,
        /// El que acaba de anunciarse: el `traverse` que sigue es el de su contenido.
        anunciado: Option<Marco>,
        /// Lo que se funde al pie del `scrollable` que se anuncia después.
        funde: f32,
        pila: Vec<Marco>,
        destino: Option<(usize, AbsoluteOffset<Option<f32>>)>,
    }

    impl<T: Send + 'static> Operation<T> for Busca {
        fn scrollable(
            &mut self,
            _: Option<&Id>,
            bounds: Rectangle,
            contenido: Rectangle,
            va: Vector,
            _: &mut dyn Scrollable,
        ) {
            self.anunciado = Some(Marco {
                n: self.vistos,
                bounds,
                contenido,
                va,
                funde: std::mem::take(&mut self.funde),
            });
            self.vistos += 1;
        }

        fn custom(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn std::any::Any) {
            if let Some(FundeAbajo(alto)) = state.downcast_ref() {
                self.funde = *alto;
            }
        }

        fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
            if let Some(m) = self.pila.last()
                && state.is_focused()
            {
                let r = bounds.expand(FOCO_HUECO + FOCO_ANCHO);
                self.destino = m.para_ver(r).map(|a| (m.n, a));
            }
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
            match self.anunciado.take() {
                Some(m) => {
                    self.pila.push(m);
                    operate(self);
                    self.pila.pop();
                }
                None => operate(self),
            }
        }

        fn finish(&self) -> Outcome<T> {
            match self.destino {
                Some((n, a)) => Outcome::Chain(Box::new(Desplaza { n, a, vistos: 0 })),
                None => Outcome::None,
            }
        }
    }

    struct Desplaza {
        n: usize,
        a: AbsoluteOffset<Option<f32>>,
        vistos: usize,
    }

    impl<T> Operation<T> for Desplaza {
        fn scrollable(
            &mut self,
            _: Option<&Id>,
            _: Rectangle,
            _: Rectangle,
            _: Vector,
            state: &mut dyn Scrollable,
        ) {
            if self.vistos == self.n {
                state.scroll_to(self.a);
            }
            self.vistos += 1;
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
            operate(self);
        }
    }

    Busca {
        vistos: 0,
        anunciado: None,
        funde: 0.0,
        pila: Vec::new(),
        destino: None,
    }
}

/// A dónde desplazar, en un eje, un `scrollable` que empieza en `desde`, ve `ve` de un contenido de `mide` y va
/// desplazado `va`, para ver entero lo que va de `lo` a `lo + largo`; `None` si ya se ve o si no puede moverse. Si no
/// cabe, se ve su principio. Redondea hacia donde se ve entero: iced redondea el desplazamiento al dibujar.
fn eje(lo: f32, largo: f32, desde: f32, ve: f32, mide: f32, va: f32) -> Option<f32> {
    let mut a = va;
    if lo + largo > desde + a + ve {
        a = (lo + largo - desde - ve).ceil();
    }
    if lo < desde + a {
        a = (lo - desde).floor();
    }
    let a = a.clamp(0.0, (mide - ve).max(0.0));
    (a != va).then_some(a)
}

/// Le quita el foco a todo enfocable, menos a `campo`, que lo recupera; sin volver a dárselo si ya lo tiene, que a un
/// campo le movería el cursor al final.
fn deja<T: Send + 'static>(campo: Option<Id>) -> impl Operation<T> {
    struct Deja(Option<Id>);

    impl<T> Operation<T> for Deja {
        fn focusable(&mut self, id: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
            if id.is_some() && id == self.0.as_ref() {
                if !state.is_focused() {
                    state.focus();
                }
            } else {
                state.unfocus();
            }
        }

        fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
            operate(self);
        }
    }

    Deja(campo)
}

/// Las flechas mueven lo elegido y no el foco (D2): con ellas, lo que hay en el contenedor `id` suelta el foco de Tab,
/// que se quedaría en un lugar que ya es otro (F11). Si se nombra `campo`, el foco vuelve a él (`deja`).
pub(crate) fn quita_foco(id: Id, campo: Option<Id>) -> Task<Message> {
    iced::advanced::widget::operate(operation::scope(id, deja(campo)))
}

/// 1 si `si`, y si no 0: a dónde va un tramo.
fn uno_si(si: bool) -> f32 {
    f32::from(u8::from(si))
}

impl<'a> Tocable<'a> {
    pub(crate) fn new(content: impl Into<Element<'a, Message>>, estilo: Estilo) -> Tocable<'a> {
        Tocable {
            content: content.into(),
            flecha: None,
            estilo,
            elegida: estilo,
            elegido: false,
            on_press: None,
            inerte: false,
            suelta_el_foco: false,
            width: Length::Shrink,
            height: Length::Shrink,
            radio: 0.0,
            alfa: 1.0,
            reducir: false,
            marcas: Vec::new(),
            marca: [fade(look::tinta(), 0.0); 2],
            anillo: false,
            sin_espacio: false,
        }
    }

    /// Una flecha tras su contenido, separada `FLECHA_HUECO`, cada uno centrado en su alto: se dibuja corrida lo que
    /// dice `Aspecto::flecha`, sin mover el layout. Solo se dibuja: no recibe eventos.
    pub(crate) fn flecha(mut self, f: impl Into<Element<'a, Message>>) -> Self {
        self.flecha = Some(f.into());
        self
    }

    /// Su estilo cuando está elegido (`si`). Cruza entre `estilo` y este en `MEDIO` con `ease`, o de golpe con
    /// `reducir`; el que nace elegido nace en él, sin cruzar. No lo apaga ni cambia dónde recibe el clic.
    pub(crate) fn elegida(mut self, estilo: Estilo, si: bool) -> Self {
        self.elegida = estilo;
        self.elegido = si;
        self
    }

    /// Lo que manda al soltarlo encima. `None`: apagado.
    pub(crate) fn on_press(mut self, m: Option<Message>) -> Self {
        self.on_press = m;
        self
    }

    /// No responde: su hoja se va o aún no recibe. Lo que traía (encendido, presionado) vuelve a reposo a su tiempo.
    pub(crate) fn inerte(mut self, si: bool) -> Self {
        self.inerte = si;
        self
    }

    /// Inerte, pierde el foco del teclado en su primer evento, en vez de conservarlo (con su anillo) mientras su hoja se
    /// funde: para la que se va mientras otra con el mismo `foco_id` llega (el vistazo).
    pub(crate) fn suelta_el_foco(mut self, si: bool) -> Self {
        self.suelta_el_foco = si;
        self
    }

    pub(crate) fn width(mut self, w: impl Into<Length>) -> Self {
        self.width = w.into();
        self
    }

    pub(crate) fn height(mut self, h: impl Into<Length>) -> Self {
        self.height = h.into();
        self
    }

    /// El radio de las esquinas de su fondo y su borde.
    pub(crate) fn radio(mut self, r: f32) -> Self {
        self.radio = r;
        self
    }

    /// El fundido de su hoja: multiplica el alfa de su fondo, su borde y su letra.
    pub(crate) fn alfa(mut self, a: f32) -> Self {
        self.alfa = a;
        self
    }

    pub(crate) fn reducir(mut self, r: bool) -> Self {
        self.reducir = r;
        self
    }

    /// Rectángulos (desde su esquina) que pinta sobre su contenido en `reposo` y, encima, en `encima`, y que se encogen
    /// con él: las marcas de un proyecto. Van en esos colores tal cual, como lo que trae color propio: sin `alfa` ni
    /// apagado.
    pub(crate) fn marcas(mut self, r: Vec<Rectangle>, reposo: Color, encima: Color) -> Self {
        self.marcas = r;
        self.marca = [reposo, encima];
        self
    }

    /// Lleva el anillo aunque iced no le dé el foco: la pestaña de la capa partida, cuyo foco guarda la app
    /// (`Partida::foco`) y mueve `partida_tecla`.
    pub(crate) fn anillo(mut self, si: bool) -> Self {
        self.anillo = si;
        self
    }

    /// Con el foco, solo Enter lo aprieta: el espacio sigue a quien venga después. Para el renglón del vistazo, que
    /// deja las teclas a la terminal: el espacio de `ls -la` es de la shell (I1).
    pub(crate) fn sin_espacio(mut self, si: bool) -> Self {
        self.sin_espacio = si;
        self
    }

    /// Si responde: con `on_press` y sin `inerte`.
    fn responde(&self) -> bool {
        self.on_press.is_some() && !self.inerte
    }
}

impl Widget<Message, Theme, Renderer> for Tocable<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Pulso>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Pulso::de(self.elegido))
    }

    fn children(&self) -> Vec<Tree> {
        std::iter::once(&self.content)
            .chain(&self.flecha)
            .map(Tree::new)
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.flecha {
            Some(f) => tree.diff_children(&[&self.content, f]),
            None => tree.diff_children(std::slice::from_ref(&self.content)),
        }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let Some(flecha) = &mut self.flecha else {
            return layout::padded(limits, self.width, self.height, Padding::ZERO, |limits| {
                self.content
                    .as_widget_mut()
                    .layout(&mut tree.children[0], renderer, limits)
            });
        };
        // `[contenido, flecha]` en fila, cada uno centrado en su alto.
        let limits = limits.width(self.width).height(self.height);
        let (contenido, resto) = tree.children.split_at_mut(1);
        let f = flecha
            .as_widget_mut()
            .layout(&mut resto[0], renderer, &limits.loose());
        let antes = Size::new(f.size().width + FLECHA_HUECO, 0.0);
        let c = self.content.as_widget_mut().layout(
            &mut contenido[0],
            renderer,
            &limits.loose().shrink(antes),
        );
        let (cs, fs) = (c.size(), f.size());
        let size = limits.resolve(
            self.width,
            self.height,
            Size::new(cs.width + antes.width, cs.height.max(fs.height)),
        );
        let c = c.move_to(Point::new(0.0, (size.height - cs.height) / 2.0));
        let f = f.move_to(Point::new(
            cs.width + FLECHA_HUECO,
            (size.height - fs.height) / 2.0,
        ));
        layout::Node::with_children(size, vec![c, f])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        // Apagado o inerte, Tab no lo alcanza.
        if self.responde() {
            operation.focusable(None, layout.bounds(), tree.state.downcast_mut::<Pulso>());
        }
        operation.traverse(&mut |operation| {
            self.content.as_widget_mut().operate(
                &mut tree.children[0],
                layout.children().next().expect("su contenido"),
                renderer,
                operation,
            );
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let pulso = tree.state.downcast_mut::<Pulso>();
        // Un clic (o un dedo) en cualquier lugar quita el foco del teclado, sin quedarse con el evento: antes de ver si
        // es suyo. Apagado lo pierde al instante; inerte lo conserva para fundirse con su hoja, y lo pierde al volver a
        // responder (su hoja se reabre sobre el mismo árbol).
        if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_))
                | Event::Touch(touch::Event::FingerPressed { .. })
        ) || self.on_press.is_none()
            || pulso.inerte && !self.inerte
            || self.inerte && self.suelta_el_foco
        {
            pulso.desenfoca(shell);
        }
        pulso.inerte = self.inerte;
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().expect("su contenido"),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let pulso = tree.state.downcast_mut::<Pulso>();
        if !self.responde() {
            // No responde ni se queda con nada, pero lo que traía vuelve a reposo a su tiempo, sin saltar: el «×» que
            // cerró su hoja se suelta mientras ella se funde.
            pulso.apretado = false;
            pulso.tecla = None;
            pulso.quiere = (0.0, 0.0);
        } else if shell.is_event_captured() {
            return;
        } else {
            pulso.atiende(
                event,
                cursor.is_over(layout.bounds()),
                &self.on_press,
                self.sin_espacio,
                shell,
            );
        }
        if let Event::Window(window::Event::RedrawRequested(at)) = event {
            let at = *at;
            pulso.now = Some(at);
            let (encima, presionado) = pulso.quiere;
            let dura = |d: Duration| if self.reducir { Duration::ZERO } else { d };
            pulso.encima.ir(encima, dura(MEDIO), at);
            pulso.corre.ir(encima, dura(MEDIO), at);
            pulso.elegido.ir(uno_si(self.elegido), dura(MEDIO), at);
            let baja = presionado > pulso.presionado.destino();
            let dura = dura(if baja { RAPIDO } else { MEDIO });
            pulso.presionado.ir(presionado, dura, at);
            pulso.encoge.ir(presionado, dura, at);
            if pulso.moving(at) {
                shell.request_redraw();
            }
        } else if pulso.quiere != (pulso.encima.destino(), pulso.presionado.destino())
            || uno_si(self.elegido) != pulso.elegido.destino()
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let pulso = tree.state.downcast_ref::<Pulso>();
        let (encima, presionado, encogido, corrido, elegido) = match pulso.now {
            Some(now) => {
                let (e, p) = pulso.en(now);
                (
                    e,
                    p,
                    pulso.encogido(now),
                    pulso.corrido(now),
                    pulso.elegido.at(now),
                )
            }
            None => (
                pulso.encima.destino(),
                pulso.presionado.destino(),
                pulso.encoge.destino(),
                pulso.corre.destino(),
                pulso.elegido.destino(),
            ),
        };
        // De su estilo hacia el de elegido, en todo: los colores, la escala y la flecha.
        let en = |e: f32, p: f32| self.estilo.en(e, p).hacia(&self.elegida.en(e, p), elegido);
        let color = en(encima, presionado);
        let escala = en(encima, encogido).escala;
        let corre = en(corrido, encogido).flecha;
        let alfa = if self.on_press.is_some() {
            self.alfa
        } else {
            self.alfa * APAGADO
        };
        let marca = mezcla(self.marca[0], self.marca[1], encima);
        let b = layout.bounds();
        let (fondo, borde) = (fade(color.fondo, alfa), fade(color.borde, alfa));
        let pinta = |r: &mut Renderer| {
            // Sin caja (un chip del rango, un proyecto), no manda un cuadro que no se vería.
            if fondo.a > 0.0 || borde.a > 0.0 {
                r.fill_quad(
                    renderer::Quad {
                        bounds: b,
                        border: borde_de(borde, self.radio),
                        ..renderer::Quad::default()
                    },
                    fondo,
                );
            }
            let style = renderer::Style {
                text_color: fade(color.tinta, alfa),
            };
            let mut hijos = layout.children();
            self.content.as_widget().draw(
                &tree.children[0],
                r,
                theme,
                &style,
                hijos.next().expect("su contenido"),
                cursor,
                viewport,
            );
            if let Some(f) = &self.flecha {
                let lugar = hijos.next().expect("su flecha");
                r.with_translation(Vector::new(corre, 0.0), |r| {
                    f.as_widget().draw(
                        &tree.children[1],
                        r,
                        theme,
                        &style,
                        lugar,
                        cursor,
                        viewport,
                    );
                });
            }
            for m in &self.marcas {
                r.fill_quad(
                    renderer::Quad {
                        bounds: Rectangle {
                            x: b.x + m.x,
                            y: b.y + m.y,
                            ..*m
                        },
                        ..renderer::Quad::default()
                    },
                    marca,
                );
            }
        };
        if escala == 1.0 {
            pinta(renderer);
        } else {
            let c = b.center();
            renderer.with_transformation(
                Transformation::translate(c.x, c.y)
                    * Transformation::scale(escala)
                    * Transformation::translate(-c.x, -c.y),
                pinta,
            );
        }
        if self.anillo || pulso.foco && self.on_press.is_some() {
            anillo(renderer, b, self.radio, alfa, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> mouse::Interaction {
        if self.responde() && cursor.is_over(layout.bounds()) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

/// El anillo del foco de `Tocable` alrededor de lo que envuelve, cuando `si`: para lo que tiene el foco de la app sin ser
/// un `Tocable` (la pestaña activa de la capa partida, que no tiene clic). Se mide, se dibuja y recibe como lo que
/// envuelve, y no se enfoca.
pub(crate) struct Anillo<'a> {
    content: Element<'a, Message>,
    si: bool,
    radio: f32,
    alfa: f32,
}

impl<'a> Anillo<'a> {
    pub(crate) fn new(content: impl Into<Element<'a, Message>>, si: bool) -> Anillo<'a> {
        Anillo {
            content: content.into(),
            si,
            radio: 0.0,
            alfa: 1.0,
        }
    }

    /// El radio de las esquinas de lo que envuelve, como `Tocable::radio`.
    pub(crate) fn radio(mut self, r: f32) -> Self {
        self.radio = r;
        self
    }

    /// El fundido de su hoja, como `Tocable::alfa`.
    pub(crate) fn alfa(mut self, a: f32) -> Self {
        self.alfa = a;
        self
    }
}

impl Widget<Message, Theme, Renderer> for Anillo<'_> {
    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        if self.si {
            anillo(renderer, layout.bounds(), self.radio, self.alfa, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

#[cfg(test)]
pub(crate) mod tests;
