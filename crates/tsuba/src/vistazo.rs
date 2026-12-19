//! El vistazo (boceto `pie-tocable.html`, `.sube` y `.renglon`): lo que sube encima de una pieza del pie al tocarla.
//! Lleva un rótulo, un título, y lo que haya: un sub, un medidor, cifras, las tiras de las tareas, renglones que llevan
//! a algún lado y una pista. Se arma en cada cuadro desde un `Contenido`, que da la app o un plugin (`Vistazo`), así
//! que siempre está al día. Es una capa más (`Layer::Vistazo`): entra fundiéndose en `MEDIO` y subiendo
//! `VISTAZO_SUBE` px en `LENTO`, y se cierra con Esc, con un clic fuera o tocando su pieza otra vez.

use std::path::{Path, PathBuf};

use cosmic_text::FamilyOwned;
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{Column, Row, canvas, column, container, opaque, pin, row, space, stack, text};
use iced::{
    Border, Center, Color, Element, Fill, Padding, Point, Rectangle, Shadow, Size, Task, Vector,
};
use tsuba_plugin::{ButtonId, ToPlugin, Vistazo};
use unicode_segmentation::UnicodeSegmentation;

use crate::agentes_vista::renglones;
use crate::ajustes::atajos::junto;
use crate::app::{App, Message};
use crate::bindings::{Action, Os};
use crate::cajon::{self, carpeta, nombre_wt};
use crate::dossier::{fantasma, lamina};
use crate::grabados::Grabado;
use crate::header::{cells, cortar, text_width};
use crate::idioma::t;
use crate::input::shortcut;
use crate::layers::Layer;
use crate::layout::Rect;
use crate::look::{self, DISPLAY_FONT, GHOST_FONT, UI_FONT, UI_FONT_NAME, UI_SIZE, fade};
use crate::nombre_y_cara::nombre_lado;
use crate::panel_proyecto::{Leido, carpetas, leido};
use crate::panel_vista::Fundido;
use crate::plan_vista::{Vista, hechas};
use crate::preview::tilde;
use crate::proyecto::ProyectoId;
use crate::status;
use crate::tabs::folder_name;
use crate::taisho_vista::{cuantos, llave, van};
use crate::tocable::{self, Tocable};

/// El ancho del vistazo.
pub(crate) const VISTAZO_ANCHO: f32 = 360.0;
/// Lo que sube al entrar, en px (`.sube { transform: translateY(6px) }`).
pub(crate) const VISTAZO_SUBE: f32 = 6.0;
/// El radio de sus esquinas.
pub(crate) const VISTAZO_RADIO: f32 = 8.0;
/// Lo que lo separa de la línea del pie.
pub(crate) const VISTAZO_HUECO: f32 = 8.0;
/// Lo menos que lo separa de la orilla de la ventana.
pub(crate) const VISTAZO_MARGEN: f32 = 14.0;

// Las medidas del boceto.

/// Su borde y su margen por dentro (`padding: 16px 18px`).
const BORDE: f32 = 1.0;
const PAD_Y: f32 = 16.0;
const PAD_X: f32 = 18.0;
/// El rótulo (`.rotulo`, mono 11 en mayúsculas, `letter-spacing: 0.2em`) y lo que lo separa del título. iced no tiene
/// espaciado entre letras: va letra por letra, separadas `ROTULO_ESPACIADO`.
const ROTULO: f32 = 11.0;
const ROTULO_ESPACIADO: f32 = 0.2 * ROTULO;
const ROTULO_HUECO: f32 = 8.0;
/// El título (`h3`, la letra del nombre del panel del proyecto a 20, renglón de 1.2) y lo que deja abajo.
const TITULO: f32 = 20.0;
const TITULO_H: f32 = 24.0;
const TITULO_ABAJO: f32 = 4.0;
/// El sub (`.sub`, mono 12, renglón de 1.4) y lo que deja abajo.
const SUB: f32 = 12.0;
const SUB_H: f32 = 17.0;
const SUB_ABAJO: f32 = 12.0;
/// El medidor (`.medidor`): su alto, su radio, lo que deja arriba y abajo, y el alfa de su riel.
const MEDIDOR: f32 = 6.0;
const MEDIDOR_RADIO: f32 = 3.0;
const MEDIDOR_ARRIBA: f32 = 6.0;
const MEDIDOR_ABAJO: f32 = 4.0;
const MEDIDOR_RIEL: f32 = 0.12;
/// Las cifras (`.cifras`, mono 12, renglón de 1.4): entre renglones, entre el nombre y el valor, y lo que dejan arriba
/// justo bajo el título (el `margin-top: 8px` de las del modelo); bajo otra parte, lo que esa deje.
const CIFRA: f32 = 12.0;
const CIFRA_H: f32 = 17.0;
const CIFRAS_HUECO: f32 = 6.0;
const CIFRAS_COLUMNA: f32 = 18.0;
const CIFRAS_ARRIBA: f32 = 8.0;
/// Las tiras de las tareas (`.tareas`): su alto, su radio, lo que las separa, lo que dejan arriba y abajo, y el alfa
/// de las que faltan.
const TAREA: f32 = 6.0;
const TAREA_RADIO: f32 = 3.0;
const TAREAS_HUECO: f32 = 4.0;
const TAREAS_ARRIBA: f32 = 10.0;
const TAREAS_ABAJO: f32 = 4.0;
const TAREA_FALTA: f32 = 0.14;
/// Un renglón (`.renglon`, mono 13, renglón de 1.3): su margen por dentro, lo que separa sus partes y su radio. Se sale
/// `RENGLON_PAD_X` del margen del vistazo a cada lado (`margin: 0 -10px`), para que su texto quede alineado.
const RENGLON: f32 = 13.0;
const RENGLON_H: f32 = 17.0;
const RENGLON_PAD_Y: f32 = 8.0;
const RENGLON_PAD_X: f32 = 10.0;
const RENGLON_HUECO: f32 = 10.0;
const RENGLON_RADIO: f32 = 6.0;
/// El punto de «aquí» y el ancho de la marca de un renglón (`.marca`).
const PUNTO: f32 = 6.0;
const MARCA_W: f32 = 16.0;
/// La pista (`.pista`, mono 11, renglón de 1.4): lo que deja arriba, su raya y lo que la separa de la raya.
const PISTA: f32 = 11.0;
const PISTA_H: f32 = 15.0;
const PISTA_ARRIBA: f32 = 12.0;
const PISTA_RAYA: f32 = 1.0;
const PISTA_HUECO: f32 = 10.0;
/// Lo que va al final de un renglón que lleva a otro lugar: no se traduce.
const FLECHA: &str = "›";
/// Cuántos worktrees se ven en el de la rama; los demás, en el cajón.
const WORKTREES: usize = 5;
/// El grabado (`.sube .arte`): lo que mide del alto, lo que se sale por la derecha y por abajo, y su opacidad.
const ARTE_ALTO: f32 = 0.92;
const ARTE_DERECHA: f32 = 6.0;
const ARTE_ABAJO: f32 = 8.0;
const ARTE_ALFA: f32 = 0.15;
/// El kanji fantasma (`.sube .kanji`): su tamaño y lo que lo separa de la derecha y de arriba.
const KANJI: f32 = 64.0;
const KANJI_DERECHA: f32 = 16.0;
const KANJI_ARRIBA: f32 = 6.0;

/// La sombra (`box-shadow: 0 18px 40px rgba(0, 0, 0, .55)`), sin el alfa de la capa.
const SOMBRA: Shadow = Shadow {
    color: Color {
        a: 0.55,
        ..Color::BLACK
    },
    offset: Vector::new(0.0, 18.0),
    blur_radius: 40.0,
};

/// Lo que abre un vistazo: una pieza del pie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mira {
    Carpeta,
    Rama,
    Lado,
    /// El vistazo `id` del plugin `plugin`.
    Plugin {
        plugin: String,
        id: String,
    },
}

/// A dónde lleva un renglón de un vistazo de la app.
#[derive(Clone, Debug, PartialEq)]
pub enum Ir {
    /// El panel fijo del proyecto.
    Panel(ProyectoId),
    /// La carpeta, en el Finder (en Linux, con lo que la abra).
    Finder(PathBuf),
    /// El worktree `w` del proyecto, en su pestaña.
    Worktree(ProyectoId, usize),
    /// El cajón, en el proyecto.
    Cajon(ProyectoId),
    /// La vista completa del plan de la pestaña.
    Plan,
    /// La hoja «Nombre y cara» del proyecto.
    NombreYCara(ProyectoId),
    /// Ajustes → Lados.
    AjustesLados,
}

/// Una tira de las tareas de un plan (`.tareas i`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tarea {
    Hecha,
    Ahora,
    Falta,
}

/// Un renglón (`.renglon`): su marca (un kanji), su texto, lo de su derecha, si es «aquí» y lo que manda al tocarlo.
/// Sin acción no se toca: ni mano ni fondo.
#[derive(Clone, Debug)]
pub(crate) struct Fila {
    pub marca: Option<String>,
    pub texto: String,
    pub der: String,
    pub aqui: bool,
    pub accion: Option<Message>,
}

impl Fila {
    /// Un renglón que lleva a `ir`.
    fn a(texto: impl Into<String>, der: impl Into<String>, ir: Ir) -> Fila {
        Fila {
            marca: None,
            texto: texto.into(),
            der: der.into(),
            aqui: false,
            accion: Some(Message::VistazoIr(ir)),
        }
    }

    /// El de «aquí»: no lleva a ningún lado.
    fn aqui(texto: impl Into<String>, lang: &str) -> Fila {
        Fila {
            marca: None,
            texto: texto.into(),
            der: t(lang, "aqui").to_owned(),
            aqui: true,
            accion: None,
        }
    }
}

/// Lo que muestra un vistazo. Lo vacío no sale: ni sub, ni medidor, ni cifras, ni pista.
#[derive(Clone, Debug)]
pub(crate) struct Contenido {
    pub rotulo: String,
    pub titulo: String,
    pub sub: String,
    /// De 0 a 1.
    pub medidor: Option<f32>,
    /// Nombre y valor.
    pub cifras: Vec<(String, String)>,
    pub tareas: Vec<Tarea>,
    pub filas: Vec<Fila>,
    pub pista: String,
    /// El grabado y el kanji de su fondo (`fondo_de`); sin kanji, solo el grabado.
    pub fondo: Option<(Grabado, Option<char>)>,
}

/// Una parte del vistazo, de arriba abajo, con lo que mide y lo que deja libre arriba y abajo: entre dos va lo mayor de
/// los dos, como los márgenes del boceto.
struct Parte {
    que: Que,
    arriba: f32,
    abajo: f32,
    alto: f32,
}

enum Que {
    Encabezado,
    Sub(Vec<String>),
    Medidor(f32),
    Cifras,
    Tareas,
    Filas,
    Pista(Vec<String>),
}

/// El ancho de lo de adentro: sin el borde ni el margen.
fn adentro(w: f32) -> f32 {
    (w - 2.0 * BORDE - 2.0 * PAD_X).max(0.0)
}

/// El avance de Space Mono a `size`, desde el de `UI_SIZE`.
fn a(advance: f32, size: f32) -> f32 {
    advance * size / UI_SIZE
}

impl Contenido {
    /// Lo que mide de alto la vista, para su rect.
    pub(crate) fn alto(&self, advance: f32) -> f32 {
        medida(&self.partes(advance, VISTAZO_ANCHO))
    }

    /// El de un plugin: sus renglones con botón mandan VistazoClic(plugin, button).
    pub(crate) fn de_plugin(plugin: &str, v: &Vistazo) -> Contenido {
        Contenido {
            rotulo: v.rotulo.clone(),
            titulo: v.titulo.clone(),
            sub: v.sub.clone(),
            medidor: v.medidor,
            cifras: v
                .cifras
                .iter()
                .map(|c| (c.nombre.clone(), c.valor.clone()))
                .collect(),
            tareas: Vec::new(),
            filas: v
                .renglones
                .iter()
                .map(|r| Fila {
                    marca: None,
                    texto: r.texto.clone(),
                    der: r.der.clone(),
                    aqui: false,
                    accion: r
                        .button
                        .clone()
                        .map(|b| Message::VistazoClic(plugin.to_owned(), b)),
                })
                .collect(),
            pista: v.pista.clone(),
            fondo: None,
        }
    }

    /// Lo que lleva, de arriba abajo, en un vistazo de `w`; `advance` es el de la interfaz.
    fn partes(&self, advance: f32, w: f32) -> Vec<Parte> {
        let room = adentro(w);
        let parte = |que, arriba, abajo, alto| Parte {
            que,
            arriba,
            abajo,
            alto,
        };
        let mut partes = vec![parte(
            Que::Encabezado,
            0.0,
            TITULO_ABAJO,
            ROTULO + ROTULO_HUECO + TITULO_H,
        )];
        let lineas = |s: &str, size| renglones(s, a(advance, size), room);
        if !self.sub.trim().is_empty() {
            let sub = lineas(&self.sub, SUB);
            let alto = sub.len() as f32 * SUB_H;
            partes.push(parte(Que::Sub(sub), 0.0, SUB_ABAJO, alto));
        }
        if let Some(m) = self.medidor {
            partes.push(parte(
                Que::Medidor(m.clamp(0.0, 1.0)),
                MEDIDOR_ARRIBA,
                MEDIDOR_ABAJO,
                MEDIDOR,
            ));
        }
        let cifras = self.cifras().count();
        if cifras > 0 {
            let alto = cifras as f32 * CIFRA_H + (cifras - 1) as f32 * CIFRAS_HUECO;
            let bajo_el_titulo = matches!(
                partes.last(),
                Some(Parte {
                    que: Que::Encabezado,
                    ..
                })
            );
            let arriba = if bajo_el_titulo { CIFRAS_ARRIBA } else { 0.0 };
            partes.push(parte(Que::Cifras, arriba, 0.0, alto));
        }
        if !self.tareas.is_empty() {
            partes.push(parte(Que::Tareas, TAREAS_ARRIBA, TAREAS_ABAJO, TAREA));
        }
        if !self.filas.is_empty() {
            let alto = self.filas.len() as f32 * (RENGLON_H + 2.0 * RENGLON_PAD_Y);
            partes.push(parte(Que::Filas, 0.0, 0.0, alto));
        }
        if !self.pista.trim().is_empty() {
            let pista = lineas(&self.pista, PISTA);
            let alto = PISTA_RAYA + PISTA_HUECO + pista.len() as f32 * PISTA_H;
            partes.push(parte(Que::Pista(pista), PISTA_ARRIBA, 0.0, alto));
        }
        partes
    }

