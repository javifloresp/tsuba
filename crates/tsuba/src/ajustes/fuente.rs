//! Ajustes → Fuente (boceto `temas-v2.html`, «Ajustes → Fuente»; diseño «Temas y Aspecto», §6): la familia y el tamaño
//! de la rejilla, con una prueba de cuatro renglones. La interfaz sigue en Space Mono y los títulos en Fraunces.
//!
//! Elegir una cambia la rejilla al instante (`App::elegir_fuente`). `tsuba.toml` espera, como con la flecha apretada en
//! Temas (T14), a que pase `ESPERA` sin otro cambio o a que se cierre la ventana o la app: varios clics seguidos en «+»
//! se guardan una vez.

use std::sync::PoisonError;

use cosmic_text::{FamilyOwned, fontdb};
use iced::alignment::Vertical;
use iced::widget::scrollable::{AbsoluteOffset, Direction, Scrollbar};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{
    Column, column, container, mouse_area, operation, rich_text, row, scrollable, space, span,
};
use iced::{Center, Color, Element, Fill, Font, Size, Task, mouse};
use tsuba_term::Rgb;

use super::temas::{
    DATO_ETIQUETA, DATO_VALOR, ESPERA, HOJA, Propio, QUIEN, QUIEN_H, con_fondo, sobre_arte,
};
use super::vista::{ROTULO, TITULO, VERSION, borde, letra};
use crate::app::{App, Message};
use crate::config::{Cambio, SIZE_RANGE};
use crate::dossier::{con_halo_fuerte, desvanece, linea, rotulo};
use crate::font::{FONTS, en_uso, nombre, resolve_family};
use crate::header::{cells, cortar};
use crate::hojas::Pose;
use crate::idioma::t;
use crate::look::{self, DISPLAY_FONT, UI_FONT, UI_SIZE, fade};
use crate::metrics::Metrics;
use crate::preview::grid_font;

/// El id de la sección en `SECCIONES`.
pub const ID: &str = "fuente";

// Las medidas del boceto. `[tamaño, espacio arriba]` en los textos.

/// Lo que mide la columna (`.izq`).
const FUENTE_W: f32 = 430.0;
/// La lista (`.familias`): el espacio arriba; y un renglón suyo (`.f-op`): su alto, su margen, lo que hay entre sus
/// partes, el lugar de «//», su letra y la de la muestra.
const LISTA_ARRIBA: f32 = 18.0;
const RENGLON: f32 = 34.0;
const RENGLON_X: f32 = 10.0;
const RENGLON_GAP: f32 = 10.0;
const RENGLON_MARCA: f32 = 18.0;
const RENGLON_LETRA: f32 = 12.5;
const RENGLON_RADIO: f32 = 6.0;
const MUESTRA_LETRA: f32 = 13.0;
/// El lugar que se le deja a la muestra al cortar un nombre largo: casi ninguna monoespaciada avanza más que esto.
const MUESTRA_W: f32 = 100.0;
const MARCA: &str = "//";
/// La muestra, y el último renglón de la prueba. La rejilla dibuja celda por celda, sin ligaduras: el U+200B, que no se
/// ve, las parte para que «=>» salga aquí como va a salir allá.
const MUESTRA: &str = "0O il1 =\u{200b}> ≠";
const SIMBOLOS: &str = "0O il1 {} [] =\u{200b}> !\u{200b}= <\u{200b}= 字 鍔";
/// El tamaño (`.tamano`): el espacio arriba, entre el número y los botones, y el lado y la letra de un botón (`.btn`).
const TAMANO_ARRIBA: f32 = 20.0;
const TAMANO_GAP: f32 = 18.0;
const BOTON: f32 = 30.0;
const BOTON_LETRA: f32 = 11.0;
/// La prueba (`.prueba`): el espacio arriba, su margen y su radio. Crece con la fuente hasta `PRUEBA_MAX`, que deja
/// cinco renglones a la lista en los 620 px de la ventana; lo que no cabe se corta.
const PRUEBA_ARRIBA: f32 = 18.0;
const PRUEBA_PAD: [f32; 2] = [14.0, 16.0];
const PRUEBA_RADIO: f32 = 8.0;
const PRUEBA_RENGLONES: f32 = 4.0;
const PRUEBA_MAX: f32 = 168.0;
/// Lo que mide todo menos la lista.
const SIN_LISTA: f32 = HOJA.top
    + ROTULO
    + TITULO[2]
    + TITULO[1]
    + QUIEN[1]
    + QUIEN_H
    + LISTA_ARRIBA
    + TAMANO_ARRIBA
    + DATO_ETIQUETA[1]
    + DATO_VALOR[2]
    + DATO_VALOR[1]
    + PRUEBA_ARRIBA
    + PRUEBA_MAX
    + HOJA.bottom;
const PALABRA: &str = "LITTERA";
const KANJI: &str = "字";
const DONDE: &str = "tsuba.toml [font]";
/// El `scrollable` de la lista.
const LISTA_ID: &str = "ajustes-fuente";