    /// Las cifras que llegaron de verdad: con nombre y valor.
    fn cifras(&self) -> impl Iterator<Item = &(String, String)> {
        self.cifras
            .iter()
            .filter(|(n, v)| !n.trim().is_empty() && !v.trim().is_empty())
    }
}

/// Lo que mide de alto un vistazo con `partes`, con su borde y su margen.
fn medida(partes: &[Parte]) -> f32 {
    2.0 * BORDE
        + 2.0 * PAD_Y
        + entre(partes).iter().sum::<f32>()
        + partes.iter().map(|p| p.alto).sum::<f32>()
}

/// Lo que va entre cada parte y la siguiente: lo mayor de lo que deja una abajo y la otra arriba.
fn entre(partes: &[Parte]) -> Vec<f32> {
    partes
        .windows(2)
        .map(|par| par[0].abajo.max(par[1].arriba))
        .collect()
}

/// El vistazo `c` en `at` (px lógicos de la ventana), con el alfa de su capa y `sube` px más abajo de su lugar. El
/// abierto se queda con los clics que caen en él; el que se va no responde.
pub(crate) fn vista<'a>(
    c: Contenido,
    at: Rect,
    alfa: f32,
    sube: f32,
    abierta: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let caja = caja(c, at.w, alfa, abierta, reducir);
    let caja: Element<'a, Message> = if abierta { opaque(caja) } else { caja };
    pin(caja).position(Point::new(at.x, at.y + sube)).into()
}

/// La x de su orilla izquierda: la de la pieza, sin salirse de `ventana_w`.
pub(crate) fn x_de(pieza_x: f32, ventana_w: f32) -> f32 {
    pieza_x
        .min(ventana_w - VISTAZO_ANCHO - VISTAZO_MARGEN)
        .max(VISTAZO_MARGEN)
}

/// La caja del vistazo de `w` de ancho, con el alto que pide lo que lleva (`Contenido::alto`).
fn caja<'a>(c: Contenido, w: f32, alfa: f32, abierta: bool, reducir: bool) -> Element<'a, Message> {
    let advance = crate::font::advance(&FamilyOwned::Name(UI_FONT_NAME.into()), UI_SIZE);
    let partes = c.partes(advance, w);
    let huecos = entre(&partes);
    let room = adentro(w);
    let mut col = Column::new().width(Fill);
    for (i, p) in partes.iter().enumerate() {
        if i > 0 {
            col = col.push(space().height(huecos[i - 1]));
        }
        let pieza = match &p.que {
            // Los renglones se salen del margen; lo demás, no.
            Que::Filas => filas(&c, room, advance, alfa, abierta, reducir),
            que => container(parte(que, &c, room, advance, alfa))
                .padding(Padding::ZERO.left(RENGLON_PAD_X).right(RENGLON_PAD_X))
                .width(Fill)
                .into(),
        };
        col = col.push(pieza);
    }
    let col = container(col)
        .padding(Padding {
            top: PAD_Y,
            bottom: PAD_Y,
            left: PAD_X - RENGLON_PAD_X,
            right: PAD_X - RENGLON_PAD_X,
        })
        .width(Fill);
    // Debajo de todo, su grabado y su kanji.
    let adentro: Element<'a, Message> = match c.fondo {
        Some(f) => {
            let dentro = Size::new(w - 2.0 * BORDE, medida(&partes) - 2.0 * BORDE);
            stack![fondo(f, dentro, alfa), col].into()
        }
        None => col.into(),
    };
    let estilo = estilo_de_la_caja(alfa);
    container(adentro)
        .padding(BORDE)
        .width(w)
        .style(move |_| estilo)
        .into()
}

/// El fondo, el borde y la sombra de la caja, fundidos con `alfa`. El borde que no se ve no pide su px, como
/// `tocable::borde_de`.
fn estilo_de_la_caja(alfa: f32) -> container::Style {
    let borde = fade(look::borde(), alfa);
    container::Style {
        background: Some(fade(look::alzado(), alfa).into()),
        border: Border {
            color: borde,
            width: if borde.a > 0.0 { BORDE } else { 0.0 },
            radius: VISTAZO_RADIO.into(),
        },
        shadow: Shadow {
            color: fade(SOMBRA.color, alfa),
            ..SOMBRA
        },
        ..container::Style::default()
    }
}

/// Dónde va el grabado `g` en un vistazo que mide `dentro` sin su borde: `ARTE_ALTO` de su alto, sin deformarse, y
/// salido `ARTE_DERECHA` por la derecha y `ARTE_ABAJO` por abajo (`.sube .arte`).
fn lugar_del_grabado(g: Grabado, dentro: Size) -> Rectangle {
    let (iw, ih) = g.tamano();
    let h = ARTE_ALTO * dentro.height;
    let w = h * iw / ih;
    Rectangle::new(
        Point::new(
            dentro.width + ARTE_DERECHA - w,
            dentro.height + ARTE_ABAJO - h,
        ),
        Size::new(w, h),
    )
}

/// El fondo de un vistazo que mide `dentro` sin su borde: el grabado, tenue, que solo funde `Fundido::vistazo` (como
/// la `mask` del boceto) hacia la izquierda y hacia abajo para no tapar las cifras, y el kanji fantasma arriba a la
/// derecha. Todo con el alfa de la capa; no se toca.
fn fondo<'a>((g, kanji): (Grabado, Option<char>), dentro: Size, alfa: f32) -> Element<'a, Message> {
    let lugar = lugar_del_grabado(g, dentro);
    let radio = VISTAZO_RADIO - BORDE;
    let kanji_en = [dentro.width - KANJI_DERECHA - KANJI, KANJI_ARRIBA, KANJI];
    stack![
        // Un `stack` no corta su primera capa.
        space(),
        lamina(g, lugar, ARTE_ALFA * alfa),
        canvas(Fundido::vistazo(lugar, radio, alfa))
            .width(Fill)
            .height(Fill),
        fantasma(kanji, kanji_en, alfa),
    ]
    .width(dentro.width)
    .height(dentro.height)
    .clip(true)
    .into()
}

/// El grabado y el kanji de cada vistazo (`.sube .arte`, `.sube .kanji`). Son de la app aunque el contenido venga de
/// un plugin, que no conoce los grabados: los de un plugin van por su id, y uno que la app no conoce no lleva. El de la
/// cuenta lleva el kanji de su lado, `lado`; sin él, solo el grabado.
pub(crate) fn fondo_de(m: &Mira, lado: Option<char>) -> Option<(Grabado, Option<char>)> {
    let (g, k) = match m {
        Mira::Carpeta => (Grabado::Casco, '家'),
        Mira::Rama => (Grabado::Katana, '枝'),
        Mira::Lado => return Some((Grabado::Menpo, lado)),
        Mira::Plugin { id, .. } => match id.as_str() {
            "ctx" => (Grabado::Taisho, '心'),
            "modelo" => (Grabado::Seneca, '智'),
            "limites" => (Grabado::Hoplita, '時'),
            "gasto" => (Grabado::Ronin, '金'),
            _ => return None,
        },
    };
    Some((g, Some(k)))
}

/// Un texto de un renglón en `font` a `size`, con renglón de `alto`, sin partirse, en `color` o, sin él, en el del que
/// lo contiene (la letra de un `Tocable`).
fn letra<'a>(
    s: impl Into<String>,
    font: iced::Font,
    size: f32,
    alto: f32,
    color: Option<Color>,
) -> iced::widget::Text<'a> {
    let t = text(s.into())
        .font(font)
        .size(size)
        .line_height(LineHeight::Absolute(alto.into()))
        .wrapping(Wrapping::None);
    match color {
        Some(c) => t.color(c),
        None => t,
    }
}

/// Una parte que no son los renglones, de `room` de ancho.
fn parte<'a>(que: &Que, c: &Contenido, room: f32, advance: f32, alfa: f32) -> Element<'a, Message> {
    let tinta = fade(look::tinta(), alfa);
    match que {
        Que::Encabezado => column![
            container(espaciado(
                &c.rotulo.to_uppercase(),
                fade(look::apagado(), alfa)
            ))
            .width(Fill)
            .clip(true),
            space().height(ROTULO_HUECO),
            container(letra(
                c.titulo.clone(),
                DISPLAY_FONT,
                TITULO,
                TITULO_H,
                Some(tinta)
            ))
            .width(Fill)
            .clip(true),
        ]
        .into(),
        Que::Sub(lineas) => Column::with_children(lineas.iter().map(|l| {
            letra(
                l.clone(),
                UI_FONT,
                SUB,
                SUB_H,
                Some(fade(look::tenue(), alfa)),
            )
            .into()
        }))
        .into(),
        Que::Medidor(m) => {
            let lleno = container(space())
                .width(room * m)
                .height(MEDIDOR)
                .style(move |_| barra(tinta, MEDIDOR_RADIO));
            let riel = fade(look::tinta(), MEDIDOR_RIEL * alfa);
            container(lleno)
                .width(Fill)
                .height(MEDIDOR)
                .style(move |_| barra(riel, MEDIDOR_RADIO))
                .into()
        }
        Que::Cifras => {
            let adv = a(advance, CIFRA);
            let nombre = fade(look::apagado(), alfa);
            Column::with_children(c.cifras().map(|(n, v)| {
                let cabe = room - CIFRAS_COLUMNA - text_width(cells(v), adv);
                row![
                    letra(
                        cortar(n, adv, cabe.max(0.0)),
                        UI_FONT,
                        CIFRA,
                        CIFRA_H,
                        Some(nombre)
                    ),
                    space::horizontal(),
                    letra(v.clone(), UI_FONT, CIFRA, CIFRA_H, Some(tinta)),
                ]
                .width(Fill)
                .into()
            }))
            .spacing(CIFRAS_HUECO)
            .into()
        }
        Que::Tareas => Row::with_children(c.tareas.iter().map(|t| {
            let color = match t {
                Tarea::Hecha => look::tinta(),
                Tarea::Ahora => look::oxido(),
                Tarea::Falta => fade(look::tinta(), TAREA_FALTA),
            };
            let color = fade(color, alfa);
            container(space())
                .width(Fill)
                .height(TAREA)
                .style(move |_| barra(color, TAREA_RADIO))
                .into()
        }))
        .spacing(TAREAS_HUECO)
        .into(),
        Que::Pista(lineas) => {
            let raya = fade(look::linea_suave(), alfa);
            let apagado = fade(look::apagado(), alfa);
            column![
                container(space())
                    .width(Fill)
                    .height(PISTA_RAYA)
                    .style(move |_| container::Style::default().background(raya)),
                space().height(PISTA_HUECO),
                Column::with_children(
                    lineas
                        .iter()
                        .map(|l| letra(l.clone(), UI_FONT, PISTA, PISTA_H, Some(apagado)).into())
                ),
            ]
            .into()
        }
        // Los renglones van aparte, fuera del margen (`filas`).
        Que::Filas => space().into(),
    }
}

/// El rótulo letra por letra, separadas `ROTULO_ESPACIADO` (`letter-spacing: 0.2em`).
fn espaciado<'a>(rotulo: &str, color: Color) -> Element<'a, Message> {
    Row::with_children(
        rotulo
            .graphemes(true)
            .map(|g| letra(g.to_owned(), UI_FONT, ROTULO, ROTULO, Some(color)).into()),
    )
    .spacing(ROTULO_ESPACIADO)
    .into()
}

/// Una barra de `color` con esquinas de `radio`.
fn barra(color: Color, radio: f32) -> container::Style {
    container::Style::default()
        .background(color)
        .border(Border::default().rounded(radio))
}

/// Los renglones, de `room` más lo que se salen a cada lado.
fn filas<'a>(
    c: &Contenido,
    room: f32,
    advance: f32,
    alfa: f32,
    abierta: bool,
    reducir: bool,
) -> Element<'a, Message> {
    Column::with_children(
        c.filas
            .iter()
            .map(|f| fila(f, room, advance, alfa, abierta, reducir)),
    )
    .width(Fill)
    .into()
}

/// Un renglón (`.renglon`): con acción, un `Tocable` con la mano; sin ella, quieto. El «aquí» lleva su punto de óxido,
/// o su marca, y su texto en tinta.
fn fila<'a>(
    f: &Fila,
    room: f32,
    advance: f32,
    alfa: f32,
    abierta: bool,
    reducir: bool,
) -> Element<'a, Message> {
    let adv = a(advance, RENGLON);
    let mut partes = Row::new().spacing(RENGLON_HUECO).align_y(Center);
    let mut cabe = room;
    if let Some(m) = &f.marca {
        let color = if f.aqui {
            look::tinta()
        } else {
            look::apagado()
        };
        partes = partes.push(
            container(letra(
                m.clone(),
                GHOST_FONT,
                RENGLON,
                RENGLON_H,
                Some(fade(color, alfa)),
            ))
            .center_x(MARCA_W),
        );
        cabe -= MARCA_W + RENGLON_HUECO;
    } else if f.aqui {
        let oxido = fade(look::oxido(), alfa);
        partes = partes.push(
            container(space())
                .width(PUNTO)
                .height(PUNTO)
                .style(move |_| barra(oxido, PUNTO / 2.0)),
        );
        cabe -= PUNTO + RENGLON_HUECO;
    }
    if !f.der.is_empty() {
        cabe -= text_width(cells(&f.der), adv) + RENGLON_HUECO;
    }
    // El «aquí», en tinta; con acción, la letra es la del `Tocable`: `suave`, y tinta encima.
    let color = match (f.aqui, &f.accion) {
        (true, _) => Some(fade(look::tinta(), alfa)),
        (false, Some(_)) => None,
        (false, None) => Some(fade(look::suave(), alfa)),
    };
    partes = partes.push(letra(
        cortar(&f.texto, adv, cabe.max(0.0)),
        UI_FONT,
        RENGLON,
        RENGLON_H,
        color,
    ));
    if !f.der.is_empty() {
        partes = partes.push(space::horizontal()).push(letra(
            f.der.clone(),
            UI_FONT,
            RENGLON,
            RENGLON_H,
            Some(fade(look::tenue(), alfa)),
        ));
    }
    let cuerpo = container(partes.width(Fill))
        .padding(Padding::from([RENGLON_PAD_Y, RENGLON_PAD_X]))
        .width(Fill);
    match &f.accion {
        Some(accion) => Element::new(
            Tocable::new(cuerpo, tocable::renglon(look::suave(), look::tinta()))
                .radio(RENGLON_RADIO)
                .on_press(Some(accion.clone()))
                .inerte(!abierta)
                .suelta_el_foco(true)
                .sin_espacio(true)
                .alfa(alfa)
                .reducir(reducir)
                .width(Fill),
        ),
        None => cuerpo.into(),
    }
}