/// Lo que se recuerda de la sección.
#[derive(Debug, Default)]
pub struct Fuente {
    /// Las instaladas, desde que se mostró la sección.
    familias: Vec<String>,
    /// La familia con que se dibuja la rejilla. Puede no estar en `familias`, si `tsuba.toml` pide una que no es
    /// monoespaciada.
    elegida: String,
    /// La fuente puesta todavía no va a `tsuba.toml`.
    espera: bool,
    /// La familia en la que se hizo clic desde la última vez que se guardó. Sin ella solo se guarda el tamaño: la de
    /// `tsuba.toml` puede ser una que no está en esta máquina.
    por_guardar: Option<String>,
    /// El número del último cambio: el plazo de uno anterior no cuenta.
    pedido: u64,
}

/// Las familias monoespaciadas de `db`, por nombre y sin repetir. Las que empiezan con un punto son de uso interno del
/// sistema.
pub fn familias(db: &fontdb::Database) -> Vec<String> {
    let mut familias: Vec<String> = db
        .faces()
        .filter(|face| face.monospaced)
        .filter_map(nombre)
        .filter(|name| !name.starts_with('.'))
        .collect();
    familias.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    familias.dedup();
    familias
}

/// `size` con `d` puntos más, sin salir del rango de `tsuba.toml`.
fn paso(size: f32, d: f32) -> f32 {
    (size + d).clamp(*SIZE_RANGE.start(), *SIZE_RANGE.end())
}

/// Lo que se ve de una lista de `n` familias en una ventana de `ventana`: entera si cabe con lo demás.
fn visible(n: usize, ventana: f32) -> f32 {
    (n as f32 * RENGLON).min((ventana - SIN_LISTA).max(0.0))
}

impl App {
    /// Lee las familias instaladas y cuál usa la rejilla. Recorrer mil caras toma medio milisegundo: no hace falta otro
    /// hilo.
    pub(super) fn leer_familias(&mut self) -> Task<Message> {
        {
            let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
            let f = &mut self.ajustes.fuente;
            f.familias = familias(fonts.system.db());
            f.elegida = en_uso(&mut fonts.system, &self.family).unwrap_or_default();
        }
        self.mostrar_familia()
    }

    /// Pone la fuente en la rejilla: la celda se vuelve a medir y cada panel recibe su tamaño nuevo, como al cambiar el
    /// de la ventana. El atlas de glifos se vacía solo si cambia la familia (`grid::Atlas::begin`). Guardarla espera
    /// (`asentar_fuente`). Sin `family` solo cambia el tamaño.
    ///
    /// Con `[font] family` sin poner, o con una que no está, la rejilla va en `Monospace`: un clic en la que ya se ve
    /// marcada la pone por su nombre.
    pub(crate) fn elegir_fuente(&mut self, family: Option<String>, size: f32) -> Task<Message> {
        let puesta = match &family {
            None => self.family.clone(),
            Some(family) => {
                let fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
                match resolve_family(&fonts.system, Some(family)) {
                    // Ya no está: se queda la de antes.
                    FamilyOwned::Monospace => return Task::none(),
                    puesta => puesta,
                }
            }
        };
        if puesta == self.family && size == self.font_size {
            return Task::none();
        }
        self.family = puesta;
        self.font_size = size;
        self.metrics = Metrics::new(&self.family, size, self.metrics.scale);
        self.sync();
        let f = &mut self.ajustes.fuente;
        if let Some(family) = family {
            f.elegida.clone_from(&family);
            f.por_guardar = Some(family);
        }
        f.espera = true;
        f.pedido += 1;
        let pedido = f.pedido;
        Task::perform(async { tokio::time::sleep(ESPERA).await }, move |()| {
            Message::FuenteQuieta(pedido)
        })
    }

    /// Pasó `ESPERA` desde el cambio `pedido`: si fue el último, se guarda.
    pub(crate) fn fuente_quieta(&mut self, pedido: u64) -> Task<Message> {
        if pedido != self.ajustes.fuente.pedido {
            return Task::none();
        }
        self.asentar_fuente()
    }

    /// La fuente, si está en espera, a `tsuba.toml`.
    pub(super) fn asentar_fuente(&mut self) -> Task<Message> {
        let f = &mut self.ajustes.fuente;
        if !std::mem::take(&mut f.espera) {
            return Task::none();
        }
        let cambio = Cambio::Fuente {
            family: f.por_guardar.take(),
            size: self.font_size,
        };
        self.guardar_config(cambio)
    }

    /// Corre la lista hasta la familia elegida, si no caben todas: la deja a la mitad.
    pub(super) fn mostrar_familia(&self) -> Task<Message> {
        let f = &self.ajustes.fuente;
        let alto = f.familias.len() as f32 * RENGLON;
        let ve = visible(f.familias.len(), self.ajustes.tamano.height);
        let lugar = f.familias.iter().position(|n| *n == f.elegida);
        let Some(i) = lugar.filter(|_| alto > ve) else {
            return Task::none();
        };
        let y = (i as f32 * RENGLON + (RENGLON - ve) / 2.0).clamp(0.0, alto - ve);
        operation::scroll_to(LISTA_ID, AbsoluteOffset { x: 0.0, y })
    }
}

/// La hoja de la sección en `pose`, de `caja`.
pub(super) fn hoja<'a>(
    a: &'a Fuente,
    propio: Propio,
    pose: Pose,
    responde: bool,
    caja: Size,
    avance: f32,
    lang: &'static str,
) -> Element<'a, Message> {
    let al = pose.alpha;
    let renglones = a.familias.iter().map(|familia| {
        let puesta = *familia == a.elegida;
        renglon(familia, puesta, propio.tamano, al, responde, avance)
    });
    let lista = scrollable(Column::with_children(renglones).width(FUENTE_W))
        .id(LISTA_ID)
        .direction(Direction::Vertical(Scrollbar::hidden()))
        .width(FUENTE_W)
        .height(visible(a.familias.len(), caja.height));
    let izq = column![
        rotulo(format!("{KANJI} · {}", t(lang, "aspecto")), al),
        space().height(TITULO[2]),
        linea(
            t(lang, ID),
            DISPLAY_FONT,
            TITULO[0],
            TITULO[1],
            look::tinta(),
            pose.grande,
        ),
        space().height(QUIEN[1]),
        sobre_arte(
            t(lang, "de-la-rejilla").to_owned(),
            QUIEN[0],
            QUIEN_H,
            look::apagado(),
            al
        ),
        space().height(LISTA_ARRIBA),
        desvanece(lista, fade(look::alzado(), al)),
        space().height(TAMANO_ARRIBA),
        tamano(propio, al, responde, lang),
        space().height(PRUEBA_ARRIBA),
        prueba(propio, al),
    ]
    .width(FUENTE_W);
    let meta = [VERSION, t(lang, "aspecto"), t(lang, ID), DONDE].join(" · ");
    con_fondo(
        container(izq).padding(HOJA).into(),
        PALABRA,
        KANJI,
        meta,
        pose,
        caja,
    )
}

/// Una familia: su nombre en la letra de la interfaz y la muestra en la suya, para compararlas sin elegirlas. La
/// elegida, en la pastilla con «//».
fn renglon<'a>(
    familia: &str,
    puesta: bool,
    size: f32,
    al: f32,
    responde: bool,
    avance: f32,
) -> Element<'a, Message> {
    let cabe = FUENTE_W - 2.0 * RENGLON_X - RENGLON_MARCA - 2.0 * RENGLON_GAP - MUESTRA_W;
    let corto = cortar(familia, avance * RENGLON_LETRA / UI_SIZE, cabe);
    let suya = grid_font(&FamilyOwned::Name(familia.into()));
    let (marca, corto, muestra) = if puesta {
        let negro = |a: f32| fade(look::negro(), a * al);
        (
            letra(MARCA, RENGLON_LETRA, RENGLON_LETRA, negro(0.45)),
            letra(corto, RENGLON_LETRA, RENGLON_LETRA, negro(1.0)),
            con_halo_fuerte(
                MUESTRA.to_owned(),
                suya,
                MUESTRA_LETRA,
                RENGLON,
                negro(0.7),
                Color::TRANSPARENT,
            ),
        )
    } else {
        (
            space().into(),
            sobre_arte(corto, RENGLON_LETRA, RENGLON_LETRA, look::suave(), al),
            con_halo_fuerte(
                MUESTRA.to_owned(),
                suya,
                MUESTRA_LETRA,
                RENGLON,
                fade(look::apagado(), al),
                fade(look::alzado(), al),
            ),
        )
    };
    let fondo = puesta.then(|| fade(look::tinta(), al));
    let caja = container(
        row![
            container(marca).width(RENGLON_MARCA),
            container(corto).width(Fill).clip(true),
            muestra,
        ]
        .spacing(RENGLON_GAP)
        .align_y(Center),
    )
    .padding([0.0, RENGLON_X])
    .width(FUENTE_W)
    .height(RENGLON)
    .align_y(Center)
    .clip(true)
    .style(move |_| container::Style {
        background: fondo.map(Into::into),
        border: borde(Color::TRANSPARENT, RENGLON_RADIO),
        ..container::Style::default()
    });
    al_clic(caja, Some(familia.to_owned()), size, responde)
}

/// `caja`, que con un clic pide esa fuente si la hoja `responde`.
fn al_clic<'a>(
    caja: impl Into<Element<'a, Message>>,
    family: Option<String>,
    size: f32,
    responde: bool,
) -> Element<'a, Message> {
    if !responde {
        return caja.into();
    }
    mouse_area(caja)
        .on_press(Message::Fuente { family, size })
        .interaction(mouse::Interaction::Pointer)
        .into()
}

/// El tamaño en grande, en la fuente de la rejilla, con «−» y «+».
fn tamano<'a>(propio: Propio, al: f32, responde: bool, lang: &'static str) -> Element<'a, Message> {
    let size = propio.tamano;
    let numero = format!("{size} pt");
    // El lugar de dos cifras: los botones no se mueven al pasar de 9 a 10.
    let celdas = cells(&numero) + usize::from(size < 10.0);
    let dato = column![
        linea(
            t(lang, "tamano").to_uppercase(),
            UI_FONT,
            DATO_ETIQUETA[0],
            DATO_ETIQUETA[1],
            look::tenue(),
            al
        ),
        space().height(DATO_VALOR[2]),
        linea(
            numero,
            propio.rejilla,
            DATO_VALOR[0],
            DATO_VALOR[1],
            look::tinta(),
            al
        ),
    ]
    .width((celdas as f32 * propio.rejilla_avance * DATO_VALOR[0]).ceil());
    let boton = |signo: &'static str, d: f32| {
        let caja = container(letra(
            signo,
            BOTON_LETRA,
            BOTON_LETRA,
            fade(look::tinta(), al),
        ))
        .center(BOTON)
        .style(move |_| container::Style::default().border(borde(fade(look::borde(), al), 0.0)));
        al_clic(caja, None, paso(size, d), responde)
    };
    row![dato, boton("−", -1.0), boton("+", 1.0)]
        .spacing(TAMANO_GAP)
        .align_y(Vertical::Bottom)
        .into()
}