/// `n` cosas con la clave de una (`una`) o de varias (`varias`, con `{n}`): «1 pestaña», «2 pestañas».
fn cuantas(n: usize, una: &'static str, varias: &'static str, lang: &str) -> String {
    match n {
        1 => t(lang, una).to_owned(),
        n => t(lang, varias).replace("{n}", &n.to_string()),
    }
}

impl App {
    /// Abre el vistazo `m`; si ya estaba abierto, lo cierra, y si había otro, lo cambia. Sin nada que mostrar no se
    /// abre: sería una capa invisible que se come Tab, Esc y el primer clic. Al de un plugin se le dice que se abrió,
    /// con las carpetas del proyecto de la pestaña (`ToPlugin::Vistazo`), para que lea lo que lee al abrir.
    pub(crate) fn mirar(&mut self, m: Mira) -> Task<Message> {
        let capa = Layer::Vistazo(m.clone());
        if self.layers.top() == Some(&capa) {
            self.layers.close(self.now);
            return Task::none();
        }
        if self.contenido(&m).is_none() {
            return Task::none();
        }
        self.layers.open(capa, self.now);
        match (m, self.focused) {
            (Mira::Plugin { plugin, id }, Some(pane)) => {
                let abierto = ToPlugin::Vistazo {
                    pane: self.pane_ref(pane),
                    id,
                    dirs: self.carpetas_de_la_pestana(),
                };
                self.plugins.send_to(&plugin, &abierto);
                Task::none()
            }
            // Los worktrees se leen como al asomarse al panel del proyecto, si hace falta; llegan con el vistazo
            // abierto.
            (Mira::Rama, _) => match self.tabs.get(self.active) {
                Some(tab) => self.leer_proyecto(&tab.proyecto.clone(), false),
                None => Task::none(),
            },
            _ => Task::none(),
        }
    }

    /// Lo que muestra el vistazo `m`, si lo hay: el de un plugin, con el avance de la pestaña si lo pide, o el de la
    /// carpeta, la rama o la cuenta.
    pub(crate) fn contenido(&self, m: &Mira) -> Option<Contenido> {
        let mut c = match m {
            Mira::Plugin { plugin, id } => {
                let v = self.vistazo_de(plugin, id)?;
                let mut c = Contenido::de_plugin(plugin, v);
                if v.avance {
                    self.con_el_avance(&mut c);
                }
                c
            }
            Mira::Carpeta => self.de_la_carpeta()?,
            Mira::Rama => self.de_la_rama()?,
            Mira::Lado => self.de_la_cuenta()?,
        };
        c.fondo = fondo_de(m, self.kanji_del_lado());
        Some(c)
    }

    /// El kanji del lado del panel con foco: el de por omisión o el de uno de la lista. Uno que ya no está, ninguno.
    fn kanji_del_lado(&self) -> Option<char> {
        match self.focused.and_then(|p| self.panes.get(&p)?.lado.clone()) {
            None => Some(self.lados.omision.kanji),
            Some(id) => self.lados.buscar(&id).map(|l| l.kanji),
        }
    }

    /// La carpeta de la pestaña (`.sube#s-carpeta`). En un proyecto, su panel: su nombre, la carpeta, cuántas pestañas
    /// y cuántos agentes tiene, y lo que lleva a su panel. Fuera de uno, solo la carpeta. Sin saber la carpeta de la
    /// pestaña, la del proyecto.
    fn de_la_carpeta(&self) -> Option<Contenido> {
        let tab = self.tabs.get(self.active)?;
        let lang = self.lang;
        let home = self.home.as_deref();
        let id = &tab.proyecto;
        let dir = match (carpeta(self, tab), id) {
            (Some(dir), _) => dir,
            (None, ProyectoId::Repo(root)) => root.as_path(),
            (None, ProyectoId::Sueltas) => return None,
        };
        let abrir = match self.os {
            Os::Mac => "abrir-en-finder",
            Os::Linux => "abrir-la-carpeta",
        };
        let mut c = Contenido {
            rotulo: t(lang, "vistazo-carpeta").into(),
            titulo: folder_name(dir, home).unwrap_or_else(|| tilde(dir, home)),
            sub: tilde(dir, home),
            medidor: None,
            cifras: Vec::new(),
            tareas: Vec::new(),
            filas: vec![Fila::a(
                t(lang, abrir),
                FLECHA,
                Ir::Finder(dir.to_path_buf()),
            )],
            pista: String::new(),
            fondo: None,
        };
        if *id == ProyectoId::Sueltas {
            return Some(c);
        }
        let pestanas = self.tabs.iter().filter(|t| &t.proyecto == id).count();
        let agentes = self.todos_los_agentes_de(id).len();
        c.rotulo = t(lang, "vistazo-proyecto").into();
        c.titulo = self.proyectos.nombre(id);
        c.sub = format!(
            "{} · {}",
            c.sub,
            cuantas(pestanas, "una-pestana", "n-pestanas", lang)
        );
        c.filas.push(Fila::a(
            t(lang, "comandos-del-proyecto"),
            FLECHA,
            Ir::Panel(id.clone()),
        ));
        if agentes > 0 {
            c.sub = format!(
                "{} · {}",
                c.sub,
                cuantas(agentes, "un-agente", "n-agentes", lang)
            );
            c.filas.push(Fila::a(
                t(lang, "agentes-del-proyecto"),
                format!("{agentes} {FLECHA}"),
                Ir::Panel(id.clone()),
            ));
        }
        Some(c)
    }

    /// Los worktrees del proyecto de la pestaña (`.sube#s-rama`), con su rama de título: en el orden del cajón y con lo
    /// que dice a su derecha, hasta `WORKTREES`; los demás, en el cajón. Los que ya leyó su panel (`mirar` lo manda a
    /// leer). Fuera de un proyecto, ninguno.
    fn de_la_rama(&self) -> Option<Contenido> {
        let rama = self.branch.name()?;
        let tab = self.tabs.get(self.active)?;
        let id = &tab.proyecto;
        if *id == ProyectoId::Sueltas {
            return None;
        }
        let lang = self.lang;
        let leido = leido(self, id);
        let leidos = leido.map_or(&[][..], |l| l.worktrees.as_slice());
        let worktrees = leido.map(Leido::lista).unwrap_or_default();
        let aqui = cajon::aqui(self, id, &worktrees);
        // Los primeros; si el de aquí no cae entre ellos, ocupa el último lugar.
        let mut vistos: Vec<usize> = (0..leidos.len().min(WORKTREES)).collect();
        if let Some(a) = aqui.filter(|&a| a >= WORKTREES) {
            vistos[WORKTREES - 1] = a;
        }
        let mut filas: Vec<Fila> = vistos
            .into_iter()
            .map(|w| {
                let (wt, cambios) = &leidos[w];
                if aqui == Some(w) {
                    return Fila::aqui(nombre_wt(wt), lang);
                }
                let der = match self.dice_wt(id, &worktrees, w, *cambios, lang) {
                    Some(dice) => format!("{dice} {FLECHA}"),
                    None => FLECHA.into(),
                };
                Fila::a(nombre_wt(wt), der, Ir::Worktree(id.clone(), w))
            })
            .collect();
        if leidos.len() > WORKTREES {
            let todos = t(lang, "ver-en-el-cajon").replace("{n}", &leidos.len().to_string());
            filas.push(Fila::a(todos, FLECHA, Ir::Cajon(id.clone())));
        }
        filas.push(Fila::a(
            t(lang, "nuevo-worktree"),
            "",
            Ir::Cajon(id.clone()),
        ));
        Some(Contenido {
            rotulo: t(lang, "vistazo-worktrees").into(),
            titulo: rama.to_owned(),
            sub: String::new(),
            medidor: None,
            cifras: Vec::new(),
            tareas: Vec::new(),
            filas,
            pista: String::new(),
            fondo: None,
        })
    }

    /// El lado del panel con foco, el que dice su pieza (`.sube#s-cuenta`), y los demás como los lista Ajustes →
    /// Lados: el de por omisión primero. Otro lado lleva a «Nombre y cara» del proyecto, donde se elige; en «Sueltas»,
    /// que no tiene, a Ajustes → Lados. Dice que el proyecto vive ahí solo si es su lado. Uno que ya no está en la
    /// lista es «sin lado», como en la pieza, y ninguno es el de aquí.
    fn de_la_cuenta(&self) -> Option<Contenido> {
        let tab = self.tabs.get(self.active)?;
        let id = &tab.proyecto;
        let lang = self.lang;
        let suyo = self.focused.and_then(|p| self.panes.get(&p)?.lado.clone());
        let ir = match id {
            ProyectoId::Repo(_) => Ir::NombreYCara(id.clone()),
            ProyectoId::Sueltas => Ir::AjustesLados,
        };
        let lados = std::iter::once((None, self.lados.omision.kanji)).chain(
            self.lados
                .otros
                .iter()
                .map(|l| (Some(l.id.clone()), l.kanji)),
        );
        // Que el proyecto vive en este lado, solo si es verdad: el panel pudo quedarse en el de antes.
        let vive = match id {
            ProyectoId::Repo(_) if suyo == self.lado_de(id) => {
                t(lang, "vive-en-este-lado").replace("{nombre}", &self.proyectos.nombre(id))
            }
            _ => String::new(),
        };
        let mut titulo = t(lang, "lado-quitado").to_owned();
        let mut filas: Vec<Fila> = lados
            .map(|(lado, kanji)| {
                let nombre = nombre_lado(lado.as_ref(), &self.lados, lang);
                let fila = if lado == suyo {
                    titulo = format!("{kanji} {nombre}");
                    Fila::aqui(nombre, lang)
                } else {
                    Fila::a(nombre, "", ir.clone())
                };
                Fila {
                    marca: Some(kanji.to_string()),
                    ..fila
                }
            })
            .collect();
        let ajustes = format!(
            "{} → {}",
            t(lang, "ajustes"),
            crate::ajustes::nombre(crate::ajustes::lados::ID, lang)
        );
        filas.push(Fila::a(ajustes, FLECHA, Ir::AjustesLados));
        Some(Contenido {
            rotulo: t(lang, "vistazo-cuenta").into(),
            titulo,
            sub: vive,
            medidor: None,
            cifras: Vec::new(),
            tareas: Vec::new(),
            filas,
            pista: String::new(),
            fondo: None,
        })
    }

    /// Debajo del contexto, el tablero del taisho de la pestaña o, si no hay, su plan (`.sube#s-ctx`): su nombre de
    /// título, cómo va y lo que lo abre completo. Sin ninguno, el contexto solo.
    fn con_el_avance(&self, c: &mut Contenido) {
        let lang = self.lang;
        let abrir = format!(
            "{} {FLECHA}",
            junto(self.os, shortcut(self.os, Action::Plan))
        );
        if let Some(card) = self.taisho_a_la_vista() {
            c.titulo = card.title.clone();
            c.sub = format!("taisho · {}", cuantos(card, lang));
            c.cifras.push((t(lang, "tareas").into(), van(card)));
            c.filas
                .push(Fila::a(t(lang, "abrir-el-tablero"), abrir, Ir::Plan));
        } else if let Some(card) = self.plan_a_la_vista() {
            c.titulo = card.name.clone();
            if let Some(tarea) = card.current.as_ref().filter(|_| card.total > 0) {
                let de = t(lang, "tarea-de")
                    .replace("{n}", &tarea.n.to_string())
                    .replace("{total}", &card.total.to_string());
                c.cifras.push((tarea.title.clone(), de));
            }
            let total = card.total as usize;
            let hechas = hechas(card).min(total);
            let ahora = usize::from(card.current.is_some()).min(total - hechas);
            c.tareas = std::iter::repeat_n(Tarea::Hecha, hechas)
                .chain(std::iter::repeat_n(Tarea::Ahora, ahora))
                .chain(std::iter::repeat_n(Tarea::Falta, total - hechas - ahora))
                .collect();
            c.filas
                .push(Fila::a(t(lang, "abrir-el-plan"), abrir, Ir::Plan));
        }
    }

    /// Dónde va el vistazo `m`, en px lógicos de la ventana: `VISTAZO_HUECO` sobre la línea del pie, con su orilla
    /// izquierda en la de su pieza (`x_de`). Sin su pieza en el pie (`status::sitios`) o sin contenido, ninguno.
    pub(crate) fn vistazo_rect(&self, m: &Mira) -> Option<Rect> {
        let pieza = self.sitio_de(m)?;
        let alto = self.contenido(m)?.alto(self.ui_advance);
        let pie = self.chrome_del_pie().footer;
        Some(Rect {
            x: x_de(pieza.x, pie.x + pie.w),
            y: (pie.y - VISTAZO_HUECO - alto).max(0.0),
            w: VISTAZO_ANCHO,
            h: alto,
        })
    }