/// Cuatro renglones en la fuente de la rejilla, a su tamaño y con sus colores. Lo que no cabe en la caja se corta.
fn prueba<'a>(propio: Propio, al: f32) -> Element<'a, Message> {
    let p = look::tema().rejilla;
    let [_, rojo, verde, amarillo, ..] = p.ansi;
    let trozo = |s: &'static str, [r, g, b]: Rgb| {
        span::<(), Font>(s).color(fade(Color::from_rgb8(r, g, b), al))
    };
    let texto = rich_text![
        span::<(), Font>("~/Sites/tsuba").color(fade(look::tenue(), al)),
        trozo(" main ", p.fg),
        trozo("❯", rojo),
        trozo(" cargo test\n   ", p.fg),
        trozo("Compiling", verde),
        trozo(" tsuba v0.1.0\n", p.fg),
        trozo("warning", amarillo),
        trozo(": unused variable: `dirty` → app.rs:212\n", p.fg),
        trozo(SIMBOLOS, p.fg),
    ]
    .font(propio.rejilla)
    .size(propio.tamano)
    .line_height(LineHeight::Absolute(propio.renglon.into()))
    .wrapping(Wrapping::None);
    let alto = PRUEBA_RENGLONES * propio.renglon + 2.0 * PRUEBA_PAD[0];
    container(texto)
        .padding(PRUEBA_PAD)
        .width(FUENTE_W)
        .height(alto.min(PRUEBA_MAX))
        .clip(true)
        .style(move |_| {
            container::Style::default().border(borde(fade(look::borde(), al), PRUEBA_RADIO))
        })
        .into()
}

#[cfg(test)]
mod tests {
    use iced::advanced::widget::Tree;
    use iced::keyboard::key::Named;
    use iced::{Point, Rectangle, window};
    use tsuba_sesion::ToSession;
    use tsuba_term::{Cmd, GridSize};

    use super::super::TAMANO;
    use super::super::temas::tests::{
        BAJA, anota, eventos, lugar, primer_mensaje, rueda, rueda_en, textos,
    };
    use super::super::tests::{abierta, en, flecha, vista_de};
    use super::*;
    use crate::app::tests::app;
    use crate::backend::tests::{Recorder, connected, eventually};
    use crate::bindings::Action;
    use crate::config::{self, Escritor};
    use crate::grid::PaneId;
    use crate::header::tests::{px, render};
    use crate::layout::Dir;
    use crate::look::LENTO;
    use crate::look::tests::Hueso;
    use crate::palette::tests::{fraunces, space_mono};
    use crate::panel_proyecto::tests::{donde, hay};
    use crate::tab_life::tests::with_tabs;
    use crate::temas::tests::carpeta;

    /// Las dos familias que vienen con la app: las pruebas no dependen de las instaladas.
    const SPACE: &str = look::UI_FONT_NAME;
    const FRAUNCES: &str = look::DISPLAY_FONT_NAME;

    /// La ventana de ajustes de `app` abierta en Fuente, quieta, con la rejilla en Space Mono a `size`. La lista trae
    /// también Fraunces, que no es monoespaciada pero mide distinto.
    fn en_fuente(app: &mut App, size: f32) -> window::Id {
        space_mono();
        fraunces();
        let id = abierta(app);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        app.ajustes.cambio = None;
        {
            let mut fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
            if resolve_family(&fonts.system, Some(FRAUNCES)) == FamilyOwned::Monospace {
                let db = fonts.system.db_mut();
                db.load_font_data(look::FRAUNCES.to_vec());
            }
        }
        app.ajustes.fuente.familias = [FRAUNCES, SPACE].map(str::to_owned).to_vec();
        let _ = app.update(pide(SPACE, size));
        let _ = app.asentar_fuente();
        id
    }

    fn pide(family: &str, size: f32) -> Message {
        Message::Fuente {
            family: Some(family.to_owned()),
            size,
        }
    }

    /// Lo que manda «−» o «+».
    fn pide_tamano(size: f32) -> Message {
        Message::Fuente { family: None, size }
    }

    fn guardada(family: Option<&str>, size: f32) -> Cambio {
        Cambio::Fuente {
            family: family.map(str::to_owned),
            size,
        }
    }

    /// Un clic en el centro del texto `t`, y lo que manda.
    fn clic(app: &mut App, t: &str) -> Vec<Message> {
        let p = donde(&textos(app), t).center();
        let mandan = eventos(app, &[(BAJA, p)]);
        for m in &mandan {
            let _ = app.update(m.clone());
        }
        mandan
    }

    #[test]
    fn only_monospaced_families() {
        let mut db = fontdb::Database::new();
        for data in [look::SPACE_MONO, look::FRAUNCES, look::FRAUNCES_ITALIC] {
            db.load_font_data(data.to_vec());
            db.load_font_data(data.to_vec());
        }
        let cara = db.faces().find(|f| f.monospaced).expect("Space Mono");
        let mut otra = cara.clone();
        for (nombre, monospaced) in [
            (".Oculta Mono", true),
            ("zeta Mono", true),
            ("Alfa Mono", true),
            ("Alfa Sans", false),
        ] {
            otra.families[0].0 = nombre.to_owned();
            otra.monospaced = monospaced;
            db.push_face_info(otra.clone());
        }
        // Por nombre, sin mirar mayúsculas.
        assert_eq!(familias(&db), ["Alfa Mono", SPACE, "zeta Mono"]);
    }

    #[test]
    fn the_size_stays_between_6_and_72() {
        let mut app = app();
        en_fuente(&mut app, 13.5);
        for (desde, boton, hasta, dice) in [
            (13.5, "+", 14.5, "14.5 pt"),
            (13.0, "−", 12.0, "12 pt"),
            (14.1, "+", 15.1, "15.1 pt"),
            (6.5, "−", 6.0, "6 pt"),
            (6.0, "−", 6.0, "6 pt"),
            (6.0, "+", 7.0, "7 pt"),
            (71.5, "+", 72.0, "72 pt"),
            (72.0, "+", 72.0, "72 pt"),
        ] {
            let _ = app.update(pide(SPACE, desde));
            let _ = app.asentar_fuente();
            let guardado = anota(&mut app);
            assert_eq!(clic(&mut app, boton).len(), 1, "{desde} {boton}");
            assert_eq!(app.font_size, hasta, "{desde} {boton}");
            assert!(hay(&textos(&app), dice), "{dice}");
            // En el tope no hay nada que guardar.
            let _ = app.asentar_fuente();
            let cambios = if desde == hasta {
                vec![]
            } else {
                vec![guardada(None, hasta)]
            };
            assert_eq!(guardado(), cambios, "{desde} {boton}");
        }
    }

    #[test]
    fn each_row_is_written_in_its_font() {
        let _hueso = Hueso;
        let mut app = app();
        en_fuente(&mut app, 13.5);
        let ts = textos(&app);
        for (familia, font) in [(SPACE, UI_FONT), (FRAUNCES, DISPLAY_FONT)] {
            let y = donde(&ts, familia).center_y();
            let muestra = ts
                .iter()
                .find(|(t, r)| t == MUESTRA && (r.center_y() - y).abs() < 2.0)
                .unwrap_or_else(|| panic!("{familia} no trae su muestra"));
            let mide = crate::font::ancho(MUESTRA, font, MUESTRA_LETRA);
            assert!((muestra.1.width - mide).abs() < 0.5, "{familia}: {mide}");
        }
        // «//» va solo en la elegida, y un clic en otra la cambia en la lista, en la rejilla y en la prueba.
        let marcada = |app: &App| {
            let ts = textos(app);
            let marcas: Vec<_> = ts
                .iter()
                .filter(|(t, r)| t == MARCA && r.x > 310.0)
                .collect();
            assert_eq!(marcas.len(), 1);
            let y = marcas[0].1.center_y();
            [SPACE, FRAUNCES].map(|f| (donde(&ts, f).center_y() - y).abs() < 2.0)
        };
        assert_eq!(marcada(&app), [true, false]);
        // La prueba, debajo de los botones, deja de verse igual.
        let y = donde(&ts, "+").y + BOTON;
        let prueba = |app: &App| {
            let pixels = render(vista_de(app), TAMANO);
            pixels[(y * TAMANO.width) as usize * 4..].to_vec()
        };
        let antes = prueba(&app);
        clic(&mut app, FRAUNCES);
        assert_eq!(marcada(&app), [false, true]);
        assert_eq!(app.family, FamilyOwned::Name(FRAUNCES.into()));
        assert_ne!(prueba(&app), antes);
    }

    /// Lo que mide cada panel de la sesión según el último `Resize` que le llegó.
    fn tamanos(t: &Recorder) -> std::collections::BTreeMap<PaneId, GridSize> {
        let mut tamanos = std::collections::BTreeMap::new();
        for m in t.got() {
            match m {
                ToSession::Spawn(s) => _ = tamanos.insert(s.pane, s.size),
                ToSession::Cmd {
                    pane,
                    cmd: Cmd::Resize(size),
                } => _ = tamanos.insert(pane, size),
                _ => {}
            }
        }
        tamanos
    }

    #[test]
    fn choosing_a_font_resizes_the_grid() {
        let t = Recorder::new();
        let mut app = connected(Ok(t.session()));
        en_fuente(&mut app, 13.5);
        let _ = app.action(Action::Split(Dir::Right));
        let esperados = |app: &App| {
            let v = app.visible().into_iter();
            v.map(|(id, r)| (id, app.metrics.grid_size((r.w, r.h))))
                .collect()
        };
        assert_eq!(app.visible().len(), 2);
        assert!(eventually(|| tamanos(&t) == esperados(&app)));
        let (antes, metricas) = (tamanos(&t), app.metrics);

        let _ = app.update(pide(SPACE, 27.0));
        assert_ne!(app.metrics, metricas);
        assert!(
            eventually(|| tamanos(&t) == esperados(&app)),
            "{:?}",
            tamanos(&t)
        );
        for (id, size) in tamanos(&t) {
            assert!(
                size.cols < antes[&id].cols && size.rows < antes[&id].rows,
                "{size:?}"
            );
        }
        // Otra familia al mismo tamaño también cambia la celda.
        let metricas = app.metrics;
        let _ = app.update(pide(FRAUNCES, 27.0));
        assert_ne!(app.metrics.cell_w, metricas.cell_w);
        assert!(eventually(|| tamanos(&t) == esperados(&app)));
        // La misma fuente otra vez no manda nada.
        let mandados = t.got().len();
        let _ = app.update(pide(FRAUNCES, 27.0));
        let _ = app.update(pide(FRAUNCES, 28.0));
        assert!(eventually(|| tamanos(&t) == esperados(&app)));
        assert_eq!(t.got().len(), mandados + 2, "uno por panel");
    }