    /// Un renglón de un vistazo que lleva a otro lugar de la app: el vistazo se cierra y se va ahí.
    pub(crate) fn vistazo_ir(&mut self, ir: Ir) -> Task<Message> {
        self.cerrar_vistazo();
        match ir {
            Ir::Panel(id) => self.fijar_proyecto(id),
            Ir::Finder(dir) => {
                (self.abre_carpeta)(dir.into_os_string());
                Task::none()
            }
            Ir::Worktree(id, w) => {
                let worktrees = leido(self, &id).map(Leido::lista).unwrap_or_default();
                if w < worktrees.len() {
                    self.ir_al_worktree(&id, &worktrees, w)
                } else {
                    Task::none()
                }
            }
            Ir::Cajon(id) => self.abrir_cajon(Some(id)),
            Ir::Plan => {
                let id = match (self.taisho_a_la_vista(), self.plan_a_la_vista()) {
                    (Some(card), _) => llave(card),
                    (None, Some(card)) => card.id.clone(),
                    (None, None) => return Task::none(),
                };
                self.ver_plan(id, Vista::Completa);
                Task::none()
            }
            Ir::NombreYCara(id) => self.editar_proyecto(id),
            Ir::AjustesLados => self.abrir_ajustes_en(crate::ajustes::lados::ID),
        }
    }

    /// Un renglón con botón del vistazo de `plugin`: se lo dice como `clicked` con `layer: "vistazo"`, y el vistazo se
    /// cierra.
    pub(crate) fn vistazo_clic(&mut self, plugin: &str, button: ButtonId) {
        self.plugins.send_to(
            plugin,
            &ToPlugin::Clicked {
                layer: "vistazo".into(),
                button,
            },
        );
        self.cerrar_vistazo();
    }

    /// Cierra el vistazo de arriba si ya no se puede pintar (`vistazo_rect`): su plugin lo quitó (`Vistazos []`, otro
    /// id) o se apagó, o su pieza se fue del pie (`status::sitios`): el campo dejó de llegar o ya no cabe (la ventana,
    /// un aviso, una pastilla, la página). Arriba e invisible se comería Tab, Esc y el primer clic. Corre tras cada
    /// mensaje (`App::update`); sin un vistazo arriba no hace la cuenta.
    ///
    /// Tras un `Status` de `campos_de`, a uno de sus vistazos se le da hasta el mensaje siguiente: sus `Vistazos`
    /// llegan aparte, y si cambió cuántos campos hay, los índices viejos no apuntan a su pieza.
    pub(crate) fn vistazo_sin_lugar(&mut self, campos_de: Option<&str>) {
        if let Some(Layer::Vistazo(m)) = self.layers.top()
            && !matches!(m, Mira::Plugin { plugin, .. } if Some(plugin.as_str()) == campos_de)
            && self.vistazo_rect(m).is_none()
        {
            self.layers.close(self.now);
        }
    }

    /// Cierra el vistazo, si está arriba.
    fn cerrar_vistazo(&mut self) {
        if matches!(self.layers.top(), Some(Layer::Vistazo(_))) {
            self.layers.close(self.now);
        }
    }

    /// Dónde está la pieza del pie que abre `m`.
    fn sitio_de(&self, m: &Mira) -> Option<Rect> {
        let sitios = status::sitios(&self.chrome_del_pie(), &self.pie());
        #[cfg(test)]
        let sitios: Vec<_> = self
            .sitios_de_prueba
            .iter()
            .cloned()
            .chain(sitios)
            .collect();
        sitios.into_iter().find(|(de, _)| de == m).map(|(_, r)| r)
    }