    #[test]
    fn local_panes_take_the_new_size() {
        let sin_sesion = Err(tsuba_sesion::ConnectError::NoBinary);
        let mut app = connected(sin_sesion);
        en_fuente(&mut app, 13.5);
        let id = app.focused.expect("un panel");
        let filas = |app: &mut App| {
            let _ = app.update(Message::Wake);
            let (_, r) = app.visible()[0];
            let quiere = usize::from(app.metrics.grid((r.w, r.h)).1);
            (app.panes[&id].screen.rows.len(), quiere)
        };
        let llega = |app: &mut App| {
            eventually(|| {
                let (hay, quiere) = filas(app);
                hay == quiere
            })
        };
        assert!(llega(&mut app));
        let antes = filas(&mut app).1;
        let _ = app.update(pide(SPACE, 40.0));
        assert!(llega(&mut app));
        assert!(filas(&mut app).1 < antes);
    }

    #[test]
    fn many_clicks_save_once() {
        let mut app = app();
        let id = en_fuente(&mut app, 13.5);
        let guardado = anota(&mut app);
        let mut ultima = Task::none();
        for n in 1..=5 {
            ultima = app.update(pide_tamano(13.5 + n as f32));
            // La rejilla va con cada uno.
            assert_eq!(app.metrics.font_px, 13.5 + n as f32);
        }
        let vence = primer_mensaje(ultima).expect("el plazo");
        let Message::FuenteQuieta(pedido) = vence else {
            panic!("{vence:?}");
        };
        let _ = app.update(Message::FuenteQuieta(pedido - 1));
        assert_eq!(guardado(), []);
        let _ = app.update(vence.clone());
        let _ = app.update(vence);
        assert_eq!(guardado(), [guardada(None, 18.5)]);
        // Cerrar los ajustes con algo en espera lo guarda.
        let _ = app.update(pide(FRAUNCES, 18.5));
        assert_eq!(guardado().len(), 1);
        let _ = app.update(en(id, Message::Key(flecha(Named::Escape))));
        assert_eq!(guardado()[1..], [guardada(Some(FRAUNCES), 18.5)]);
    }

    #[test]
    fn the_font_comes_back_after_quitting() {
        let dir = carpeta("fuente-salir", &[]);
        let path = dir.join("tsuba.toml");
        let mut app = app();
        en_fuente(&mut app, 13.5);
        app.escritor = Some(Escritor::nuevo(path.clone()));
        let _ = app.update(pide(SPACE, 15.0));
        let _ = app.quit();
        assert!(eventually(|| {
            let font = config::load(&path).expect("se lee").0.font;
            (font.family.as_deref(), font.size) == (Some(SPACE), 15.0)
        }));
        std::fs::remove_dir_all(&dir).unwrap();
        // Al volver, Space Mono está aunque el sistema no la tenga.
        let fonts = FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        let otra_vez = resolve_family(&fonts.system, Some(SPACE));
        assert_eq!(otra_vez, FamilyOwned::Name(SPACE.into()));
    }

    #[test]
    fn a_family_that_disappears_does_not_crash() {
        let mut app = app();
        en_fuente(&mut app, 13.5);
        let guardado = anota(&mut app);
        // Sigue en la lista, pero ya no está: se queda la de antes.
        let f = &mut app.ajustes.fuente;
        f.familias.push("No Existe 123".to_owned());
        clic(&mut app, "No Existe 123");
        assert_eq!(app.family, FamilyOwned::Name(SPACE.into()));
        assert_eq!(app.ajustes.fuente.elegida, SPACE);
        // Con la configuración pidiendo una que no está, la rejilla va en la monoespaciada, y esa se marca.
        app.family = FamilyOwned::Monospace;
        let _ = app.leer_familias();
        assert_ne!(app.ajustes.fuente.elegida, SPACE);
        render(vista_de(&app), TAMANO);
        let _ = app.asentar_fuente();
        assert_eq!(guardado(), []);
    }

    #[test]
    fn without_a_family_the_one_in_use_is_marked() {
        let mut app = app();
        assert_eq!(app.family, FamilyOwned::Monospace);
        let _ = abierta(&mut app);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        let elegida = app.ajustes.fuente.elegida.clone();
        // La celda es la de esa familia.
        let suya = FamilyOwned::Name(elegida.as_str().into());
        assert_eq!(app.metrics, Metrics::new(&suya, app.font_size, 1.0));
        // La prueba se dibuja en ella, kanji incluidos.
        space_mono();
        fraunces();
        app.ajustes.cambio = None;
        render(vista_de(&app), TAMANO);
        // Abrir la sección no cambia ni guarda nada.
        let guardado = anota(&mut app);
        let _ = app.asentar_aspecto();
        assert_eq!(app.family, FamilyOwned::Monospace);
        assert_eq!(guardado(), []);
    }

    #[test]
    fn a_size_click_never_rewrites_the_family() {
        let dir = carpeta("fuente-tamano", &[]);
        let path = dir.join("tsuba.toml");
        // Una que no está en esta máquina, en unos «dotfiles» compartidos con otra; y ninguna.
        for (antes, despues) in [
            (
                "[font]\nfamily = \"No Existe 123\" # la de casa\n",
                "[font]\nfamily = \"No Existe 123\" # la de casa\nsize = 14.5\n",
            ),
            ("", "[font]\nsize = 14.5\n"),
        ] {
            std::fs::write(&path, antes).unwrap();
            space_mono();
            let mut app = app();
            let _ = abierta(&mut app);
            let _ = app.update(Message::AjustesElegir(lugar(ID)));
            app.ajustes.cambio = None;
            app.escritor = Some(Escritor::nuevo(path.clone()));
            clic(&mut app, "+");
            // La rejilla sigue con la misma, más grande.
            assert_eq!(app.family, FamilyOwned::Monospace);
            assert_eq!(app.metrics, Metrics::new(&app.family, 14.5, 1.0));
            let _ = app.quit();
            let queda = || std::fs::read_to_string(&path).unwrap();
            assert!(eventually(|| queda() != antes));
            assert_eq!(queda(), despues);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_chosen_family_is_saved_with_the_next_size() {
        let mut app = app();
        en_fuente(&mut app, 13.5);
        let guardado = anota(&mut app);
        clic(&mut app, FRAUNCES);
        clic(&mut app, "+");
        let _ = app.asentar_fuente();
        assert_eq!(guardado(), [guardada(Some(FRAUNCES), 14.5)]);
        // Ya guardada, el siguiente «+» solo escribe el tamaño.
        clic(&mut app, "+");
        let _ = app.asentar_fuente();
        assert_eq!(guardado()[1..], [guardada(None, 15.5)]);
    }

    #[test]
    fn clicking_the_marked_row_saves_a_family_not_configured() {
        space_mono();
        let mut app = app();
        let _ = abierta(&mut app);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        app.ajustes.cambio = None;
        let elegida = app.ajustes.fuente.elegida.clone();
        app.ajustes.fuente.familias = vec![elegida.clone()];
        let guardado = anota(&mut app);
        clic(&mut app, &elegida);
        let _ = app.asentar_fuente();
        assert_eq!(app.family, FamilyOwned::Name(elegida.as_str().into()));
        assert_eq!(guardado(), [guardada(Some(&elegida), 13.5)]);
        // Ya es la configurada: otro clic no cambia nada.
        clic(&mut app, &elegida);
        let _ = app.asentar_fuente();
        assert_eq!(guardado().len(), 1);
    }

    /// Veinte familias, con la elegida en el lugar `i`.
    fn muchas(app: &mut App, i: usize) {
        let f = &mut app.ajustes.fuente;
        f.familias = (0..20).map(|n| format!("familia-{n:02}")).collect();
        f.elegida = f.familias[i].clone();
    }

    #[test]
    fn the_chosen_one_is_in_sight_when_the_section_opens() {
        let mut app = app();
        en_fuente(&mut app, 13.5);
        for i in [0, 9, 19] {
            muchas(&mut app, i);
            let (vista, adentro, corrido) = rueda(&app, app.mostrar_familia());
            assert!(adentro.height > vista.height);
            let y = donde(&textos(&app), &format!("familia-{i:02}")).center_y() - corrido.y;
            assert!(
                y - RENGLON / 2.0 >= vista.y - 1.0
                    && y + RENGLON / 2.0 <= vista.y + vista.height + 1.0,
                "{i}: {y} en {vista:?}"
            );
            // Lo demás sigue en la ventana.
            assert!(donde(&textos(&app), "TAMAÑO").y < TAMANO.height - 100.0);
        }
    }

    #[test]
    fn the_chosen_one_is_in_sight_when_the_window_opens() {
        // La ventana se abre después de pedir la lista: lo que se corra antes se pierde.
        let mut app = app();
        let id = en_fuente(&mut app, 13.5);
        muchas(&mut app, 19);
        let abre = window::Event::Opened {
            position: None,
            size: TAMANO,
        };
        let task = app.update(en(id, Message::Window(abre)));
        assert!(rueda(&app, task).2.y > 0.0);
    }

    #[test]
    fn the_list_stays_put_when_the_sheet_settles() {
        // De Temas a Fuente, en el mismo árbol de widgets, como la app: lo que se corrió la lista al llegar la hoja
        // sigue corrido cuando la que sale ya no está.
        let mut app = app();
        en_fuente(&mut app, 13.5);
        muchas(&mut app, 19);
        let _ = app.update(Message::AjustesElegir(lugar("temas")));
        app.ajustes.cambio = None;
        let mut tree = Tree::empty();
        rueda_en(&app, &mut tree, Task::none());
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        muchas(&mut app, 19);
        let corrido = |app: &App, tree: &mut Tree, task| {
            let listas = rueda_en(app, tree, task);
            let de_fuente =
                |l: &&(Rectangle, Rectangle, iced::Vector)| l.1.height == 20.0 * RENGLON;
            listas.iter().find(de_fuente).expect("la lista").2.y
        };
        let llega = corrido(&app, &mut tree, app.mostrar_familia());
        assert!(llega > 0.0);
        let _ = app.update(Message::Frame(app.now + LENTO * 3));
        assert_eq!(corrido(&app, &mut tree, Task::none()), llega);
    }

    #[test]
    fn the_sample_never_leaves_its_box() {
        let _hueso = Hueso;
        let mut app = app();
        en_fuente(&mut app, 13.0);
        let caja = |app: &App| {
            let y = donde(&textos(app), "+").y;
            Rectangle::new(
                Point::new(300.0 + HOJA.left, y),
                Size::new(FUENTE_W, TAMANO.height - y),
            )
        };
        let antes = (caja(&app), textos(&app), render(vista_de(&app), TAMANO));
        let _ = app.update(pide(SPACE, 72.0));
        let despues = (caja(&app), textos(&app), render(vista_de(&app), TAMANO));
        // Nada se mueve: ni la lista ni los botones.
        assert_eq!(antes.0, despues.0);
        assert_eq!(donde(&antes.1, FRAUNCES), donde(&despues.1, FRAUNCES));
        assert_eq!(donde(&antes.1, "−"), donde(&despues.1, "−"));
        // Los px que cambian son los del número y los de la caja, que deja el margen de abajo.
        let numero = donde(&despues.1, "72 pt").expand(3.0);
        let mut caja = despues.0;
        caja.height -= HOJA.bottom;
        let mut cambian = 0;
        for (i, (p, q)) in antes.2.chunks(4).zip(despues.2.chunks(4)).enumerate() {
            let w = TAMANO.width as usize;
            let p_en = Point::new((i % w) as f32, (i / w) as f32);
            if p != q {
                cambian += 1;
                assert!(caja.contains(p_en) || numero.contains(p_en), "{p_en:?}");
            }
        }
        assert!(cambian > 1000, "la prueba se ve en grande");
    }

    #[test]
    fn the_chosen_row_is_a_pill() {
        let _hueso = Hueso;
        let mut app = app();
        en_fuente(&mut app, 13.5);
        let ts = textos(&app);
        let pixels = render(vista_de(&app), TAMANO);
        for (familia, color) in [(SPACE, look::tinta()), (FRAUNCES, look::alzado())] {
            let y = donde(&ts, familia).center_y();
            let p = px(&pixels, TAMANO.width, 300.0 + HOJA.left + 4.0, y);
            assert!(crate::header::tests::is(p, color), "{familia}: {p:?}");
        }
    }

    #[test]
    fn the_texts_come_in_both_languages() {
        let mut app = app();
        en_fuente(&mut app, 13.5);
        for (lang, dice) in [
            (
                "es",
                [
                    "Fuente",
                    "字 · ASPECTO",
                    "la de la rejilla · se guarda en tsuba.toml",
                    "TAMAÑO",
                ],
            ),
            (
                "en",
                [
                    "Font",
                    "字 · APPEARANCE",
                    "the grid's own · saved in tsuba.toml",
                    "SIZE",
                ],
            ),
        ] {
            app.lang = lang;
            let ts = textos(&app);
            for t in dice.iter().chain(&["LITTERA", "字", "13.5 pt", SPACE]) {
                donde(&ts, t);
            }
        }
    }

    /// `TSUBA_TEMA=aztlan TSUBA_FUENTE=72 TSUBA_FUENTE_PNG=fuente.png cargo test -p tsuba paints_the_font --
    /// --ignored`: la sección con ese tema, ese tamaño y, con `TSUBA_FAMILIA`, esa familia, como en el boceto.
    #[test]
    #[ignore = "escribe un PNG para compararlo a ojo con el boceto"]
    fn paints_the_font() {
        let _hueso = Hueso;
        space_mono();
        fraunces();
        let out = std::env::var("TSUBA_FUENTE_PNG").expect("falta TSUBA_FUENTE_PNG");
        let mut app = with_tabs(&["a"], 0);
        let _ = abierta(&mut app);
        let _ = app.update(Message::AjustesElegir(lugar(ID)));
        if let Ok(nombre) = std::env::var("TSUBA_TEMA") {
            let todos = crate::tema::tests::los_14();
            let (_, tema) = todos.iter().find(|t| t.0 == nombre).expect("hay tal tema");
            app.cambiar_tema(*tema);
        }
        let familia = std::env::var("TSUBA_FAMILIA").unwrap_or(app.ajustes.fuente.elegida.clone());
        let size = std::env::var("TSUBA_FUENTE").map_or(13.0, |s| s.parse().expect("un número"));
        let _ = app.update(pide(&familia, size));
        app.ajustes.cambio = None;
        let mut tree = Tree::empty();
        rueda_en(&app, &mut tree, app.mostrar_familia());
        ::image::save_buffer(
            out,
            &crate::header::tests::render_en(&mut tree, vista_de(&app), TAMANO),
            TAMANO.width as u32,
            TAMANO.height as u32,
            ::image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    }
}