    /// Las carpetas del proyecto de la pestaña con foco, las mismas que se dicen al abrir su panel (la raíz y los
    /// worktrees que ya se leyeron); fuera de un proyecto, la carpeta de la pestaña, si se sabe.
    fn carpetas_de_la_pestana(&self) -> Vec<PathBuf> {
        let Some(tab) = self.tabs.get(self.active) else {
            return Vec::new();
        };
        match &tab.proyecto {
            ProyectoId::Repo(root) => carpetas(root, leido(self, &tab.proyecto)),
            ProyectoId::Sueltas => carpeta(self, tab)
                .map(Path::to_path_buf)
                .into_iter()
                .collect(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Instant;

    use iced::advanced::widget::Id;
    use iced::advanced::widget::operation::focusable::{Count, count};
    use iced::advanced::widget::operation::{Outcome, scope};
    use iced::keyboard::key::{Code, Named, Physical};
    use iced::keyboard::{self, Key, Modifiers};
    use iced::{Size, mouse};
    use tsuba_plugin::{
        BlockedKind, Cifra, FromPlugin, PlanCard, PlanTask, Renglon, RunState, TaishoPlan,
    };
    use tsuba_term::{Cmd, Mods, MouseAction, MouseButton, MouseInput};

    use super::*;
    use crate::ajustes::SECCIONES;
    use crate::bindings::Os;
    use crate::header::tests::{is, px};
    use crate::lados::{Lado, LadoId, Lados};
    use crate::layers::Layers;
    use crate::look::{LENTO, MEDIO, sobre};
    use crate::palette::tests::{Ui, fraunces, space_mono};
    use crate::panel_proyecto::Leido;
    use crate::panel_proyecto::tests::{donde, textos_de};
    use crate::panel_proyecto::tests::{llega, wt};
    use crate::panel_vista::tests::{TRABAJA, dice, en_carpeta};
    use crate::plan_vista::Vista;
    use crate::plan_vista::tests::{llega as llega_el_plan, plan_7};
    use crate::sheet_spec::tests::{click, widgets_click};
    use crate::tab_life::tests::{with_projects, with_tabs};
    use crate::tabs::Tab;
    use crate::taisho_vista::tests::{al_mando, llega as llega_el_tablero};
    use crate::taisho_vista::{llave, van};
    use crate::tema::Tema;
    use crate::tocable::tests::{Viva, mano};

    /// Donde se dibuja una vista sola, y dónde va en ella.
    const VENTANA: Size = Size::new(480.0, 420.0);
    const X: f32 = 40.0;
    const Y: f32 = 40.0;
    /// La pieza de la prueba, sobre la línea del pie de `with_tabs` (800 − 38).
    const PIEZA: Rect = Rect {
        x: 300.0,
        y: 762.0,
        w: 80.0,
        h: 32.0,
    };

    fn fuentes() {
        space_mono();
        fraunces();
        look::poner_tema(Tema::hueso());
    }

    fn avance() -> f32 {
        crate::font::advance(&FamilyOwned::Name(UI_FONT_NAME.into()), UI_SIZE)
    }

    fn renglon(texto: &str, button: &str) -> Renglon {
        Renglon {
            texto: texto.into(),
            der: "⌘⇧U ›".into(),
            button: Some(button.into()),
        }
    }

    /// El vistazo de ctx del boceto, con dos cifras y un renglón.
    fn de_ctx() -> Vistazo {
        Vistazo {
            id: "ctx".into(),
            campos: vec![0],
            rotulo: "Contexto y avance".into(),
            titulo: "Lo que se toca".into(),
            sub: "taisho · 4 planes".into(),
            medidor: Some(0.23),
            cifras: vec![
                Cifra {
                    nombre: "contexto usado".into(),
                    valor: "23 % · queda 77 %".into(),
                },
                Cifra {
                    nombre: "libre".into(),
                    valor: "106 k".into(),
                },
            ],
            renglones: vec![renglon("Abrir el consumo", "consumo")],
            pista: String::new(),
            avance: false,
        }
    }

    fn ctx() -> Mira {
        Mira::Plugin {
            plugin: "agentes".into(),
            id: "ctx".into(),
        }
    }

    /// `c` en su lugar de la ventana de prueba.
    fn en(c: &Contenido) -> Rect {
        Rect {
            x: X,
            y: Y,
            w: VISTAZO_ANCHO,
            h: c.alto(avance()),
        }
    }

    /// Dónde empieza cada parte de `c`, desde arriba de la caja.
    fn arriba_de(c: &Contenido) -> Vec<f32> {
        let partes = c.partes(avance(), VISTAZO_ANCHO);
        let huecos = entre(&partes);
        let mut y = BORDE + PAD_Y;
        let mut ys = Vec::new();
        for (i, p) in partes.iter().enumerate() {
            if i > 0 {
                y += huecos[i - 1];
            }
            ys.push(y);
            y += p.alto;
        }
        ys
    }

    /// Los vistazos de `agentes` para el panel 100, con ctx anclado en `PIEZA` y estos renglones.
    fn con_vistazo(app: &mut App, renglones: Vec<Renglon>) {
        let pane = app.pane_ref(100);
        let vistazo = Vistazo {
            renglones,
            ..de_ctx()
        };
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Vistazos {
                pane,
                vistazos: vec![vistazo],
            },
        ));
        app.sitios_de_prueba = vec![(ctx(), PIEZA)];
    }

    fn tecla(key: Key, code: Code, text: Option<&str>) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
            text: text.map(Into::into),
            repeat: false,
        }
    }

    fn suelta(key: Key, code: Code) -> keyboard::Event {
        keyboard::Event::KeyReleased {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::empty(),
        }
    }

    /// Lo último que se le mandó a un plugin, y a cuál.
    fn al_plugin(app: &App) -> Option<(Option<String>, ToPlugin)> {
        app.plugins.sent.borrow().last().cloned()
    }

    #[test]
    fn the_glance_draws_like_the_sketch() {
        fuentes();
        let mut c = Contenido::de_plugin("agentes", &de_ctx());
        c.tareas = vec![Tarea::Hecha, Tarea::Ahora, Tarea::Falta];
        let at = en(&c);
        let textos = textos_de(vista(c.clone(), at, 1.0, 0.0, true, false), VENTANA);
        // El rótulo, en mayúsculas y letra por letra, con su espaciado de 0.2 em, sobre el título.
        let letras: Vec<_> = textos
            .iter()
            .filter(|(t, _)| t.chars().count() == 1)
            .collect();
        let dice: String = letras.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(dice, "CONTEXTO Y AVANCE");
        let (rotulo, segunda) = (letras[0].1, letras[1].1);
        let paso = a(avance(), ROTULO) + 0.2 * ROTULO;
        assert!(
            (segunda.x - rotulo.x - paso).abs() < 0.5,
            "{rotulo:?} {segunda:?}"
        );
        let titulo = donde(&textos, "Lo que se toca");
        assert!(
            rotulo.y + rotulo.height <= titulo.y,
            "{rotulo:?} {titulo:?}"
        );
        assert!((rotulo.x - (X + BORDE + PAD_X)).abs() < 1.0, "{rotulo:?}");
        // Cada cifra con su valor a la derecha, en su renglón.
        let derecha = X + VISTAZO_ANCHO - BORDE - PAD_X;
        for (nombre, valor) in [("contexto usado", "23 % · queda 77 %"), ("libre", "106 k")] {
            let (n, v) = (donde(&textos, nombre), donde(&textos, valor));
            assert!((n.y - v.y).abs() < 1.0, "{nombre}: {n:?} {v:?}");
            assert!((v.x + v.width - derecha).abs() <= 1.0, "{valor}: {v:?}");
        }
        // El renglón, al fondo, con su texto alineado con lo demás.
        let fila = donde(&textos, "Abrir el consumo");
        assert!(fila.y > donde(&textos, "libre").y, "{fila:?}");
        assert!((fila.x - rotulo.x).abs() < 1.0, "{fila:?}");

        let mut v = Viva::de(vista(c.clone(), at, 1.0, 0.0, true, false), VENTANA);
        let p = v.pixeles(mouse::Cursor::Unavailable);
        let en_px = |x: f32, y: f32| px(&p, VENTANA.width, x, y);
        let alzado = look::alzado();
        // Fondo alzado, borde de 1 px y la esquina redonda: ahí se ve la ventana.
        assert!(
            is(en_px(X + 12.0, Y + 6.0), alzado),
            "{:?}",
            en_px(X + 12.0, Y + 6.0)
        );
        let borde = sobre(look::borde(), look::borde().a, alzado);
        let medio = Y + at.h / 2.0;
        for (x, y) in [
            (X, medio),
            (X + at.w - 1.0, medio),
            (X + 60.0, Y),
            (X + 60.0, Y + at.h - 1.0),
        ] {
            assert!(
                is(en_px(x, y), borde),
                "borde en ({x}, {y}): {:?}",
                en_px(x, y)
            );
        }
        assert_eq!(en_px(X, Y), [0, 0, 0], "la esquina va redonda");
        assert!(is(en_px(X + 1.0, medio), alzado), "el borde mide 1 px");
        // Debajo del borde de abajo ya no hay vistazo: la columna mide `alto()`.
        assert!(!is(en_px(X + 60.0, Y + at.h + 1.0), alzado));
        let natural = Viva::de(caja(c.clone(), VISTAZO_ANCHO, 1.0, true, false), VENTANA)
            .node
            .size()
            .height;
        assert!((natural - at.h).abs() <= 1.0, "{natural} ≠ {}", at.h);

        // El medidor: lleno en tinta hasta el 23 %, y el riel al 12 %.
        let ys = arriba_de(&c);
        let x0 = X + BORDE + PAD_X;
        let room = adentro(VISTAZO_ANCHO);
        let tinta = look::tinta();
        let y_medidor = Y + ys[2] + MEDIDOR / 2.0;
        // Entre el medidor y las cifras, 4 px, como el boceto.
        assert_eq!(ys[3] - (ys[2] + MEDIDOR), 4.0);
        assert!(is(en_px(x0 + room * 0.1, y_medidor), tinta));
        let riel = sobre(tinta, MEDIDOR_RIEL, alzado);
        assert!(
            is(en_px(x0 + room * 0.6, y_medidor), riel),
            "{:?}",
            en_px(x0 + room * 0.6, y_medidor)
        );
        // Las tiras: hecha en tinta, ahora en óxido y la que falta en tinta al 14 %.
        let y_tareas = Y + ys[4] + TAREA / 2.0;
        let tira = (room - 2.0 * TAREAS_HUECO) / 3.0;
        let centro = |i: f32| x0 + i * (tira + TAREAS_HUECO) + tira / 2.0;
        assert!(is(en_px(centro(0.0), y_tareas), tinta));
        assert!(is(en_px(centro(1.0), y_tareas), look::oxido()));
        let falta = sobre(tinta, TAREA_FALTA, alzado);
        assert!(
            is(en_px(centro(2.0), y_tareas), falta),
            "{:?}",
            en_px(centro(2.0), y_tareas)
        );
    }

    #[test]
    fn only_rows_that_act_show_the_hand() {
        fuentes();
        let c = Contenido {
            rotulo: "Worktrees del proyecto".into(),
            titulo: "kiosko-api".into(),
            sub: String::new(),
            medidor: None,
            cifras: vec![("ventana de 5 h".into(), "10 %".into())],
            tareas: Vec::new(),
            filas: vec![
                Fila {
                    marca: None,
                    texto: "main".into(),
                    der: "aquí".into(),
                    aqui: true,
                    accion: None,
                },
                Fila {
                    marca: Some("公".into()),
                    texto: "interaccion-3".into(),
                    der: "36 commits ›".into(),
                    aqui: false,
                    accion: Some(Message::CloseLayer),
                },
                // El mismo texto en un «aquí» con acción y en otro renglón con acción: el del «aquí», en tinta.
                Fila {
                    marca: None,
                    texto: "plan-11".into(),
                    der: String::new(),
                    aqui: true,
                    accion: Some(Message::CloseLayer),
                },
                Fila {
                    marca: None,
                    texto: "plan-11".into(),
                    der: String::new(),
                    aqui: false,
                    accion: Some(Message::CloseLayer),
                },
            ],
            pista: "Tocar una rama la abre en una pestaña nueva.".into(),
            fondo: None,
        };
        let at = en(&c);
        let textos = textos_de(vista(c.clone(), at, 1.0, 0.0, true, false), VENTANA);
        // La que se va no responde: sin mano, y un clic no manda nada. No es `opaque`: no dice nada del puntero
        // (`None`), y decide lo de debajo.
        let mut yendo = Viva::de(vista(c.clone(), at, 1.0, 0.0, false, false), VENTANA);
        let sobre_fila = mouse::Cursor::Available(donde(&textos, "interaccion-3").center());
        assert_eq!(mano(&yendo, sobre_fila), mouse::Interaction::None);
        yendo.raton(mouse::Event::ButtonPressed(mouse::Button::Left), sobre_fila);
        yendo.raton(
            mouse::Event::ButtonReleased(mouse::Button::Left),
            sobre_fila,
        );
        assert!(yendo.mensajes.is_empty(), "{:?}", yendo.mensajes);
        let mut v = Viva::de(vista(c, at, 1.0, 0.0, true, false), VENTANA);
        let sobre_el = |t: &str| mouse::Cursor::Available(donde(&textos, t).center());
        let tocable = donde(&textos, "interaccion-3");
        assert_eq!(
            mano(&v, sobre_el("interaccion-3")),
            mouse::Interaction::Pointer
        );
        // A lo ancho del renglón, también fuera de su texto.
        let hueco = Point::new(tocable.x + tocable.width + 30.0, tocable.center_y());
        assert_eq!(
            mano(&v, mouse::Cursor::Available(hueco)),
            mouse::Interaction::Pointer
        );
        for quieto in ["main", "aquí", "10 %", "ventana de 5 h", "kiosko-api"] {
            assert_eq!(
                mano(&v, sobre_el(quieto)),
                mouse::Interaction::Idle,
                "{quieto}"
            );
        }
        assert_eq!(
            mano(&v, sobre_el("Tocar una rama la abre en una pestaña nueva.")),
            mouse::Interaction::Idle
        );
        // El «aquí» con acción va en tinta; el otro, en `suave`: su px más claro lo es menos.
        let p = v.pixeles(mouse::Cursor::Unavailable);
        let planes: Vec<_> = textos
            .iter()
            .filter(|(t, _)| t == "plan-11")
            .map(|(_, r)| *r)
            .collect();
        let claro = |r: &iced::Rectangle| {
            let mut max = 0;
            for y in r.y as usize..(r.y + r.height) as usize {
                for x in r.x as usize..(r.x + r.width) as usize {
                    max = max.max(px(&p, VENTANA.width, x as f32, y as f32)[0]);
                }
            }
            max
        };
        let (aqui, otro) = (claro(&planes[0]), claro(&planes[1]));
        assert!(aqui > otro + 10, "aquí {aqui}, otro {otro}");
        // Encima, a `MEDIO`, el fondo del renglón con acción es tinta al 6 %; en reposo, alzado.
        let [reposo, _, encima] = v.llega(hueco, Instant::now());
        let en_px = |p: &[u8]| px(p, VENTANA.width, hueco.x, hueco.y);
        assert!(is(en_px(&reposo), look::alzado()), "{:?}", en_px(&reposo));
        let seis = sobre(look::tinta(), tocable::FONDO_ENCIMA, look::alzado());
        assert!(is(en_px(&encima), seis), "{:?}", en_px(&encima));
    }

    #[test]
    fn the_glance_rises_six_px_and_fades_in_medio() {
        let t0 = Instant::now();
        let capa = Layer::Vistazo(Mira::Lado);
        let mut layers = Layers::default();
        layers.open(capa.clone(), t0);
        assert_eq!(layers.alpha(&capa, t0), 0.0);
        assert_eq!(layers.rise(&capa, t0, false), VISTAZO_SUBE);
        let medio = layers.alpha(&capa, t0 + MEDIO / 2);
        assert!((medio - look::ease(0.5)).abs() < 0.01, "{medio}");
        assert_eq!(layers.alpha(&capa, t0 + MEDIO), 1.0);
        let sube = layers.rise(&capa, t0 + LENTO / 2, false);
        assert!(sube > 0.0 && sube < VISTAZO_SUBE, "{sube}");
        assert!(
            (sube - VISTAZO_SUBE * (1.0 - look::sale(0.5))).abs() < 0.05,
            "{sube}"
        );
        assert_eq!(layers.rise(&capa, t0 + LENTO, false), 0.0);
        // Con «reducir», no sube desde el primer cuadro.
        assert_eq!(layers.rise(&capa, t0, true), 0.0);
        // Al cerrar, se va en `MEDIO`.
        let t1 = t0 + LENTO;
        layers.close(t1);
        assert!(layers.alpha(&capa, t1 + MEDIO / 2) > 0.0);
        assert_eq!(layers.alpha(&capa, t1 + MEDIO), 0.0);
        // Las demás capas siguen fundiéndose en `LENTO`.
        layers.open(Layer::Palette, t1);
        assert!(layers.alpha(&Layer::Palette, t1 + MEDIO) < 1.0);
    }

    #[test]
    fn the_glance_stays_inside_the_window() {
        assert_eq!(x_de(10.0, 1200.0), 14.0);
        assert_eq!(x_de(1000.0, 1200.0), 1200.0 - 360.0 - 14.0);
        assert_eq!(x_de(500.0, 300.0), 14.0);
        assert_eq!(x_de(400.0, 1200.0), 400.0);
    }

    #[test]
    fn the_glance_sits_over_its_piece() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        con_vistazo(&mut app, Vec::new());
        let at = app.vistazo_rect(&ctx()).expect("con su pieza");
        let alto = app
            .contenido(&ctx())
            .expect("del plugin")
            .alto(app.ui_advance);
        assert_eq!(
            at,
            Rect {
                x: PIEZA.x,
                y: app.chrome.footer.y - VISTAZO_HUECO - alto,
                w: VISTAZO_ANCHO,
                h: alto,
            }
        );
        // Sin su pieza en el pie, no se pinta.
        app.sitios_de_prueba.clear();
        assert_eq!(app.vistazo_rect(&ctx()), None);
    }

    /// Los vistazos de `agentes` para el panel 100: ctx y `otro`, que abre el campo 1, anclados en `PIEZA` y 100 px
    /// más allá.
    fn con_otro(app: &mut App, otro: &str) -> Mira {
        let pane = app.pane_ref(100);
        let vistazos = vec![
            de_ctx(),
            Vistazo {
                id: otro.into(),
                campos: vec![1],
                ..de_ctx()
            },
        ];
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Vistazos { pane, vistazos },
        ));
        let otro = Mira::Plugin {
            plugin: "agentes".into(),
            id: otro.into(),
        };
        let mas_alla = Rect {
            x: PIEZA.x + 100.0,
            ..PIEZA
        };
        app.sitios_de_prueba = vec![(ctx(), PIEZA), (otro.clone(), mas_alla)];
        otro
    }

    #[test]
    fn the_same_piece_closes_another_switches() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        let modelo = con_otro(&mut app, "modelo");
        let _ = app.update(Message::Mirar(ctx()));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
        let _ = app.update(Message::Mirar(ctx()));
        assert_eq!(app.layers.top(), None);
        let _ = app.update(Message::Mirar(ctx()));
        let _ = app.update(Message::Mirar(modelo.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(modelo.clone())));
        assert_eq!(
            app.layers.visible(app.now),
            [Layer::Vistazo(ctx()), Layer::Vistazo(modelo)],
            "el de ctx se va fundiéndose"
        );
    }

    #[test]
    fn mirar_without_content_opens_nothing() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        let antes = app.plugins.sent.borrow().len();
        // Lo de la app en una pestaña suelta sin carpeta ni rama, y un vistazo que su plugin no mandó: no hay qué
        // mostrar.
        for m in [Mira::Carpeta, Mira::Rama, Mira::Lado, ctx()] {
            let _ = app.update(Message::Mirar(m.clone()));
            assert_eq!(app.layers.top(), None, "{m:?}");
        }
        // Ni se le dice al plugin que se abrió.
        assert_eq!(app.plugins.sent.borrow().len(), antes);
    }

    #[test]
    fn esc_and_a_click_outside_close_it() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        con_vistazo(&mut app, vec![renglon("Abrir el consumo", "consumo")]);
        let abierto = Some(Layer::Vistazo(ctx()));
        let _ = app.update(Message::Mirar(ctx()));
        assert!(matches!(app.escape(), Some(Message::CloseLayer)));
        let esc = tecla(Key::Named(Named::Escape), Code::Escape, None);
        let _ = app.update(Message::Key(esc));
        assert_eq!(app.layers.top(), None);

        // Con la pieza a la orilla, el vistazo cae en parte sobre el riel, fuera de los paneles.
        app.sitios_de_prueba = vec![(ctx(), Rect { x: 0.0, ..PIEZA })];
        let _ = app.update(Message::Mirar(ctx()));
        let at = app.vistazo_rect(&ctx()).expect("con su pieza");
        // Dentro, junto al rótulo, sigue abierto, y se queda con el clic: no le llega a lo de debajo.
        let dentro = Point::new(at.x + 10.0, at.y + 8.0);
        assert!(dentro.x < app.chrome.rail.w, "{dentro:?}");
        let ventana = app.window;
        let (_, status) = widgets_click(&mut app, dentro, ventana);
        assert_eq!(status, iced::event::Status::Captured);
        click(&mut app, dentro);
        assert_eq!(app.layers.top().cloned(), abierto);
        // En el riel, fuera de él, se cierra.
        click(&mut app, Point::new(20.0, 300.0));
        assert_eq!(app.layers.top(), None);
        // En la terminal, también, y el clic no le llega: es lo que manda la rejilla de un panel al apretar
        // (`grid.rs`), que en la app de prueba no se dibuja porque sus paneles no tienen shell.
        let _ = app.update(Message::Mirar(ctx()));
        let pane = app.focused.expect("panel con foco");
        for action in [MouseAction::Press, MouseAction::Release] {
            let input = MouseInput {
                action,
                button: Some(MouseButton::Left),
                cell: (3, 2),
                px: (30.0, 40.0),
                mods: Mods::default(),
                clicks: 1,
            };
            let _ = app.update(Message::Mouse { pane, input });
        }
        assert_eq!(app.layers.top(), None);
        let al_pty = app
            .sent
            .borrow()
            .iter()
            .filter(|(id, c)| *id == pane && matches!(c, Cmd::Mouse(_)))
            .count();
        assert_eq!(al_pty, 0);
    }

    #[test]
    fn tab_walks_the_rows_and_letters_reach_the_shell() {
        fuentes();
        let mut app = with_tabs(&["kiosko-api"], 0);
        let pane = app.focused.expect("panel con foco");
        con_vistazo(
            &mut app,
            vec![
                renglon("Abrir el consumo", "consumo"),
                renglon("Abrir el tablero", "tablero"),
            ],
        );
        // Las letras siguen a la terminal; Tab, al vistazo.
        assert!(!Layer::Vistazo(ctx()).keeps_keys());
        let _ = app.update(Message::Mirar(ctx()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let mut ui = Ui::new(&app);
        let enfocado = |ui: &mut Ui, app: &App| match ui
            .run(app, &mut scope(Id::new("capa-vistazo"), count()))
        {
            Outcome::Some(Count { focused, total }) => (focused, total),
            _ => (None, 0),
        };
        assert_eq!(enfocado(&mut ui, &app), (None, 2));
        let t = app.now;
        let task = app.update(Message::Key(tecla(
            Key::Named(Named::Tab),
            Code::Tab,
            Some("\t"),
        )));
        let _ = app.update(Message::Frame(t));
        ui.hace(&app, task);
        assert_eq!(enfocado(&mut ui, &app), (Some(0), 2));
        let teclas = |app: &App| {
            app.sent
                .borrow()
                .iter()
                .filter(|(id, c)| *id == pane && matches!(c, Cmd::Key(_)))
                .count()
        };
        assert_eq!(teclas(&app), 0, "Tab no fue a la shell");
        // Una letra va a la terminal, y el vistazo se queda; el renglón suelta el foco, como con las flechas en Ajustes
        // (F11): lo que sigue es para la shell.
        ui.teclea(
            &mut app,
            tecla(Key::Character("a".into()), Code::KeyA, Some("a")),
        );
        assert_eq!(teclas(&app), 1);
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
        assert_eq!(enfocado(&mut ui, &app), (None, 2), "la letra lo suelta");
        // Tab lo vuelve a enfocar, y Enter manda lo del renglón enfocado.
        let task = app.update(Message::Key(tecla(
            Key::Named(Named::Tab),
            Code::Tab,
            Some("\t"),
        )));
        ui.hace(&app, task);
        assert_eq!(enfocado(&mut ui, &app), (Some(0), 2));
        let enter = Key::Named(Named::Enter);
        ui.send(&mut app, tecla(enter.clone(), Code::Enter, Some("\r")));
        ui.teclea(&mut app, suelta(enter, Code::Enter));
        assert_eq!(
            al_plugin(&app),
            Some((
                Some("agentes".into()),
                ToPlugin::Clicked {
                    layer: "vistazo".into(),
                    button: "consumo".into(),
                }
            ))
        );
        assert_eq!(teclas(&app), 1, "Enter no fue a la shell");
        assert_eq!(app.layers.top(), None);
        // El que se va suelta el foco de su renglón en su primer cuadro: inerte, Tab no lo cuenta, pero lo conservaría
        // mientras se funde (con su anillo). Al volver a abrirse sobre el mismo árbol se ve si lo conservó.
        let t = app.now;
        ui.cuadro(&mut app, t);
        let _ = app.update(Message::Mirar(ctx()));
        assert_eq!(enfocado(&mut ui, &app), (None, 2));
    }

    #[test]
    fn a_space_goes_to_the_shell_and_lets_go_of_the_row() {
        // Con un renglón enfocado con Tab, el espacio de `ls -la` es de la shell: no aprieta el renglón (I1). Solo
        // Enter lo aprieta, y lo que llega a la terminal le quita el foco.
        fuentes();
        let mut app = with_tabs(&["kiosko-api"], 0);
        let pane = app.focused.expect("panel con foco");
        con_vistazo(
            &mut app,
            vec![
                renglon("Abrir el consumo", "consumo"),
                renglon("Abrir el tablero", "tablero"),
            ],
        );
        let _ = app.update(Message::Mirar(ctx()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let mut ui = Ui::new(&app);
        let enfocado = |ui: &mut Ui, app: &App| match ui
            .run(app, &mut scope(Id::new("capa-vistazo"), count()))
        {
            Outcome::Some(Count { focused, total }) => (focused, total),
            _ => (None, 0),
        };
        let teclas = |app: &App| {
            app.sent
                .borrow()
                .iter()
                .filter(|(id, c)| *id == pane && matches!(c, Cmd::Key(_)))
                .count()
        };
        let clics = |app: &App| {
            app.plugins
                .sent
                .borrow()
                .iter()
                .filter(|(_, m)| matches!(m, ToPlugin::Clicked { .. }))
                .count()
        };
        let espacios = [
            (Key::Named(Named::Space), Code::Space, Some(" ")),
            (Key::Character(" ".into()), Code::Space, Some(" ")),
            (Key::Named(Named::ArrowDown), Code::ArrowDown, None),
        ];
        for (key, code, texto) in espacios {
            let task = app.update(Message::Key(tecla(
                Key::Named(Named::Tab),
                Code::Tab,
                Some("\t"),
            )));
            ui.hace(&app, task);
            assert_eq!(enfocado(&mut ui, &app), (Some(0), 2), "{key:?}");
            let antes = teclas(&app);
            ui.teclea(&mut app, tecla(key.clone(), code, texto));
            assert_eq!(teclas(&app), antes + 1, "{key:?} va a la shell");
            ui.teclea(&mut app, suelta(key.clone(), code));
            assert_eq!(clics(&app), 0, "{key:?} no aprieta el renglón");
            assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())), "{key:?}");
            assert_eq!(enfocado(&mut ui, &app), (None, 2), "{key:?} lo suelta");
        }
    }

    #[test]
    fn a_paste_goes_to_the_shell_and_lets_go_of_the_row() {
        // Lo pegado con ⌘V o «Pegar» del menú, texto o las rutas de archivos copiados, llega a la terminal por
        // `Pasted`: como una tecla, le quita el foco al renglón, y el Enter que corre el comando pegado no lo aprieta
        // (N1).
        fuentes();
        let mut app = with_tabs(&["kiosko-api"], 0);
        let pane = app.focused.expect("panel con foco");
        con_vistazo(
            &mut app,
            vec![
                renglon("Abrir el consumo", "consumo"),
                renglon("Abrir el tablero", "tablero"),
            ],
        );
        let _ = app.update(Message::Mirar(ctx()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let mut ui = Ui::new(&app);
        let enfocado = |ui: &mut Ui, app: &App| match ui
            .run(app, &mut scope(Id::new("capa-vistazo"), count()))
        {
            Outcome::Some(Count { focused, total }) => (focused, total),
            _ => (None, 0),
        };
        let task = app.update(Message::Key(tecla(
            Key::Named(Named::Tab),
            Code::Tab,
            Some("\t"),
        )));
        ui.hace(&app, task);
        assert_eq!(enfocado(&mut ui, &app), (Some(0), 2));
        let task = app.update(Message::Pasted(Some("ls -la".into())));
        ui.hace(&app, task);
        assert!(
            app.sent
                .borrow()
                .iter()
                .any(|(id, c)| *id == pane
                    && matches!(c, Cmd::Paste { text, .. } if text == "ls -la")),
            "lo pegado va a la shell"
        );
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
        assert_eq!(enfocado(&mut ui, &app), (None, 2), "lo pegado lo suelta");
        // El Enter que sigue es de la shell.
        let enter = Key::Named(Named::Enter);
        ui.teclea(&mut app, tecla(enter.clone(), Code::Enter, Some("\r")));
        ui.teclea(&mut app, suelta(enter, Code::Enter));
        let clics = app
            .plugins
            .sent
            .borrow()
            .iter()
            .filter(|(_, m)| matches!(m, ToPlugin::Clicked { .. }))
            .count();
        assert_eq!(clics, 0, "Enter no aprieta el renglón");
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
    }

    #[test]
    fn an_image_paste_goes_to_the_agent_and_lets_go_of_the_row() {
        // Pegar una imagen le manda ⌃V al agente de la terminal, que la lee del portapapeles: como lo pegado con texto
        // (N1), le quita el foco al renglón, y el Enter que sigue no lo aprieta (N1b).
        fuentes();
        let mut app = with_tabs(&["kiosko-api"], 0);
        let pane = app.focused.expect("panel con foco");
        app.told.insert(pane, (None, Some("claude".into())));
        con_vistazo(
            &mut app,
            vec![
                renglon("Abrir el consumo", "consumo"),
                renglon("Abrir el tablero", "tablero"),
            ],
        );
        let _ = app.update(Message::Mirar(ctx()));
        let _ = app.update(Message::Frame(app.now + LENTO));
        let mut ui = Ui::new(&app);
        let enfocado = |ui: &mut Ui, app: &App| match ui
            .run(app, &mut scope(Id::new("capa-vistazo"), count()))
        {
            Outcome::Some(Count { focused, total }) => (focused, total),
            _ => (None, 0),
        };
        let task = app.update(Message::Key(tecla(
            Key::Named(Named::Tab),
            Code::Tab,
            Some("\t"),
        )));
        ui.hace(&app, task);
        assert_eq!(enfocado(&mut ui, &app), (Some(0), 2));
        let task = app.update(Message::Pasted(None));
        ui.hace(&app, task);
        let ultimo = app
            .sent
            .borrow()
            .iter()
            .filter(|(id, _)| *id == pane)
            .map(|(_, c)| c.clone())
            .next_back();
        assert!(
            matches!(&ultimo, Some(Cmd::Key(k)) if *k == crate::input::ctrl_v()),
            "⌃V va al agente: {ultimo:?}"
        );
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
        assert_eq!(enfocado(&mut ui, &app), (None, 2), "la imagen lo suelta");
        // El Enter que sigue es de la terminal.
        let enter = Key::Named(Named::Enter);
        ui.teclea(&mut app, tecla(enter.clone(), Code::Enter, Some("\r")));
        ui.teclea(&mut app, suelta(enter, Code::Enter));
        let clics = app
            .plugins
            .sent
            .borrow()
            .iter()
            .filter(|(_, m)| matches!(m, ToPlugin::Clicked { .. }))
            .count();
        assert_eq!(clics, 0, "Enter no aprieta el renglón");
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
    }

    #[test]
    fn the_box_asks_for_no_border_it_does_not_show() {
        // Como `tocable::borde_de`: un borde que no se ve no pide su px, que en wgpu lleva su color y no el del fondo.
        fuentes();
        assert_eq!(estilo_de_la_caja(0.0).border.width, 0.0);
        assert_eq!(estilo_de_la_caja(0.5).border.width, BORDE);
        assert_eq!(estilo_de_la_caja(1.0).border.width, BORDE);
    }

    #[test]
    fn a_plugin_row_tells_its_plugin() {
        let root = PathBuf::from("/Users/ana/kiosko-api");
        let proyecto = ProyectoId::Repo(root.clone());
        let mut app = with_projects(&[("kiosko-api", &proyecto)], 0);
        let gasto = con_otro(&mut app, "gasto");
        let _ = app.update(Message::Mirar(ctx()));
        let _ = app.update(Message::VistazoClic("agentes".into(), "consumo".into()));
        assert_eq!(
            al_plugin(&app),
            Some((
                Some("agentes".into()),
                ToPlugin::Clicked {
                    layer: "vistazo".into(),
                    button: "consumo".into(),
                }
            ))
        );
        assert_eq!(app.layers.top(), None);

        // Al abrirse, el del gasto se lo dice a su plugin, con las carpetas del proyecto.
        let _ = app.update(Message::Mirar(gasto.clone()));
        let abierto = |dirs: Vec<PathBuf>, app: &App| {
            Some((
                Some("agentes".to_owned()),
                ToPlugin::Vistazo {
                    pane: app.pane_ref(100),
                    id: "gasto".into(),
                    dirs,
                },
            ))
        };
        assert_eq!(al_plugin(&app), abierto(vec![root], &app));
        // Al cerrarlo no se le dice nada más.
        let antes = app.plugins.sent.borrow().len();
        let _ = app.update(Message::Mirar(gasto.clone()));
        assert_eq!(app.plugins.sent.borrow().len(), antes);
        // Fuera de un proyecto y sin saber la carpeta de la pestaña, sin carpetas.
        let mut app = with_tabs(&["suelta"], 0);
        con_otro(&mut app, "gasto");
        let _ = app.update(Message::Mirar(gasto));
        assert_eq!(al_plugin(&app), abierto(Vec::new(), &app));
    }

    #[test]
    fn a_glance_without_content_closes() {
        let mut app = with_tabs(&["kiosko-api", "estudio-ana"], 0);
        let pane = app.focused.expect("panel con foco");
        con_vistazo(&mut app, vec![renglon("Abrir el consumo", "consumo")]);
        let _ = app.update(Message::Mirar(ctx()));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
        // El plugin quita sus vistazos: el de arriba se cierra, y Esc vuelve a la terminal.
        let sin = FromPlugin::Vistazos {
            pane: app.pane_ref(pane),
            vistazos: Vec::new(),
        };
        let _ = app.update(Message::Plugin("agentes".into(), sin));
        assert_eq!(app.layers.top(), None);
        let al_pty = |app: &App| {
            app.sent
                .borrow()
                .iter()
                .filter(|(id, c)| *id == pane && matches!(c, Cmd::Key(_)))
                .count()
        };
        let antes = al_pty(&app);
        let esc = tecla(Key::Named(Named::Escape), Code::Escape, None);
        let _ = app.update(Message::Key(esc));
        assert_eq!(al_pty(&app), antes + 1);
        // El plugin se apaga con su vistazo abierto: también.
        con_vistazo(&mut app, Vec::new());
        let _ = app.update(Message::Mirar(ctx()));
        let _ = app.update(Message::PluginOff(
            "agentes".into(),
            "agentes se apagó".into(),
        ));
        assert_eq!(app.layers.top(), None);
        // Otro panel toma el foco: lo que mostraba ya no es suyo.
        con_vistazo(&mut app, Vec::new());
        let _ = app.update(Message::Mirar(ctx()));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())));
        let _ = app.update(Message::SelectTab(1));
        assert_ne!(app.focused, Some(pane));
        assert_eq!(app.layers.top(), None);
    }

    #[test]
    fn every_way_out_closes_the_glance() {
        let proyecto = ProyectoId::Repo("/Users/ana/kiosko-api".into());
        for ir in [
            Ir::Panel(proyecto.clone()),
            Ir::Finder("/Users/ana/kiosko-api".into()),
            Ir::Worktree(proyecto.clone(), 1),
            Ir::Cajon(proyecto.clone()),
            Ir::Plan,
            Ir::NombreYCara(proyecto.clone()),
            Ir::AjustesLados,
        ] {
            // Finder no lanza nada: en las pruebas, `abre_carpeta` no hace nada.
            let mut app = with_tabs(&["kiosko-api"], 0);
            con_vistazo(&mut app, Vec::new());
            let _ = app.update(Message::Mirar(ctx()));
            assert_eq!(app.layers.top(), Some(&Layer::Vistazo(ctx())), "{ir:?}");
            let _ = app.update(Message::VistazoIr(ir.clone()));
            assert!(
                !matches!(app.layers.top(), Some(Layer::Vistazo(_))),
                "{ir:?}"
            );
        }
    }

    // Lo que muestra la app.

    const CASA: &str = "/Users/ana";
    const RAIZ: &str = "/Users/ana/kiosko-api";
    const WT: &str = "/Users/ana/kiosko-api-885";

    pub(crate) fn kiosko_id() -> ProyectoId {
        ProyectoId::Repo(RAIZ.into())
    }

    /// Los dos worktrees de kiosko-api: el checkout, limpio, y el de las portadas, con tres cambios.
    fn dos_worktrees() -> Leido {
        Leido {
            worktrees: vec![
                (wt(RAIZ, "main", true), Some(0)),
                (wt(WT, "feat/885-portadas", false), Some(3)),
            ],
            comandos: Vec::new(),
        }
    }

    /// kiosko-api con dos pestañas: la primera (panel 100) en su checkout, en `main`, con un agente que trabaja; la
    /// segunda (101) en el worktree de las portadas. La casa es /Users/ana y sus worktrees ya se leyeron.
    pub(crate) fn kiosko() -> App {
        fuentes();
        let id = kiosko_id();
        let mut app = with_projects(&[("k1", &id), ("k2", &id)], 0);
        app.lang = "es";
        app.en_os(Os::Mac);
        app.home = Some(CASA.into());
        en_carpeta(&mut app, 100, RAIZ);
        en_carpeta(&mut app, 101, WT);
        dice(&mut app, 100, "claude", TRABAJA, 70);
        let _ = app.leer_proyecto(&id, true);
        llega(&mut app, &id, dos_worktrees());
        // La rama del pie, la del panel con foco.
        let _ = app.update(Message::Expire);
        let _ = app.update(Message::Branch {
            dir: RAIZ.into(),
            name: Some("main".into()),
        });
        app
    }

    /// A dónde lleva una fila.
    fn a_donde(f: &Fila) -> Option<Ir> {
        match &f.accion {
            Some(Message::VistazoIr(ir)) => Some(ir.clone()),
            _ => None,
        }
    }

    /// Lo que dice cada fila y a dónde lleva.
    fn filas_de(c: &Contenido) -> Vec<(&str, &str, Option<Ir>)> {
        c.filas
            .iter()
            .map(|f| (f.texto.as_str(), f.der.as_str(), a_donde(f)))
            .collect()
    }

    fn encabezado(c: &Contenido) -> (&str, &str, &str) {
        (c.rotulo.as_str(), c.titulo.as_str(), c.sub.as_str())
    }

    #[test]
    fn the_folder_glance() {
        let mut app = kiosko();
        let id = kiosko_id();
        let c = app.contenido(&Mira::Carpeta).expect("la carpeta");
        assert_eq!(
            encabezado(&c),
            (
                "Panel del proyecto",
                "kiosko-api",
                "~/kiosko-api · 2 pestañas · 1 agente"
            )
        );
        assert_eq!(
            filas_de(&c),
            [
                ("Abrir en Finder", "›", Some(Ir::Finder(RAIZ.into()))),
                ("Comandos del proyecto", "›", Some(Ir::Panel(id.clone()))),
                (
                    "Agentes en este proyecto",
                    "1 ›",
                    Some(Ir::Panel(id.clone()))
                ),
            ]
        );
        // Desde la otra pestaña, su carpeta: la del worktree.
        app.activar(1);
        let c = app.contenido(&Mira::Carpeta).expect("la carpeta");
        assert_eq!(c.sub, "~/kiosko-api-885 · 2 pestañas · 1 agente");
        assert_eq!(a_donde(&c.filas[0]), Some(Ir::Finder(WT.into())));
        app.activar(0);
        // Plural, y en inglés; en Linux, la carpeta se abre con lo que la abra.
        dice(&mut app, 101, "claude", TRABAJA, 30);
        app.lang = "en";
        app.en_os(Os::Linux);
        let c = app.contenido(&Mira::Carpeta).expect("la carpeta");
        assert_eq!(
            encabezado(&c),
            (
                "Project panel",
                "kiosko-api",
                "~/kiosko-api · 2 tabs · 2 agents"
            )
        );
        let textos: Vec<_> = filas_de(&c).into_iter().map(|(t, d, _)| (t, d)).collect();
        assert_eq!(
            textos,
            [
                ("Open the folder", "›"),
                ("Project commands", "›"),
                ("Agents in this project", "2 ›"),
            ]
        );
        // Sin agentes, ni la fila ni la cuenta; con una pestaña, en singular.
        let listo = (RunState::Done, BlockedKind::None, "Listo");
        dice(&mut app, 100, "claude", listo, 10);
        dice(&mut app, 101, "claude", listo, 10);
        app.lang = "es";
        let c = app.contenido(&Mira::Carpeta).expect("la carpeta");
        assert_eq!(c.sub, "~/kiosko-api · 2 pestañas");
        assert_eq!(c.filas.len(), 2);
        let _ = app.update(Message::CloseTab(101));
        let c = app.contenido(&Mira::Carpeta).expect("la carpeta");
        assert_eq!(c.sub, "~/kiosko-api · 1 pestaña");
        app.lang = "en";
        let c = app.contenido(&Mira::Carpeta).expect("la carpeta");
        assert_eq!(c.sub, "~/kiosko-api · 1 tab");
        app.lang = "es";
        app.en_os(Os::Mac);

        // En una carpeta que no es proyecto: solo abrirla.
        app.tabs.push(Tab::new(102, ProyectoId::Sueltas));
        en_carpeta(&mut app, 102, "/Users/ana/notas");
        app.activar(app.tabs.len() - 1);
        let c = app.contenido(&Mira::Carpeta).expect("la carpeta");
        assert_eq!(encabezado(&c), ("Carpeta", "notas", "~/notas"));
        assert_eq!(
            filas_de(&c),
            [(
                "Abrir en Finder",
                "›",
                Some(Ir::Finder("/Users/ana/notas".into()))
            )]
        );
    }

    #[test]
    fn the_branch_glance() {
        let mut app = kiosko();
        let id = kiosko_id();
        let c = app.contenido(&Mira::Rama).expect("la rama");
        assert_eq!(
            (c.rotulo.as_str(), c.titulo.as_str()),
            ("Worktrees del proyecto", "main")
        );
        // En el orden del cajón; la de aquí, sin acción, y a la derecha de las otras lo que dice el cajón.
        assert_eq!(
            filas_de(&c),
            [
                ("main", "aquí", None),
                (
                    "feat/885-portadas",
                    "3 cambios ›",
                    Some(Ir::Worktree(id.clone(), 1))
                ),
                ("+ nuevo worktree", "", Some(Ir::Cajon(id.clone()))),
            ]
        );
        let aqui: Vec<bool> = c.filas.iter().map(|f| f.aqui).collect();
        assert_eq!(aqui, [true, false, false]);
        // Con un agente que trabaja ahí, lo dice como el cajón.
        app.badges
            .insert(101, ("agentes".into(), RunState::Working));
        let c = app.contenido(&Mira::Rama).expect("la rama");
        assert_eq!(c.filas[1].der, "trabajando ›");
        // En inglés.
        app.lang = "en";
        let c = app.contenido(&Mira::Rama).expect("la rama");
        assert_eq!(
            (c.rotulo.as_str(), c.filas[0].der.as_str()),
            ("Project worktrees", "here")
        );
        // Entero en inglés, también lo que dice el cajón (que sigue en español).
        assert_eq!(c.filas[1].der, "working ›");
        app.badges.clear();
        let c = app.contenido(&Mira::Rama).expect("la rama");
        assert_eq!(c.filas[1].der, "3 changes ›");
        assert_eq!(c.filas[2].texto, "+ new worktree");
        app.lang = "es";

        // Con más de 5: las 5 primeras y el cajón.
        let mut siete = dos_worktrees();
        for n in 1..=5 {
            let dir = format!("{RAIZ}-{n}");
            siete
                .worktrees
                .push((wt(&dir, &format!("rama-{n}"), false), None));
        }
        let _ = app.leer_proyecto(&id, true);
        llega(&mut app, &id, siete);
        let c = app.contenido(&Mira::Rama).expect("la rama");
        let ultimas: Vec<_> = filas_de(&c)[4..].to_vec();
        assert_eq!(
            ultimas,
            [
                ("rama-3", "›", Some(Ir::Worktree(id.clone(), 4))),
                ("Ver los 7 en el cajón", "›", Some(Ir::Cajon(id.clone()))),
                ("+ nuevo worktree", "", Some(Ir::Cajon(id.clone()))),
            ]
        );
        // Si el de aquí cae después de los 5 primeros, ocupa el último lugar.
        app.panes.get_mut(&101).expect("el panel").pwd = Some(format!("{RAIZ}-5").into());
        app.activar(1);
        let c = app.contenido(&Mira::Rama).expect("la rama");
        let vistas: Vec<_> = filas_de(&c).into_iter().map(|(t, d, _)| (t, d)).collect();
        assert_eq!(
            vistas,
            [
                ("main", "limpio ›"),
                ("feat/885-portadas", "3 cambios ›"),
                ("rama-1", "›"),
                ("rama-2", "›"),
                ("rama-5", "aquí"),
                ("Ver los 7 en el cajón", "›"),
                ("+ nuevo worktree", ""),
            ]
        );
        assert!(c.filas[4].aqui);
        app.activar(0);
        app.lang = "en";
        let c = app.contenido(&Mira::Rama).expect("la rama");
        assert_eq!(c.filas[5].texto, "See all 7 in the drawer");

        // Sin leer todavía, solo «+ nuevo worktree»; al abrirlo, se leen.
        app.paneles.clear();
        app.lang = "es";
        let c = app.contenido(&Mira::Rama).expect("la rama");
        assert_eq!(
            filas_de(&c),
            [("+ nuevo worktree", "", Some(Ir::Cajon(id.clone())))]
        );
        app.sitios_de_prueba = vec![(Mira::Rama, PIEZA)];
        let _ = app.update(Message::Mirar(Mira::Rama));
        assert_eq!(app.layers.top(), Some(&Layer::Vistazo(Mira::Rama)));
        assert!(app.paneles[&id].en_vuelo, "se mandó a leer");
    }

    /// Los lados de prueba: el de por omisión («公 Trabajo»), «私 Personal» y «外 Estudio».
    pub(crate) fn tres_lados() -> Lados {
        let lado = |id: &str, nombre: &str, kanji| Lado {
            id: LadoId(id.into()),
            nombre: nombre.into(),
            kanji,
        };
        Lados {
            otros: vec![
                lado("personal", "Personal", '私'),
                lado("estudio", "Estudio", '外'),
            ],
            ..Lados::default()
        }
    }

    #[test]
    fn the_account_glance() {
        let mut app = kiosko();
        let id = kiosko_id();
        app.lados = tres_lados();
        let en = |app: &mut App, lado: Option<&str>| {
            app.panes.get_mut(&100).expect("el panel").lado = lado.map(|l| LadoId(l.into()));
        };
        let proyecto_en = |app: &mut App, lado: Option<&str>| {
            let lado = lado.map(|l| LadoId(l.into()));
            app.proyectos.cambiar(&id, None, None, None, None, lado);
        };
        // El panel y el proyecto en el mismo lado: vive ahí.
        en(&mut app, Some("personal"));
        proyecto_en(&mut app, Some("personal"));
        let c = app.contenido(&Mira::Lado).expect("la cuenta");
        assert_eq!(
            encabezado(&c),
            (
                "Cuenta de este proyecto",
                "私 Personal",
                "kiosko-api vive en este lado"
            )
        );
        // El del panel, el que dice su pieza, aunque el proyecto ya esté en otro: no se dice que vive ahí.
        proyecto_en(&mut app, Some("estudio"));
        let c = app.contenido(&Mira::Lado).expect("la cuenta");
        assert_eq!(
            encabezado(&c),
            ("Cuenta de este proyecto", "私 Personal", "")
        );
        let marcas: Vec<_> = c.filas.iter().map(|f| f.marca.as_deref()).collect();
        assert_eq!(marcas, [Some("公"), Some("私"), Some("外"), None]);
        let ir = Some(Ir::NombreYCara(id.clone()));
        assert_eq!(
            filas_de(&c),
            [
                ("Trabajo", "", ir.clone()),
                ("Personal", "aquí", None),
                ("Estudio", "", ir),
                ("Ajustes → Lados", "›", Some(Ir::AjustesLados)),
            ]
        );
        let aqui: Vec<bool> = c.filas.iter().map(|f| f.aqui).collect();
        assert_eq!(aqui, [false, true, false, false]);
        // En inglés, con el nombre de la sección como la da Ajustes; en el de por omisión, ese es el de aquí.
        app.lang = "en";
        en(&mut app, None);
        proyecto_en(&mut app, None);
        let c = app.contenido(&Mira::Lado).expect("la cuenta");
        assert_eq!(
            encabezado(&c),
            (
                "This project's account",
                "公 Work",
                "kiosko-api lives on this side"
            )
        );
        assert_eq!(c.filas[0].der, "here");
        assert!(c.filas[0].aqui);
        assert_eq!(c.filas[3].texto, "Settings → Sides");
        // Uno que ya no está en la lista: «sin lado», como la pieza, y ninguno es el de aquí.
        app.lang = "es";
        en(&mut app, Some("quitado"));
        let c = app.contenido(&Mira::Lado).expect("la cuenta");
        assert_eq!((c.titulo.as_str(), c.sub.as_str()), ("sin lado", ""));
        assert!(c.filas.iter().all(|f| !f.aqui && f.accion.is_some()));
    }

    /// Un plan de cinco tareas: dos hechas y la tercera corriendo.
    fn de_cinco() -> PlanCard {
        let mut card = plan_7();
        card.name = "El pie que lleva a algún lado".into();
        card.total = 5;
        card.finished.truncate(2);
        card.current = Some(PlanTask {
            n: 3,
            title: "El foco con Tab".into(),
            started: None,
        });
        card.pending.truncate(2);
        card
    }

    /// El ctx de `agentes` para el panel 100, que pide el avance debajo.
    fn con_avance(app: &mut App) {
        let pane = app.pane_ref(100);
        let ctx = Vistazo {
            avance: true,
            ..de_ctx()
        };
        let modelo = Vistazo {
            id: "modelo".into(),
            campos: vec![1],
            ..de_ctx()
        };
        let _ = app.update(Message::Plugin(
            "agentes".into(),
            FromPlugin::Vistazos {
                pane,
                vistazos: vec![ctx, modelo],
            },
        ));
    }

    #[test]
    fn the_context_glance_adds_the_plan() {
        let mut app = with_tabs(&["kiosko-api"], 0);
        app.lang = "es";
        app.en_os(Os::Mac);
        con_avance(&mut app);
        let solo = Contenido::de_plugin("agentes", &de_ctx());
        // Sin plan: solo lo del plugin.
        let c = app.contenido(&ctx()).expect("el ctx");
        assert_eq!(encabezado(&c), encabezado(&solo));
        assert_eq!(c.cifras, solo.cifras);
        assert!(c.tareas.is_empty());
        assert_eq!(filas_de(&c), filas_de(&solo));

        llega_el_plan(&mut app, 100, Some(de_cinco()));
        let c = app.contenido(&ctx()).expect("el ctx");
        assert_eq!(c.titulo, "El pie que lleva a algún lado");
        assert_eq!(c.medidor, Some(0.23));
        let mut cifras = solo.cifras.clone();
        cifras.push(("El foco con Tab".into(), "3 de 5".into()));
        assert_eq!(c.cifras, cifras);
        use Tarea::{Ahora, Falta, Hecha};
        assert_eq!(c.tareas, [Hecha, Hecha, Ahora, Falta, Falta]);
        let mut filas = filas_de(&solo);
        filas.push(("Abrir el plan", "⌘⇧E ›", Some(Ir::Plan)));
        assert_eq!(filas_de(&c), filas);
        // Sin el total todavía, ni «3 de 0» ni tiras.
        let sin_total = PlanCard {
            total: 0,
            ..de_cinco()
        };
        llega_el_plan(&mut app, 100, Some(sin_total));
        let c = app.contenido(&ctx()).expect("el ctx");
        assert_eq!(c.cifras, solo.cifras);
        assert!(c.tareas.is_empty());
        llega_el_plan(&mut app, 100, Some(de_cinco()));
        // El otro vistazo del plugin no lo pide.
        let modelo = Mira::Plugin {
            plugin: "agentes".into(),
            id: "modelo".into(),
        };
        let m = app.contenido(&modelo).expect("el modelo");
        assert!(m.tareas.is_empty() && m.titulo == solo.titulo);
        // En inglés y en Linux.
        app.lang = "en";
        app.en_os(Os::Linux);
        let c = app.contenido(&ctx()).expect("el ctx");
        assert_eq!(c.cifras.last().map(|(_, v)| v.as_str()), Some("3 of 5"));
        assert_eq!(
            filas_de(&c).last().map(|(t, d, _)| (*t, *d)),
            Some(("Open the plan", "Ctrl+Shift+E ›"))
        );
        app.lang = "es";
        app.en_os(Os::Mac);

        // Con el tablero del taisho en la pestaña, el tablero: el plan no sale.
        let mut tablero = al_mando();
        tablero.plans.push(TaishoPlan {
            name: "Los avisos".into(),
            done: 1,
            total: 4,
            ..TaishoPlan::default()
        });
        llega_el_tablero(&mut app, 100, Some(tablero.clone()));
        let c = app.contenido(&ctx()).expect("el ctx");
        assert_eq!(
            (c.titulo.as_str(), c.sub.as_str()),
            ("kiosko-api", "taisho · 4 planes")
        );
        let mut cifras = solo.cifras.clone();
        cifras.push(("tareas".into(), van(&tablero)));
        assert_eq!(c.cifras, cifras);
        assert!(c.tareas.is_empty());
        let mut filas = filas_de(&solo);
        filas.push(("Abrir el tablero", "⌘⇧E ›", Some(Ir::Plan)));
        assert_eq!(filas_de(&c), filas);
    }

    #[test]
    fn each_row_goes_where_it_says() {
        thread_local! {
            static ABIERTAS: std::cell::RefCell<Vec<std::ffi::OsString>> = const {
                std::cell::RefCell::new(Vec::new())
            };
        }
        let id = kiosko_id();
        // Abre el vistazo de la carpeta y va a `ir`.
        let ve = |app: &mut App, ir: Ir| {
            app.sitios_de_prueba = vec![(Mira::Carpeta, PIEZA)];
            let _ = app.update(Message::Mirar(Mira::Carpeta));
            assert_eq!(app.layers.top(), Some(&Layer::Vistazo(Mira::Carpeta)));
            let task = app.vistazo_ir(ir.clone());
            assert!(
                !matches!(app.layers.top(), Some(Layer::Vistazo(_))),
                "{ir:?}"
            );
            task
        };

        let mut app = kiosko();
        let _ = ve(&mut app, Ir::Panel(id.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::Proyecto(id.clone())));

        let mut app = kiosko();
        let _ = ve(&mut app, Ir::Cajon(id.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::Cajon));
        assert_eq!(app.cajon.arriba, Some(id.clone()));

        // A la pestaña que ya está en ese worktree, con el foco.
        let mut app = kiosko();
        let _ = ve(&mut app, Ir::Worktree(id.clone(), 1));
        assert_eq!((app.active, app.focused), (1, Some(101)));
        // A uno sin pestaña: la abre en su carpeta, ubicándola en un hilo.
        let mut tres = dos_worktrees();
        tres.worktrees
            .push((wt("/Users/ana/kiosko-api-qr", "feat/qr", false), None));
        let _ = app.leer_proyecto(&id, true);
        llega(&mut app, &id, tres);
        let abre = ve(&mut app, Ir::Worktree(id.clone(), 2));
        assert_eq!(abre.units(), 1);
        assert_eq!(app.tabs.len(), 2);

        // La vista completa del plan de la pestaña, y la del tablero.
        let mut app = kiosko();
        let card = de_cinco();
        llega_el_plan(&mut app, 100, Some(card.clone()));
        app.ver_plan(card.id.clone(), Vista::Pastilla);
        let _ = ve(&mut app, Ir::Plan);
        assert_eq!(app.vista_de_plan(&card.id), Vista::Completa);
        let tablero = al_mando();
        llega_el_tablero(&mut app, 100, Some(tablero.clone()));
        app.ver_plan(llave(&tablero), Vista::Pastilla);
        let _ = ve(&mut app, Ir::Plan);
        assert_eq!(app.vista_de_plan(&llave(&tablero)), Vista::Completa);

        let mut app = kiosko();
        let _ = ve(&mut app, Ir::NombreYCara(id.clone()));
        assert_eq!(app.layers.top(), Some(&Layer::NombreYCara));
        assert_eq!(app.edicion.as_ref().map(|e| &e.id), Some(&id));

        let mut app = kiosko();
        let _ = ve(&mut app, Ir::AjustesLados);
        let lados = SECCIONES
            .iter()
            .position(|s| s.0 == crate::ajustes::lados::ID);
        assert_eq!(Some(app.ajustes.elegida), lados);
        assert!(app.ajustes.ventana.is_some());

        // La carpeta: lo que se le pasaría al sistema, sin lanzar nada.
        let mut app = kiosko();
        app.abre_carpeta = |arg| ABIERTAS.with(|a| a.borrow_mut().push(arg));
        let _ = ve(&mut app, Ir::Finder(RAIZ.into()));
        assert_eq!(ABIERTAS.with(|a| a.borrow().clone()), [RAIZ]);
    }

    #[test]
    fn every_app_row_that_acts_shows_the_hand() {
        crate::caras::tests::ghost_font_installed();
        let mut app = kiosko();
        app.lados = tres_lados();
        con_avance(&mut app);
        llega_el_plan(&mut app, 100, Some(de_cinco()));
        dice(&mut app, 101, "claude", TRABAJA, 30);
        for m in [Mira::Carpeta, Mira::Rama, Mira::Lado, ctx()] {
            let c = app.contenido(&m).expect("con contenido");
            // El «aquí» no se toca; lo demás, sí.
            for f in &c.filas {
                assert_eq!(f.accion.is_none(), f.aqui, "{m:?}: {}", f.texto);
            }
            let at = en(&c);
            let textos = textos_de(vista(c.clone(), at, 1.0, 0.0, true, false), VENTANA);
            let v = Viva::de(vista(c.clone(), at, 1.0, 0.0, true, false), VENTANA);
            for f in &c.filas {
                // La última vez que sale: el título de la rama dice lo mismo que su «aquí».
                let (_, r) = textos
                    .iter()
                    .rev()
                    .find(|(t, _)| *t == f.texto)
                    .expect("la fila se ve");
                let sobre = mouse::Cursor::Available(r.center());
                let espera = if f.aqui {
                    mouse::Interaction::Idle
                } else {
                    mouse::Interaction::Pointer
                };
                assert_eq!(mano(&v, sobre), espera, "{m:?}: {}", f.texto);
            }
        }
    }

    #[test]
    fn each_glance_has_its_engraving_and_kanji() {
        let mut app = kiosko();
        app.lados = tres_lados();
        let fondo = |app: &App, m: &Mira| app.contenido(m).expect("con contenido").fondo;
        assert_eq!(
            fondo(&app, &Mira::Carpeta),
            Some((Grabado::Casco, Some('家')))
        );
        assert_eq!(
            fondo(&app, &Mira::Rama),
            Some((Grabado::Katana, Some('枝')))
        );
        // Los del plugin, por su id: la app los pone, el plugin no conoce los grabados.
        for (id, g, k) in [
            ("ctx", Grabado::Taisho, '心'),
            ("modelo", Grabado::Seneca, '智'),
            ("limites", Grabado::Hoplita, '時'),
            ("gasto", Grabado::Ronin, '金'),
        ] {
            let m = con_otro(&mut app, id);
            assert_eq!(fondo(&app, &m), Some((g, Some(k))), "{id}");
        }
        let otro = con_otro(&mut app, "otro");
        assert_eq!(fondo(&app, &otro), None);
        // La cuenta, con el kanji del lado del panel; el de por omisión tiene el suyo. Uno que ya no está en la
        // lista no tiene kanji: grabado sin fantasma.
        for (lado, k) in [
            (Some("personal"), Some('私')),
            (None, Some('公')),
            (Some("quitado"), None),
        ] {
            app.panes.get_mut(&100).expect("el panel").lado = lado.map(|l| LadoId(l.into()));
            assert_eq!(
                fondo(&app, &Mira::Lado),
                Some((Grabado::Menpo, k)),
                "{lado:?}"
            );
        }
    }

    #[test]
    fn the_engraving_does_not_cover_the_figures() {
        fuentes();
        crate::caras::tests::ghost_font_installed();
        let ctx = Contenido::de_plugin("agentes", &de_ctx());
        let con = |fondo| Contenido {
            fondo,
            ..ctx.clone()
        };
        let c = con(fondo_de(&self::ctx(), None));
        assert_eq!(c.fondo, Some((Grabado::Taisho, Some('心'))));
        let at = en(&c);
        let pinta = |c: &Contenido, alfa| {
            Viva::de(vista(c.clone(), at, alfa, 0.0, true, false), VENTANA)
                .pixeles(mouse::Cursor::Unavailable)
        };
        let (todo, sin_kanji, nada) = (
            pinta(&c, 1.0),
            pinta(&con(Some((Grabado::Taisho, None))), 1.0),
            pinta(&con(None), 1.0),
        );
        // Cuántos px de `zona` (x, y, ancho, alto, en la ventana) cambian de `b` a `a`, más que el redondeo.
        let cambian = |a: &[u8], b: &[u8], [x, y, w, h]: [f32; 4]| {
            let mut n = 0;
            for yy in y as usize..(y + h) as usize {
                for xx in x as usize..(x + w) as usize {
                    let (pa, pb) = (
                        px(a, VENTANA.width, xx as f32, yy as f32),
                        px(b, VENTANA.width, xx as f32, yy as f32),
                    );
                    if pa.iter().zip(pb).any(|(&u, v)| u.abs_diff(v) > 2) {
                        n += 1;
                    }
                }
            }
            n
        };
        let dentro = Size::new(at.w - 2.0 * BORDE, at.h - 2.0 * BORDE);
        let lugar = lugar_del_grabado(Grabado::Taisho, dentro);
        // El grabado: el 92 % del alto, 6 px fuera por la derecha y 8 por abajo.
        assert!(
            (lugar.height - 0.92 * dentro.height).abs() < 0.01,
            "{lugar:?}"
        );
        assert!((lugar.x + lugar.width - dentro.width - 6.0).abs() < 0.01);
        assert!((lugar.y + lugar.height - dentro.height - 8.0).abs() < 0.01);
        let (ox, oy) = (X + BORDE, Y + BORDE);
        // En el cuarto de abajo a la derecha se ve: entre el 70 % y el 95 % de su ancho, de la mitad del vistazo al
        // 55 % de su alto, donde ninguna máscara lo borra.
        let abajo = oy + dentro.height / 2.0;
        let hasta = (oy + lugar.y + 0.55 * lugar.height).min(Y + at.h);
        let derecha = [
            ox + lugar.x + 0.70 * lugar.width,
            abajo,
            0.25 * lugar.width,
            hasta - abajo,
        ];
        assert!(hasta > abajo, "{lugar:?}");
        assert!(cambian(&todo, &nada, derecha) > 20, "no se ve el grabado");
        // Se funde: en el tercio izquierdo, bajo las cifras, y en el 10 % izquierdo del grabado no queda nada.
        let izquierda = [ox, abajo, dentro.width / 3.0, Y + at.h - abajo];
        assert_eq!(cambian(&todo, &nada, izquierda), 0);
        let orilla = [
            ox + lugar.x.max(0.0),
            abajo,
            0.10 * lugar.width,
            Y + at.h - abajo,
        ];
        assert_eq!(cambian(&todo, &nada, orilla), 0);
        // Abajo a la derecha, la esquina sigue redonda: el fundido no pinta fuera de ella.
        let esquina = [X + at.w - 2.0, Y + at.h - 2.0, 1.0, 1.0];
        assert_eq!(cambian(&todo, &nada, esquina), 0);
        // El kanji, de 64 px, a 16 de la derecha y 6 de arriba.
        let kanji = [ox + dentro.width - 16.0 - 64.0, oy + 6.0, 64.0, 64.0];
        assert!(cambian(&todo, &sin_kanji, kanji) > 20, "no se ve el kanji");
        let fuera = [ox, oy, dentro.width - 16.0 - 64.0 - 2.0, 64.0];
        assert_eq!(cambian(&todo, &sin_kanji, fuera), 0);
        // Con la capa en 0, nada: ni grabado ni kanji, solo la ventana.
        let cero = pinta(&c, 0.0);
        let ventana = px(&cero, VENTANA.width, 2.0, 2.0);
        for zona in [derecha, izquierda, kanji] {
            let [x, y, w, h] = zona;
            for (xx, yy) in [
                (x, y),
                (x + w - 1.0, y + h - 1.0),
                (x + w / 2.0, y + h / 2.0),
            ] {
                assert_eq!(px(&cero, VENTANA.width, xx, yy), ventana, "({xx}, {yy})");
            }
        }
    }
}
